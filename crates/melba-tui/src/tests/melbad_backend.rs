//! Melba-side test support (no upstream counterpart): runs `backend::Melbad`
//! against a private `dbus-daemon` (abstract socket under
//! `crates/melba-tui/target/tmp` config, never the user's session bus) plus a
//! fake `org.mpris.MediaPlayer2.melba` service that mirrors `src/player.rs`
//! `serve()` signatures and keeps a real queue model. Fail loudly when
//! `dbus-daemon` cannot start.
#![allow(clippy::unwrap_used)]

use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, Once,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use dbus::{arg::PropMap, blocking::SyncConnection, channel::MatchingReceiver};
use dbus_crossroads::Crossroads;

use crate::{
    backend::{Backend, ErrorSurface, Melbad, SignInRequired, surface_error},
    model::{QueuePosition, RepeatMode, Status, ValueChange, Volume},
};

const BUS_NAME: &str = "org.mpris.MediaPlayer2.melba";
const OBJECT_PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";

// ---------------------------------------------------------------------------
// log capture: status_warn!/status_info! log at target `{status_bar}`; the
// test logger records those records so warning-once assertions are possible.
// ---------------------------------------------------------------------------

pub(crate) static STATUS_LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
static LOG_INIT: Once = Once::new();

struct Capture;
impl log::Log for Capture {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target() == "{status_bar}"
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            STATUS_LOG
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(record.args().to_string());
        }
    }
    fn flush(&self) {}
}

/// Polls `cond` until it holds or ~2 s pass (async fakes apply edits late).
pub(crate) fn wait_for(mut cond: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !cond() {
        assert!(std::time::Instant::now() < deadline, "wait_for timed out");
        std::thread::sleep(Duration::from_millis(15));
    }
}

pub(crate) fn status_log() -> Vec<String> {
    LOG_INIT.call_once(|| {
        log::set_logger(&Capture).unwrap();
        log::set_max_level(log::LevelFilter::Trace);
    });
    STATUS_LOG.lock().unwrap().clone()
}

pub(crate) fn status_log_len() -> usize {
    status_log().len()
}

pub(crate) fn status_log_since(marker: usize) -> Vec<String> {
    status_log()[marker..].to_vec()
}

// ---------------------------------------------------------------------------
// private dbus-daemon
// ---------------------------------------------------------------------------

static BUS_SEQ: AtomicU64 = AtomicU64::new(0);

pub(crate) struct TestBus {
    child: Child,
    pub(crate) address: String,
    config: std::path::PathBuf,
}

impl TestBus {
    /// Fails loudly when `dbus-daemon` is missing or cannot start, per the
    /// test contract (these tests must not silently skip).
    pub(crate) fn spawn() -> Self {
        let seq = BUS_SEQ.fetch_add(1, Ordering::SeqCst);
        let socket_name = format!("melba-tui-test-{}-{seq}", std::process::id());
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tmp");
        std::fs::create_dir_all(&dir).expect("create test tmp dir");
        let config = dir.join(format!("bus-{socket_name}.conf"));
        std::fs::write(
            &config,
            format!(
                "<busconfig>\n  <type>session</type>\n  \
                 <listen>unix:abstract={socket_name}</listen>\n  \
                 <policy context=\"default\">\n    \
                 <allow send_destination=\"*\" eavesdrop=\"true\"/>\n    \
                 <allow eavesdrop=\"true\"/>\n    <allow own=\"*\"/>\n    \
                 <allow user=\"*\"/>\n  </policy>\n</busconfig>\n"
            ),
        )
        .expect("write bus config");

        let mut child = Command::new("dbus-daemon")
            .args([
                &format!("--config-file={}", config.display()),
                "--nofork",
                "--print-address=1",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("dbus-daemon must be runnable for melbad tests");

        let stdout = child.stdout.take().expect("daemon stdout");
        let mut lines = BufReader::new(stdout).lines();
        let address = lines
            .next()
            .and_then(Result::ok)
            .expect("dbus-daemon printed no bus address");
        assert!(
            child.try_wait().expect("dbus-daemon wait").is_none(),
            "dbus-daemon exited during startup"
        );
        std::mem::forget(lines); // keep the pipe open for the daemon
        Self {
            child,
            address,
            config,
        }
    }
}

impl Drop for TestBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.config);
    }
}

// ---------------------------------------------------------------------------
// fake melbad service
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Row {
    uri: String,
    title: String,
    artist: String,
    art_url: String,
}

impl Row {
    fn new(uri: &str) -> Self {
        Self {
            uri: uri.to_owned(),
            title: String::new(),
            artist: String::new(),
            art_url: String::new(),
        }
    }
}

#[derive(Default)]
struct Fake {
    playback: String,
    position_us: i64,
    loop_status: String,
    shuffle: bool,
    volume: f64,
    queue: Vec<Row>,
    idx: u32,
    next: Vec<u32>,
    url: String,
    title: String,
    album: String,
    art_url: String,
    length_us: i64,
    codec: String,
    sample_rate: u32,
    bits: u32,
    channels: u32,
    sink: String,
    verdict: String,
    calls: Vec<String>,
    /// `MelbaQueueEmpty` only exists on newer daemons; the clear-fallback
    /// test registers a service without it.
    expose_empty: bool,
    /// Async mode: queue mutations go through this channel and a worker
    /// applies them after `delay_ms`, like the real daemon's Cmd channel.
    delay_ms: u64,
    pending: Option<std::sync::mpsc::Sender<Op>>,
}

