//! Melba-side file (no upstream counterpart): the real playback backend over
//! melbad's D-Bus/MPRIS surface (`src/player.rs` `serve`): one
//! `Properties.GetAll` snapshot per poll, diffed into `BackendEvent`s;
//! transport on the MPRIS verbs, queue work on the `Melba*` methods.
//! Interactive runs coordinate daemon startup/shutdown through
//! [`DaemonLifecycle`] and [`melba_core::FrontendLease`]; if no `melbad` is
//! reachable, reads still answer a stopped, empty status while polls watch for
//! the bus name to appear.
use std::{
    collections::HashSet,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use dbus::blocking::stdintf::org_freedesktop_dbus::Properties as _;
use dbus::{
    arg::{PropMap, prop_cast},
    blocking::{Connection, Proxy},
    channel::Channel,
};
use parking_lot::Mutex;

use crate::{
    backend::{Backend, Catalog, CatalogLane, state_from_str},
    model::{
        AlbumSummary, ArtistSummary, BackendEvent, Bound, Lyrics, PlaylistSummary, QueuePosition,
        RepeatMode, SearchKind, SearchResults, SearchScope, Song, Status, ValueChange, Volume,
    },
    musickit::MusicKit,
    shared::version::Version,
};

const BUS_NAME: &str = "org.mpris.MediaPlayer2.melba";
const OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";
const ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
const DBUS_IFACE: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
const INTROSPECT_IFACE: &str = "org.freedesktop.DBus.Introspectable";

/// Method calls bound so a hung service cannot stall the backend thread.
const CALL_TIMEOUT: Duration = Duration::from_millis(500);
/// Startup/shutdown readiness deadline for coordinated `melbad` lifecycle.
const DAEMON_LIFECYCLE_TIMEOUT: Duration = Duration::from_secs(4);
/// Minimum cooldown between crash-recovery restarts of `melbad`.
const DAEMON_RESTART_COOLDOWN: Duration = Duration::from_secs(3);
/// Maximum crash-recovery restarts before giving up (reset after sustained health).
const DAEMON_RESTART_LIMIT: u32 = 3;
/// Sustained healthy uptime after which the restart budget resets.
const DAEMON_HEALTHY_RESET: Duration = Duration::from_secs(60);
/// At most one `GetAll` per interval except right after a command.
const POLL_INTERVAL: Duration = Duration::from_millis(200);
/// A dead bus connection is retried no faster than this.
const CONNECT_RETRY: Duration = Duration::from_secs(5);
/// Position drift that makes the daemon's word win over local extrapolation.
const POSITION_DRIFT: Duration = Duration::from_millis(1500);

/// Shared `track_uri` from `melba-core` matching `melbad`'s D-Bus/MPRIS URI form.
pub(crate) fn track_uri(orig: &str) -> String {
    melba_core::track_uri(orig)
}

const NOT_RUNNING: &str = "melbad is not running; start Melba or run `melbad serve`";

/// One `Properties.GetAll` answer, already unwrapped.
#[derive(Default)]
struct Snapshot {
    playback: String,
    trackid: String,
    position_us: i64,
    loop_status: String,
    shuffle: bool,
    volume: f64,
    title: String,
    artists_meta: Vec<String>,
    album: String,
    art_url: String,
    length_us: i64,
    queue: Vec<String>,
    titles: Vec<String>,
    artists: Vec<String>,
    art_urls: Vec<String>,
    idx: usize,
    next_indices: Vec<usize>,
    codec: String,
    sample_rate: u32,
    bits: u32,
    channels: u32,
    sink: String,
    verdict: String,
    daemon_version: String,
}

/// Clean daemon queue titles of the form `"Artist – Title"` (U+2013) or
/// `"Artist - Title"` when the daemon left the artist empty or duplicated it
/// into the title string.
fn split_artist_title(
    raw_artist: Option<&str>,
    raw_title: Option<&str>,
) -> (Option<String>, Option<String>) {
    let artist = raw_artist.map(str::trim).filter(|s| !s.is_empty());
    let title = raw_title.map(str::trim).filter(|s| !s.is_empty());
    match (artist, title) {
        (None, Some(t)) => {
            for sep in [" \u{2013} ", " - "] {
                if let Some((a, rest)) = t.split_once(sep) {
                    let a = a.trim();
                    let rest = rest.trim();
                    if !a.is_empty() && !rest.is_empty() {
                        return (Some(a.to_owned()), Some(rest.to_owned()));
                    }
                }
            }
            (None, Some(t.to_owned()))
        }
        (Some(a), Some(t)) => {
            for sep in [" \u{2013} ", " - "] {
                if let Some(rest) = t.strip_prefix(a).and_then(|s| s.strip_prefix(sep)) {
                    let rest = rest.trim();
                    if !rest.is_empty() {
                        return (Some(a.to_owned()), Some(rest.to_owned()));
                    }
                }
            }
            (Some(a.to_owned()), Some(t.to_owned()))
        }
        (a, t) => (a.map(str::to_owned), t.map(str::to_owned)),
    }
}

impl Snapshot {
    fn raw_song_at(&self, i: usize, duration: Duration) -> Option<Song> {
        let uri = self.queue.get(i)?;
        let mut song = Song {
            id: i as u32,
            file: track_uri(uri),
            ..Song::default()
        };
        let (artist, title) = split_artist_title(
            self.artists.get(i).map(String::as_str),
            self.titles.get(i).map(String::as_str),
        );
        if let Some(title) = title {
            song.metadata.insert("title".to_owned(), title.into());
        }
        if let Some(artist) = artist {
            song.metadata.insert("artist".to_owned(), artist.into());
        }
        if let Some(art) = self.art_urls.get(i).filter(|a| !a.is_empty()) {
            song.metadata
                .insert("art_url".to_owned(), art.clone().into());
        }
        if i == self.idx {
            if !song.metadata.contains_key("title") && !self.title.is_empty() {
                let (meta_artist, meta_title) = split_artist_title(
                    self.artists_meta.first().map(String::as_str),
                    Some(self.title.as_str()),
                );
                if let Some(t) = meta_title {
                    song.metadata.insert("title".to_owned(), t.into());
                }
                if !song.metadata.contains_key("artist")
                    && let Some(a) = meta_artist
                {
                    song.metadata.insert("artist".to_owned(), a.into());
                }
            }
            if !song.metadata.contains_key("art_url") && !self.art_url.is_empty() {
                song.metadata
                    .insert("art_url".to_owned(), self.art_url.clone().into());
            }
            if !self.album.is_empty() {
                song.metadata
                    .insert("album".to_owned(), self.album.clone().into());
            }
            if self.length_us > 0 {
                song.duration = Some(duration);
            }
        }
        Some(song)
    }

    fn queue_songs(&self, catalog: &Catalog) -> Vec<Song> {
        let duration = Duration::from_micros(self.length_us.max(0) as u64);
        let mut songs: Vec<Song> = (0..self.queue.len())
            .filter_map(|i| self.raw_song_at(i, duration))
            .collect();
        catalog.apply_cache_batch(&mut songs);
        songs
    }
}

/// Blocking D-Bus client of `org.mpris.MediaPlayer2.melba`.
pub struct Melbad {
    /// `Some(address)` for a private test bus, `None` for the session bus.
    address: Option<String>,
    conn: Option<Connection>,
    connect_after: Instant,
    /// `None` until the first name-owner check answers.
    up: Option<bool>,
    poll_at: Instant,
    /// A command ran since the last snapshot; the next read is fresh.
    fresh: bool,
    snapshot: Option<Snapshot>,
    snapshot_at: Instant,
    events: Vec<BackendEvent>,
    supported: HashSet<String>,
    introspected: bool,
    /// Shared synchronous Apple Music client — catalog reads/writes work
    /// whether or not melbad is running.
    catalog: Catalog,
    /// Optional daemon supervisor shared with [`DaemonLifecycle`] so interactive
    /// sessions reap and restart a crashed `melbad`.
    supervisor: Option<DaemonSupervisor>,
    /// Last mismatched `melba:daemonVersion` warned about in this session.
    warned_daemon_version: Option<String>,
}

impl Melbad {
    /// Backend bound to the session bus (the melba app's melbad instance).
    pub fn session() -> Self {
        Self::new(None, MusicKit::from_env(), None)
    }

    /// Session-bus backend wired to [`DaemonLifecycle`]'s crash supervisor.
    pub fn session_supervised(supervisor: DaemonSupervisor) -> Self {
        Self::new(None, MusicKit::from_env(), Some(supervisor))
    }

    /// Backend bound to a private bus address (`unix:abstract=...`), for tests
    /// that must never touch the user's session bus.
    pub fn with_address(address: &str) -> Self {
        Self::new(Some(address.to_owned()), MusicKit::from_env(), None)
    }

    /// Test constructor: injectable session paths/endpoints, loopback-only.
    #[cfg(test)]
    pub(crate) fn with_musickit(address: Option<String>, musickit: MusicKit) -> Self {
        Self::new(address, musickit, None)
    }

    fn new(
        address: Option<String>,
        musickit: MusicKit,
        supervisor: Option<DaemonSupervisor>,
    ) -> Self {
        Self {
            address,
            conn: None,
            connect_after: Instant::now()
                .checked_sub(CONNECT_RETRY)
                .unwrap_or_else(Instant::now),
            up: None,
            poll_at: Instant::now()
                .checked_sub(POLL_INTERVAL)
                .unwrap_or_else(Instant::now),
            fresh: true,
            snapshot: None,
            snapshot_at: Instant::now(),
            events: Vec::new(),
            supported: HashSet::new(),
            introspected: false,
            catalog: Catalog::new(std::sync::Arc::new(musickit)),
            supervisor,
            warned_daemon_version: None,
        }
    }

    fn catalog_lane_backend(&self) -> CatalogLane {
        CatalogLane::new(self.catalog.clone())
    }

    fn connect(&mut self) {
        if self.conn.is_some() || Instant::now() < self.connect_after {
            return;
        }
        // The next attempt is not allowed before `CONNECT_RETRY` has elapsed,
        // counted from this attempt, not from when the result came back.
        self.connect_after = Instant::now() + CONNECT_RETRY;
        self.conn = open_bus(self.address.as_deref());
        if self.conn.is_some() {
            log::info!("melbad backend: bus connection opened");
            // A new connection has no introspection result and no owner yet.
            self.introspected = false;
            self.up = None;
        }
    }

    fn proxy(&self) -> Option<Proxy<'_, &Connection>> {
        self.conn
            .as_ref()
            .map(|conn| conn.with_proxy(BUS_NAME, OBJECT_PATH, CALL_TIMEOUT))
    }

    /// Runs the connected/disconnected transition once: warns on every fall
    /// and on startup while absent, informs on the return.
    fn set_up(&mut self, up: bool) {
        if self.up == Some(up) {
            return;
        }
        match (self.up, up) {
            (_, false) => crate::status_warn!("{NOT_RUNNING}"),
            (Some(false), true) => crate::status_info!("melbad is running"),
            (None, true) | (Some(true), true) => {}
        }
        self.up = Some(up);
        if !up {
            self.snapshot = None;
            self.introspected = false;
        }
    }

    /// Whether the service name is owned right now. A dead bus drops the
    /// connection so it is retried on `CONNECT_RETRY`.
    fn service_up(&mut self) -> bool {
        self.connect();
        let Some(conn) = self.conn.as_ref() else {
            self.set_up(false);
            return false;
        };
        let dbus_proxy = conn.with_proxy(DBUS_IFACE, DBUS_PATH, CALL_TIMEOUT);
        let up = if let Ok((has,)) =
            dbus_proxy.method_call::<(bool,), _, _, _>(DBUS_IFACE, "NameHasOwner", (BUS_NAME,))
        {
            has
        } else {
            // The bus connection itself is dead; drop it so `connect`
            // retries opening on `CONNECT_RETRY`.
            self.conn = None;
            false
        };
        self.set_up(up);
        up
    }

    /// Fetches one `GetAll` when the previous snapshot is stale; commands set
    /// `fresh` so their effect is visible on the very next read.
    fn poll(&mut self) {
        if !self.fresh && self.poll_at.elapsed() < POLL_INTERVAL {
            return;
        }
        self.fresh = false;
        self.poll_at = Instant::now();
        if !self.service_up() {
            if let Some(supervisor) = self.supervisor.as_ref()
                && supervisor.supervise(self.conn.as_ref())
            {
                self.service_up();
            }
            if self.up != Some(true) {
                return;
            }
        } else if let Some(supervisor) = self.supervisor.as_ref() {
            supervisor.note_healthy();
        }
        if !self.introspected {
            self.introspect();
        }
        let Some(proxy) = self.proxy() else {
            return;
        };
        match proxy.get_all(PLAYER_IFACE) {
            Ok(map) => {
                self.apply_snapshot(Snapshot::from_map(&map));
            }
            Err(err) => {
                log::warn!(
                    "melbad GetAll failed: {}",
                    err.message().unwrap_or("dbus error")
                );
                // A transient stall — melbad's D-Bus thread is busy during
                // a track transition — is not a disconnect. Only fall when
                // the bus says the name is actually gone (NameHasOwner is
                // answered by the daemon, not melbad's blocked thread).
                self.service_up();
            }
        }
    }

    /// Forces the next poll to run, then borrows the fresh snapshot.
    fn refreshed(&mut self) -> Option<&Snapshot> {
        self.fresh = true;
        self.poll();
        self.snapshot.as_ref()
    }

    /// `refreshed` for commands that would misbehave on a missing snapshot:
    /// `Err` for a down service, or when a still-up daemon left the poll
    /// without data, instead of silently computing on an empty queue.
    fn require_snapshot(&mut self) -> Result<&Snapshot> {
        self.require_up()?;
        self.refreshed().context("melbad is not answering")
    }

    fn introspect(&mut self) {
        if let Some(proxy) = self.proxy()
            && let Ok((xml,)) =
                proxy.method_call::<(String,), _, _, _>(INTROSPECT_IFACE, "Introspect", ())
        {
            self.supported = parse_methods(&xml);
        }
        self.introspected = true;
    }

    fn apply_snapshot(&mut self, next: Snapshot) {
        if !next.daemon_version.is_empty()
            && next.daemon_version != env!("CARGO_PKG_VERSION")
            && self.warned_daemon_version.as_deref() != Some(next.daemon_version.as_str())
        {
            self.warned_daemon_version = Some(next.daemon_version.clone());
            crate::status_warn!(
                "Running melbad ({}) does not match melba-tui ({}); close all Melba frontends to restart melbad",
                next.daemon_version,
                env!("CARGO_PKG_VERSION")
            );
        }
        if let Some(prev) = self.snapshot.take() {
            self.diff(&prev, &next);
        } else {
            // First snapshot after (re)connect: every surface needs data.
            for event in [
                BackendEvent::Player,
                BackendEvent::Playlist,
                BackendEvent::Options,
                BackendEvent::Mixer,
            ] {
                self.push_event(event);
            }
        }
        self.snapshot = Some(next);
        self.snapshot_at = Instant::now();
    }

    /// Snapshot diffs -> the MPD-shaped idle events the panes listen to.
    fn diff(&mut self, prev: &Snapshot, next: &Snapshot) {
        if prev.playback != next.playback
            || prev.trackid != next.trackid
            || prev.idx != next.idx
            || prev.title != next.title
            || prev.artists_meta != next.artists_meta
            || prev.album != next.album
            || prev.art_url != next.art_url
            || prev.length_us != next.length_us
            || prev.codec != next.codec
            || prev.sample_rate != next.sample_rate
            || prev.bits != next.bits
            || prev.channels != next.channels
            || prev.sink != next.sink
            || prev.verdict != next.verdict
        {
            self.push_event(BackendEvent::Player);
        } else if next.playback == "Playing" {
            // The daemon's Position is the truth; local elapsed only
            // extrapolates. Past the drift bound, re-read so the display
            // snaps back (seeks that missed the trackid, clock races).
            let expected = prev.position_us + self.snapshot_at.elapsed().as_micros() as i64;
            if (next.position_us - expected).abs() > POSITION_DRIFT.as_micros() as i64 {
                self.push_event(BackendEvent::Player);
            }
        } else if next.playback == "Paused" && prev.position_us != next.position_us {
            // External seeks while paused (e.g. from the GUI or MPRIS) must
            // reflect in the TUI progress bar and lyrics immediately.
            self.push_event(BackendEvent::Player);
        }
        if prev.queue != next.queue
            || prev.titles != next.titles
            || prev.artists != next.artists
            || prev.art_urls != next.art_urls
            || prev.next_indices != next.next_indices
            || (next.shuffle && prev.idx != next.idx)
        {
            self.push_event(BackendEvent::Playlist);
        }
        if prev.shuffle != next.shuffle || prev.loop_status != next.loop_status {
            self.push_event(BackendEvent::Options);
        }
        if (prev.volume - next.volume).abs() > f64::EPSILON {
            self.push_event(BackendEvent::Mixer);
        }
    }

    fn push_event(&mut self, event: BackendEvent) {
        if !self.events.contains(&event) {
            self.events.push(event);
        }
    }

    /// Commands only run against a live service.
    fn require_up(&mut self) -> Result<()> {
        if self.service_up() {
            Ok(())
        } else {
            bail!("{NOT_RUNNING}")
        }
    }

    fn call<R: dbus::arg::ReadAll, A: dbus::arg::AppendAll>(
        &mut self,
        method: &str,
        args: A,
    ) -> Result<R> {
        self.require_up()?;
        let conn = self.conn.as_ref().context("melbad connection lost")?;
        let proxy = conn.with_proxy(BUS_NAME, OBJECT_PATH, CALL_TIMEOUT);
        let reply = proxy
            .method_call::<R, _, _, _>(PLAYER_IFACE, method, args)
            .map_err(|e| anyhow!("melbad {method}: {}", e.message().unwrap_or("dbus error")))?;
        self.fresh = true;
        Ok(reply)
    }

    fn call0(&mut self, method: &str) -> Result<()> {
        self.call::<(), ()>(method, ())
    }

    fn set_prop<V: dbus::arg::Arg + dbus::arg::Append>(
        &mut self,
        property: &str,
        value: V,
    ) -> Result<()> {
        self.require_up()?;
        let conn = self.conn.as_ref().context("melbad connection lost")?;
        let proxy = conn.with_proxy(BUS_NAME, OBJECT_PATH, CALL_TIMEOUT);
        proxy
            .set(PLAYER_IFACE, property, value)
            .map_err(|e| anyhow!("melbad {property}: {}", e.message().unwrap_or("dbus error")))?;
        self.fresh = true;
        Ok(())
    }

    /// Polls until `pred` holds on a fresh snapshot or `timeout` elapses.
    fn settle_until(&mut self, timeout: Duration, mut pred: impl FnMut(&Snapshot) -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            self.fresh = true;
            self.poll();
            if self.snapshot.as_ref().is_some_and(&mut pred) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    /// Waits until a fresh snapshot shows `expected_len` queue rows. The
    /// daemon applies queue commands on its playback thread after the D-Bus
    /// call returns, so a read right after a length-changing edit can predate
    /// it; commands stay ordered, so later edits are still correct once the
    /// length is confirmed.
    fn settle(&mut self, expected_len: usize) -> Result<()> {
        if self.settle_until(Duration::from_secs(1), |s| s.queue.len() == expected_len) {
            Ok(())
        } else {
            bail!("melbad did not confirm the queue change");
        }
    }

    /// [`settle`] for edits whose follow-up work does not depend on the new
    /// length: a timeout warns instead of failing the whole edit.
    fn settle_soft(&mut self, expected_len: usize) {
        if let Err(err) = self.settle(expected_len) {
            log::warn!(error:? = err; "melbad queue change not confirmed");
        }
    }

    /// Waits until the daemon's queue matches `expected_uris` (normalized).
    /// Unlike `settle(len)`, this catches replacing a queue with a different
    /// queue of the exact same length.
    fn settle_queue_uris(&mut self, expected_uris: &[String]) {
        if !self.settle_until(Duration::from_secs(1), |s| {
            s.queue.len() == expected_uris.len()
                && s.queue
                    .iter()
                    .zip(expected_uris)
                    .all(|(actual, expected)| track_uri(actual) == *expected)
        }) {
            log::warn!("melbad queue replacement not confirmed within timeout");
        }
    }

    /// Appends `file` and moves it to `target`. `from` is the length before
    /// the append (the Reorder command is queued after the Enqueue command on
    /// the daemon's playback thread), and the append is confirmed before the
    /// move is computed.
    fn enqueue_at(&mut self, file: &str, target: usize) -> Result<()> {
        let len_before = self.require_snapshot()?.queue.len();
        let uri = track_uri(file);
        self.call::<(), _>("MelbaEnqueue", (vec![uri.clone()],))?;
        self.settle(len_before + 1)?;
        let to = target.min(len_before);
        self.call::<(), _>("MelbaQueueReorder", (len_before as u32, to as u32))?;
        let _ = self.settle_until(Duration::from_millis(250), |s| {
            s.queue.get(to).is_some_and(|u| track_uri(u) == uri)
        });
        Ok(())
    }
}

fn parse_methods(xml: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut rest = xml;
    while let Some(pos) = rest.find("<method name=\"") {
        rest = &rest[pos + 14..];
        if let Some(end) = rest.find('"') {
            out.insert(rest[..end].to_owned());
        }
    }
    out
}

impl Snapshot {
    /// `Properties.GetAll(org.mpris.MediaPlayer2.Player)`: the transport
    /// properties sit at the top level, everything else inside `Metadata`.
    fn from_map(props: &PropMap) -> Self {
        let s =
            |key: &str| -> String { prop_cast::<String>(props, key).cloned().unwrap_or_default() };
        let meta: Option<&PropMap> = prop_cast::<PropMap>(props, "Metadata");
        Snapshot {
            playback: s("PlaybackStatus"),
            position_us: prop_cast::<i64>(props, "Position").copied().unwrap_or(0),
            loop_status: s("LoopStatus"),
            shuffle: prop_cast::<bool>(props, "Shuffle")
                .copied()
                .unwrap_or(false),
            volume: prop_cast::<f64>(props, "Volume").copied().unwrap_or(1.0),
            ..Snapshot::from_meta(meta)
        }
    }

    fn from_meta(meta: Option<&PropMap>) -> Self {
        let ms = |key: &str| -> String {
            meta.and_then(|m| prop_cast::<String>(m, key))
                .cloned()
                .unwrap_or_default()
        };
        let strings = |key: &str| -> Vec<String> {
            meta.and_then(|m| prop_cast::<Vec<String>>(m, key))
                .cloned()
                .unwrap_or_default()
        };
        let unum = |key: &str| -> u32 {
            meta.and_then(|m| prop_cast::<u32>(m, key))
                .copied()
                .unwrap_or(0)
        };
        Snapshot {
            trackid: meta
                .and_then(|m| prop_cast::<dbus::Path>(m, "mpris:trackid"))
                .map(|p| p.to_string())
                .unwrap_or_default(),
            title: ms("xesam:title"),
            artists_meta: strings("xesam:artist"),
            album: ms("xesam:album"),
            art_url: ms("mpris:artUrl"),
            length_us: meta
                .and_then(|m| prop_cast::<i64>(m, "mpris:length"))
                .copied()
                .unwrap_or(0),
            queue: strings("melba:queue"),
            titles: strings("melba:titles"),
            artists: strings("melba:artists"),
            art_urls: strings("melba:artUrls"),
            idx: unum("melba:idx") as usize,
            next_indices: meta
                .and_then(|m| prop_cast::<Vec<u32>>(m, "melba:nextIndices"))
                .map(|v| v.iter().map(|&n| n as usize).collect())
                .unwrap_or_default(),
            codec: ms("melba:codec"),
            sample_rate: unum("melba:sampleRate"),
            bits: unum("melba:bitDepth"),
            channels: unum("melba:channels"),
            sink: ms("melba:sink"),
            verdict: ms("melba:verdict"),
            daemon_version: ms("melba:daemonVersion"),
            ..Snapshot::default()
        }
    }
}

impl Backend for Melbad {
    /// The catalog lane: same shared `MusicKit`, player ops refused. Works
    /// with or without a running melbad.
    fn catalog_lane(&mut self) -> Option<Box<dyn Backend + Send>> {
        Some(Box::new(self.catalog_lane_backend()))
    }

    fn version(&self) -> Version {
        // The MPRIS surface advertises no protocol version.
        Version::new(0, 0, 0)
    }

    fn supported_commands(&self) -> HashSet<String> {
        self.supported.clone()
    }

    fn get_status(&mut self) -> Result<Status> {
        self.poll();
        let Some(snap) = self.snapshot.as_ref() else {
            return Ok(Status::default());
        };
        let current = (!snap.queue.is_empty()).then_some(snap.idx);
        let next = snap.next_indices.first().copied();
        Ok(Status {
            volume: Volume::new((snap.volume.clamp(0.0, 1.0) * 100.0).round() as u32),
            repeat: match snap.loop_status.as_str() {
                "Playlist" => RepeatMode::All,
                "Track" => RepeatMode::One,
                _ => RepeatMode::Off,
            },
            random: snap.shuffle,
            playlistlength: snap.queue.len() as u32,
            state: state_from_str(&snap.playback),
            song: current,
            songid: current.map(|i| i as u32),
            nextsong: next.map(|i| i as u32),
            nextsongid: next.map(|i| i as u32),
            next_indices: snap.next_indices.clone(),
            elapsed: Duration::from_micros(snap.position_us.max(0) as u64),
            duration: Duration::from_micros(snap.length_us.max(0) as u64),
            audio: (!snap.codec.is_empty())
                .then(|| format!("{}:{}:{}", snap.sample_rate, snap.bits, snap.channels)),
            codec: (!snap.codec.is_empty()).then(|| snap.codec.clone()),
            sink: (!snap.sink.is_empty()).then(|| snap.sink.clone()),
            verdict: (!snap.verdict.is_empty()).then(|| snap.verdict.clone()),
            ..Status::default()
        })
    }

    fn get_current_song(&mut self) -> Result<Option<Song>> {
        self.poll();
        Ok(self.snapshot.as_ref().and_then(|snap| {
            let duration = Duration::from_micros(snap.length_us.max(0) as u64);
            let mut song = snap.raw_song_at(snap.idx, duration)?;
            // `xesam:url` already equals the normalized row (`track_uri`).
            let (artist, title) = split_artist_title(
                snap.artists_meta.first().map(String::as_str),
                (!snap.title.is_empty()).then_some(snap.title.as_str()),
            );
            if let Some(title) = title {
                song.metadata.insert("title".to_owned(), title.into());
            }
            if let Some(artist) = artist {
                song.metadata.insert("artist".to_owned(), artist.into());
            }
            if !snap.art_url.is_empty() {
                song.metadata
                    .insert("art_url".to_owned(), snap.art_url.clone().into());
            }
            self.catalog.apply_cache(&mut song);
            Some(song)
        }))
    }

    fn take_events(&mut self) -> Vec<BackendEvent> {
        self.poll();
        for ev in self.catalog.take_events() {
            self.push_event(ev);
        }
        std::mem::take(&mut self.events)
    }

    fn playlist_info(&mut self) -> Result<Option<Vec<Song>>> {
        self.poll();
        Ok(Some(
            self.snapshot
                .as_ref()
                .map(|s| s.queue_songs(&self.catalog))
                .unwrap_or_default(),
        ))
    }

    fn lyrics(&mut self, song: &Song) -> Result<Option<Lyrics>> {
        self.catalog.lyrics(song)
    }

    /// `file://` artwork is the daemon's cover cache (read locally); remote
    /// `https` covers come from Apple unauthenticated through the client.
    fn album_art(&mut self, song: &Song) -> Result<Option<Vec<u8>>> {
        self.catalog.album_art(song)
    }

    fn play(&mut self) -> Result<()> {
        self.call0("Play")?;
        let _ = self.settle_until(Duration::from_millis(100), |s| {
            s.queue.is_empty() || s.playback == "Playing"
        });
        Ok(())
    }

    /// `MelbaPlayQueued`'s `row` is a position in the upcoming plan
    /// (`melba:nextIndices`), not a queue index (`queued_position` in
    /// src/player.rs): an upcoming row goes through it; any other row —
    /// played, or outside the plan (e.g. repeat-one) — goes through
    /// `MelbaGoTo`.
    fn play_pos(&mut self, pos: usize) -> Result<()> {
        let (uri, plan) = if let Some(snap) = self.snapshot.as_ref().filter(|s| pos < s.queue.len())
        {
            (track_uri(&snap.queue[pos]), snap.next_indices.clone())
        } else {
            let snap = self.refreshed().context("queue row out of range")?;
            let uri = snap
                .queue
                .get(pos)
                .cloned()
                .context("queue row out of range")?;
            (track_uri(&uri), snap.next_indices.clone())
        };
        let res = if let Some(plan_pos) = plan.iter().position(|&i| i == pos) {
            self.call::<(), _>("MelbaPlayQueued", (plan_pos as u32, uri))
        } else {
            self.call::<(), _>("MelbaGoTo", (pos as u32,))
        };
        if res.is_ok() {
            if !self.settle_until(Duration::from_millis(150), |s| s.idx == pos) {
                if let Some(snap) = self.snapshot.as_mut() {
                    snap.idx = pos;
                    snap.position_us = 0;
                }
                self.fresh = true;
            }
            self.push_event(BackendEvent::Player);
        }
        res
    }

    /// Queue ids are row indices; `play_id` is `play_pos`.
    fn play_id(&mut self, id: u32) -> Result<()> {
        self.play_pos(id as usize)
    }

    fn pause(&mut self, pause: bool) -> Result<()> {
        self.call0(if pause { "Pause" } else { "Play" })?;
        let want = if pause { "Paused" } else { "Playing" };
        let _ = self.settle_until(Duration::from_millis(100), |s| {
            s.queue.is_empty() || s.playback == want
        });
        Ok(())
    }

    fn toggle_pause(&mut self) -> Result<()> {
        let prev = self
            .snapshot
            .as_ref()
            .map(|s| s.playback.clone())
            .unwrap_or_default();
        self.call0("PlayPause")?;
        if !prev.is_empty() {
            let _ = self.settle_until(Duration::from_millis(100), |s| {
                s.queue.is_empty() || s.playback != prev
            });
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        self.call0("Stop")?;
        let _ = self.settle_until(Duration::from_millis(100), |s| s.playback == "Stopped");
        Ok(())
    }

    fn next(&mut self) -> Result<()> {
        let prev = self.snapshot.as_ref().map(|s| (s.idx, s.trackid.clone()));
        self.call0("Next")?;
        if let Some((idx, tid)) = prev {
            let _ = self.settle_until(Duration::from_millis(100), |s| {
                s.idx != idx || s.trackid != tid
            });
        }
        Ok(())
    }

    fn prev(&mut self) -> Result<()> {
        let prev = self.snapshot.as_ref().map(|s| (s.idx, s.trackid.clone()));
        self.call0("Previous")?;
        if let Some((idx, tid)) = prev {
            let _ = self.settle_until(Duration::from_millis(100), |s| {
                s.idx != idx || s.trackid != tid
            });
        }
        Ok(())
    }

    /// Absolute seeks name the current trackid (`SetPosition` ignores a stale
    /// one); relative seeks go through `Seek` in microseconds. Reuses the
    /// cached snapshot's trackid to avoid an extra D-Bus `GetAll` round-trip
    /// before seeking, and holds off an immediate racy `GetAll` while the
    /// daemon's playback thread drains `Cmd::Seek`.
    fn seek_current(&mut self, value: ValueChange) -> Result<()> {
        match value {
            ValueChange::Set(seconds) => self.seek_current_ms(u64::from(seconds) * 1_000),
            ValueChange::Increase(seconds) => {
                let delta_us = i64::from(seconds) * 1_000_000;
                self.call::<(), _>("Seek", (delta_us,))?;
                if let Some(snap) = self.snapshot.as_mut() {
                    let max_us = snap.length_us.max(0);
                    let next_us = snap.position_us.saturating_add(delta_us);
                    snap.position_us = if max_us > 0 {
                        next_us.min(max_us)
                    } else {
                        next_us
                    };
                    let now = Instant::now();
                    self.snapshot_at = now;
                    self.poll_at = now;
                    self.fresh = false;
                }
                Ok(())
            }
            ValueChange::Decrease(seconds) => {
                let delta_us = i64::from(seconds) * 1_000_000;
                self.call::<(), _>("Seek", (-delta_us,))?;
                if let Some(snap) = self.snapshot.as_mut() {
                    snap.position_us = snap.position_us.saturating_sub(delta_us).max(0);
                    let now = Instant::now();
                    self.snapshot_at = now;
                    self.poll_at = now;
                    self.fresh = false;
                }
                Ok(())
            }
        }
    }

    fn seek_current_ms(&mut self, position_ms: u64) -> Result<()> {
        let trackid = if let Some(tid) = self
            .snapshot
            .as_ref()
            .map(|s| s.trackid.clone())
            .filter(|t| !t.is_empty())
        {
            tid
        } else {
            self.require_snapshot()?.trackid.clone()
        };
        if !trackid.is_empty() {
            let target_us = i64::try_from(position_ms)
                .unwrap_or(i64::MAX / 1_000)
                .saturating_mul(1_000);
            self.call::<(), _>("SetPosition", (dbus::Path::from(trackid), target_us))?;
            if let Some(snap) = self.snapshot.as_mut() {
                snap.position_us = target_us;
                let now = Instant::now();
                self.snapshot_at = now;
                self.poll_at = now;
                self.fresh = false;
            }
        }
        Ok(())
    }

    fn volume(&mut self, change: ValueChange) -> Result<()> {
        let current = self
            .refreshed()
            .map_or(0, |s| (s.volume.clamp(0.0, 1.0) * 100.0).round() as u32);
        let mut volume = Volume::new(current);
        match change {
            ValueChange::Increase(v) => {
                volume.inc_by(v);
            }
            ValueChange::Decrease(v) => {
                volume.dec_by(v);
            }
            ValueChange::Set(v) => {
                volume.set_value(v);
            }
        }
        self.set_volume(volume)
    }

    fn set_volume(&mut self, volume: Volume) -> Result<()> {
        let v = f64::from(*volume.value()) / 100.0;
        self.set_prop("Volume", v)?;
        let changed = self
            .snapshot
            .as_ref()
            .is_some_and(|s| (s.volume - v).abs() > f64::EPSILON);
        if let Some(snap) = self.snapshot.as_mut() {
            snap.volume = v;
        }
        if changed {
            self.push_event(BackendEvent::Mixer);
        }
        Ok(())
    }

    fn set_repeat(&mut self, mode: RepeatMode) -> Result<()> {
        let expected = match mode {
            RepeatMode::Off => "None",
            RepeatMode::All => "Playlist",
            RepeatMode::One => "Track",
        };
        self.set_prop("LoopStatus", expected.to_owned())?;
        let _ = self.settle_until(Duration::from_millis(150), |s| s.loop_status == expected);
        Ok(())
    }

    fn random(&mut self, enabled: bool) -> Result<()> {
        self.set_prop("Shuffle", enabled)?;
        let _ = self.settle_until(Duration::from_millis(150), |s| s.shuffle == enabled);
        Ok(())
    }

    // --- Apple Music reads/writes via `catalog` (slice 4) ---
    fn is_favorite(&mut self, uris: &[String]) -> Result<Vec<bool>> {
        self.catalog.is_favorite(uris)
    }

    fn set_favorite(&mut self, uris: &[String], favorite: bool) -> Result<()> {
        self.catalog.set_favorite(uris, favorite)
    }

    fn library_playlists(&mut self) -> Result<Vec<PlaylistSummary>> {
        self.catalog.library_playlists()
    }

    fn add_to_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()> {
        self.catalog.add_to_playlist(playlist_id, uris)
    }

    fn create_playlist(&mut self, name: &str) -> Result<PlaylistSummary> {
        self.catalog.create_playlist(name)
    }

    fn playlist_songs(&mut self, playlist_id: &str) -> Result<Vec<Song>> {
        self.catalog.playlist_songs(playlist_id)
    }

    fn remove_from_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()> {
        self.catalog.remove_from_playlist(playlist_id, uris)
    }

    fn delete_playlist(&mut self, playlist_id: &str) -> Result<()> {
        self.catalog.delete_playlist(playlist_id)
    }

    fn library_artists(&mut self) -> Result<Vec<ArtistSummary>> {
        self.catalog.library_artists()
    }

    fn library_albums(&mut self) -> Result<Vec<AlbumSummary>> {
        self.catalog.library_albums()
    }

    fn library_artist_albums(&mut self, artist: &ArtistSummary) -> Result<Vec<AlbumSummary>> {
        self.catalog.library_artist_albums(artist)
    }

    fn album_songs(&mut self, album_id: &str) -> Result<Vec<Song>> {
        self.catalog.album_songs(album_id)
    }

    fn search(
        &mut self,
        query: &str,
        scope: SearchScope,
        kind: SearchKind,
    ) -> Result<SearchResults> {
        self.catalog.search(query, scope, kind)
    }

    fn recently_played(&mut self, limit: usize) -> Result<Vec<Song>> {
        self.catalog.recently_played(limit)
    }

    fn liked_songs(&mut self) -> Result<Vec<Song>> {
        self.catalog.liked_songs()
    }

    fn made_for_you(&mut self) -> Result<Vec<PlaylistSummary>> {
        self.catalog.made_for_you()
    }

    fn top_artists(&mut self) -> Result<Vec<ArtistSummary>> {
        self.catalog.top_artists()
    }

    fn artist_top_songs(&mut self, artist_id: &str) -> Result<Vec<Song>> {
        self.catalog.artist_top_songs(artist_id)
    }

    fn artist_albums(&mut self, artist_id: &str) -> Result<Vec<AlbumSummary>> {
        self.catalog.artist_albums(artist_id)
    }

    fn similar_artists(&mut self, artist_id: &str) -> Result<Vec<ArtistSummary>> {
        self.catalog.similar_artists(artist_id)
    }

    fn hydrate_songs(
        &mut self,
        uris: &[String],
    ) -> Result<std::collections::HashMap<String, Song>> {
        self.catalog.hydrate_songs(uris)
    }

    fn playlist_duplicates(&mut self, playlist_id: &str, uris: &[String]) -> Result<Vec<String>> {
        self.catalog.mk.playlist_duplicates(playlist_id, uris)
    }

    // --- queue ---

    /// The daemon has no row-delete verb; the GUI's answer is
    /// clear-and-re-add (see `daemon_worker.rs` and plan slice 3).
    fn delete_from_queue(&mut self, songs: Vec<u32>) -> Result<()> {
        self.require_up()?;
        let (queue, idx, stopped) = {
            let snap = self.require_snapshot()?;
            (
                snap.queue.clone(),
                snap.idx,
                snap.playback.as_str() != "Playing" && snap.playback.as_str() != "Paused",
            )
        };
        let deleted: HashSet<usize> = songs
            .iter()
            .map(|&i| i as usize)
            .filter(|&i| i < queue.len())
            .collect();
        if deleted.is_empty() {
            return Ok(());
        }
        let remaining: Vec<String> = queue
            .iter()
            .enumerate()
            .filter(|(i, _)| !deleted.contains(i))
            .map(|(_, u)| track_uri(u))
            .collect();
        if stopped {
            if remaining.is_empty() {
                return self.clear_queue();
            }
            let below = deleted.iter().filter(|&&d| d < idx).count();
            let at_idx = usize::from(deleted.contains(&idx));
            let new_idx = idx.saturating_sub(below + at_idx).min(remaining.len() - 1) as u32;
            let new_len = remaining.len();
            self.call::<(), _>("MelbaLoadQueue", (remaining, new_idx, 0u32, false))?;
            self.settle_soft(new_len);
        } else {
            if deleted.contains(&idx) {
                crate::status_warn!("Cannot delete the playing song; skip it with Next first");
                return Ok(());
            }
            // QueueClear keeps the song at the cursor (and its playback);
            // rows below it are history the daemon drops either way.
            self.call0("MelbaQueueClear")?;
            let upcoming: Vec<String> = queue
                .iter()
                .enumerate()
                .skip(idx + 1)
                .filter(|(i, _)| !deleted.contains(i))
                .map(|(_, u)| track_uri(u))
                .collect();
            let new_len = 1 + upcoming.len();
            if !upcoming.is_empty() {
                self.call::<(), _>("MelbaEnqueue", (upcoming,))?;
            }
            self.settle_soft(new_len);
        }
        Ok(())
    }

    fn move_in_queue(&mut self, from: usize, to: usize) -> Result<()> {
        let (len, moved_uri) = {
            let snap = self.require_snapshot()?;
            (snap.queue.len(), snap.queue.get(from).map(|u| track_uri(u)))
        };
        if from < len && to < len && from != to {
            self.call::<(), _>("MelbaQueueReorder", (from as u32, to as u32))?;
            if let Some(uri) = moved_uri {
                let _ = self.settle_until(Duration::from_millis(250), |s| {
                    s.queue.get(to).is_some_and(|u| track_uri(u) == uri)
                });
            }
        }
        Ok(())
    }

    /// `MelbaQueueReorder` moves; MPD `swap` is two moves. a<b: the element
    /// from `b` sits at `b-1` after the first move; a>b at `b+1`.
    fn swap_in_queue(&mut self, a: usize, b: usize) -> Result<()> {
        if a == b {
            return Ok(());
        }
        let (len, uri_a, uri_b) = {
            let snap = self.require_snapshot()?;
            (
                snap.queue.len(),
                snap.queue.get(a).map(|u| track_uri(u)),
                snap.queue.get(b).map(|u| track_uri(u)),
            )
        };
        if a >= len || b >= len {
            return Ok(());
        }
        let (a_u32, b_u32) = (a as u32, b as u32);
        if a_u32 < b_u32 {
            self.call::<(), _>("MelbaQueueReorder", (a_u32, b_u32))?;
            self.call::<(), _>("MelbaQueueReorder", (b_u32 - 1, a_u32))?;
        } else {
            self.call::<(), _>("MelbaQueueReorder", (a_u32, b_u32))?;
            self.call::<(), _>("MelbaQueueReorder", (b_u32 + 1, a_u32))?;
        }
        if let (Some(ua), Some(ub)) = (uri_a, uri_b) {
            let _ = self.settle_until(Duration::from_millis(250), |s| {
                s.queue.get(b).is_some_and(|u| track_uri(u) == ua)
                    && s.queue.get(a).is_some_and(|u| track_uri(u) == ub)
            });
        }
        Ok(())
    }

    fn add_to_queue(&mut self, file: &str, position: Option<QueuePosition>) -> Result<()> {
        let Some(position) = position else {
            let len = self.require_snapshot()?.queue.len();
            self.call::<(), _>("MelbaEnqueue", (vec![track_uri(file)],))?;
            self.settle_soft(len + 1);
            return Ok(());
        };
        let (idx, _) = {
            let snap = self.require_snapshot()?;
            (snap.idx, snap.queue.len())
        };
        let target = match position {
            QueuePosition::Absolute(n) => n,
            QueuePosition::RelativeAdd(n) => idx + 1 + n,
            QueuePosition::RelativeSub(n) => idx.saturating_sub(n),
        };
        self.enqueue_at(file, target)
    }

    fn play_next(&mut self, file: &str) -> Result<()> {
        if self.supported.contains("MelbaPlayNext") {
            let len = self.require_snapshot()?.queue.len();
            self.call::<(), _>("MelbaPlayNext", (vec![track_uri(file)],))?;
            self.settle_soft(len + 1);
            return Ok(());
        }
        let target = {
            let snap = self.require_snapshot()?;
            if snap.queue.is_empty() {
                0
            } else {
                snap.idx + 1
            }
        };
        self.enqueue_at(file, target)
    }

    fn play_next_batch(&mut self, files: &[String]) -> Result<()> {
        if files.is_empty() {
            return Ok(());
        }
        if self.supported.contains("MelbaPlayNext") {
            let len = self.require_snapshot()?.queue.len();
            let uris: Vec<String> = files.iter().map(|f| track_uri(f)).collect();
            let added = uris.len();
            self.call::<(), _>("MelbaPlayNext", (uris,))?;
            self.settle_soft(len + added);
            return Ok(());
        }
        for uri in files.iter().rev() {
            self.add_to_queue(uri, Some(QueuePosition::RelativeAdd(0)))?;
        }
        Ok(())
    }

    fn append_to_queue(&mut self, files: &[String]) -> Result<()> {
        if files.is_empty() {
            return Ok(());
        }
        let len = self.require_snapshot()?.queue.len();
        let uris: Vec<String> = files.iter().map(|f| track_uri(f)).collect();
        let added = uris.len();
        self.call::<(), _>("MelbaEnqueue", (uris,))?;
        self.settle_soft(len + added);
        Ok(())
    }

    fn replace_queue(&mut self, files: &[String], autoplay_idx: Option<usize>) -> Result<()> {
        if files.is_empty() {
            return self.clear_queue();
        }
        let uris: Vec<String> = files.iter().map(|f| track_uri(f)).collect();
        let len = uris.len();
        let start_idx = autoplay_idx.unwrap_or(0).min(len - 1) as u32;
        let play = autoplay_idx.is_some();
        self.call::<(), _>("MelbaLoadQueue", (uris.clone(), start_idx, 0u32, play))?;
        self.settle_queue_uris(&uris);
        Ok(())
    }

    /// `MelbaQueueEmpty` when the daemon advertises it; otherwise the older
    /// `Stop` + `MelbaQueueClear` approximation. The fallback predates
    /// v0.3.27 (where `MelbaQueueEmpty` landed) and leaves the one row
    /// `MelbaQueueClear` keeps at the cursor.
    fn clear_queue(&mut self) -> Result<()> {
        if self.supported.contains("MelbaQueueEmpty") {
            self.call0("MelbaQueueEmpty")?;
            self.settle_soft(0);
        } else {
            let kept = usize::from(!self.require_snapshot()?.queue.is_empty());
            self.call0("Stop")?;
            self.call0("MelbaQueueClear")?;
            self.settle_soft(kept);
        }
        Ok(())
    }
}

fn open_bus(address: Option<&str>) -> Option<Connection> {
    match address {
        Some(address) => Channel::open_private(address)
            .and_then(|mut channel| {
                channel.register()?;
                Ok(channel)
            })
            .map(Connection::from)
            .ok(),
        None => Connection::new_session().ok(),
    }
}

fn mpris_owner(conn: &Connection) -> Option<String> {
    conn.with_proxy(DBUS_IFACE, DBUS_PATH, CALL_TIMEOUT)
        .method_call::<(String,), _, _, _>(DBUS_IFACE, "GetNameOwner", (BUS_NAME,))
        .ok()
        .map(|(owner,)| owner)
        .filter(|owner| !owner.is_empty())
}

fn bus_name_active(conn: &Connection, name: &str) -> bool {
    conn.with_proxy(DBUS_IFACE, DBUS_PATH, CALL_TIMEOUT)
        .method_call::<(bool,), _, _, _>(DBUS_IFACE, "NameHasOwner", (name,))
        .is_ok_and(|(active,)| active)
}

fn daemon_available_on(conn: &Connection) -> bool {
    conn.with_proxy(BUS_NAME, OBJECT_PATH, CALL_TIMEOUT)
        .get::<PropMap>(PLAYER_IFACE, "Metadata")
        .is_ok_and(|metadata| metadata.contains_key("melba:idx"))
}

fn default_daemon_command() -> Command {
    let exe = std::env::current_exe().ok();
    let binary = melba_core::resolve_melbad_binary(exe.as_deref());
    let mut command = Command::new(binary);
    command
        .args(["serve", "--paused", "--exit-with-frontends"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    command
}

fn stop_daemon_on(address: Option<&str>, lease_path: &std::path::Path, mut owned: Option<Child>) {
    let deadline = Instant::now() + DAEMON_LIFECYCLE_TIMEOUT;
    if let Some(conn) = open_bus(address)
        && let Some(owner) = mpris_owner(&conn)
    {
        // Pin to the unique owner name and verify it is Melba's daemon so we
        // never send Quit to an unrelated MPRIS player.
        let proxy = conn.with_proxy(owner.as_str(), OBJECT_PATH, CALL_TIMEOUT);
        let mut sent = false;
        while Instant::now() < deadline {
            if !bus_name_active(&conn, &owner) {
                break;
            }
            if !sent {
                if melba_core::any_frontend_active_at(lease_path) {
                    log::info!("Another Melba frontend started during shutdown; keeping melbad");
                    drop(owned);
                    return;
                }
                if let Ok(metadata) = proxy.get::<PropMap>(PLAYER_IFACE, "Metadata") {
                    if !metadata.contains_key("melba:idx") {
                        break;
                    }
                    // Prefer lease-aware MelbaQuitIfIdle so a concurrent frontend
                    // acquiring a lease mid-flight cannot lose its daemon; fall
                    // back to MPRIS Quit only for older daemons lacking it.
                    match proxy.method_call::<(), _, _, _>(PLAYER_IFACE, "MelbaQuitIfIdle", ()) {
                        Ok(()) => sent = true,
                        Err(err)
                            if err.name() == Some("org.freedesktop.DBus.Error.UnknownMethod") =>
                        {
                            if melba_core::any_frontend_active_at(lease_path) {
                                log::info!(
                                    "Another Melba frontend started during shutdown; keeping melbad"
                                );
                                drop(owned);
                                return;
                            }
                            sent = proxy
                                .method_call::<(), _, _, _>(ROOT_IFACE, "Quit", ())
                                .is_ok();
                        }
                        Err(_) => {}
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    if let Some(child) = owned.as_mut() {
        while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
            if melba_core::any_frontend_active_at(lease_path) {
                log::info!("Another Melba frontend started during shutdown; keeping melbad");
                drop(owned);
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        if matches!(child.try_wait(), Ok(None)) {
            if melba_core::any_frontend_active_at(lease_path) {
                log::info!("Another Melba frontend started during shutdown; keeping melbad");
                drop(owned);
                return;
            }
            let _ = child.kill();
        }
        let _ = child.wait();
    }
}

#[derive(Default)]
struct SupervisorState {
    child: Option<Child>,
    lost_at: Option<Instant>,
    healthy_since: Option<Instant>,
    restarts: u32,
    gave_up_warned: bool,
}

/// Crash-recovery handle shared between [`DaemonLifecycle`] and [`Melbad`].
#[derive(Clone)]
pub struct DaemonSupervisor {
    state: Arc<Mutex<SupervisorState>>,
}

impl DaemonSupervisor {
    fn new(child: Option<Child>) -> Self {
        Self {
            state: Arc::new(Mutex::new(SupervisorState {
                child,
                ..SupervisorState::default()
            })),
        }
    }

    fn note_healthy(&self) {
        let mut st = self.state.lock();
        if let Some(child) = st.child.as_mut()
            && !matches!(child.try_wait(), Ok(None))
            && let Some(mut dead) = st.child.take()
        {
            let _ = dead.wait();
        }
        let since = *st.healthy_since.get_or_insert_with(Instant::now);
        if since.elapsed() >= DAEMON_HEALTHY_RESET {
            st.restarts = 0;
            st.lost_at = None;
            st.gave_up_warned = false;
        }
    }

    /// Reap an exited child and restart `melbad` if nothing else answers MPRIS
    /// (including when another frontend originally started `melbad` and exited).
    /// Returns `true` if a replacement `melbad` became available.
    fn supervise(&self, conn: Option<&Connection>) -> bool {
        let Some(conn) = conn else {
            return false;
        };
        let mut st = self.state.lock();
        if let Some(child) = st.child.as_mut() {
            if matches!(child.try_wait(), Ok(None)) {
                return false;
            }
            if let Some(mut dead) = st.child.take() {
                let _ = dead.wait();
            }
        }
        if daemon_available_on(conn) {
            return true;
        }
        st.healthy_since = None;
        if st.restarts >= DAEMON_RESTART_LIMIT {
            if !st.gave_up_warned {
                st.gave_up_warned = true;
                crate::status_error!("melbad keeps exiting; reinstall melba and melbad together");
            }
            return false;
        }
        if st
            .lost_at
            .is_some_and(|at| at.elapsed() < DAEMON_RESTART_COOLDOWN)
        {
            return false;
        }
        st.lost_at = Some(Instant::now());
        st.restarts += 1;
        let attempt = st.restarts;
        let mut cmd = default_daemon_command();
        let Ok(mut child) = cmd.spawn() else {
            log::warn!("Could not restart melbad ({attempt} of {DAEMON_RESTART_LIMIT})");
            return false;
        };
        let deadline = Instant::now() + DAEMON_LIFECYCLE_TIMEOUT;
        while Instant::now() < deadline {
            if daemon_available_on(conn) {
                log::warn!("melbad exited; restarted it ({attempt} of {DAEMON_RESTART_LIMIT})");
                st.child = Some(child);
                return true;
            }
            if !matches!(child.try_wait(), Ok(None)) {
                let _ = child.wait();
                return daemon_available_on(conn);
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = child.kill();
        let _ = child.wait();
        daemon_available_on(conn)
    }

    fn take_child(&self) -> Option<Child> {
        self.state.lock().child.take()
    }
}

/// Coordinates `melbad` startup and shutdown for an interactive `melba-tui`
/// session via the shared kernel-backed [`melba_core::FrontendLease`].
///
/// - Acquires a shared frontend lease before inspecting or starting `melbad`.
/// - Attaches without spawning if `melbad` is already running (e.g. started by
///   `melba` GUI or another `melba-tui` instance).
/// - Spawns `melbad serve --paused --exit-with-frontends` in its own process
///   group when absent, keeping its stdio detached from the terminal.
/// - Shares a [`DaemonSupervisor`] with [`Melbad`] so a crashed `melbad` is
///   reaped and restarted while this TUI remains active.
/// - On drop, releases its lease and stops `melbad` only when neither `melba`
///   GUI nor another `melba-tui` still holds an active lease.
#[must_use = "dropping DaemonLifecycle immediately releases the frontend lease and may stop melbad"]
pub struct DaemonLifecycle {
    address: Option<String>,
    lease_path: PathBuf,
    lease: Option<melba_core::FrontendLease>,
    supervisor: DaemonSupervisor,
}

impl DaemonLifecycle {
    /// Ensure `melbad` is running on the user's session bus for the lifetime of
    /// this TUI process.
    pub fn ensure_session() -> Self {
        Self::ensure_with(
            None,
            melba_core::frontend_lease_path(),
            default_daemon_command(),
        )
    }

    /// Returns a cloneable supervisor handle to pass into
    /// [`Melbad::session_supervised`].
    #[must_use]
    pub fn supervisor(&self) -> DaemonSupervisor {
        self.supervisor.clone()
    }

    pub(crate) fn ensure_with(
        address: Option<String>,
        lease_path: PathBuf,
        mut command: Command,
    ) -> Self {
        let lease = melba_core::FrontendLease::acquire_at(lease_path.clone())
            .inspect_err(|err| log::warn!(err:?; "Failed to acquire frontend lease"))
            .ok();
        let Some(conn) = open_bus(address.as_deref()) else {
            log::warn!("Session bus unavailable; skipping melbad auto-start");
            return Self {
                address,
                lease_path,
                lease,
                supervisor: DaemonSupervisor::new(None),
            };
        };

        if daemon_available_on(&conn) {
            log::info!("melbad is already running; attaching without spawning");
            return Self {
                address,
                lease_path,
                lease,
                supervisor: DaemonSupervisor::new(None),
            };
        }

        if mpris_owner(&conn).is_some() {
            let deadline = Instant::now() + DAEMON_LIFECYCLE_TIMEOUT;
            while Instant::now() < deadline {
                if daemon_available_on(&conn) {
                    log::info!("melbad became ready while another owner was starting");
                    return Self {
                        address,
                        lease_path,
                        lease,
                        supervisor: DaemonSupervisor::new(None),
                    };
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            log::warn!("MPRIS bus name is owned, but melbad did not answer");
            return Self {
                address,
                lease_path,
                lease,
                supervisor: DaemonSupervisor::new(None),
            };
        }

        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(err) => {
                log::warn!(err:?; "Could not auto-start melbad");
                return Self {
                    address,
                    lease_path,
                    lease,
                    supervisor: DaemonSupervisor::new(None),
                };
            }
        };

        let deadline = Instant::now() + DAEMON_LIFECYCLE_TIMEOUT;
        while Instant::now() < deadline {
            if daemon_available_on(&conn) {
                log::info!("Auto-started melbad in background");
                return Self {
                    address,
                    lease_path,
                    lease,
                    supervisor: DaemonSupervisor::new(Some(child)),
                };
            }
            if !matches!(child.try_wait(), Ok(None)) {
                let _ = child.wait();
                if daemon_available_on(&conn) {
                    log::info!("Another frontend started melbad concurrently; attaching");
                    return Self {
                        address,
                        lease_path,
                        lease,
                        supervisor: DaemonSupervisor::new(None),
                    };
                }
                log::warn!("melbad exited before becoming ready");
                return Self {
                    address,
                    lease_path,
                    lease,
                    supervisor: DaemonSupervisor::new(None),
                };
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        let _ = child.kill();
        let _ = child.wait();
        if !daemon_available_on(&conn) {
            log::warn!("melbad did not become ready before timeout");
        }
        Self {
            address,
            lease_path,
            lease,
            supervisor: DaemonSupervisor::new(None),
        }
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn spawned_daemon(&self) -> bool {
        self.supervisor.state.lock().child.is_some()
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn daemon_available_at(address: &str) -> bool {
        open_bus(Some(address)).is_some_and(|conn| daemon_available_on(&conn))
    }
}

impl Drop for DaemonLifecycle {
    fn drop(&mut self) {
        drop(self.lease.take());
        if melba_core::any_frontend_active_at(&self.lease_path) {
            log::info!("Another Melba frontend is active; keeping melbad running");
            drop(self.supervisor.take_child());
            return;
        }
        stop_daemon_on(
            self.address.as_deref(),
            &self.lease_path,
            self.supervisor.take_child(),
        );
    }
}
