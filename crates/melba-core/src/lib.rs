//! Shared Apple Music / Melba utilities used across `melbad`, `melba` (GUI),
//! and `melba-tui` (TUI) with zero external dependencies.

use std::fmt::Write as _;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

/// Validate and normalize a two-letter Apple Music storefront code (e.g. `jp`, `us`, `gb`).
pub fn normalize_storefront(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.len() == 2 && s.bytes().all(|b| b.is_ascii_alphabetic()) {
        Some(s.to_ascii_lowercase())
    } else {
        None
    }
}

/// Truncate `s` to at most `max_bytes` without splitting a UTF-8 codepoint.
pub fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Fill Apple Music `{w}x{h}` artwork URL template placeholders.
pub fn artwork_url(template: &str, width: u32, height: u32) -> String {
    template
        .replace("{w}", &width.to_string())
        .replace("{h}", &height.to_string())
        .replace("{c}", "bb")
        .replace("{f}", "jpg")
}

/// Only an `https://` URL without whitespace may be fetched as remote artwork.
pub fn artwork_url_ok(url: &str) -> bool {
    url.starts_with("https://") && url.len() > 8 && !url.contains(char::is_whitespace)
}

/// Apple Music library resource IDs (`i.*`, `l.*`, `r.*`, `p.*`) cannot be
/// passed directly to catalog endpoints.
pub fn is_library_id(id: &str) -> bool {
    id.starts_with("i.") || id.starts_with("l.") || id.starts_with("r.") || id.starts_with("p.")
}

/// Map `stream:<id>` or `melba:{kind}:{id}` / legacy `spotify:{kind}:{id}` to
/// `(apple_kind, id)`.
pub fn apple_ref(uri: &str) -> Option<(&'static str, &str)> {
    if let Some(id) = uri.strip_prefix("stream:") {
        return Some(("songs", id));
    }
    let rest = uri
        .strip_prefix("melba:")
        .or_else(|| uri.strip_prefix("spotify:"))?;
    let (kind, id) = rest.split_once(':')?;
    let kind = match kind {
        "track" => "songs",
        "album" => "albums",
        "artist" => "artists",
        "playlist" => "playlists",
        _ => return None,
    };
    Some((kind, id))
}

/// Normalize a queue entry into the daemon's D-Bus/MPRIS URI form: bare local
/// paths become percent-encoded `file://` URIs; `stream:`, `preview:`, and
/// scheme URIs pass through unchanged.
pub fn track_uri(orig: &str) -> String {
    if orig.contains("://") || orig.starts_with("preview:") || orig.starts_with("stream:") {
        orig.to_string()
    } else {
        let mut u = String::from("file://");
        for b in orig.as_bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' | b'~' => {
                    u.push(*b as char);
                }
                _ => {
                    let _ = write!(u, "%{b:02X}");
                }
            }
        }
        u
    }
}

/// Extract the MusicKit JS bundle path (`/assets/index~*.js` or `/assets/index.*.js`)
/// from the `music.apple.com` storefront HTML.
pub fn extract_js_path(html: &str) -> Option<String> {
    for needle in ["/assets/index~", "/assets/index."] {
        if let Some(i) = html.find(needle) {
            let rest = &html[i..];
            let end = rest.find('"').unwrap_or(rest.len());
            let p = &rest[..end];
            let is_js = std::path::Path::new(p)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("js"));
            if is_js {
                return Some(p.to_string());
            }
        }
    }
    None
}

/// Minimal URL-safe base64 decoder (unpadded, used for JWT payload claims).
pub fn b64url_decode(s: &str) -> Result<Vec<u8>, &'static str> {
    let mut v = Vec::new();
    let mut acc = 0u32;
    let mut n = 0;
    for c in s.chars() {
        let d = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '-' => 62,
            '_' => 63,
            '=' => break,
            _ => return Err("invalid base64url"),
        };
        acc = (acc << 6) | d;
        n += 6;
        if n >= 8 {
            n -= 8;
            v.push((acc >> n) as u8);
        }
    }
    Ok(v)
}

