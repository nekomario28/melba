//! Melba-side file (no upstream counterpart): the real playback backend over
//! melbad's D-Bus/MPRIS surface (`src/player.rs` `serve`): one
//! `Properties.GetAll` snapshot per poll, diffed into `BackendEvent`s;
//! transport on the MPRIS verbs, queue work on the `Melba*` methods.
//! melba-tui never owns the bus name and never starts or stops the daemon:
//! with no `melbad` running, reads answer a stopped, empty status, commands
//! fail, and polls keep watching for the name to appear.
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use dbus::blocking::stdintf::org_freedesktop_dbus::Properties as _;
use dbus::{
    arg::{PropMap, prop_cast},
    blocking::{Connection, Proxy},
    channel::Channel,
};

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
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";
const DBUS_IFACE: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
const INTROSPECT_IFACE: &str = "org.freedesktop.DBus.Introspectable";

/// Method calls bound so a hung service cannot stall the backend thread.
const CALL_TIMEOUT: Duration = Duration::from_millis(500);
/// At most one `GetAll` per interval except right after a command.
const POLL_INTERVAL: Duration = Duration::from_millis(200);
/// A dead bus connection is retried no faster than this.
const CONNECT_RETRY: Duration = Duration::from_secs(5);
/// Position drift that makes the daemon's word win over local extrapolation.
const POSITION_DRIFT: Duration = Duration::from_millis(1500);

