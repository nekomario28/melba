//! Protocol tests use private buses, homes and a bounded loopback feed. No
//! desktop input, real account, service-manager commands or audio device.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

fn private_case(name: &str) -> bool {
    if std::env::var("MELBA_DESKTOP_CASE").as_deref() == Ok(name) {
        assert_ne!(
            std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap(),
            std::env::var("MELBA_DESKTOP_PARENT_BUS").unwrap()
        );
        return true;
    }
    let root = std::env::temp_dir().join(format!("mlb-ux-{:016x}", rand::random::<u64>()));
    std::fs::create_dir_all(&root).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    for dir in ["config", "state", "cache", "data", "run"] {
        std::fs::create_dir(root.join(dir)).unwrap();
    }
    let output = std::process::Command::new("dbus-run-session")
        .arg("--")
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env("MELBA_DESKTOP_CASE", name)
        .env(
            "MELBA_DESKTOP_PARENT_BUS",
            std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default(),
        )
        .env("HOME", &root)
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_STATE_HOME", root.join("state"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_RUNTIME_DIR", root.join("run"))
        .env(
            "DBUS_SYSTEM_BUS_ADDRESS",
            "unix:path=/nonexistent-melba-test-bus",
        )
        .env("HTTP_PROXY", "http://127.0.0.1:9")
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("ALL_PROXY", "http://127.0.0.1:9")
        .env("NO_PROXY", "")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(root);
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed; 0 failed"));
    false
}

/// A worker whose app directories point at a throwaway tree, so a cache test
/// never reads or writes the user's real state.
fn cache_worker(events: Sender<Event>, root: &std::path::Path) -> DaemonWorker {
    DaemonWorker::new(
        events,
        crate::backend::Waker::default(),
        Arc::new(std::sync::atomic::AtomicU64::new(0)),
        crate::settings::ProxyConfig::Off,
        DaemonDirs {
            config: root.join("config"),
            state: root.join("state"),
            cache: root.join("cache"),
        },
    )
}

fn worker(events: Sender<Event>) -> DaemonWorker {
    DaemonWorker::new(
        events,
        crate::backend::Waker::default(),
        Arc::new(std::sync::atomic::AtomicU64::new(0)),
        crate::settings::ProxyConfig::Off,
        crate::daemon_worker::DaemonDirs::default(),
    )
}

fn fake_daemon() {
    use dbus::channel::{MatchingReceiver, Sender as _};
    let connection = Connection::new_session().unwrap();
    assert_eq!(
        connection.request_name(BUS, false, false, true).unwrap(),
        dbus::blocking::stdintf::org_freedesktop_dbus::RequestNameReply::PrimaryOwner
    );
    let quitting = Arc::new(AtomicBool::new(false));
    let quit = quitting.clone();
    let mut slow_metadata = 0u32;
    let mut plan_mode = 0u32;
    connection.start_receive(
        dbus::message::MatchRule::new_method_call(),
        Box::new(move |message, connection| {
            let mut reply = message.method_return();
            match message.member().map(|member| member.to_string()).as_deref() {
                Some("Get") => {
                    let (_, property) = message.read2::<String, String>().unwrap();
                    match property.as_str() {
                        "Metadata" => {
                            if slow_metadata > 0 {
                                slow_metadata -= 1;
                                if slow_metadata == 0 {
                                    std::thread::sleep(Duration::from_millis(500));
                                }
                            }
                            let mut metadata = dbus::arg::PropMap::new();
                            metadata.insert("melba:idx".into(), dbus::arg::Variant(Box::new(0u32)));
                            metadata.insert(
                                "mpris:trackid".into(),
                                dbus::arg::Variant(Box::new(dbus::Path::from(format!(
                                    "/org/mpris/MediaPlayer2/melba/Track/{}",
                                    if plan_mode == 2 { 11 } else { 10 }
                                )))),
                            );
                            metadata.insert(
                                "xesam:url".into(),
                                dbus::arg::Variant(Box::new("stream:101".to_owned())),
                            );
                            metadata.insert(
                                "melba:queue".into(),
                                dbus::arg::Variant(Box::new(vec![
                                    "stream:101".to_owned(),
                                    "stream:102".into(),
                                    "stream:101".into(),
                                ])),
                            );
                            metadata.insert(
                                "melba:titles".into(),
                                dbus::arg::Variant(Box::new(vec![
                                    "Synthetic One".to_owned(),
                                    "Synthetic Two".into(),
                                    "Synthetic One".into(),
                                ])),
                            );
                            metadata.insert(
                                "melba:artists".into(),
                                dbus::arg::Variant(Box::new(vec![
                                    "Synthetic Artist".to_owned();
                                    3
                                ])),
                            );
                            if plan_mode != 2 {
                                let next = if plan_mode == 0 {
                                    vec![1u32, 0, 2]
                                } else {
                                    vec![]
                                };
                                metadata.insert(
                                    "melba:nextIndices".into(),
                                    dbus::arg::Variant(Box::new(next)),
                                );
                            }
                            reply = reply.append1(dbus::arg::Variant(metadata));
                        }
                        "PlaybackStatus" => {
                            reply = reply.append1(dbus::arg::Variant("Stopped".to_owned()))
                        }
                        _ => {} // Unused optional properties fail decoding, not a timed-out RPC.
                    }
                }
                Some("ArmSlowMetadata") => slow_metadata = message.read1::<u32>().unwrap(),
                Some("SetPlanMode") => plan_mode = message.read1::<u32>().unwrap(),
                Some("MelbaAudioDevices") => {
                    reply = reply.append1(
                        "{\"current\":\"hw:3,3\",\"devices\":[{\"device\":\"hw:3,3\",\"card_name\":\"USB Audio\",\"rate_min\":44100,\"rate_max\":192000,\"ch_min\":2,\"ch_max\":2,\"openable\":true,\"note\":\"\"}]}",
                    );
                }
                Some("MelbaSetAudioDevice") => {}
                Some("MelbaQuitIfIdle") => {
                    if !melba_core::any_frontend_active() {
                        quit.store(true, Ordering::Release);
                    }
                }
                Some("Quit") => quit.store(true, Ordering::Release),
                _ => {}
            }
            connection.send(reply).unwrap();
            true
        }),
    );
    while !quitting.load(Ordering::Acquire) {
        connection.process(Duration::from_millis(10)).unwrap();
    }
}