/// TTML timestamp (`s(.mmm)[s]`, `mm:ss(.mmm)`, `h:mm:ss(.mmm)`) → milliseconds.
/// UTF-8 safe and overflow-checked.
pub fn ttml_ms(t: &str) -> Option<u32> {
    let t = t.trim();
    let t = t.strip_suffix('s').unwrap_or(t);
    if t.is_empty() || t.starts_with('-') {
        return None;
    }
    let (hms, frac) = t.split_once('.').unwrap_or((t, ""));
    let parts: Vec<&str> = hms.split(':').collect();
    let (h, m, s): (u32, u32, u32) = match parts.as_slice() {
        [s] => (0, 0, s.parse().ok()?),
        [m, s] => (0, m.parse().ok()?, s.parse().ok()?),
        [h, m, s] => (h.parse().ok()?, m.parse().ok()?, s.parse().ok()?),
        _ => return None,
    };
    if !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let ms: u32 = match frac.len() {
        0 => 0,
        1..=3 => frac.parse::<u32>().ok()? * 10u32.pow(3 - frac.len() as u32),
        _ => frac.get(..3)?.parse().ok()?,
    };
    let total_secs = h
        .checked_mul(60)?
        .checked_add(m)?
        .checked_mul(60)?
        .checked_add(s)?;
    total_secs.checked_mul(1000)?.checked_add(ms)
}

/// One parsed TTML lyric line (`at_ms`, unescaped text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TtmlLine {
    pub at_ms: Option<u32>,
    pub text: String,
}

fn ttml_attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let key = format!("{name}=\"");
    let start = tag.find(&key)? + key.len();
    let end = tag[start..].find('"')? + start;
    Some(&tag[start..end])
}

fn ttml_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
}

/// Parse Apple Music TTML XML into timed lyric lines (folding nested word `<span>`s).
pub fn parse_ttml(ttml: &str) -> Vec<TtmlLine> {
    let mut lines = Vec::new();
    let b = ttml.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let Some(e) = ttml[i..].find('>').map(|e| i + e) else {
            break;
        };
        let tag = &ttml[i + 1..e];
        i = e + 1;
        if !tag.starts_with("p ") && !tag.starts_with("p\t") {
            continue;
        }
        let (Some(begin), Some(_end)) = (ttml_attr(tag, "begin"), ttml_attr(tag, "end")) else {
            continue;
        };
        let close = ttml[i..].find("</p>").map_or(ttml.len(), |c| i + c);
        let mut text = String::new();
        let mut j = i;
        while j < close {
            if ttml[j..].starts_with('<') {
                j += ttml[j..].find('>').map_or(close - j, |e| e + 1);
            } else {
                let next = ttml[j..close].find('<').map_or(close, |n| j + n);
                text.push_str(&ttml[j..next]);
                j = next;
            }
        }
        let text = ttml_unescape(text.trim());
        if !text.is_empty() {
            lines.push(TtmlLine {
                at_ms: ttml_ms(begin),
                text,
            });
        }
    }
    lines
}

/// Resolve `$XDG_*_HOME/melba/<name>` with `$HOME` fallback, returning `None`
/// when neither an absolute XDG directory nor an absolute `$HOME` is available.
/// Non-absolute XDG env values are ignored per the XDG Base Directory Specification.
pub fn try_xdg_melba_path(var: &str, fallback: &str, name: &str) -> Option<PathBuf> {
    let dir = std::env::var(var)
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|h| h.join(fallback))
        })?;
    Some(dir.join("melba").join(name))
}

/// `$XDG_*_HOME/melba/<name>` with `$HOME` fallback; non-absolute XDG env values
/// are ignored per the XDG Base Directory Specification.
pub fn xdg_melba_path(var: &str, fallback: &str, name: &str) -> PathBuf {
    try_xdg_melba_path(var, fallback, name)
        .unwrap_or_else(|| PathBuf::from(fallback).join("melba").join(name))
}

/// Shared Melba artwork disk cache directory (`~/.cache/melba/art`).
pub fn art_cache_dir() -> PathBuf {
    xdg_melba_path("XDG_CACHE_HOME", ".cache", "art")
}

/// Shared Melba account-scoped cache root (`~/.cache/melba/accounts`).
pub fn accounts_cache_dir() -> PathBuf {
    xdg_melba_path("XDG_CACHE_HOME", ".cache", "accounts")
}

/// Lock filename under the Melba state directory shared by `melbad`, `melba`
/// (GUI), and `melba-tui` (TUI) to track live frontends via kernel file locks.
pub const FRONTEND_LEASE_FILE: &str = "frontends.lock";

