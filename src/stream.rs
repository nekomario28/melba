//! Full-track subscription playback: `stream:<id>` queue entries.
//!
//! Resolution order per track:
//!   1. lossless — catalog extendedAssetUrls.enhancedHls → ALAC variant →
//!      cbcs decrypt with content keys from a configured local wrapper
//!      (`~/.config/melba/config.json` → {"wrapper_url": "http://…"}).
//!   2. fallback — webPlayback ctrp (Widevine cenc) AAC-256 → per-sample
//!      decrypt inside the installed browser CDM.
//!
//! Both paths produce one VirtualMedia: a lazily-fetched, decrypted fMP4
//! byte stream handed to symphonia's isomp4 reader — so queueing, seek,
//! gapless stream reuse and the bit-perfect sink pick all behave exactly
//! as for local files.

use std::io::{Read, Seek};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use melba_cdm::stream as ams;
use symphonia::core::errors::{Error as SymphoniaError, Result as SymphoniaResult, SeekErrorKind};
use symphonia::core::formats::{
    Cue, FormatOptions, FormatReader, Packet, SeekMode, SeekTo, SeekedTo, Track,
};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::{Metadata, MetadataOptions};
use symphonia::core::probe::Hint;

use crate::audio::{self, ProbedFile};

/// Parse a `stream:[<storefront>:]<song-id>` queue entry.
pub fn stream_parts(s: &str) -> Option<(String, String)> {
    let rest = s.strip_prefix("stream:")?;
    let mut it = rest.rsplitn(2, ':');
    let id = it.next()?.to_string();
    let cc = it.next().map(String::from);
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let cc = match cc.as_deref() {
        // `stream::id` carries an empty storefront slot — treat it the
        // same as a bare id rather than building a malformed URL
        None | Some("") => crate::musickit::storefront().to_string(),
        Some(c) if c.len() == 2 && c.chars().all(|x| x.is_ascii_alphabetic()) => {
            c.to_ascii_lowercase()
        }
        // anything else in that slot means the URI is malformed, not
        // a stream entry with an exotic storefront
        Some(_) => return None,
    };
    Some((cc, id))
}

/// Locate a Widevine CDM shared object from an installed browser.
pub fn cdm_so() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let mut cands = Vec::new();
    // config.json may override
    if let Some(p) = crate::config::config().cdm_path.as_deref() {
        cands.push(PathBuf::from(p));
    }
    for base in [
        home.join(".config/vivaldi/WidevineCdm"),
        home.join(".config/google-chrome/WidevineCdm"),
        home.join(".config/chromium/WidevineCdm"),
        home.join(".config/BraveSoftware/Brave-Browser/WidevineCdm"),
    ] {
        if let Ok(rd) = std::fs::read_dir(&base) {
            for e in rd.flatten() {
                cands.push(
                    e.path()
                        .join("_platform_specific/linux_x64/libwidevinecdm.so"),
                );
            }
        }
    }
    cands.into_iter().find(|p| p.exists())
}

fn cdm_store() -> Option<PathBuf> {
    crate::config::xdg_dir("XDG_DATA_HOME", ".local/share")
        .map(|p| p.join("melba").join("cdm-store"))
}

/// symphonia MediaSource over the lazy decrypted stream.
///
trait FragmentMedia: Send {
    fn is_seg_loaded(&self, seg: usize) -> bool;
    fn seg_for_ms(&self, ms: u64) -> Option<usize>;
    fn window_len(&self, start_seg: usize) -> u64;
    fn read_window_at(
        &mut self,
        start_seg: usize,
        pos: u64,
        buf: &mut [u8],
    ) -> std::io::Result<usize>;
    fn load_seg_base_ts(&mut self, seg: usize) -> std::io::Result<Option<u64>>;
}

impl FragmentMedia for ams::VirtualMedia {
    fn is_seg_loaded(&self, seg: usize) -> bool {
        self.is_seg_loaded(seg)
    }
    fn seg_for_ms(&self, ms: u64) -> Option<usize> {
        self.seg_for_ms(ms)
    }
    fn window_len(&self, start_seg: usize) -> u64 {
        self.window_len(start_seg)
    }
    fn read_window_at(
        &mut self,
        start_seg: usize,
        pos: u64,
        buf: &mut [u8],
    ) -> std::io::Result<usize> {
        self.read_window_at(start_seg, pos, buf)
            .map_err(|e| std::io::Error::other(e.to_string()))
    }
    fn load_seg_base_ts(&mut self, seg: usize) -> std::io::Result<Option<u64>> {
        self.load_seg_base_ts(seg)
            .map_err(|e| std::io::Error::other(e.to_string()))
    }
}

/// Symphonia MediaSource over a windowed view `[clean_init][seg[start_seg]..]`
/// of a fragmented MP4 stream.
///
/// While Symphonia's `isomp4` reader runs `try_new`, reporting
/// `is_seekable() == false` stops its top-level atom scan at the first
/// `moof` instead of walking every fragment to EOF (which would otherwise
/// download and decrypt the entire track before the first sample plays).
/// Right after `open_media` returns, `probing` clears so playback and
/// seeking use the full seekable stream.
pub struct AmSource {
    media: Arc<Mutex<dyn FragmentMedia>>,
    probing: Arc<AtomicBool>,
    start_seg: usize,
    pos: u64,
}

impl AmSource {
    fn windowed(
        media: Arc<Mutex<dyn FragmentMedia>>,
        start_seg: usize,
        probing: Arc<AtomicBool>,
    ) -> Self {
        Self {
            media,
            probing,
            start_seg,
            pos: 0,
        }
    }
}