/// Byte-exact port of the daemon's `track_uri` (src/player.rs): queue rows
/// are stored raw (bare local paths, `stream:`/`preview:` ids), and this is
/// the URI form every D-Bus consumer sees and sends back.
pub(crate) fn track_uri(orig: &str) -> String {
    if orig.contains("://") || orig.starts_with("preview:") || orig.starts_with("stream:") {
        orig.to_string()
    } else {
        use std::fmt::Write as _;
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
    fn queue_songs(&self, catalog: &Catalog) -> Vec<Song> {
        let duration = Duration::from_micros(self.length_us.max(0) as u64);
        self.queue
            .iter()
            .enumerate()
            .map(|(i, uri)| {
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
                    if !self.album.is_empty() {
                        song.metadata
                            .insert("album".to_owned(), self.album.clone().into());
                    }
                    if self.length_us > 0 {
                        song.duration = Some(duration);
                    }
                }
                catalog.apply_cache(&mut song);
                song
            })
            .collect()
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
}

impl Melbad {
    /// Backend bound to the session bus (the melba app's melbad instance).
    pub fn session() -> Self {
        Self::new(None, MusicKit::from_env())
    }

    /// Backend bound to a private bus address (`unix:abstract=...`), for tests
    /// that must never touch the user's session bus.
    pub fn with_address(address: &str) -> Self {
        Self::new(Some(address.to_owned()), MusicKit::from_env())
    }

    /// Test constructor: injectable session paths/endpoints, loopback-only.
    #[cfg(test)]
    pub(crate) fn with_musickit(address: Option<String>, musickit: MusicKit) -> Self {
        Self::new(address, musickit)
    }

    fn new(address: Option<String>, musickit: MusicKit) -> Self {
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
        self.conn = match &self.address {
            Some(address) => Channel::open_private(address)
                .and_then(|mut channel| {
                    channel.register()?;
                    Ok(channel)
                })
                .map(Connection::from)
                .ok(),
            None => Connection::new_session().ok(),
        };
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
            return;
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
        if prev.playback != next.playback || prev.trackid != next.trackid {
            self.push_event(BackendEvent::Player);
        } else if next.playback == "Playing" {
            // The daemon's Position is the truth; local elapsed only
            // extrapolates. Past the drift bound, re-read so the display
            // snaps back (seeks that missed the trackid, clock races).
            let expected = prev.position_us + self.snapshot_at.elapsed().as_micros() as i64;
            if (next.position_us - expected).abs() > POSITION_DRIFT.as_micros() as i64 {
                self.push_event(BackendEvent::Player);
            }
        }
        if prev.queue != next.queue
            || prev.titles != next.titles
            || prev.artists != next.artists
            || prev.art_urls != next.art_urls
            || prev.next_indices != next.next_indices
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

    /// Waits until a fresh snapshot shows `expected_len` queue rows. The
    /// daemon applies queue commands on its playback thread after the D-Bus
    /// call returns, so a read right after a length-changing edit can predate
    /// it; commands stay ordered, so later edits are still correct once the
    /// length is confirmed.
    fn settle(&mut self, expected_len: usize) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            self.fresh = true;
            self.poll();
            if self
                .snapshot
                .as_ref()
                .is_some_and(|s| s.queue.len() == expected_len)
            {
                return Ok(());
            }
            if Instant::now() >= deadline {
                bail!("melbad did not confirm the queue change");
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    /// [`settle`] for edits whose follow-up work does not depend on the new
    /// length: a timeout warns instead of failing the whole edit.
    fn settle_soft(&mut self, expected_len: usize) {
        if let Err(err) = self.settle(expected_len) {
            log::warn!(error:? = err; "melbad queue change not confirmed");
        }
    }

    /// Appends `file` and moves it to `target`. `from` is the length before
    /// the append (the Reorder command is queued after the Enqueue command on
    /// the daemon's playback thread), and the append is confirmed before the
    /// move is computed.
    fn enqueue_at(&mut self, file: &str, target: usize) -> Result<()> {
        let len_before = self.require_snapshot()?.queue.len();
        self.call::<(), _>("MelbaEnqueue", (vec![track_uri(file)],))?;
        self.settle(len_before + 1)?;
        let to = target.min(len_before) as u32;
        self.call::<(), _>("MelbaQueueReorder", (len_before as u32, to))?;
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
        Ok(self
            .snapshot
            .as_ref()
            .filter(|s| !s.queue.is_empty() && s.idx < s.queue.len())
            .map(|snap| {
                let mut song = snap.queue_songs(&self.catalog).swap_remove(snap.idx);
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
                song
            }))
    }

    fn take_events(&mut self) -> Vec<BackendEvent> {
        self.poll();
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
        self.call0("Play")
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
            if let Some(snap) = self.snapshot.as_mut() {
                snap.idx = pos;
                snap.position_us = 0;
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
        self.call0(if pause { "Pause" } else { "Play" })
    }

    fn toggle_pause(&mut self) -> Result<()> {
        self.call0("PlayPause")
    }

    fn stop(&mut self) -> Result<()> {
        self.call0("Stop")
    }

    fn next(&mut self) -> Result<()> {
        self.call0("Next")
    }

    fn prev(&mut self) -> Result<()> {
        self.call0("Previous")
    }

    /// Absolute seeks name the current trackid (`SetPosition` ignores a stale
    /// one); relative seeks go through `Seek` in microseconds. Reuses the
    /// cached snapshot's trackid to avoid an extra D-Bus `GetAll` round-trip
    /// before seeking, and updates the cached position optimistically.
    fn seek_current(&mut self, value: ValueChange) -> Result<()> {
        match value {
            ValueChange::Set(seconds) => {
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
                    let target_us = i64::from(seconds) * 1_000_000;
                    self.call::<(), _>("SetPosition", (dbus::Path::from(trackid), target_us))?;
                    if let Some(snap) = self.snapshot.as_mut() {
                        snap.position_us = target_us;
                        self.snapshot_at = Instant::now();
                    }
                    self.push_event(BackendEvent::Player);
                }
                Ok(())
            }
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
                    self.snapshot_at = Instant::now();
                }
                self.push_event(BackendEvent::Player);
                Ok(())
            }
            ValueChange::Decrease(seconds) => {
                let delta_us = i64::from(seconds) * 1_000_000;
                self.call::<(), _>("Seek", (-delta_us,))?;
                if let Some(snap) = self.snapshot.as_mut() {
                    snap.position_us = snap.position_us.saturating_sub(delta_us).max(0);
                    self.snapshot_at = Instant::now();
                }
                self.push_event(BackendEvent::Player);
                Ok(())
            }
        }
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
        self.set_prop(
            "LoopStatus",
            match mode {
                RepeatMode::Off => "None".to_owned(),
                RepeatMode::All => "Playlist".to_owned(),
                RepeatMode::One => "Track".to_owned(),
            },
        )
    }

    fn random(&mut self, enabled: bool) -> Result<()> {
        self.set_prop("Shuffle", enabled)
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
        self.catalog.mk.playlist_add(playlist_id, uris)
    }

    fn create_playlist(&mut self, name: &str) -> Result<PlaylistSummary> {
        self.catalog.mk.playlist_create(name, "")
    }

    fn playlist_songs(&mut self, playlist_id: &str) -> Result<Vec<Song>> {
        self.catalog.playlist_songs(playlist_id)
    }

    fn remove_from_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()> {
        self.catalog.mk.playlist_remove(playlist_id, uris)
    }

    fn delete_playlist(&mut self, playlist_id: &str) -> Result<()> {
        self.catalog.mk.playlist_delete(playlist_id)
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

    fn top_songs(&mut self) -> Result<Vec<Song>> {
        self.catalog.top_songs()
    }

    fn top_artists(&mut self) -> Result<Vec<ArtistSummary>> {
        self.catalog.top_artists()
    }

    fn recommendations(&mut self) -> Result<Vec<Song>> {
        self.catalog.recommendations()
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
        let len = self.require_snapshot()?.queue.len();
        if from < len && to < len {
            self.call::<(), _>("MelbaQueueReorder", (from as u32, to as u32))?;
        }
        Ok(())
    }

    /// `MelbaQueueReorder` moves; MPD `swap` is two moves. a<b: the element
    /// from `b` sits at `b-1` after the first move; a>b at `b+1`.
    fn swap_in_queue(&mut self, a: usize, b: usize) -> Result<()> {
        if a == b {
            return Ok(());
        }
        let len = self.require_snapshot()?.queue.len();
        if a >= len || b >= len {
            return Ok(());
        }
        let (a, b) = (a as u32, b as u32);
        if a < b {
            self.call::<(), _>("MelbaQueueReorder", (a, b))?;
            self.call::<(), _>("MelbaQueueReorder", (b - 1, a))?;
        } else {
            self.call::<(), _>("MelbaQueueReorder", (a, b))?;
            self.call::<(), _>("MelbaQueueReorder", (b + 1, a))?;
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