/// Resolve the default shared frontend lease lock path, or `None` when neither
/// an absolute `$XDG_STATE_HOME` nor an absolute `$HOME` is set.
pub fn try_frontend_lease_path() -> Option<PathBuf> {
    try_xdg_melba_path("XDG_STATE_HOME", ".local/state", FRONTEND_LEASE_FILE)
}

/// Default path of the shared frontend lease lock (`$XDG_STATE_HOME/melba/frontends.lock`).
pub fn frontend_lease_path() -> PathBuf {
    xdg_melba_path("XDG_STATE_HOME", ".local/state", FRONTEND_LEASE_FILE)
}

/// Frontend lease lock path inside an explicit Melba state directory (`<state_dir>/frontends.lock`).
pub fn frontend_lease_path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FRONTEND_LEASE_FILE)
}

/// Kernel-backed shared file lock held by each running Melba frontend (`melba`
/// GUI or `melba-tui`).
///
/// Multiple frontends hold shared locks simultaneously; when the last frontend
/// exits — cleanly or abruptly via `SIGHUP` / `SIGTERM` / `SIGKILL` — the OS
/// immediately releases its lock and [`any_frontend_active_at`] becomes `false`.
/// Rust opens files with `O_CLOEXEC` on Unix, so a child `melbad` process
/// spawned by a frontend never inherits the lease descriptor.
#[derive(Debug)]
pub struct FrontendLease {
    _file: File,
    path: PathBuf,
}

impl FrontendLease {
    /// Acquire a frontend lease at the default state path.
    /// Fails instead of creating a cwd-relative lock file when neither an
    /// absolute `XDG_STATE_HOME` nor an absolute `HOME` is configured.
    pub fn acquire() -> std::io::Result<Self> {
        let path = try_frontend_lease_path().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "cannot resolve frontend lease path: neither absolute XDG_STATE_HOME nor HOME is set",
            )
        })?;
        Self::acquire_at(path)
    }

    /// Acquire a frontend lease inside an explicit Melba state directory.
    pub fn acquire_in(state_dir: &Path) -> std::io::Result<Self> {
        Self::acquire_at(frontend_lease_path_in(state_dir))
    }

    /// Acquire a frontend lease at an explicit lock file path.
    pub fn acquire_at(path: PathBuf) -> std::io::Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        file.lock_shared()?;
        Ok(Self { _file: file, path })
    }

    /// The lock file path held by this lease.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Returns `true` while at least one Melba frontend holds a [`FrontendLease`]
/// at the default state path.
pub fn any_frontend_active() -> bool {
    try_frontend_lease_path().is_some_and(|path| any_frontend_active_at(&path))
}

/// Returns `true` while at least one Melba frontend holds a [`FrontendLease`]
/// inside `state_dir`.
pub fn any_frontend_active_in(state_dir: &Path) -> bool {
    any_frontend_active_at(&frontend_lease_path_in(state_dir))
}

/// Returns `true` while at least one Melba frontend holds a [`FrontendLease`]
/// at `path`.
pub fn any_frontend_active_at(path: &Path) -> bool {
    let file = match OpenOptions::new().read(true).write(true).open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return false,
        Err(_) => return true,
    };
    match file.try_lock() {
        Ok(()) => {
            // Exclusive lock succeeded -> zero shared leases are held.
            let _ = file.unlock();
            false
        }
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(_)) => true,
    }
}

/// Locate the `melbad` executable for a frontend binary:
/// 1. Sibling `melbad` next to `current_exe` (installed / portable layout).
/// 2. Workspace root `target/<profile>/melbad` when running an uninstalled
///    frontend binary from `<repo>/crates/<frontend>/target/<profile>/<bin>`.
/// 3. Bare `"melbad"` resolved via `PATH`.
pub fn resolve_melbad_binary(current_exe: Option<&Path>) -> PathBuf {
    if let Some(exe) = current_exe {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("melbad");
            if sibling.is_file() {
                return sibling;
            }
            // Dev checkout: `<repo>/crates/<crate>/target/<profile>/<bin>`
            if let Some(profile) = dir.file_name() {
                let target_dir = dir.parent();
                let crate_dir = target_dir.and_then(Path::parent);
                let crates_dir = crate_dir.and_then(Path::parent);
                let repo_root = crates_dir.and_then(Path::parent);
                if target_dir.and_then(Path::file_name) == Some(std::ffi::OsStr::new("target"))
                    && crates_dir.and_then(Path::file_name) == Some(std::ffi::OsStr::new("crates"))
                {
                    if let Some(root) = repo_root {
                        let dev_bin = root.join("target").join(profile).join("melbad");
                        if dev_bin.is_file() {
                            return dev_bin;
                        }
                    }
                }
            }
        }
    }
    PathBuf::from("melbad")
}