impl Read for AmSource {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        // a panicking mid-decode read poisons the lock — recover the
        // guard instead of panicking again, which would kill the
        // decode thread
        let media = Arc::clone(&self.media);
        let start_seg = self.start_seg;
        let pos = self.pos;
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut guard = media.lock().unwrap_or_else(|e| e.into_inner());
            guard.read_window_at(start_seg, pos, buf)
        }))
        .unwrap_or_else(|_| Err(std::io::Error::other("decrypt read panicked")))?;
        self.pos += res as u64;
        Ok(res)
    }
}
impl Seek for AmSource {
    fn seek(&mut self, p: std::io::SeekFrom) -> std::io::Result<u64> {
        let len = self
            .media
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .window_len(self.start_seg);
        let next = match p {
            std::io::SeekFrom::Start(v) => v as i128,
            std::io::SeekFrom::End(v) => len as i128 + v as i128,
            std::io::SeekFrom::Current(v) => self.pos as i128 + v as i128,
        };
        if !(0..=u64::MAX as i128).contains(&next) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "seek out of range",
            ));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}
impl MediaSource for AmSource {
    fn is_seekable(&self) -> bool {
        !self.probing.load(Ordering::Acquire)
    }
    fn byte_len(&self) -> Option<u64> {
        Some(
            self.media
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .window_len(self.start_seg),
        )
    }
}

fn open_windowed_reader(
    media: Arc<Mutex<dyn FragmentMedia>>,
    start_seg: usize,
) -> SymphoniaResult<Box<dyn FormatReader>> {
    let probing = Arc::new(AtomicBool::new(true));
    let source = AmSource::windowed(media, start_seg, Arc::clone(&probing));
    let mss = MediaSourceStream::new(Box::new(source), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("m4a");
    let res = symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    );
    probing.store(false, Ordering::Release);
    res.map(|probed| probed.format)
}

/// FormatReader wrapper that makes arbitrary seeks in fragmented Apple Music
/// streams O(1) in network & decryption cost: instead of letting Symphonia's
/// `IsoMp4Reader` walk and decrypt every intermediate segment `seg[1..target]`,
/// seeks outside the already-loaded window jump straight to `[clean_init][seg[target]..]`,
/// reading exact `tfdt` timestamps and seeking sample-accurately inside `seg[target]`.
struct AmFormatReader {
    media: Arc<Mutex<dyn FragmentMedia>>,
    inner: Box<dyn FormatReader>,
    window_start_seg: usize,
    window_base_ts: u64,
}

impl AmFormatReader {
    fn new(media: Arc<Mutex<dyn FragmentMedia>>, inner: Box<dyn FormatReader>) -> Self {
        Self {
            media,
            inner,
            window_start_seg: 0,
            window_base_ts: 0,
        }
    }

    fn resolve_seek_target(&self, to: SeekTo) -> SymphoniaResult<(u32, u64, u64)> {
        let tracks = self.inner.tracks();
        let (track_id, track, ts, time) = match to {
            SeekTo::TimeStamp { ts, track_id } => {
                let track = tracks
                    .iter()
                    .find(|t| t.id == track_id)
                    .ok_or(SymphoniaError::SeekError(SeekErrorKind::Unseekable))?;
                let tb = track
                    .codec_params
                    .time_base
                    .ok_or(SymphoniaError::SeekError(SeekErrorKind::Unseekable))?;
                (track_id, track, ts, tb.calc_time(ts))
            }
            SeekTo::Time { time, track_id } => {
                let track = match track_id {
                    Some(id) => tracks.iter().find(|t| t.id == id),
                    None => tracks.first(),
                }
                .ok_or(SymphoniaError::SeekError(SeekErrorKind::Unseekable))?;
                let tb = track
                    .codec_params
                    .time_base
                    .ok_or(SymphoniaError::SeekError(SeekErrorKind::Unseekable))?;
                (track.id, track, tb.calc_timestamp(time), time)
            }
        };
        let _ = track;
        let ms = time
            .seconds
            .saturating_mul(1000)
            .saturating_add((time.frac.clamp(0.0, 1.0) * 1000.0) as u64);
        Ok((track_id, ts, ms))
    }

    fn seek_from_window_zero(
        &mut self,
        mode: SeekMode,
        track_id: u32,
        target_ts: u64,
    ) -> SymphoniaResult<SeekedTo> {
        if self.window_start_seg != 0 {
            self.inner = open_windowed_reader(Arc::clone(&self.media), 0)?;
            self.window_start_seg = 0;
            self.window_base_ts = 0;
        }
        self.inner.seek(
            mode,
            SeekTo::TimeStamp {
                ts: target_ts,
                track_id,
            },
        )
    }
}

impl FormatReader for AmFormatReader {
    fn try_new(_source: MediaSourceStream, _options: &FormatOptions) -> SymphoniaResult<Self>
    where
        Self: Sized,
    {
        Err(SymphoniaError::Unsupported(
            "AmFormatReader must be created from Opened::probe",
        ))
    }

    fn cues(&self) -> &[Cue] {
        self.inner.cues()
    }