/// Ports of the daemon's URI helpers (`percent_decode`/`track_uri` in
/// src/player.rs): the daemon stores queue rows raw and only accepts
/// `file://` (decoded), `preview:` and `stream:` on writes.
fn percent_decode(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn track_uri(orig: &str) -> String {
    melba_core::track_uri(orig)
}

/// What the daemon accepts on a write (`MelbaEnqueue`/`MelbaLoadQueue`):
/// `file://` decoded to a raw path, `preview:`/`stream:` kept, the rest
/// silently dropped.
fn daemon_accept(uri: &str) -> Option<String> {
    if let Some(p) = uri.strip_prefix("file://") {
        Some(percent_decode(p))
    } else if uri.starts_with("preview:") || uri.starts_with("stream:") {
        Some(uri.to_owned())
    } else {
        None
    }
}

/// Queue mutations the fake applies, in arrival order, either inline (sync
/// mode) or on a worker thread after `delay_ms` (async mode, like the real
/// daemon's Cmd channel).
#[derive(Debug)]
enum Op {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
    Seek(i64),
    SetPosition(dbus::Path<'static>, i64),
    SetLoop(String),
    SetShuffle(bool),
    SetVolume(f64),
    Enqueue(Vec<String>),
    PlayQueued(u32, String),
    GoTo(u32),
    Reorder(u32, u32),
    QueueClear,
    QueueEmpty,
    LoadQueue(Vec<String>, u32, u32, bool),
}

impl Fake {
    fn new() -> Self {
        Self {
            playback: "Stopped".to_owned(),
            loop_status: "None".to_owned(),
            volume: 0.5,
            expose_empty: true,
            ..Default::default()
        }
    }

    fn metadata(&self) -> PropMap {
        let mut map = PropMap::new();
        map.insert(
            "mpris:trackid".into(),
            dbus::arg::Variant(Box::new(dbus::Path::new("/track/0").unwrap())),
        );
        map.insert(
            "xesam:url".into(),
            dbus::arg::Variant(Box::new(self.url.clone())),
        );
        map.insert(
            "xesam:title".into(),
            dbus::arg::Variant(Box::new(self.title.clone())),
        );
        map.insert(
            "xesam:artist".into(),
            dbus::arg::Variant(Box::new(if self.title.is_empty() {
                Vec::<String>::new()
            } else {
                vec!["Artist".to_owned()]
            })),
        );
        map.insert(
            "xesam:album".into(),
            dbus::arg::Variant(Box::new(self.album.clone())),
        );
        map.insert(
            "mpris:artUrl".into(),
            dbus::arg::Variant(Box::new(self.art_url.clone())),
        );
        map.insert(
            "mpris:length".into(),
            dbus::arg::Variant(Box::new(self.length_us)),
        );
        map.insert(
            "melba:queue".into(),
            dbus::arg::Variant(Box::new(
                self.queue.iter().map(|r| r.uri.clone()).collect::<Vec<_>>(),
            )),
        );
        map.insert(
            "melba:titles".into(),
            dbus::arg::Variant(Box::new(
                self.queue
                    .iter()
                    .map(|r| r.title.clone())
                    .collect::<Vec<_>>(),
            )),
        );
        map.insert(
            "melba:artists".into(),
            dbus::arg::Variant(Box::new(
                self.queue
                    .iter()
                    .map(|r| r.artist.clone())
                    .collect::<Vec<_>>(),
            )),
        );
        map.insert(
            "melba:artUrls".into(),
            dbus::arg::Variant(Box::new(
                self.queue
                    .iter()
                    .map(|r| r.art_url.clone())
                    .collect::<Vec<_>>(),
            )),
        );
        map.insert("melba:idx".into(), dbus::arg::Variant(Box::new(self.idx)));
        map.insert(
            "melba:nextIndices".into(),
            dbus::arg::Variant(Box::new(self.next.clone())),
        );
        map.insert(
            "melba:codec".into(),
            dbus::arg::Variant(Box::new(self.codec.clone())),
        );
        map.insert(
            "melba:sampleRate".into(),
            dbus::arg::Variant(Box::new(self.sample_rate)),
        );
        map.insert(
            "melba:bitDepth".into(),
            dbus::arg::Variant(Box::new(self.bits)),
        );
        map.insert(
            "melba:channels".into(),
            dbus::arg::Variant(Box::new(self.channels)),
        );
        map.insert(
            "melba:sink".into(),
            dbus::arg::Variant(Box::new(self.sink.clone())),
        );
        map.insert(
            "melba:verdict".into(),
            dbus::arg::Variant(Box::new(self.verdict.clone())),
        );
        map
    }

    /// Applies one queued mutation; called inline in sync mode and by the
    /// worker thread in async mode. `calls` are recorded here, so an async
    /// fake reflects the daemon ordering (reply first, effect later).
    fn apply(&mut self, op: Op) {
        match op {
            Op::Play => {
                self.calls.push("Play".into());
                self.playback = "Playing".into();
            }
            Op::Pause => {
                self.calls.push("Pause".into());
                self.playback = "Paused".into();
            }
            Op::PlayPause => {
                self.calls.push("PlayPause".into());
                self.playback = match self.playback.as_str() {
                    "Playing" => "Paused".into(),
                    _ => "Playing".into(),
                };
            }
            Op::Stop => {
                self.calls.push("Stop".into());
                self.playback = "Stopped".into();
                self.position_us = 0;
            }
            Op::Next => {
                self.calls.push("Next".into());
                if (self.idx as usize) + 1 < self.queue.len() {
                    self.idx += 1;
                }
            }
            Op::Previous => {
                self.calls.push("Previous".into());
                if self.idx > 0 {
                    self.idx -= 1;
                }
            }
            Op::Seek(off) => {
                self.calls.push(format!("Seek({off})"));
                self.position_us += off;
            }
            Op::SetPosition(trackid, pos) => {
                self.calls.push(format!("SetPosition({trackid},{pos})"));
                self.position_us = pos;
            }
            Op::SetLoop(v) => {
                self.calls.push(format!("SetLoopStatus({v})"));
                self.loop_status = v;
            }
            Op::SetShuffle(v) => {
                self.calls.push(format!("SetShuffle({v})"));
                self.shuffle = v;
            }
            Op::SetVolume(v) => {
                self.calls.push(format!("SetVolume({v})"));
                self.volume = v;
            }
            Op::Enqueue(uris) => {
                self.calls.push(format!("MelbaEnqueue({})", uris.len()));
                self.queue.extend(
                    uris.iter()
                        .filter_map(|u| daemon_accept(u))
                        .map(|u| Row::new(&u)),
                );
            }
            // `queued_position`/`select_queued` in src/player.rs: `row` is a
            // position in the plan (`self.next`), preferring plan[row] when
            // it names `uri`, else the first matching plan position; rows
            // outside the plan are refused.
            Op::PlayQueued(row, uri) => {
                let matches = |fake: &Fake, index: usize| {
                    fake.queue
                        .get(index)
                        .is_some_and(|r| r.uri == uri || track_uri(&r.uri) == uri)
                };
                let position = if self
                    .next
                    .get(row as usize)
                    .is_some_and(|&i| matches(self, i as usize))
                {
                    Some(row as usize)
                } else {
                    self.next.iter().position(|&i| matches(self, i as usize))
                };
                match position {
                    Some(p) => {
                        self.calls.push(format!("MelbaPlayQueued({row},{uri})"));
                        self.idx = self.next[p];
                        self.playback = "Playing".into();
                    }
                    None => {
                        self.calls
                            .push(format!("MelbaPlayQueuedRefused({row},{uri})"));
                    }
                }
            }
            // `Cmd::LoadTrack`/`goto_valid`: any in-range queue index.
            Op::GoTo(i) => {
                self.calls.push(format!("GoTo({i})"));
                if (i as usize) < self.queue.len() {
                    self.idx = i;
                    self.playback = "Playing".into();
                }
            }
            Op::Reorder(from, to) => {
                self.calls.push(format!("Reorder({from},{to})"));
                let row = self.queue.remove(from as usize);
                self.queue.insert(to as usize, row);
            }
            // GUI semantics: keeps the row under the cursor, drops the rest.
            Op::QueueClear => {
                self.calls.push("QueueClear".into());
                let kept = self.queue.get(self.idx as usize).cloned();
                self.queue = kept.into_iter().collect();
                self.idx = 0;
            }
            Op::QueueEmpty => {
                self.calls.push("QueueEmpty".into());
                self.queue.clear();
                self.idx = 0;
                self.playback = "Stopped".into();
            }
            Op::LoadQueue(uris, idx, pos, play) => {
                self.calls
                    .push(format!("LoadQueue({},{idx},{pos},{play})", uris.len()));
                self.queue = uris
                    .iter()
                    .filter_map(|u| daemon_accept(u))
                    .map(|u| Row::new(&u))
                    .collect();
                self.idx = idx;
                if play {
                    self.playback = "Playing".into();
                }
            }
        }
    }

    /// Sends an op to the async worker when one is wired, else applies it.
    fn dispatch(&mut self, op: Op) {
        if let Some(tx) = &self.pending {
            tx.send(op).ok();
        } else {
            self.apply(op);
        }
    }
}

/// Holding the connection keeps the name owned; `Drop` stops the serve
/// thread and lets the channel close, so the backend sees the name vanish
/// (a real service exit looks the same to `NameHasOwner`).
struct FakeService {
    /// Kept so the channel (and bus name) stays alive until drop.
    #[allow(dead_code)]
    conn: Arc<SyncConnection>,
    state: Arc<Mutex<Fake>>,
    shutdown: Arc<AtomicU64>,
    serve: Option<std::thread::JoinHandle<()>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Drop for FakeService {
    fn drop(&mut self) {
        self.shutdown.store(1, Ordering::Relaxed);
        if let Some(serve) = self.serve.take() {
            let _ = serve.join();
        }
        if let Ok(mut state) = self.state.lock() {
            state.pending = None; // closes the channel -> the worker exits
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        // `conn` drops here; closing the channel releases the bus name.
    }
}

impl FakeService {
    /// Registers the fake service on `bus` and serves it on a thread. With
    /// `expose_empty`, `MelbaQueueEmpty` appears in introspection.
    fn start(bus: &TestBus, state: Fake) -> Self {
        Self::start_on_address(&bus.address, state)
    }

    fn start_on_address(address: &str, state: Fake) -> Self {
        let conn = Arc::new(SyncConnection::new_address(address).expect("service bus connect"));
        conn.request_name(BUS_NAME, false, false, false)
            .expect("own test service name");
        let delay_ms = state.delay_ms;
        let state = Arc::new(Mutex::new(state));
        let worker = (delay_ms > 0).then(|| {
            let (tx, rx) = std::sync::mpsc::channel::<Op>();
            state.lock().unwrap().pending = Some(tx);
            let worker_state = state.clone();
            std::thread::spawn(move || {
                // The daemon applies queue commands on its playback thread
                // after the D-Bus reply; ops arrive strictly in order.
                while let Ok(op) = rx.recv() {
                    std::thread::sleep(Duration::from_millis(delay_ms));
                    worker_state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .apply(op);
                }
            })
        });
        let expose_empty = state.lock().unwrap().expose_empty;
        let mut cr = Crossroads::new();
        let token = cr.register(PLAYER_IFACE, |b| {
            b.property("PlaybackStatus")
                .get(move |_, s: &mut Arc<Mutex<Fake>>| Ok(s.lock().unwrap().playback.clone()));
            b.property("LoopStatus")
                .get(move |_, s: &mut Arc<Mutex<Fake>>| Ok(s.lock().unwrap().loop_status.clone()))
                .set(move |_, s: &mut Arc<Mutex<Fake>>, v: String| {
                    s.lock().unwrap().dispatch(Op::SetLoop(v.clone()));
                    Ok(Some(v))
                });
            b.property("Shuffle")
                .get(move |_, s: &mut Arc<Mutex<Fake>>| Ok(s.lock().unwrap().shuffle))
                .set(move |_, s: &mut Arc<Mutex<Fake>>, v: bool| {
                    s.lock().unwrap().dispatch(Op::SetShuffle(v));
                    Ok(Some(v))
                });
            b.property("Volume")
                .get(move |_, s: &mut Arc<Mutex<Fake>>| Ok(s.lock().unwrap().volume))
                .set(move |_, s: &mut Arc<Mutex<Fake>>, v: f64| {
                    s.lock().unwrap().dispatch(Op::SetVolume(v));
                    Ok(Some(v))
                });
            b.property("Position")
                .get(move |_, s: &mut Arc<Mutex<Fake>>| Ok(s.lock().unwrap().position_us));
            b.property("Metadata")
                .get(move |_, s: &mut Arc<Mutex<Fake>>| Ok(s.lock().unwrap().metadata()));

            b.method("Play", (), (), |_, s: &mut Arc<Mutex<Fake>>, ()| {
                s.lock().unwrap().dispatch(Op::Play);
                Ok(())
            });
            b.method("Pause", (), (), |_, s: &mut Arc<Mutex<Fake>>, ()| {
                s.lock().unwrap().dispatch(Op::Pause);
                Ok(())
            });
            b.method("PlayPause", (), (), |_, s: &mut Arc<Mutex<Fake>>, ()| {
                s.lock().unwrap().dispatch(Op::PlayPause);
                Ok(())
            });
            b.method("Stop", (), (), |_, s: &mut Arc<Mutex<Fake>>, ()| {
                s.lock().unwrap().dispatch(Op::Stop);
                Ok(())
            });
            b.method("Next", (), (), |_, s: &mut Arc<Mutex<Fake>>, ()| {
                s.lock().unwrap().dispatch(Op::Next);
                Ok(())
            });
            b.method("Previous", (), (), |_, s: &mut Arc<Mutex<Fake>>, ()| {
                s.lock().unwrap().dispatch(Op::Previous);
                Ok(())
            });
            b.method(
                "Seek",
                ("offset",),
                (),
                |_, s: &mut Arc<Mutex<Fake>>, (off,): (i64,)| {
                    s.lock().unwrap().dispatch(Op::Seek(off));
                    Ok(())
                },
            );
            b.method(
                "SetPosition",
                ("trackid", "position"),
                (),
                |_, s: &mut Arc<Mutex<Fake>>, (trackid, pos): (dbus::Path<'static>, i64)| {
                    s.lock().unwrap().dispatch(Op::SetPosition(trackid, pos));
                    Ok(())
                },
            );
            b.method(
                "MelbaEnqueue",
                ("uris",),
                (),
                |_, s: &mut Arc<Mutex<Fake>>, (uris,): (Vec<String>,)| {
                    s.lock().unwrap().dispatch(Op::Enqueue(uris));
                    Ok(())
                },
            );
            b.method(
                "MelbaPlayQueued",
                ("row", "uri"),
                (),
                |_, s: &mut Arc<Mutex<Fake>>, (row, uri): (u32, String)| {
                    s.lock().unwrap().dispatch(Op::PlayQueued(row, uri));
                    Ok(())
                },
            );
            b.method(
                "MelbaGoTo",
                ("u",),
                (),
                |_, s: &mut Arc<Mutex<Fake>>, (i,): (u32,)| {
                    s.lock().unwrap().dispatch(Op::GoTo(i));
                    Ok(())
                },
            );
            b.method(
                "MelbaQueueReorder",
                ("from", "to"),
                (),
                |_, s: &mut Arc<Mutex<Fake>>, (from, to): (u32, u32)| {
                    s.lock().unwrap().dispatch(Op::Reorder(from, to));
                    Ok(())
                },
            );
            b.method(
                "MelbaQueueClear",
                (),
                (),
                |_, s: &mut Arc<Mutex<Fake>>, ()| {
                    s.lock().unwrap().dispatch(Op::QueueClear);
                    Ok(())
                },
            );
            b.method(
                "MelbaLoadQueue",
                ("uris", "idx", "position_ms", "play"),
                (),
                |_,
                 s: &mut Arc<Mutex<Fake>>,
                 (uris, idx, pos, play): (Vec<String>, u32, u32, bool)| {
                    s.lock()
                        .unwrap()
                        .dispatch(Op::LoadQueue(uris, idx, pos, play));
                    Ok(())
                },
            );
            if expose_empty {
                b.method(
                    "MelbaQueueEmpty",
                    (),
                    (),
                    |_, s: &mut Arc<Mutex<Fake>>, ()| {
                        s.lock().unwrap().dispatch(Op::QueueEmpty);
                        Ok(())
                    },
                );
            }
        });
        let shutdown = Arc::new(AtomicU64::new(0));
        let quit_shutdown = shutdown.clone();
        let root_token = cr.register("org.mpris.MediaPlayer2", move |b| {
            let quit_shutdown = quit_shutdown.clone();
            b.method("Quit", (), (), move |_, s: &mut Arc<Mutex<Fake>>, ()| {
                s.lock().unwrap().calls.push("Quit".into());
                quit_shutdown.store(1, Ordering::Relaxed);
                Ok(())
            });
        });
        cr.insert(OBJECT_PATH, &[root_token, token], state.clone());
        let serve_conn = conn.clone();
        let serve_shutdown = shutdown.clone();
        let serve = std::thread::spawn(move || {
            // `start_receive` needs a `Sync` callback; `Crossroads` is not
            // `Sync`, so it lives behind a mutex.
            let crm = Mutex::new(cr);
            serve_conn.start_receive(
                dbus::message::MatchRule::new_method_call(),
                Box::new(move |msg, conn| {
                    let _ = crm
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .handle_message(msg, conn);
                    true
                }),
            );
            while serve_shutdown.load(Ordering::Relaxed) == 0 {
                let _ = serve_conn.process(Duration::from_millis(50));
            }
            let _ = serve_conn.release_name(BUS_NAME);
        });
        Self {
            conn,
            state,
            shutdown,
            serve: Some(serve),
            worker,
        }
    }

    /// Starts a fake whose queue mutations apply `delay` later on a worker
    /// thread (the daemon's post-reply Cmd channel semantics).
    fn start_async(bus: &TestBus, delay: Duration, mut state: Fake) -> Self {
        state.delay_ms = delay.as_millis() as u64;
        Self::start(bus, state)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, Fake> {
        self.state.lock().unwrap()
    }

    fn calls(&self) -> Vec<String> {
        self.state.lock().unwrap().calls.clone()
    }

    fn queue_uris(&self) -> Vec<String> {
        self.state().queue.iter().map(|r| r.uri.clone()).collect()
    }
}

/// A playing queue of `n` songs with cursor at `idx` and metadata on it.
fn playing_fake(n: usize, idx: u32) -> Fake {
    let mut fake = Fake::new();
    fake.playback = "Playing".into();
    fake.queue = (0..n).map(|i| Row::new(&format!("stream:{i}"))).collect();
    fake.idx = idx;
    fake.next = ((idx + 1)..n as u32).collect();
    fake.url = format!("stream:{idx}");
    fake.title = format!("Song {idx}");
    fake.album = "Album".into();
    fake.art_url = format!("file:///art/{idx}.png");
    fake.length_us = 180_000_000;
    fake
}

/// Forces the backend's next poll through the rate limiter with a stateless
/// property round-trip.
fn force_refresh(backend: &mut Melbad, fake: &FakeService) {
    let v = fake.state().volume;
    backend.set_volume(Volume::new((v * 100.0) as u32)).unwrap();
    backend.get_status().unwrap();
}

// ---------------------------------------------------------------------------
// tests
// ---------------------------------------------------------------------------

#[test]
fn status_and_queue_mapping() {
    let bus = TestBus::spawn();
    let mut fake = playing_fake(4, 1);
    fake.queue[1].title = "Current".into();
    fake.queue[1].artist = "CurArtist".into();
    fake.queue[2].title = "Next".into();
    fake.queue[1].art_url = "file:///art/one.png".into();
    fake.codec = "alac".into();
    fake.sample_rate = 96_000;
    fake.bits = 24;
    fake.channels = 2;
    fake.sink = "PipeWire".into();
    fake.verdict = "Bit-perfect".into();
    let service = FakeService::start(&bus, fake);
    let mut backend = Melbad::with_address(&bus.address);

    let status = backend.get_status().unwrap();
    assert_eq!(status.playlistlength, 4);
    assert_eq!(status.song, Some(1));
    assert_eq!(status.songid, Some(1));
    assert_eq!(status.nextsong, Some(2));
    assert_eq!(status.nextsongid, Some(2));
    assert_eq!(status.audio.as_deref(), Some("96000:24:2"));
    assert_eq!(status.codec.as_deref(), Some("alac"));
    assert_eq!(status.sink.as_deref(), Some("PipeWire"));
    assert_eq!(status.verdict.as_deref(), Some("Bit-perfect"));

    let queue = backend.playlist_info().unwrap().unwrap();
    assert_eq!(queue.len(), 4);
    // Row ids are indices; titles/artists come from the parallel arrays.
    assert_eq!(queue[2].id, 2);
    assert_eq!(queue[2].file, "stream:2");
    assert_eq!(queue[2].metadata.get("title").unwrap().first(), "Next");
    assert!(!queue[2].metadata.contains_key("artist"));
    assert!(
        queue[0].duration.is_none(),
        "non-current rows carry no duration"
    );
    assert_eq!(queue[1].duration, Some(Duration::from_secs(180)));
    assert_eq!(queue[1].metadata.get("album").unwrap().first(), "Album");
    assert_eq!(
        queue[1].metadata.get("art_url").unwrap().first(),
        "file:///art/one.png"
    );

    let current = backend.get_current_song().unwrap().unwrap();
    assert_eq!(current.file, "stream:1");
    assert_eq!(current.metadata.get("album").unwrap().first(), "Album");
    assert_eq!(service.calls().len(), 0);
}

#[test]
fn events_follow_snapshot_diffs() {
    let bus = TestBus::spawn();
    let fake = playing_fake(3, 0);
    let service = FakeService::start(&bus, fake);
    let mut backend = Melbad::with_address(&bus.address);
    backend.get_status().unwrap();
    assert!(
        !backend.take_events().is_empty(),
        "first snapshot emits events"
    );

    // Unchanged poll: no events.
    force_refresh(&mut backend, &service);
    assert!(
        backend.take_events().is_empty(),
        "unchanged poll emits no events"
    );

    service.state().playback = "Paused".into();
    force_refresh(&mut backend, &service);
    assert_eq!(
        backend.take_events(),
        vec![crate::model::BackendEvent::Player]
    );

    service.state().queue.push(Row::new("stream:new"));
    force_refresh(&mut backend, &service);
    assert_eq!(
        backend.take_events(),
        vec![crate::model::BackendEvent::Playlist]
    );

    service.state().loop_status = "Track".into();
    force_refresh(&mut backend, &service);
    assert_eq!(
        backend.take_events(),
        vec![crate::model::BackendEvent::Options]
    );

    service.state().volume = 0.9;
    backend.get_status().unwrap();
    std::thread::sleep(Duration::from_millis(600));
    backend.get_status().unwrap();
    assert_eq!(
        backend.take_events(),
        vec![crate::model::BackendEvent::Mixer]
    );
}

#[test]
fn positioned_add_and_play_next() {
    let bus = TestBus::spawn();
    let fake = playing_fake(3, 0);
    let service = FakeService::start(&bus, fake);
    let mut backend = Melbad::with_address(&bus.address);
    backend.get_status().unwrap();

    backend.play_next("stream:x").unwrap();
    assert_eq!(service.queue_uris()[1], "stream:x");

    backend
        .add_to_queue("stream:tail", Some(QueuePosition::Absolute(0)))
        .unwrap();
    assert_eq!(service.queue_uris()[0], "stream:tail");

    backend.add_to_queue("stream:end", None).unwrap();
    assert_eq!(service.queue_uris().last().unwrap(), "stream:end");
}

#[test]
fn swap_produces_mpd_results() {
    let bus = TestBus::spawn();
    let service = FakeService::start(&bus, playing_fake(4, 0));
    let mut backend = Melbad::with_address(&bus.address);
    backend.get_status().unwrap();

    backend.swap_in_queue(0, 2).unwrap();
    assert_eq!(
        service.queue_uris(),
        vec!["stream:2", "stream:1", "stream:0", "stream:3"]
    );

    backend.swap_in_queue(3, 0).unwrap();
    assert_eq!(
        service.queue_uris(),
        vec!["stream:3", "stream:1", "stream:0", "stream:2"]
    );

    let before = service.calls().len();
    backend.swap_in_queue(1, 1).unwrap();
    assert_eq!(service.calls().len(), before, "a==b must be a no-op");
}

#[test]
fn delete_while_stopped_loads_remaining() {
    let bus = TestBus::spawn();
    let mut fake = playing_fake(5, 3);
    fake.playback = "Stopped".into();
    let service = FakeService::start(&bus, fake);
    let mut backend = Melbad::with_address(&bus.address);
    backend.get_status().unwrap();

    // Deleting rows 0,1 (both above idx 3): history kept exact, idx shifts.
    backend.delete_from_queue(vec![0, 1]).unwrap();
    assert_eq!(
        service.queue_uris(),
        vec!["stream:2", "stream:3", "stream:4"]
    );
    assert_eq!(service.state().idx, 1);
    assert!(
        service
            .calls()
            .iter()
            .any(|c| c == "LoadQueue(3,1,0,false)")
    );
}

#[test]
fn delete_while_playing_keeps_current_first() {
    let bus = TestBus::spawn();
    let service = FakeService::start(&bus, playing_fake(5, 3));
    let mut backend = Melbad::with_address(&bus.address);
    backend.get_status().unwrap();

    // Deleting upcoming row 4 plus played row 0.
    backend.delete_from_queue(vec![4, 0]).unwrap();
    assert_eq!(
        service.queue_uris(),
        vec!["stream:3"],
        "played rows are history; only the kept playing row survives"
    );
    assert!(service.calls().iter().any(|c| c == "QueueClear"));
    assert!(
        !service
            .calls()
            .iter()
            .any(|c| c.starts_with("MelbaEnqueue")),
        "no upcoming rows remain"
    );

    // Now with an upcoming row left: it is re-enqueued after the clear.
    {
        let mut s = service.state();
        s.queue = vec![
            Row::new("stream:a"),
            Row::new("stream:b"),
            Row::new("stream:c"),
        ];
        s.idx = 0;
        s.calls.clear();
    }
    backend.get_status().unwrap();
    backend.delete_from_queue(vec![2]).unwrap();
    assert_eq!(service.queue_uris(), vec!["stream:a", "stream:b"]);
    assert!(service.calls().iter().any(|c| c == "MelbaEnqueue(1)"));
}

#[test]
fn deleting_the_playing_row_is_refused() {
    let bus = TestBus::spawn();
    let service = FakeService::start(&bus, playing_fake(3, 1));
    let mut backend = Melbad::with_address(&bus.address);
    backend.get_status().unwrap();
    let marker = status_log_len();

    backend.delete_from_queue(vec![1]).unwrap();
    assert_eq!(service.queue_uris().len(), 3, "queue unchanged");
    assert!(
        status_log_since(marker)
            .iter()
            .any(|m| m.contains("playing song"))
    );
    assert_eq!(service.calls(), Vec::<String>::new());
}

#[test]
fn clear_prefers_queue_empty_else_falls_back() {
    let bus = TestBus::spawn();
    let service = FakeService::start(&bus, playing_fake(2, 0));
    let mut backend = Melbad::with_address(&bus.address);
    backend.get_status().unwrap();
    backend.clear_queue().unwrap();
    assert!(service.calls().iter().any(|c| c == "QueueEmpty"));
    assert_eq!(service.queue_uris(), Vec::<String>::new());

    let bus2 = TestBus::spawn();
    let mut fake = playing_fake(2, 0);
    fake.expose_empty = false;
    let service2 = FakeService::start(&bus2, fake);
    let mut backend2 = Melbad::with_address(&bus2.address);
    backend2.get_status().unwrap();
    backend2.clear_queue().unwrap();
    let calls = service2.calls();
    assert!(calls.iter().any(|c| c == "Stop"));
    assert!(calls.iter().any(|c| c == "QueueClear"));
    assert!(!calls.iter().any(|c| c == "QueueEmpty"));
}

#[test]
fn seek_set_names_the_trackid_relative_uses_seek() {
    let bus = TestBus::spawn();
    let service = FakeService::start(&bus, playing_fake(2, 0));
    let mut backend = Melbad::with_address(&bus.address);
    backend.get_status().unwrap();

    backend.seek_current(ValueChange::Set(42)).unwrap();
    backend.seek_current(ValueChange::Increase(5)).unwrap();
    backend.seek_current(ValueChange::Decrease(3)).unwrap();
    let calls = service.calls();
    assert!(calls.iter().any(|c| c == "SetPosition(/track/0,42000000)"));
    assert!(calls.iter().any(|c| c == "Seek(5000000)"));
    assert!(calls.iter().any(|c| c == "Seek(-3000000)"));
}

#[test]
fn seek_current_ms_sends_microseconds_without_premature_player_event() {
    let bus = TestBus::spawn();
    let service = FakeService::start(&bus, playing_fake(2, 0));
    let mut backend = Melbad::with_address(&bus.address);
    backend.get_status().unwrap();
    let _ = backend.take_events();

    backend.seek_current_ms(45_650).unwrap();
    let calls = service.calls();
    assert!(
        calls.iter().any(|c| c == "SetPosition(/track/0,45650000)"),
        "expected sub-second SetPosition in microseconds, got {calls:?}"
    );
    // Must not emit a synthetic Player event before melbad applies Cmd::Seek,
    // which would prematurely clear the UI's pending_seek hold.
    assert!(
        backend.take_events().is_empty(),
        "seek_current_ms should not push a premature synthetic Player event"
    );
}

#[test]
fn disconnected_lifecycle() {
    let bus = TestBus::spawn();
    status_log(); // install the capture logger before any warn can fire
    // No service yet: stopped empty status, one warning.
    let mut backend = Melbad::with_address(&bus.address);
    let status = backend.get_status().unwrap();
    assert_eq!(status.state, crate::model::State::Stop);
    assert_eq!(backend.playlist_info().unwrap(), Some(Vec::new()));
    assert_eq!(backend.get_current_song().unwrap(), None);
    let count = || {
        status_log()
            .into_iter()
            .filter(|m| m.contains("melbad is not running"))
            .count()
    };
    assert_eq!(count(), 1);
    // Repeated polls while down: still one warning, no spam.
    std::thread::sleep(Duration::from_millis(600));
    backend.get_status().unwrap();
    assert_eq!(count(), 1);
    // Commands while down error.
    assert!(backend.play().is_err());
    assert!(backend.toggle_pause().is_err());

    // Service appears: reconnect info + real data.
    let marker = status_log_len();
    let service = FakeService::start(&bus, playing_fake(2, 0));
    std::thread::sleep(Duration::from_millis(600));
    let status = backend.get_status().unwrap();
    assert_eq!(status.playlistlength, 2);
    assert!(
        status_log_since(marker)
            .iter()
            .any(|m| m.contains("melbad is running"))
    );

    // Service disappears again: one warning on the transition.
    let marker = status_log_len();
    drop(service);
    std::thread::sleep(Duration::from_millis(600));
    let status = backend.get_status().unwrap();
    assert_eq!(status.playlistlength, 0);
    let new: Vec<_> = status_log_since(marker)
        .into_iter()
        .filter(|m| m.contains("melbad is not running"))
        .collect();
    assert_eq!(new.len(), 1);
}

#[test]
fn sign_in_required_surfaces_once_per_session() {
    let first = surface_error(&SignInRequired { expired: false }.into());
    let second = surface_error(&SignInRequired { expired: false }.into());
    let other = surface_error(&SignInRequired { expired: true }.into());
    let real = surface_error(&anyhow::anyhow!("bus exploded"));
    assert!(matches!(first, ErrorSurface::Warn(_)));
    assert!(matches!(second, ErrorSurface::Debug));
    assert!(matches!(other, ErrorSurface::Warn(_)));
    assert!(matches!(real, ErrorSurface::Error));

    // Lyrics without a music-user-token is SignInRequired, not a stub; a
    // non-stream song stays Ok(None). The injected MusicKit points at
    // nowhere paths and a dead host — the missing-token check fires before
    // any request.
    let bus = TestBus::spawn();
    let _service = FakeService::start(&bus, playing_fake(1, 0));
    let musickit = crate::musickit::MusicKit::new(
        crate::tests::musickit_fake::hosts("http://127.0.0.1:1"),
        crate::musickit::Session {
            user_token_path: std::path::PathBuf::from("/nonexistent/user-token"),
            dev_token_path: std::path::PathBuf::from("/nonexistent/dev-token"),
        },
        "jp",
        false,
    );
    let mut backend = Melbad::with_musickit(Some(bus.address.clone()), musickit);
    let mut song = crate::model::Song::default();
    assert!(backend.lyrics(&song).unwrap().is_none());
    song.file = "stream:1".into();
    let Err(err) = backend.lyrics(&song) else {
        panic!("lyrics must be SignInRequired");
    };
    assert_eq!(
        err.downcast_ref::<SignInRequired>(),
        Some(&SignInRequired { expired: false })
    );
}

#[test]
fn quality_label_matches_the_gui() {
    let status = |codec: &str, rate: u32, bits: u32| Status {
        codec: Some(codec.to_owned()),
        audio: Some(format!("{rate}:{bits}:2")),
        sink: None,
        verdict: None,
        ..Status::default()
    };
    assert_eq!(
        status("alac", 96_000, 24).quality_label().as_deref(),
        Some("ALAC \u{b7} LOSSLESS \u{b7} 24-bit \u{b7} 96 kHz")
    );
    assert_eq!(
        status("aac", 44_100, 0).quality_label().as_deref(),
        Some("AAC \u{b7} 44.1 kHz")
    );
    assert_eq!(status("opus", 48_000, 0).quality_label(), None);
    assert_eq!(status("alac", 0, 24).quality_label(), None);
    let with_sink = Status {
        sink: Some("PipeWire".into()),
        verdict: Some("Bit-perfect".into()),
        ..status("alac", 48_000, 16)
    };
    assert_eq!(
        with_sink.quality_label().as_deref(),
        Some("ALAC \u{b7} LOSSLESS \u{b7} 16-bit \u{b7} 48 kHz \u{b7} PipeWire \u{b7} Bit-perfect")
    );
}

#[test]
fn quality_update_mid_track_emits_player_event() {
    let bus = TestBus::spawn();
    let service = FakeService::start(&bus, playing_fake(2, 0));
    let mut backend = Melbad::with_address(&bus.address);
    backend.get_status().unwrap();
    // Drain initial connect events.
    let _ = backend.take_events();

    // Stream finishes opening on the same track: codec/rate/bits/sink/verdict appear.
    {
        let mut s = service.state.lock().unwrap();
        s.codec = "alac".into();
        s.sample_rate = 96_000;
        s.bits = 24;
        s.channels = 2;
        s.sink = "pipewire".into();
        s.verdict = "BITPERFECT".into();
    }
    force_refresh(&mut backend, &service);

    let events = backend.take_events();
    assert!(
        events.contains(&crate::model::BackendEvent::Player),
        "quality/verdict change must emit BackendEvent::Player, got {events:?}"
    );
    let status = backend.get_status().unwrap();
    assert_eq!(
        status.quality_label().as_deref(),
        Some("ALAC \u{b7} LOSSLESS \u{b7} 24-bit \u{b7} 96 kHz \u{b7} pipewire \u{b7} BITPERFECT")
    );
}

#[test]
fn play_pos_and_commands_map_to_mpris() {
    let bus = TestBus::spawn();
    let service = FakeService::start(&bus, playing_fake(3, 0));
    let mut backend = Melbad::with_address(&bus.address);
    backend.get_status().unwrap();

    backend.play_pos(2).unwrap();
    // `row` is the position in the upcoming plan (next = [1,2]), not the
    // queue index.
    assert!(
        service
            .calls()
            .iter()
            .any(|c| c == "MelbaPlayQueued(1,stream:2)")
    );

    backend.set_repeat(RepeatMode::One).unwrap();
    backend.random(true).unwrap();
    backend.pause(true).unwrap();
    backend.next().unwrap();
    let calls = service.calls();
    assert!(calls.iter().any(|c| c == "SetLoopStatus(Track)"));
    assert!(calls.iter().any(|c| c == "SetShuffle(true)"));
    assert!(calls.iter().any(|c| c == "Pause"));
    assert!(calls.iter().any(|c| c == "Next"));
}

#[test]
fn play_pos_uses_the_plan_and_goto_for_other_rows() {
    let bus = TestBus::spawn();
    // Two upcoming rows share one uri; the plan is the queue tail.
    let mut fake = playing_fake(4, 0);
    fake.queue[1].uri = "stream:dup".into();
    fake.queue[3].uri = "stream:dup".into();
    let service = FakeService::start(&bus, fake);
    let mut backend = Melbad::with_address(&bus.address);
    backend.get_status().unwrap();

    // The second occurrence: plan row 2 -> queue index 3 plays.
    backend.play_pos(3).unwrap();
    assert!(
        service
            .calls()
            .iter()
            .any(|c| c == "MelbaPlayQueued(2,stream:dup)")
    );
    assert_eq!(service.state().idx, 3);
    assert!(!service.calls().iter().any(|c| c.contains("Refused")));
    {
        let mut s = service.state();
        s.idx = 0;
        s.calls.clear();
    }

    // A played row (above idx) is not in the plan -> MelbaGoTo.
    {
        let mut s = service.state();
        s.idx = 2;
        s.next = vec![3];
    }
    backend.get_status().unwrap();
    backend.play_pos(0).unwrap();
    let calls = service.calls();
    assert!(calls.iter().any(|c| c == "GoTo(0)"));
    assert!(!calls.iter().any(|c| c.starts_with("MelbaPlayQueued")));
    assert_eq!(service.state().idx, 0);

    // Repeat-one plan ([idx] only): another row goes through GoTo.
    {
        let mut s = service.state();
        s.idx = 1;
        s.next = vec![1];
        s.calls.clear();
    }
    backend.get_status().unwrap();
    backend.play_pos(2).unwrap();
    assert!(service.calls().iter().any(|c| c == "GoTo(2)"));
}

#[test]
fn queue_uris_are_normalized_like_track_uri() {
    let bus = TestBus::spawn();
    let mut fake = Fake::new();
    fake.queue = vec![Row::new("/music/a song é.wav"), Row::new("stream:123")];
    let service = FakeService::start(&bus, fake);
    let mut backend = Melbad::with_address(&bus.address);

    let queue = backend.playlist_info().unwrap().unwrap();
    assert_eq!(queue[0].file, track_uri("/music/a song é.wav"));
    assert!(queue[0].file.starts_with("file:///music/a%20song%20"));
    assert_eq!(queue[1].file, "stream:123");

    // Stopped delete sends the normalized uri back; the fake decodes it to
    // the original raw path.
    backend.delete_from_queue(vec![1]).unwrap();
    let calls = service.calls();
    let load = calls
        .iter()
        .find(|c| c.starts_with("LoadQueue(1,"))
        .expect("LoadQueue sent");
    let _ = load;
    assert_eq!(service.queue_uris(), vec!["/music/a song é.wav"]);
}

#[test]
fn async_daemon_edits_wait_for_the_queue() {
    let bus = TestBus::spawn();
    let service = FakeService::start_async(&bus, Duration::from_millis(40), playing_fake(3, 0));
    let mut backend = Melbad::with_address(&bus.address);
    backend.get_status().unwrap();

    // Positioned add: the reorder must move the appended row even though the
    // daemon applied the enqueue after the reply.
    backend
        .add_to_queue("stream:x", Some(QueuePosition::Absolute(0)))
        .unwrap();
    wait_for(|| service.queue_uris()[0] == "stream:x");

    backend.play_next("stream:y").unwrap();
    wait_for(|| service.queue_uris()[1] == "stream:y");

    // enqueue_multiple of 3 at RelativeAdd(0): order preserved.
    backend
        .enqueue_multiple(
            vec![
                crate::model::Enqueue::Song {
                    uri: "stream:m1".into(),
                },
                crate::model::Enqueue::Song {
                    uri: "stream:m2".into(),
                },
                crate::model::Enqueue::Song {
                    uri: "stream:m3".into(),
                },
            ],
            None,
            Some(QueuePosition::RelativeAdd(0)),
            false,
        )
        .unwrap();
    wait_for(|| service.queue_uris()[1..4] == ["stream:m1", "stream:m2", "stream:m3"]);

    // swap + delete + clear still land right in async mode.
    backend.swap_in_queue(0, 2).unwrap();
    wait_for(|| service.queue_uris()[0] == "stream:m2" && service.queue_uris()[2] == "stream:x");
    let len = service.queue_uris().len();

    {
        let mut s = service.state();
        s.idx = 0;
        s.next = (1..len as u32).collect();
    }
    backend.get_status().unwrap();
    backend.delete_from_queue(vec![(len - 1) as u32]).unwrap();
    wait_for(|| service.queue_uris().len() == len - 1);

    backend.clear_queue().unwrap();
    wait_for(|| service.queue_uris().is_empty());
}

#[test]
fn snapshot_diff_detects_paused_seek_late_artwork_and_shuffle_order() {
    use crate::model::BackendEvent;

    let bus = TestBus::spawn();
    let mut fake = playing_fake(3, 0);
    fake.playback = "Paused".to_owned();
    fake.position_us = 10_000_000;
    let service = FakeService::start(&bus, fake);
    let mut backend = Melbad::with_address(&bus.address);
    let _ = backend.take_events();

    // External seek while paused must emit BackendEvent::Player.
    service.state().position_us = 45_000_000;
    std::thread::sleep(Duration::from_millis(260));
    let evs = backend.take_events();
    assert!(
        evs.contains(&BackendEvent::Player),
        "external seek while paused must emit Player, got {evs:?}"
    );

    // Late-arriving artwork URL on the same track must emit BackendEvent::Player.
    service.state().art_url = "https://example.invalid/late.jpg".to_owned();
    std::thread::sleep(Duration::from_millis(260));
    let evs = backend.take_events();
    assert!(
        evs.contains(&BackendEvent::Player),
        "late art_url arrival must emit Player, got {evs:?}"
    );

    // Changing shuffle order (nextIndices) must emit BackendEvent::Playlist.
    {
        let mut s = service.state();
        s.shuffle = true;
        s.next = vec![2, 1];
    }
    std::thread::sleep(Duration::from_millis(260));
    let evs = backend.take_events();
    assert!(
        evs.contains(&BackendEvent::Playlist) && evs.contains(&BackendEvent::Options),
        "shuffle order change must emit Playlist + Options, got {evs:?}"
    );
}

fn spawn_marker_command(marker: &std::path::Path) -> std::process::Command {
    let mut cmd = std::process::Command::new("sh");
    cmd.args(["-c", "touch \"$1\""]).arg("_").arg(marker);
    cmd
}

struct LifecycleTempDir(std::path::PathBuf);

impl LifecycleTempDir {
    fn new(tag: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "melba-tui-lifecycle-{tag}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for LifecycleTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn fake_daemon_child_helper() {
    let Ok(address) = std::env::var("MELBA_TUI_FAKE_DAEMON_BUS") else {
        return;
    };
    let lease_path = std::env::var_os("MELBA_TUI_FAKE_DAEMON_LEASE").map(std::path::PathBuf::from);
    let mut service = FakeService::start_on_address(&address, playing_fake(1, 0));
    let mut saw_frontend = lease_path
        .as_deref()
        .is_some_and(melba_core::any_frontend_active_at);
    let started = std::time::Instant::now();
    while service.shutdown.load(Ordering::Relaxed) == 0 {
        if let Some(path) = lease_path.as_deref() {
            if melba_core::any_frontend_active_at(path) {
                saw_frontend = true;
            } else if saw_frontend || started.elapsed() >= Duration::from_secs(3) {
                service.shutdown.store(1, Ordering::Relaxed);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    if let Some(serve) = service.serve.take() {
        let _ = serve.join();
    }
}

#[test]
fn daemon_lifecycle_attaches_without_spawning_and_keeps_running_while_gui_active() {
    use crate::backend::DaemonLifecycle;

    let bus = TestBus::spawn();
    let service = FakeService::start(&bus, playing_fake(1, 0));
    let tmp = LifecycleTempDir::new("attach-gui");
    let lease_path = tmp.path().join("frontends.lock");
    let marker = tmp.path().join("should-not-spawn");

    let gui_lease = melba_core::FrontendLease::acquire_at(lease_path.clone()).unwrap();
    let lifecycle = DaemonLifecycle::ensure_with(
        Some(bus.address.clone()),
        lease_path.clone(),
        spawn_marker_command(&marker),
    );
    assert!(
        !lifecycle.spawned_daemon(),
        "must reuse already-running melbad"
    );
    assert!(
        !marker.exists(),
        "must not execute daemon spawn command when melbad is already running"
    );

    drop(lifecycle);
    assert!(
        !service.calls().iter().any(|c| c == "Quit"),
        "TUI exit must NOT stop melbad while GUI still holds a frontend lease"
    );
    assert!(DaemonLifecycle::daemon_available_at(&bus.address));
    drop(gui_lease);
}

#[test]
fn daemon_lifecycle_stops_existing_daemon_on_exit_when_no_other_frontend_remains() {
    use crate::backend::DaemonLifecycle;

    let bus = TestBus::spawn();
    let service = FakeService::start(&bus, playing_fake(1, 0));
    let tmp = LifecycleTempDir::new("stop-last");
    let lease_path = tmp.path().join("frontends.lock");
    let marker = tmp.path().join("should-not-spawn");

    let lifecycle = DaemonLifecycle::ensure_with(
        Some(bus.address.clone()),
        lease_path.clone(),
        spawn_marker_command(&marker),
    );
    assert!(!lifecycle.spawned_daemon());
    assert!(!marker.exists());

    drop(lifecycle);
    assert!(
        service.calls().iter().any(|c| c == "Quit"),
        "TUI exit must stop melbad when no GUI or other TUI holds a lease"
    );
    assert!(!DaemonLifecycle::daemon_available_at(&bus.address));
}

#[test]
fn daemon_lifecycle_spawns_when_absent_and_coordinates_shutdown_with_gui() {
    use crate::backend::DaemonLifecycle;

    let bus = TestBus::spawn();
    let tmp = LifecycleTempDir::new("spawn-handoff");
    let lease_path = tmp.path().join("frontends.lock");

    let make_helper_cmd = || {
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args([
            "--exact",
            "tests::melbad_backend::fake_daemon_child_helper",
            "--nocapture",
        ])
        .env("MELBA_TUI_FAKE_DAEMON_BUS", &bus.address)
        .env("MELBA_TUI_FAKE_DAEMON_LEASE", &lease_path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
        cmd
    };

    // Case 1: TUI alone starts melbad when absent and stops it cleanly on exit.
    let lifecycle = DaemonLifecycle::ensure_with(
        Some(bus.address.clone()),
        lease_path.clone(),
        make_helper_cmd(),
    );
    assert!(
        lifecycle.spawned_daemon(),
        "must spawn melbad when not yet running"
    );
    assert!(DaemonLifecycle::daemon_available_at(&bus.address));
    drop(lifecycle);
    wait_for(|| !DaemonLifecycle::daemon_available_at(&bus.address));

    // Case 2: TUI starts melbad, GUI opens (acquires lease), then TUI exits ->
    // melbad stays alive for GUI until GUI also exits.
    let lifecycle = DaemonLifecycle::ensure_with(
        Some(bus.address.clone()),
        lease_path.clone(),
        make_helper_cmd(),
    );
    assert!(lifecycle.spawned_daemon());
    let gui_lease = melba_core::FrontendLease::acquire_at(lease_path.clone()).unwrap();
    drop(lifecycle);

    std::thread::sleep(Duration::from_millis(250));
    assert!(
        DaemonLifecycle::daemon_available_at(&bus.address),
        "melbad spawned by TUI must stay alive after TUI exits while GUI holds a lease"
    );

    // Once GUI also releases its lease, the watchdog exits melbad cleanly.
    drop(gui_lease);
    wait_for(|| !DaemonLifecycle::daemon_available_at(&bus.address));
}