struct OwnedChild(std::process::Child);
impl Drop for OwnedChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start_fixture(probe: &DaemonWorker) -> OwnedChild {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", "daemon_worker::desktop_tests::desktop_shutdown_stops_its_daemon_but_an_isolated_client_does_not", "--nocapture"])
        .env("MELBA_DESKTOP_DAEMON_FIXTURE", "1")
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    OwnedChild(
        probe
            .start_daemon_command(command)
            .expect("daemon startup must wait for a reachable owner"),
    )
}

#[test]
fn daemon_plan_crosses_mpris_and_queue_projection_without_rerolling() {
    const NAME: &str = "daemon_worker::desktop_tests::daemon_plan_crosses_mpris_and_queue_projection_without_rerolling";
    if !private_case(NAME) {
        return;
    }
    let (events, received) = std::sync::mpsc::channel();
    let mut probe = worker(events);
    let _daemon = start_fixture(&probe);
    for mode in 0..3u32 {
        probe
            .proxy()
            .unwrap()
            .method_call::<(), _, _, _>(IFACE, "SetPlanMode", (mode,))
            .unwrap();
        assert_eq!(
            probe.poll_daemon(),
            mode != 1,
            "only a new occurrence should change the paused local snapshot"
        );
        assert_eq!(probe.local.track.as_ref().unwrap().uri, "melba:track:101");
        assert_eq!(
            probe.local.track_sequence,
            if mode == 2 { 2 } else { 1 },
            "MPRIS occurrence identity must reach local history even for the same URI"
        );
        probe.handle_api(ApiRequest::Queue { seq: 77 });
        let queue = received
            .try_iter()
            .find_map(|event| match event {
                Event::Api(answer) => match *answer {
                    ApiResponse::Queue {
                        seq,
                        result: Ok(queue),
                    } => {
                        assert_eq!(seq, 77);
                        Some(queue)
                    }
                    _ => None,
                },
                _ => None,
            })
            .expect("queue response must come from the polled daemon metadata");
        let uris: Vec<_> = queue.queue.iter().map(|item| item.uri()).collect();
        if mode == 0 {
            assert_eq!(
                uris,
                ["melba:track:102", "melba:track:101", "melba:track:101"],
                "UI queue must use the daemon plan, preserving duplicate occurrences"
            );
            assert_eq!(queue.queue[0].name(), "Synthetic Two");
        } else if mode == 1 {
            assert!(
                uris.is_empty(),
                "an explicit empty plan must not fall back to raw queue rows"
            );
        } else {
            assert_eq!(
                uris,
                ["melba:track:102", "melba:track:101"],
                "only a missing property uses the older daemon's raw suffix"
            );
        }
    }
}

