// Melba-side file (no upstream counterpart): TTML → model::Lyrics parser,
// ported verbatim from crates/melba/src/mk.rs's ttml_* helpers onto the
// TUI's Lyrics type.
use crate::model::{LyricLine, Lyrics};

/// `s(.mmm)[s]` / `mm:ss(.mmm)` / `h:mm:ss(.mmm)` → ms.
fn ttml_ms(t: &str) -> Option<u32> {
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

/// TTML → synced lyrics lines. `<p begin end>` becomes one `LyricLine`;
/// timed `<span>` word spans are folded into their line's text.
pub(crate) fn ttml_to_lyrics(ttml: &str) -> Lyrics {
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
            lines.push(LyricLine {
                at_ms: ttml_ms(begin),
                text,
            });
        }
    }
    let synced = !lines.is_empty() && lines.iter().all(|l: &LyricLine| l.at_ms.is_some());
    Lyrics {
        lines,
        synced,
        instrumental: false,
    }
}