/// Exact artwork cache filename matching `crates/melba/src/images.rs` (`sha1(url)` hex).
pub fn art_cache_filename(url: &str) -> String {
    let digest = sha1(url.as_bytes());
    let mut name = String::with_capacity(40);
    for byte in digest {
        let _ = write!(name, "{byte:02x}");
    }
    name
}

/// Pure-Rust SHA-1 (RFC 3174) used solely as a non-cryptographic cache filename
/// key matching `crates/melba/src/images.rs` without adding external crates.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xefcd_ab89;
    let mut h2: u32 = 0x98ba_dcfe;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xc3d2_e1f0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (i, &word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ed9_eba1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc),
                _ => (b ^ c ^ d, 0xca62_c1d6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    for (i, h) in [h0, h1, h2, h3, h4].iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&h.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_matches_rfc3174_vector() {
        assert_eq!(
            art_cache_filename("abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
    }

    #[test]
    fn ttml_ms_supports_all_apple_formats_and_multibyte_safely() {
        assert_eq!(ttml_ms("12.5s"), Some(12_500));
        assert_eq!(ttml_ms("75.250"), Some(75_250));
        assert_eq!(ttml_ms("01:02.3"), Some(62_300));
        assert_eq!(ttml_ms("1:00:00"), Some(3_600_000));
        assert_eq!(ttml_ms("01:02.日本語"), None);
        assert_eq!(ttml_ms("-1.0"), None);
    }

    #[test]
    fn storefront_and_utf8_truncate() {
        assert_eq!(normalize_storefront(" JP "), Some("jp".into()));
        assert_eq!(normalize_storefront("usa"), None);
        assert_eq!(truncate_utf8("あいう", 4), "あ");
    }

    #[test]
    fn frontend_lease_tracks_multiple_concurrent_holders_until_last_drops() {
        let dir = std::env::temp_dir().join(format!(
            "melba-core-lease-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = frontend_lease_path_in(&dir);
        assert!(!any_frontend_active_at(&path));

        let gui = FrontendLease::acquire_at(path.clone()).unwrap();
        assert!(any_frontend_active_at(&path));

        let tui = FrontendLease::acquire_at(path.clone()).unwrap();
        assert!(any_frontend_active_at(&path));

        // Dropping one frontend must keep the lease active for the remaining one.
        drop(gui);
        assert!(any_frontend_active_at(&path));

        // Dropping the last frontend clears the lease immediately.
        drop(tui);
        assert!(!any_frontend_active_at(&path));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_melbad_binary_prefers_sibling_then_workspace_root_then_path() {
        let dir = std::env::temp_dir().join(format!(
            "melba-core-bin-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let tui_dir = dir.join("crates/melba-tui/target/debug");
        let root_dir = dir.join("target/debug");
        std::fs::create_dir_all(&tui_dir).unwrap();
        std::fs::create_dir_all(&root_dir).unwrap();
        let tui_exe = tui_dir.join("melba-tui");
        std::fs::write(&tui_exe, b"").unwrap();

        // Neither sibling nor root melbad exists -> PATH fallback.
        assert_eq!(
            resolve_melbad_binary(Some(&tui_exe)),
            PathBuf::from("melbad")
        );

        // Workspace root melbad exists -> dev checkout fallback finds it.
        let root_melbad = root_dir.join("melbad");
        std::fs::write(&root_melbad, b"").unwrap();
        assert_eq!(resolve_melbad_binary(Some(&tui_exe)), root_melbad);

        // Installed sibling melbad takes highest priority.
        let sibling_melbad = tui_dir.join("melbad");
        std::fs::write(&sibling_melbad, b"").unwrap();
        assert_eq!(resolve_melbad_binary(Some(&tui_exe)), sibling_melbad);

        assert_eq!(resolve_melbad_binary(None), PathBuf::from("melbad"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