    fn metadata(&mut self) -> Metadata<'_> {
        self.inner.metadata()
    }

    fn seek(&mut self, mode: SeekMode, to: SeekTo) -> SymphoniaResult<SeekedTo> {
        let (track_id, target_ts, target_ms) = self.resolve_seek_target(to)?;

        // Decide under lock (never hold `self.media` while calling `self.inner`).
        let plan = {
            let media = self.media.lock().unwrap_or_else(|e| e.into_inner());
            let est_seg = media.seg_for_ms(target_ms);
            match est_seg {
                Some(est)
                    if est >= self.window_start_seg
                        && target_ts >= self.window_base_ts
                        && (self.window_start_seg..=est).all(|i| media.is_seg_loaded(i)) =>
                {
                    Ok(None)
                }
                Some(est) => Ok(Some(est)),
                None => Err(()),
            }
        };

        let est_seg = match plan {
            // Fast path: target is inside the already-loaded window (0 network, 0 rebuild).
            Ok(None) => {
                let rel_ts = target_ts.saturating_sub(self.window_base_ts);
                let seeked = self.inner.seek(
                    mode,
                    SeekTo::TimeStamp {
                        ts: rel_ts,
                        track_id,
                    },
                )?;
                return Ok(SeekedTo {
                    track_id,
                    required_ts: target_ts,
                    actual_ts: self.window_base_ts.saturating_add(seeked.actual_ts),
                });
            }
            Ok(Some(est)) => est,
            Err(()) => return self.seek_from_window_zero(mode, track_id, target_ts),
        };

        // Direct O(1) fragment jump: load ONLY the target segment and read its exact
        // `tfdt` baseMediaDecodeTime, adjusting down by up to 2 segments if #EXTINF
        // slightly overestimated. Never touches intermediate segments seg[1..target-1].
        let jump = {
            let mut media = self.media.lock().unwrap_or_else(|e| e.into_inner());
            let mut seg = est_seg;
            match media
                .load_seg_base_ts(seg)
                .map_err(SymphoniaError::IoError)?
            {
                Some(mut base_ts) => {
                    for _ in 0..2 {
                        if target_ts < base_ts && seg > 0 {
                            seg -= 1;
                            if let Some(prev_base) = media
                                .load_seg_base_ts(seg)
                                .map_err(SymphoniaError::IoError)?
                            {
                                base_ts = prev_base;
                            } else {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                    Some((seg, base_ts))
                }
                None => None,
            }
        };

        let Some((seg, base_ts)) = jump else {
            return self.seek_from_window_zero(mode, track_id, target_ts);
        };

        let mut new_inner = open_windowed_reader(Arc::clone(&self.media), seg)?;
        let rel_ts = target_ts.saturating_sub(base_ts);
        let seeked = new_inner.seek(
            mode,
            SeekTo::TimeStamp {
                ts: rel_ts,
                track_id,
            },
        )?;
        self.inner = new_inner;
        self.window_start_seg = seg;
        self.window_base_ts = base_ts;
        Ok(SeekedTo {
            track_id,
            required_ts: target_ts,
            actual_ts: base_ts.saturating_add(seeked.actual_ts),
        })
    }

    fn tracks(&self) -> &[Track] {
        self.inner.tracks()
    }

    fn next_packet(&mut self) -> SymphoniaResult<Packet> {
        self.inner.next_packet()
    }

    fn into_inner(self: Box<Self>) -> MediaSourceStream {
        self.inner.into_inner()
    }
}

/// Stream transport and playlist duration; audio::open_media owns its format.
pub struct Opened {
    media: Arc<Mutex<dyn FragmentMedia>>,
    dur_ms: u64,
    open_ms: u64,
    path_kind: &'static str,
}

impl Opened {
    pub fn probe(self, name: &str) -> Result<ProbedFile, String> {
        self.probe_with(name, false)
    }

    pub fn probe_with(self, name: &str, prefetched: bool) -> Result<ProbedFile, String> {
        let started = std::time::Instant::now();
        let probing = Arc::new(AtomicBool::new(true));
        let source = AmSource::windowed(Arc::clone(&self.media), 0, Arc::clone(&probing));
        let res = audio::open_media(Box::new(source), None, name);
        probing.store(false, Ordering::Release);
        let mut pf = res?;
        pf.format = Box::new(AmFormatReader::new(self.media, pf.format));
        // Fragmented MP4 init segments need not declare the full duration.
        pf.src.dur_ms = self.dur_ms;
        let probe_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        crate::diag::info(
            "stream_open_timing",
            &[
                ("path", self.path_kind),
                ("open_ms", &self.open_ms.to_string()),
                ("probe_ms", &probe_ms.to_string()),
                ("prefetched", if prefetched { "true" } else { "false" }),
            ],
        );
        Ok(pf)
    }
}

/// Open a `stream:` track. Lossless when a wrapper is configured and the
/// catalog offers ALAC; otherwise AAC-256 via the installed Widevine CDM.
pub fn open(storefront: &str, id: &str) -> Result<Opened, String> {
    match open_once(storefront, id) {
        // a 401 can mean the cached dev token was revoked before its
        // `exp` — invalidate and refetch once before reporting failure.
        Err(e) if e.contains("401") => {
            crate::musickit::invalidate_dev_token();
            open_once(storefront, id)
        }
        r => r,
    }
}

fn open_once(storefront: &str, id: &str) -> Result<Opened, String> {
    let started = std::time::Instant::now();
    melba_cdm::operation::check().map_err(|e| e.to_string())?;
    let dev = crate::musickit::dev_token()?;
    let user =
        crate::auth::get().ok_or_else(|| "not signed in — run `melbad auth open`".to_string())?;
    let http = ams::Http {
        dev_token: dev,
        user_token: user,
        storefront: storefront.to_string(),
    };
    // The preference decides whether the decrypt service is asked at all. `aac`
    // is the one that must not touch it: someone who picked AAC-256 for its
    // cost or its verdict is not helped by a wrapper being started first.
    let quality = crate::config::audio_quality();
    let wurl = if quality == crate::config::AudioQuality::Aac {
        crate::diag::info("quality_aac", &[("reason", "configured preference")]);
        None
    } else if crate::wrapper::managed() {
        match crate::wrapper::try_ready() {
            Ok(u) => Some(u),
            // a starting/missing service must not block the playback
            // thread (first boot can take minutes) — AAC-256 still
            // plays this subscription track and the next open finds
            // the port listening
            Err(e) => {
                crate::diag::warn("alac_fallback", &[("reason", &e.to_string())]);
                None
            }
        }
    } else {
        match crate::config::wrapper_url() {
            Some(u) => Some(u),
            None => {
                if let Some(e) = crate::config::wrapper_url_rejection() {
                    crate::diag::warn("alac_fallback", &[("reason", &e.to_string())]);
                }
                // A staged managed service is usable without a config key:
                // the bootstrap writes the expected layout, so detect it and
                // let try_ready start it. External wrapper_url still wins.
                if crate::wrapper::installed().is_some() {
                    match crate::wrapper::try_ready() {
                        Ok(u) => Some(u),
                        Err(e) => {
                            crate::diag::warn("alac_fallback", &[("reason", &e.to_string())]);
                            None
                        }
                    }
                } else {
                    None
                }
            }
        }
    };
    if let Some(wurl) = wurl {
        if let Err(e) = melba_cdm::stream::vetted_wrapper_url(&wurl) {
            crate::diag::warn("alac_fallback", &[("reason", &e.to_string())]);
        } else {
            let h = http.clone();
            let idc = id.to_string();
            let hi_res = wants_highest_alac(quality);
            let r = std::panic::catch_unwind(move || ams::open_alac_with(h, &idc, &wurl, hi_res));
            melba_cdm::operation::check().map_err(|e| e.to_string())?;
            match r {
                Ok(Ok(vm)) => return Ok(opened(vm, started, "alac")),
                Ok(Err(e)) => crate::diag::warn(
                    "alac_fallback",
                    &[
                        ("reason", &e.to_string()),
                        ("wanted", quality_name(quality)),
                    ],
                ),
                Err(_) => crate::diag::warn(
                    "alac_fallback",
                    &[
                        ("reason", "open panicked"),
                        ("wanted", quality_name(quality)),
                    ],
                ),
            }
        }
    }
    // Cancelling ALAC is not a reason to initialize the AAC fallback.
    melba_cdm::operation::check().map_err(|e| e.to_string())?;
    let so = cdm_so()
        .ok_or_else(|| "no Widevine CDM found (install Chrome/Chromium/Vivaldi)".to_string())?;
    let store = cdm_store().ok_or_else(|| "no XDG_DATA_HOME or HOME".to_string())?;
    std::fs::create_dir_all(&store).ok();
    let vm = std::panic::catch_unwind(|| ams::open_aac(http, id, &so, &store))
        .map_err(|_| "aac open panicked".to_string())?
        .map_err(|e| e.to_string())?;
    Ok(opened(vm, started, "aac"))
}

/// Which ALAC rendition a setting asks for.
///
/// `auto` asks for the best the master offers, which is what the player did before
/// the rendition was chosen by anything: v0.3.26–v0.3.28 took the first ALAC
/// variant listed, and on a real master that is the hi-res one (measured: 24-bit /
/// 192 kHz at 4,995,600 bit/s, against 24-bit / 48 kHz at 1,761,161 bit/s). Making
/// `auto` pick the lower rendition would have quietly downgraded everyone who never
/// touched the setting, so only an explicit `lossless` asks for the base tier.
fn wants_highest_alac(quality: crate::config::AudioQuality) -> bool {
    matches!(
        quality,
        crate::config::AudioQuality::Auto | crate::config::AudioQuality::HiRes
    )
}

fn quality_name(quality: crate::config::AudioQuality) -> &'static str {
    match quality {
        crate::config::AudioQuality::Auto => "auto",
        crate::config::AudioQuality::Aac => "aac",
        crate::config::AudioQuality::Lossless => "lossless",
        crate::config::AudioQuality::HiRes => "hi-res",
    }
}

fn opened(vm: ams::VirtualMedia, started: std::time::Instant, path_kind: &'static str) -> Opened {
    let dur_ms = vm.dur_ms();
    let open_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
    Opened {
        media: Arc::new(Mutex::new(vm)),
        dur_ms,
        open_ms,
        path_kind,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `auto` must not change what the player asked for before the rendition was
    /// chosen by anything: it took the first ALAC variant, which on a real master
    /// is the hi-res one. An explicit `lossless` is the only thing that asks for
    /// the base tier, so nobody is downgraded without saying so.
    #[test]
    fn the_automatic_choice_keeps_asking_for_the_best_rendition() {
        use crate::config::AudioQuality;
        assert!(wants_highest_alac(AudioQuality::Auto));
        assert!(wants_highest_alac(AudioQuality::HiRes));
        assert!(!wants_highest_alac(AudioQuality::Lossless));
        // AAC never reaches the ALAC path at all; the mapping still has to be
        // defined for it rather than picking a side by accident.
        assert!(!wants_highest_alac(AudioQuality::Aac));
    }

    #[test]
    fn stream_parts_handles_edge_uris() {
        assert_eq!(stream_parts("file://x"), None);
        assert_eq!(
            stream_parts("stream:12345"),
            Some((crate::musickit::storefront().to_string(), "12345".into()))
        );
        assert_eq!(
            stream_parts("stream:US:12345"),
            Some(("us".into(), "12345".into()))
        );
        // empty storefront slot degrades to the app's own storefront
        assert_eq!(
            stream_parts("stream::12345"),
            Some((crate::musickit::storefront().to_string(), "12345".into()))
        );
        // non-alpha-2 storefront slot means the URI is malformed
        assert_eq!(stream_parts("stream:a:b:12345"), None);
        // non-numeric ids are not stream entries
        assert_eq!(stream_parts("stream:us:pl.u-abc"), None);
        assert_eq!(stream_parts("stream:"), None);
    }

    fn mp4_box(ty: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + payload.len());
        out.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
        out.extend_from_slice(ty);
        out.extend_from_slice(payload);
        out
    }

    fn full_box(ty: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
        let mut body = Vec::with_capacity(4 + payload.len());
        body.push(version);
        body.extend_from_slice(&flags.to_be_bytes()[1..4]);
        body.extend_from_slice(payload);
        mp4_box(ty, &body)
    }

    /// Build a minimal valid fragmented MP4 (`sowt` 16-bit LE stereo 44.1 kHz)
    /// with `n_frags` distinct fragments so Symphonia's real `isomp4` demuxer
    /// and PCM decoder exercise probe, sequential decode, and seeking.
    fn build_test_fmp4(n_frags: usize, frames_per_frag: usize) -> (Vec<u8>, Vec<(u64, u64)>) {
        let ftyp = mp4_box(b"ftyp", b"isom\x00\x00\x02\x00isomiso6mp41");

        // mvhd (v0): timescale=44100, duration=0 (fragmented), next_track_id=2
        let mut mvhd_body = vec![0u8; 96];
        mvhd_body[8..12].copy_from_slice(&44100u32.to_be_bytes());
        mvhd_body[16..20].copy_from_slice(&0x0001_0000u32.to_be_bytes()); // rate 1.0
        mvhd_body[20..22].copy_from_slice(&0x0100u16.to_be_bytes()); // volume 1.0
        mvhd_body[32..36].copy_from_slice(&0x0001_0000u32.to_be_bytes()); // matrix[0]
        mvhd_body[48..52].copy_from_slice(&0x0001_0000u32.to_be_bytes()); // matrix[4]
        mvhd_body[64..68].copy_from_slice(&0x4000_0000u32.to_be_bytes()); // matrix[8]
        mvhd_body[92..96].copy_from_slice(&2u32.to_be_bytes());
        let mvhd = full_box(b"mvhd", 0, 0, &mvhd_body);

        // tkhd (v0, flags=3): track_id=1
        let mut tkhd_body = vec![0u8; 80];
        tkhd_body[8..12].copy_from_slice(&1u32.to_be_bytes());
        tkhd_body[32..34].copy_from_slice(&0x0100u16.to_be_bytes()); // volume
        tkhd_body[36..40].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        tkhd_body[52..56].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        tkhd_body[68..72].copy_from_slice(&0x4000_0000u32.to_be_bytes());
        let tkhd = full_box(b"tkhd", 0, 3, &tkhd_body);

        // mdhd (v0): timescale=44100
        let mut mdhd_body = vec![0u8; 20];
        mdhd_body[8..12].copy_from_slice(&44100u32.to_be_bytes());
        let mdhd = full_box(b"mdhd", 0, 0, &mdhd_body);

        // hdlr: soun
        let mut hdlr_body = vec![0u8; 21];
        hdlr_body[4..8].copy_from_slice(b"soun");
        let hdlr = full_box(b"hdlr", 0, 0, &hdlr_body);

        let smhd = full_box(b"smhd", 0, 0, &[0u8; 4]);
        let url_box = full_box(b"url ", 0, 1, &[]);
        let mut dref_body = 1u32.to_be_bytes().to_vec();
        dref_body.extend_from_slice(&url_box);
        let dinf = mp4_box(b"dinf", &full_box(b"dref", 0, 0, &dref_body));

        // sowt audio sample entry: 2ch, 16-bit, 44100 Hz
        let mut sowt_body = vec![0u8; 28];
        sowt_body[6..8].copy_from_slice(&1u16.to_be_bytes()); // data_ref_index
        sowt_body[16..18].copy_from_slice(&2u16.to_be_bytes()); // channels
        sowt_body[18..20].copy_from_slice(&16u16.to_be_bytes()); // sample_size
        sowt_body[24..28].copy_from_slice(&(44100u32 << 16).to_be_bytes()); // sample_rate 16.16
        let sowt = mp4_box(b"sowt", &sowt_body);
        let mut stsd_body = 1u32.to_be_bytes().to_vec();
        stsd_body.extend_from_slice(&sowt);
        let stsd = full_box(b"stsd", 0, 0, &stsd_body);

        let empty_tbl = |ty: &[u8; 4]| full_box(ty, 0, 0, &0u32.to_be_bytes());
        let stsz = full_box(b"stsz", 0, 0, &[0u8; 8]);
        let mut stbl_body = Vec::new();
        stbl_body.extend_from_slice(&stsd);
        stbl_body.extend_from_slice(&empty_tbl(b"stts"));
        stbl_body.extend_from_slice(&empty_tbl(b"stsc"));
        stbl_body.extend_from_slice(&stsz);
        stbl_body.extend_from_slice(&empty_tbl(b"stco"));
        let stbl = mp4_box(b"stbl", &stbl_body);

        let mut minf_body = Vec::new();
        minf_body.extend_from_slice(&smhd);
        minf_body.extend_from_slice(&dinf);
        minf_body.extend_from_slice(&stbl);
        let minf = mp4_box(b"minf", &minf_body);

        let mut mdia_body = Vec::new();
        mdia_body.extend_from_slice(&mdhd);
        mdia_body.extend_from_slice(&hdlr);
        mdia_body.extend_from_slice(&minf);
        let mdia = mp4_box(b"mdia", &mdia_body);

        let mut trak_body = Vec::new();
        trak_body.extend_from_slice(&tkhd);
        trak_body.extend_from_slice(&mdia);
        let trak = mp4_box(b"trak", &trak_body);

        // mvex/trex: track_id=1, default_sample_desc_idx=1, default_dur=1, default_size=4
        let mut trex_body = Vec::new();
        trex_body.extend_from_slice(&1u32.to_be_bytes());
        trex_body.extend_from_slice(&1u32.to_be_bytes());
        trex_body.extend_from_slice(&1u32.to_be_bytes());
        trex_body.extend_from_slice(&4u32.to_be_bytes());
        trex_body.extend_from_slice(&0u32.to_be_bytes());
        let mvex = mp4_box(b"mvex", &full_box(b"trex", 0, 0, &trex_body));

        let mut moov_body = Vec::new();
        moov_body.extend_from_slice(&mvhd);
        moov_body.extend_from_slice(&trak);
        moov_body.extend_from_slice(&mvex);
        let moov = mp4_box(b"moov", &moov_body);

        let mut bytes = Vec::new();
        bytes.extend_from_slice(&ftyp);
        bytes.extend_from_slice(&moov);

        let mut ranges = Vec::with_capacity(n_frags);
        for seq in 0..n_frags {
            let start = bytes.len() as u64;
            let mfhd = full_box(b"mfhd", 0, 0, &((seq as u32) + 1).to_be_bytes());
            // tfhd: flags=0x020000 (default-base-is-moof)
            let tfhd = full_box(b"tfhd", 0, 0x02_0000, &1u32.to_be_bytes());
            // tfdt (v1): baseMediaDecodeTime
            let base_ts = (seq * frames_per_frag) as u64;
            let tfdt = full_box(b"tfdt", 1, 0, &base_ts.to_be_bytes());
            // trun: flags=0x000001 (data-offset-present), sample_count=frames_per_frag
            let mut trun_body = Vec::new();
            trun_body.extend_from_slice(&(frames_per_frag as u32).to_be_bytes());
            trun_body.extend_from_slice(&0u32.to_be_bytes()); // patched below
            let trun_placeholder = full_box(b"trun", 0, 1, &trun_body);

            let mut traf_body = Vec::new();
            traf_body.extend_from_slice(&tfhd);
            traf_body.extend_from_slice(&tfdt);
            traf_body.extend_from_slice(&trun_placeholder);
            let traf_len = 8 + traf_body.len();
            let moof_len = 8 + mfhd.len() + traf_len;
            let data_offset = (moof_len + 8) as u32;

            let mut trun_body_final = Vec::new();
            trun_body_final.extend_from_slice(&(frames_per_frag as u32).to_be_bytes());
            trun_body_final.extend_from_slice(&data_offset.to_be_bytes());
            let trun = full_box(b"trun", 0, 1, &trun_body_final);

            let mut traf_body_final = Vec::new();
            traf_body_final.extend_from_slice(&tfhd);
            traf_body_final.extend_from_slice(&tfdt);
            traf_body_final.extend_from_slice(&trun);
            let traf = mp4_box(b"traf", &traf_body_final);

            let mut moof_body = Vec::new();
            moof_body.extend_from_slice(&mfhd);
            moof_body.extend_from_slice(&traf);
            let moof = mp4_box(b"moof", &moof_body);

            // Distinctive PCM samples per fragment so decode/seek assertions catch any drift.
            let mut pcm = Vec::with_capacity(frames_per_frag * 4);
            for f in 0..frames_per_frag {
                let l = ((seq as i16 + 1) * 1000 + f as i16).to_le_bytes();
                let r = (-((seq as i16 + 1) * 1000 + f as i16)).to_le_bytes();
                pcm.extend_from_slice(&l);
                pcm.extend_from_slice(&r);
            }
            let mdat = mp4_box(b"mdat", &pcm);

            bytes.extend_from_slice(&moof);
            bytes.extend_from_slice(&mdat);
            ranges.push((start, bytes.len() as u64));
        }

        (bytes, ranges)
    }

    struct TrackingFmp4Source {
        data: Vec<u8>,
        pos: u64,
        probing: Arc<AtomicBool>,
        max_read_end: Arc<std::sync::atomic::AtomicU64>,
    }

    impl Read for TrackingFmp4Source {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let p = self.pos as usize;
            if p >= self.data.len() {
                return Ok(0);
            }
            let n = (self.data.len() - p).min(buf.len());
            buf[..n].copy_from_slice(&self.data[p..p + n]);
            self.pos += n as u64;
            self.max_read_end
                .fetch_max(self.pos, std::sync::atomic::Ordering::SeqCst);
            Ok(n)
        }
    }

    impl Seek for TrackingFmp4Source {
        fn seek(&mut self, p: std::io::SeekFrom) -> std::io::Result<u64> {
            let next = match p {
                std::io::SeekFrom::Start(v) => v as i64,
                std::io::SeekFrom::End(v) => self.data.len() as i64 + v,
                std::io::SeekFrom::Current(v) => self.pos as i64 + v,
            };
            if next < 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "negative seek",
                ));
            }
            self.pos = next as u64;
            Ok(self.pos)
        }
    }

    impl MediaSource for TrackingFmp4Source {
        fn is_seekable(&self) -> bool {
            !self.probing.load(Ordering::Acquire)
        }
        fn byte_len(&self) -> Option<u64> {
            Some(self.data.len() as u64)
        }
    }

    fn decode_all_samples(pf: &mut ProbedFile) -> Vec<i16> {
        use symphonia::core::audio::AudioBufferRef;
        let mut out = Vec::new();
        while let Ok(pkt) = pf.format.next_packet() {
            if pkt.track_id() != pf.track_id {
                continue;
            }
            let decoded = pf.decoder.decode(&pkt).unwrap();
            if let AudioBufferRef::S16(buf) = decoded {
                let planes = buf.planes();
                let left = planes.planes()[0];
                let right = planes.planes()[1];
                for (&l, &r) in left.iter().zip(right.iter()) {
                    out.push(l);
                    out.push(r);
                }
            } else {
                panic!("expected S16 PCM buffer");
            }
        }
        out
    }

    #[test]
    fn probing_guard_avoids_reading_later_fragments_while_preserving_decode_and_seek() {
        use symphonia::core::formats::{SeekMode, SeekTo};
        use symphonia::core::units::Time;

        // Large enough fragments (> 64 KiB) to mirror real HLS segments so
        // MediaSourceStream's read-ahead buffer doesn't span across fragments.
        let frames_per_frag = 20_000;
        let (bytes, ranges) = build_test_fmp4(4, frames_per_frag);

        // Control arm (old behavior: is_seekable() == true during probe) walks
        // all the way into the last fragment before open_media returns.
        let control_max = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let mut control_pf = audio::open_media(
            Box::new(TrackingFmp4Source {
                data: bytes.clone(),
                pos: 0,
                probing: Arc::new(AtomicBool::new(false)),
                max_read_end: Arc::clone(&control_max),
            }),
            None,
            "control.m4a",
        )
        .unwrap();
        assert!(
            control_max.load(Ordering::SeqCst) >= ranges[3].0,
            "control arm must prove old behavior scanned through the final fragment"
        );
        let expected_samples = decode_all_samples(&mut control_pf);
        assert_eq!(expected_samples.len(), 4 * frames_per_frag * 2);

        // Guarded arm (AmSource behavior): probing=true during open_media,
        // cleared immediately after. Probe must NOT touch seg[1..].
        let guarded_max = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let probing = Arc::new(AtomicBool::new(true));
        let mut pf = audio::open_media(
            Box::new(TrackingFmp4Source {
                data: bytes.clone(),
                pos: 0,
                probing: Arc::clone(&probing),
                max_read_end: Arc::clone(&guarded_max),
            }),
            None,
            "guarded.m4a",
        )
        .unwrap();
        probing.store(false, Ordering::Release);
        assert!(
            guarded_max.load(Ordering::SeqCst) < ranges[1].0,
            "probe must stop at seg[0] without touching seg[1] (max_read={} >= seg1_start={})",
            guarded_max.load(Ordering::SeqCst),
            ranges[1].0
        );

        // 1. Sequential decode produces bit-identical samples across all fragments and clean EOF.
        let actual_samples = decode_all_samples(&mut pf);
        assert_eq!(actual_samples, expected_samples);

        // 2. Fresh guarded reader: forward seek directly to seg[3], then backward seek to seg[0],
        //    then play all the way through to EOF.
        let probing2 = Arc::new(AtomicBool::new(true));
        let max2 = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let mut pf2 = audio::open_media(
            Box::new(TrackingFmp4Source {
                data: bytes,
                pos: 0,
                probing: Arc::clone(&probing2),
                max_read_end: Arc::clone(&max2),
            }),
            None,
            "guarded-seek.m4a",
        )
        .unwrap();
        probing2.store(false, Ordering::Release);

        // Forward seek into fragment 3 (sample 60_000 / 44100 ≈ 1.3605s)
        let target_ts = (3 * frames_per_frag) as u64;
        let seeked = pf2
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::TimeStamp {
                    ts: target_ts,
                    track_id: pf2.track_id,
                },
            )
            .unwrap();
        assert_eq!(seeked.actual_ts, target_ts);
        let tail = decode_all_samples(&mut pf2);
        assert_eq!(tail, expected_samples[3 * frames_per_frag * 2..]);

        // Backward seek to 0.0s, then decode the full stream again.
        let seeked_back = pf2
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: Time::from(0.0),
                    track_id: Some(pf2.track_id),
                },
            )
            .unwrap();
        assert_eq!(seeked_back.actual_ts, 0);
        let full_after_rewind = decode_all_samples(&mut pf2);
        assert_eq!(full_after_rewind, expected_samples);
    }

    struct CountingFragmentMedia {
        init: Vec<u8>,
        frags: Vec<Vec<u8>>,
        durs_s: Vec<f64>,
        loaded: Vec<bool>,
        fetches: Vec<usize>,
    }

    impl CountingFragmentMedia {
        fn from_fmp4(bytes: &[u8], ranges: &[(u64, u64)], frames_per_frag: usize) -> Self {
            let init = bytes[..ranges[0].0 as usize].to_vec();
            let frags: Vec<Vec<u8>> = ranges
                .iter()
                .map(|&(s, e)| bytes[s as usize..e as usize].to_vec())
                .collect();
            let n = frags.len();
            Self {
                init,
                frags,
                durs_s: vec![frames_per_frag as f64 / 44_100.0; n],
                loaded: vec![false; n],
                fetches: vec![0; n],
            }
        }

        fn ensure_loaded(&mut self, i: usize) {
            if !self.loaded[i] {
                self.loaded[i] = true;
                self.fetches[i] += 1;
            }
        }
    }

    impl FragmentMedia for CountingFragmentMedia {
        fn is_seg_loaded(&self, seg: usize) -> bool {
            self.loaded.get(seg).copied().unwrap_or(false)
        }

        fn seg_for_ms(&self, ms: u64) -> Option<usize> {
            let mut accum_s = 0.0;
            let target_s = ms as f64 / 1000.0;
            for (i, &d) in self.durs_s.iter().enumerate() {
                accum_s += d;
                if accum_s > target_s {
                    return Some(i);
                }
            }
            Some(self.frags.len() - 1)
        }

        fn window_len(&self, start_seg: usize) -> u64 {
            let tail: usize = self.frags[start_seg..].iter().map(Vec::len).sum();
            (self.init.len() + tail) as u64
        }

        fn read_window_at(
            &mut self,
            start_seg: usize,
            pos: u64,
            buf: &mut [u8],
        ) -> std::io::Result<usize> {
            let init_len = self.init.len() as u64;
            if pos < init_len {
                let n = ((init_len - pos) as usize).min(buf.len());
                buf[..n].copy_from_slice(&self.init[pos as usize..pos as usize + n]);
                return Ok(n);
            }
            let mut cursor = init_len;
            for i in start_seg..self.frags.len() {
                let len = self.frags[i].len() as u64;
                if pos < cursor + len {
                    self.ensure_loaded(i);
                    let off = (pos - cursor) as usize;
                    let n = (self.frags[i].len() - off).min(buf.len());
                    buf[..n].copy_from_slice(&self.frags[i][off..off + n]);
                    return Ok(n);
                }
                cursor += len;
            }
            Ok(0)
        }

        fn load_seg_base_ts(&mut self, seg: usize) -> std::io::Result<Option<u64>> {
            if seg >= self.frags.len() {
                return Ok(None);
            }
            self.ensure_loaded(seg);
            Ok(ams::fragment_base_decode_time(&self.frags[seg]))
        }
    }

    #[test]
    fn direct_fragment_seek_skips_intermediate_segments_and_stays_bit_identical() {
        let frames_per_frag = 20_000;
        let frag_count = 8;
        let (bytes, ranges) = build_test_fmp4(frag_count, frames_per_frag);

        // Reference linear decode across all 8 fragments.
        let mut ref_pf = audio::open_media(
            Box::new(TrackingFmp4Source {
                data: bytes.clone(),
                pos: 0,
                probing: Arc::new(AtomicBool::new(false)),
                max_read_end: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            }),
            None,
            "ref.m4a",
        )
        .unwrap();
        let expected = decode_all_samples(&mut ref_pf);
        assert_eq!(expected.len(), frag_count * frames_per_frag * 2);

        let counting = Arc::new(Mutex::new(CountingFragmentMedia::from_fmp4(
            &bytes,
            &ranges,
            frames_per_frag,
        )));
        let media: Arc<Mutex<dyn FragmentMedia>> = counting.clone();
        let dur_ms = ((frag_count * frames_per_frag) as f64 * 1000.0 / 44_100.0) as u64;
        let opened = Opened {
            media,
            dur_ms,
            open_ms: 0,
            path_kind: "test",
        };
        let mut pf = opened.probe("direct-seek.m4a").unwrap();

        // After probe: only seg[0] touched.
        assert_eq!(
            counting.lock().unwrap_or_else(|e| e.into_inner()).fetches,
            vec![1, 0, 0, 0, 0, 0, 0, 0]
        );

        // Jump straight to the middle of fragment 6 without touching seg[1..6].
        let target_frame_6 = 6 * frames_per_frag + 5_000;
        let seeked = pf
            .format
            .seek(
                SeekMode::Coarse,
                SeekTo::TimeStamp {
                    ts: target_frame_6 as u64,
                    track_id: pf.track_id,
                },
            )
            .unwrap();
        assert_eq!(seeked.actual_ts, target_frame_6 as u64);
        assert_eq!(
            counting.lock().unwrap_or_else(|e| e.into_inner()).fetches,
            vec![1, 0, 0, 0, 0, 0, 1, 0],
            "direct seek to seg[6] must not fetch intermediate seg[1..6]"
        );

        // Decode from target_frame_6 through EOF (touches seg[7], still never seg[1..6]).
        pf.decoder.reset();
        let tail = decode_all_samples(&mut pf);
        assert_eq!(tail, expected[target_frame_6 * 2..]);
        assert_eq!(
            counting.lock().unwrap_or_else(|e| e.into_inner()).fetches,
            vec![1, 0, 0, 0, 0, 0, 1, 1]
        );

        // Jump backward directly to fragment 2: touches only seg[2], never seg[1] or seg[3..6].
        let target_frame_2 = 2 * frames_per_frag + 1_234;
        let seeked_back = pf
            .format
            .seek(
                SeekMode::Coarse,
                SeekTo::TimeStamp {
                    ts: target_frame_2 as u64,
                    track_id: pf.track_id,
                },
            )
            .unwrap();
        assert_eq!(seeked_back.actual_ts, target_frame_2 as u64);
        assert_eq!(
            counting.lock().unwrap_or_else(|e| e.into_inner()).fetches,
            vec![1, 0, 1, 0, 0, 0, 1, 1]
        );

        // Jump back to already-cached fragment 6: zero new fetches.
        let seeked_cached = pf
            .format
            .seek(
                SeekMode::Coarse,
                SeekTo::TimeStamp {
                    ts: target_frame_6 as u64,
                    track_id: pf.track_id,
                },
            )
            .unwrap();
        assert_eq!(seeked_cached.actual_ts, target_frame_6 as u64);
        assert_eq!(
            counting.lock().unwrap_or_else(|e| e.into_inner()).fetches,
            vec![1, 0, 1, 0, 0, 0, 1, 1]
        );
        pf.decoder.reset();
        assert_eq!(decode_all_samples(&mut pf), expected[target_frame_6 * 2..]);
    }
}