#[test]
fn audio_outputs_and_selection_cross_the_worker_api() {
    const NAME: &str =
        "daemon_worker::desktop_tests::audio_outputs_and_selection_cross_the_worker_api";
    if !private_case(NAME) {
        return;
    }
    let (events, received) = std::sync::mpsc::channel();
    let probe = worker(events);
    let _daemon = start_fixture(&probe);
    probe.handle_api(ApiRequest::AudioDevices);
    let outputs = received
        .try_iter()
        .find_map(|event| match event {
            Event::Api(answer) => match *answer {
                ApiResponse::AudioDevices(Ok(outputs)) => Some(outputs),
                _ => None,
            },
            _ => None,
        })
        .expect("audio devices response");
    assert_eq!(outputs.current, "hw:3,3");
    assert_eq!(outputs.devices.len(), 1);
    assert_eq!(outputs.devices[0].device, "hw:3,3");
    assert_eq!(outputs.devices[0].rate_max, 192_000);
    probe.handle_api(ApiRequest::SetAudioDevice {
        device: "hw:3,3".into(),
    });
    let saved = received.try_iter().any(|event| {
        matches!(
            event,
            Event::Api(answer) if matches!(*answer, ApiResponse::AudioDeviceSet(Ok(())))
        )
    });
    assert!(saved, "selection must reach the daemon");
}

#[test]
fn shutdown_retries_a_busy_existing_daemon() {
    if !private_case("daemon_worker::desktop_tests::shutdown_retries_a_busy_existing_daemon") {
        return;
    }
    let (events, _) = std::sync::mpsc::channel();
    let probe = worker(events);
    let mut daemon = start_fixture(&probe);
    probe
        .proxy()
        .unwrap()
        .method_call::<(), _, _, _>(IFACE, "ArmSlowMetadata", (1u32,))
        .unwrap();
    // No child handle is passed: this is attachment to an existing daemon.
    // The first metadata probe times out, which must not mean "absent".
    probe.stop_daemon(None);
    assert!(
        !probe.daemon_available(),
        "one timed-out probe must not skip Quit"
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    while matches!(daemon.0.try_wait(), Ok(None)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        daemon
            .0
            .try_wait()
            .unwrap()
            .expect("busy daemon must exit")
            .success()
    );
}

#[test]
fn desktop_shutdown_stops_its_daemon_but_an_isolated_client_does_not() {
    const NAME: &str = "daemon_worker::desktop_tests::desktop_shutdown_stops_its_daemon_but_an_isolated_client_does_not";
    if std::env::var_os("MELBA_DESKTOP_DAEMON_FIXTURE").is_some() {
        fake_daemon();
        return;
    }
    if !private_case(NAME) {
        return;
    }
    let (events, _) = std::sync::mpsc::channel();
    let probe = worker(events);
    assert!(!probe.daemon_available());
    let mut daemon = start_fixture(&probe);
    assert!(probe.daemon_available());
    // An existing owner prevents even an invalid second executable from being
    // launched. The same startup path is used by the real desktop worker.
    assert!(
        probe
            .start_daemon_command(std::process::Command::new("/nonexistent-duplicate-daemon"))
            .is_none()
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    for manage in [false, true] {
        let (events, _) = std::sync::mpsc::channel();
        let (commands, receiver) = tokio::sync::mpsc::unbounded_channel();
        commands.send(Command::Shutdown).unwrap();
        runtime.block_on(worker(events).run(receiver, false, manage));
        assert_eq!(
            probe.daemon_available(),
            !manage,
            "shutdown must be opt-in for isolated clients, and effective for the desktop"
        );
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while matches!(daemon.0.try_wait(), Ok(None)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        daemon
            .0
            .try_wait()
            .unwrap()
            .expect("daemon must exit, not merely acknowledge Quit")
            .success()
    );
    runtime.shutdown_timeout(Duration::from_millis(200));
}

#[test]
fn desktop_shutdown_keeps_daemon_alive_while_another_frontend_holds_lease() {
    const NAME: &str = "daemon_worker::desktop_tests::desktop_shutdown_keeps_daemon_alive_while_another_frontend_holds_lease";
    if !private_case(NAME) {
        return;
    }
    let (events, _) = std::sync::mpsc::channel();
    let probe = worker(events);
    let mut daemon = start_fixture(&probe);
    assert!(probe.daemon_available());

    let tui_lease = melba_core::FrontendLease::acquire().unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();

    // GUI shuts down while melba-tui still holds a lease -> melbad must stay alive.
    let (events, _) = std::sync::mpsc::channel();
    let (commands, receiver) = tokio::sync::mpsc::unbounded_channel();
    commands.send(Command::Shutdown).unwrap();
    runtime.block_on(worker(events).run(receiver, false, true));
    assert!(
        probe.daemon_available(),
        "GUI shutdown must keep melbad running while melba-tui holds an active lease"
    );

    // Once melba-tui releases its lease, GUI shutdown stops melbad cleanly.
    drop(tui_lease);
    let (events, _) = std::sync::mpsc::channel();
    let (commands, receiver) = tokio::sync::mpsc::unbounded_channel();
    commands.send(Command::Shutdown).unwrap();
    runtime.block_on(worker(events).run(receiver, false, true));
    assert!(
        !probe.daemon_available(),
        "GUI shutdown must stop melbad once no other frontend remains"
    );
    let deadline = Instant::now() + Duration::from_secs(2);
    while matches!(daemon.0.try_wait(), Ok(None)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        daemon
            .0
            .try_wait()
            .unwrap()
            .expect("daemon must exit")
            .success()
    );
    runtime.shutdown_timeout(Duration::from_millis(200));
}

struct Feed {
    source: crate::updates::Source,
    requests: Arc<std::sync::Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Feed {
    fn new() -> Self {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let source =
            crate::updates::Source::local(&format!("http://{}", listener.local_addr().unwrap()))
                .unwrap();
        let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
        let recorded = requests.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let thread = std::thread::spawn(move || {
            while !done.load(Ordering::Acquire) {
                let Ok((mut connection, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                connection
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .unwrap();
                let mut header = [0u8; 4096];
                let count = connection.read(&mut header).unwrap();
                let first = String::from_utf8_lossy(&header[..count])
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                recorded.lock().unwrap().push(first);
                let body =
                    br#"{"tag_name":"v999.1.0","html_url":"https://example.invalid/release"}"#;
                write!(connection, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                connection.write_all(body).unwrap();
            }
        });
        Self {
            source,
            requests,
            stop,
            thread: Some(thread),
        }
    }
}
impl Drop for Feed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

#[test]
fn updater_commands_report_real_results_instead_of_a_no_update_stub() {
    const NAME: &str = "daemon_worker::desktop_tests::updater_commands_report_real_results_instead_of_a_no_update_stub";
    if !private_case(NAME) {
        return;
    }
    let feed = Feed::new();
    let direct = crate::updates::updater(&crate::settings::ProxyConfig::Off)
        .unwrap()
        .with_source(feed.source.clone())
        .check()
        .unwrap()
        .unwrap();
    assert_eq!(direct.version, "999.1.0");
    let (events, received) = std::sync::mpsc::channel();
    let (commands, receiver) = tokio::sync::mpsc::unbounded_channel();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let task = runtime.spawn(worker(events).run(receiver, false, false));
    commands
        .send(Command::CheckForUpdates {
            manual: true,
            source: feed.source.clone(),
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let event = received
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        if let Event::UpdateChecked { manual, result } = event {
            assert!(manual);
            assert_eq!(result.unwrap(), Some(direct.clone()));
            break;
        }
    }
    assert_eq!(
        *feed.requests.lock().unwrap(),
        ["GET /latest.json HTTP/1.1", "GET /latest.json HTTP/1.1"]
    );
    commands.send(Command::InspectUpdate).unwrap();
    loop {
        if let Event::UpdateSupport(result) = received.recv_timeout(Duration::from_secs(5)).unwrap()
        {
            assert!(
                result.is_err(),
                "an unmarked test executable must not be installable"
            );
            break;
        }
    }
    commands
        .send(Command::DownloadUpdate {
            release: direct,
            source: feed.source.clone(),
        })
        .unwrap();
    loop {
        if let Event::UpdateDownloaded(result) =
            received.recv_timeout(Duration::from_secs(5)).unwrap()
        {
            assert!(
                result.is_err(),
                "a different-version daemon must block GUI-only replacement"
            );
            break;
        }
    }
    let sample = crate::updates::Prepared::sample(
        crate::updates::Installation {
            executable: std::env::current_exe().unwrap(),
            kind: crate::updates::Kind::Portable,
        },
        env!("CARGO_PKG_VERSION"),
    );
    commands
        .send(Command::InstallUpdate {
            prepared: Box::new(sample),
            arguments: Vec::new(),
        })
        .unwrap();
    loop {
        if let Event::UpdateInstalling(result) =
            received.recv_timeout(Duration::from_secs(5)).unwrap()
        {
            assert!(
                result.is_err(),
                "sample preparation must never execute an installer"
            );
            break;
        }
    }
    commands.send(Command::Shutdown).unwrap();
    runtime.block_on(task).unwrap();
    runtime.shutdown_timeout(Duration::from_millis(200));
}

/// The liked-songs cache round-trips through the worker, and an answer for
/// another account or a path that walks out of the cache directory is refused.
#[test]
fn the_liked_songs_cache_round_trips_and_stays_inside_the_account() {
    let root = std::env::temp_dir().join(format!("mlb-cache-{:016x}", rand::random::<u64>()));
    std::fs::create_dir_all(&root).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = cache_worker(tx, &root);

    // Nothing saved yet: the app is told so, and is not left waiting.
    worker.load_liked_cache(1, Some("alice"));
    match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
        Event::LikedSongsCache {
            account_id,
            generation,
            cache,
        } => {
            assert_eq!(account_id, "alice");
            assert_eq!(generation, 1);
            assert!(cache.is_none(), "an empty cache is not an answer");
        }
        _ => panic!("the worker answered with something else"),
    }

    assert!(
        worker.account_cache_dir("../../etc").is_none(),
        "an account id may not name a path outside the cache"
    );
    assert!(worker.account_cache_dir("alice").is_some());

    // A file for this account is answered with, and one written for another
    // account is not: the cache carries the id it was written for.
    let dir = worker.account_cache_dir("alice").unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let cache_json = |account: &str| {
        format!(
            r#"{{"version":1,"account_id":"{account}","items":[],"total":0,"next_offset":null,"refreshed_at":0,"changes":{{}}}}"#
        )
    };
    std::fs::write(dir.join("liked-songs.json"), cache_json("alice")).unwrap();
    worker.load_liked_cache(2, Some("alice"));
    match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
        Event::LikedSongsCache { cache, .. } => assert!(cache.is_some(), "own cache is shown"),
        _ => panic!("the worker answered with something else"),
    }

    std::fs::write(dir.join("liked-songs.json"), cache_json("bob")).unwrap();
    worker.load_liked_cache(3, Some("alice"));
    match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
        Event::LikedSongsCache { cache, .. } => {
            assert!(cache.is_none(), "another account's cache is not shown")
        }
        _ => panic!("the worker answered with something else"),
    }

    // A cache file for the signed-out session is never read.
    worker.load_liked_cache(4, None);
    match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
        Event::LikedSongsCache { cache, .. } => assert!(cache.is_none()),
        _ => panic!("the worker answered with something else"),
    }

    let _ = std::fs::remove_dir_all(&root);
}

/// Library and Home snapshots round-trip, and another account's file is not
/// shown to this one.
#[test]
fn the_account_caches_round_trip_per_account() {
    let root = std::env::temp_dir().join(format!("mlb-acct-{:016x}", rand::random::<u64>()));
    std::fs::create_dir_all(&root).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = cache_worker(tx, &root);

    worker.load_account_caches(1, Some("alice"));
    match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
        Event::AccountCaches {
            account_id,
            playlists,
            home,
            ..
        } => {
            assert_eq!(account_id, "alice");
            assert!(playlists.is_none() && home.is_none(), "nothing saved yet");
        }
        _ => panic!("the worker answered with something else"),
    }

    let cache = crate::account_cache::Cache::new(
        "alice".to_owned(),
        Vec::<crate::api::models::Playlist>::new(),
    );
    worker.store_account_cache("alice", "library.json", serde_json::to_vec(&cache));
    worker.load_account_caches(2, Some("alice"));
    match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
        Event::AccountCaches { playlists, .. } => {
            assert_eq!(playlists.as_deref(), Some(&[][..]), "own snapshot is shown")
        }
        _ => panic!("the worker answered with something else"),
    }

    // Signed out: nothing is read, and the app is not left waiting.
    worker.load_account_caches(3, None);
    match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
        Event::AccountCaches {
            playlists, home, ..
        } => assert!(playlists.is_none() && home.is_none()),
        _ => panic!("the worker answered with something else"),
    }

    let _ = std::fs::remove_dir_all(&root);
}

/// A playlist prefix is answered for the account that wrote it, and carries
/// the snapshot it was written under: the app is the one that decides whether
/// that snapshot still describes the list it is showing.
#[test]
fn the_playlist_cache_keeps_its_own_account_and_snapshot() {
    use crate::api::models::{PlayableItem, PlaylistItem, Track};
    let root = std::env::temp_dir().join(format!("mlb-plc-{:016x}", rand::random::<u64>()));
    std::fs::create_dir_all(&root).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = cache_worker(tx, &root);
    let rows = || {
        crate::backend::PlaylistCacheRows::Replace(vec![PlaylistItem {
            item: Some(PlayableItem::Track(Track {
                uri: "melba:track:one".into(),
                ..Track::default()
            })),
            ..PlaylistItem::default()
        }])
    };

    // Nothing written yet: the app hears a miss and fetches, as it would.
    worker.load_playlist_cache("p1", 1, Some("alice"));
    match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
        Event::PlaylistCache { cache, .. } => assert!(cache.is_none()),
        _ => panic!("the worker answered with something else"),
    }

    worker.store_playlist_cache(Some("alice"), "p1", 2, "snap-1".into(), rows(), 1, None);
    worker.load_playlist_cache("p1", 3, Some("alice"));
    match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
        Event::PlaylistCache { cache, .. } => {
            let cache = cache.expect("own prefix");
            assert_eq!(cache.items.len(), 1);
            assert_eq!(cache.snapshot, "snap-1");
        }
        _ => panic!("the worker answered with something else"),
    }

    // Another account's directory holds nothing for it.
    worker.load_playlist_cache("p1", 4, Some("bob"));
    match rx.recv_timeout(Duration::from_secs(2)).unwrap() {
        Event::PlaylistCache { cache, .. } => assert!(cache.is_none()),
        _ => panic!("the worker answered with something else"),
    }

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn stopped_metadata_without_url_clears_track_and_load_errors_classify_accurately() {
    const NAME: &str = "daemon_worker::desktop_tests::stopped_metadata_without_url_clears_track_and_load_errors_classify_accurately";
    if !private_case(NAME) {
        return;
    }
    use dbus::channel::{MatchingReceiver, Sender as _};
    use std::sync::atomic::AtomicBool;
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let done = Arc::new(AtomicBool::new(false));
    let stop = done.clone();
    let server = std::thread::spawn(move || {
        let conn = Connection::new_session().unwrap();
        assert_eq!(
            conn.request_name(BUS, false, false, true).unwrap(),
            dbus::blocking::stdintf::org_freedesktop_dbus::RequestNameReply::PrimaryOwner
        );
        let mut error_mode = "InvalidArgs";
        conn.start_receive(
            dbus::message::MatchRule::new_method_call(),
            Box::new(move |msg, conn| {
                let method = msg.member().map(|m| m.to_string()).unwrap();
                let reply = match method.as_str() {
                    "Get" => {
                        let (_, prop) = msg.read2::<String, String>().unwrap();
                        let mut r = msg.method_return();
                        match prop.as_str() {
                            "PlaybackStatus" => {
                                r = r.append1(dbus::arg::Variant("Stopped".to_owned()));
                            }
                            "Metadata" => {
                                let mut meta = dbus::arg::PropMap::new();
                                meta.insert("melba:idx".into(), dbus::arg::Variant(Box::new(1u32)));
                                meta.insert(
                                    "mpris:trackid".into(),
                                    dbus::arg::Variant(Box::new(dbus::Path::from(
                                        "/org/mpris/MediaPlayer2/melba/Track/1",
                                    ))),
                                );
                                // Older daemon left xesam:title populated while omitting xesam:url.
                                meta.insert(
                                    "xesam:title".into(),
                                    dbus::arg::Variant(Box::new("Stale Track Title".to_owned())),
                                );
                                r = r.append1(dbus::arg::Variant(meta));
                            }
                            _ => {}
                        }
                        r
                    }
                    "SetErrorMode" => {
                        error_mode = if msg.read1::<u32>().unwrap() == 1 {
                            "UnknownMethod"
                        } else {
                            "InvalidArgs"
                        };
                        msg.method_return()
                    }
                    "MelbaLoadQueue" => {
                        if error_mode == "UnknownMethod" {
                            msg.error(
                                &"org.freedesktop.DBus.Error.UnknownMethod".into(),
                                &std::ffi::CString::new("Unknown method").unwrap(),
                            )
                        } else {
                            msg.error(
                                &"org.freedesktop.DBus.Error.InvalidArgs".into(),
                                &std::ffi::CString::new(
                                    "Invalid argument \"unsupported queue URI\"",
                                )
                                .unwrap(),
                            )
                        }
                    }
                    _ => msg.method_return(),
                };
                conn.send(reply).unwrap();
                true
            }),
        );
        ready_tx.send(()).unwrap();
        while !stop.load(Ordering::Acquire) {
            conn.process(Duration::from_millis(10)).unwrap();
        }
    });
    ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    let (events, received) = std::sync::mpsc::channel();
    let mut probe = worker(events);
    assert!(probe.poll_daemon());
    assert!(
        probe.local.track.is_none(),
        "metadata without xesam:url must not produce a track with an empty URI"
    );
    assert!(probe.playback_state().item.is_none());

    probe.handle_player(PlayerCommand::Load(LoadSpec {
        uris: vec!["melba:track:101".into()],
        play: true,
        ..Default::default()
    }));
    match received.recv_timeout(Duration::from_secs(2)).unwrap() {
        Event::Error(msg) => assert_eq!(
            msg,
            "The playback request contains an unsupported track or position."
        ),
        other => panic!("unexpected event: {}", event_name(&other)),
    }

    probe
        .proxy()
        .unwrap()
        .method_call::<(), _, _, _>(IFACE, "SetErrorMode", (1u32,))
        .unwrap();
    probe.handle_player(PlayerCommand::Load(LoadSpec {
        uris: vec!["melba:track:101".into()],
        play: true,
        ..Default::default()
    }));
    match received.recv_timeout(Duration::from_secs(2)).unwrap() {
        Event::Error(msg) => assert!(msg.contains("restart the playback daemon")),
        other => panic!("unexpected event: {}", event_name(&other)),
    }

    done.store(true, Ordering::Release);
    server.join().unwrap();
}

#[test]
fn isolated_backend_does_not_touch_session_dbus_daemon() {
    const NAME: &str =
        "daemon_worker::desktop_tests::isolated_backend_does_not_touch_session_dbus_daemon";
    if !private_case(NAME) {
        return;
    }
    let received_calls = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let recorded = received_calls.clone();
    let done = Arc::new(AtomicBool::new(false));
    let stop = done.clone();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        use dbus::channel::{MatchingReceiver, Sender as _};
        let conn = Connection::new_session().unwrap();
        assert_eq!(
            conn.request_name(BUS, false, false, true).unwrap(),
            dbus::blocking::stdintf::org_freedesktop_dbus::RequestNameReply::PrimaryOwner
        );
        conn.start_receive(
            dbus::message::MatchRule::new_method_call(),
            Box::new(move |msg, conn| {
                if let Some(member) = msg.member() {
                    recorded.lock().unwrap().push(member.to_string());
                }
                let reply = msg.method_return();
                conn.send(reply).unwrap();
                true
            }),
        );
        ready_tx.send(()).unwrap();
        while !stop.load(Ordering::Acquire) {
            conn.process(Duration::from_millis(10)).unwrap();
        }
    });
    ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();

    let dir = std::env::temp_dir().join(format!("melba-iso-bus-{}", std::process::id()));
    let dirs = crate::paths::AppDirs {
        config: dir.join("config"),
        state: dir.join("state"),
        cache: dir.join("cache"),
    };
    let mut backend = crate::backend::Backend::spawn(
        dirs,
        crate::settings::ProxyConfig::Off,
        crate::backend::Waker::default(),
        false,
    );
    backend.send(Command::Player(PlayerCommand::AddToQueue(
        "melba:track:999".into(),
    )));
    std::thread::sleep(Duration::from_millis(250));
    backend.shutdown();

    done.store(true, Ordering::Release);
    server.join().unwrap();
    let _ = std::fs::remove_dir_all(dir);

    assert!(
        received_calls.lock().unwrap().is_empty(),
        "isolated/demo/test backends must never poll or send commands to the user's live daemon: {:?}",
        *received_calls.lock().unwrap()
    );
}
