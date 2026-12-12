//! Melba-side test support (no upstream counterpart): end-to-end run of
//! `backend::Melbad` against a real `melbad serve` on a private `dbus-daemon`,
//! playing into a private `PipeWire` null sink. Ignored by default; run with:
//!
//! ```sh
//! cargo build --bin melbad   # repo root; binary at target/debug/melbad
//! MELBA_TUI_MELBAD=/abs/path/to/melbad unshare -rn \
//!     cargo test melbad_e2e -- --ignored --nocapture
//! ```
//!
//! The `unshare -rn` puts test, daemon and dbus-daemon in one net namespace
//! (abstract sockets are per-namespace). Fails loudly when
//! `MELBA_TUI_MELBAD` is unset or the daemon cannot start. melbad's
//! environment is fully isolated (its own HOME/XDG dirs, private bus
//! address, its own `PipeWire` + `wireplumber` with only a null sink and no
//! hardware monitors, `--device pipewire`); the real user's
//! queue.json/config.json are hashed before and after.
#![allow(clippy::unwrap_used)]

use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use dbus::blocking::SyncConnection;

use crate::{
    backend::{Backend, Melbad},
    model::{Bound, Enqueue, QueuePosition, RepeatMode, State, ValueChange, Volume},
    tests::melbad_backend::{TestBus, status_log, status_log_since, wait_for},
};

const BUS_NAME: &str = "org.mpris.MediaPlayer2.melba";

fn sha256(path: &Path) -> Option<String> {
    if !path.exists() {
        return None;
    }
    let out = Command::new("sha256sum")
        .arg(path)
        .output()
        .expect("sha256sum must exist");
    Some(
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .next()?
            .to_owned(),
    )
}

/// Minimal RIFF/WAVE writer: `seconds` of a `freq` sine, 48 kHz 16-bit
/// stereo.
fn write_wav(path: &Path, freq: f32, seconds: f32) {
    let rate = 48_000u32;
    let frames = (rate as f32 * seconds) as usize;
    let mut pcm = Vec::with_capacity(frames * 4);
    for i in 0..frames {
        let t = i as f32 / rate as f32;
        let v = (t * freq * std::f32::consts::TAU).sin() * 0.25 * f32::from(i16::MAX);
        let v = v as i16;
        pcm.extend_from_slice(&v.to_le_bytes());
        pcm.extend_from_slice(&v.to_le_bytes());
    }
    let mut file = std::fs::File::create(path).unwrap();
    let data_len = pcm.len() as u32;
    file.write_all(b"RIFF").unwrap();
    file.write_all(&(36 + data_len).to_le_bytes()).unwrap();
    file.write_all(b"WAVEfmt ").unwrap();
    file.write_all(&16u32.to_le_bytes()).unwrap();
    file.write_all(&1u16.to_le_bytes()).unwrap(); // PCM
    file.write_all(&2u16.to_le_bytes()).unwrap(); // stereo
    file.write_all(&rate.to_le_bytes()).unwrap();
    file.write_all(&(rate * 4).to_le_bytes()).unwrap();
    file.write_all(&4u16.to_le_bytes()).unwrap();
    file.write_all(&16u16.to_le_bytes()).unwrap();
    file.write_all(b"data").unwrap();
    file.write_all(&data_len.to_le_bytes()).unwrap();
    file.write_all(&pcm).unwrap();
}

struct Sandbox {
    root: PathBuf,
    files: Vec<PathBuf>,
}

impl Sandbox {
    fn new() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("target/tmp/melbad-e2e-{}", std::process::id()));
        for sub in [
            "home",
            "config/pipewire/pipewire.conf.d",
            "config/wireplumber/wireplumber.conf.d",
            "state",
            "cache",
            "data",
            "runtime",
            "media",
        ] {
            std::fs::create_dir_all(root.join(sub)).unwrap();
        }
        std::fs::set_permissions(
            root.join("runtime"),
            std::os::unix::fs::PermissionsExt::from_mode(0o700),
        )
        .unwrap();
        // Private PipeWire gets exactly one sink: the built-in null node,
        // which paces like a real device instead of discarding instantly.
        std::fs::write(
            root.join("config/pipewire/pipewire.conf.d/10-nullsink.conf"),
            "context.objects = [\n    { factory = adapter\n        args = {\n                         factory.name      = support.null-audio-sink\n                         node.name         = \"null-sink\"\n                         media.class       = \"Audio/Sink\"\n                         object.linger     = true\n        }\n    }\n]\n",
        )
        .unwrap();
        // Keep the sink alive across the stream churn (pause/reopen makes
        // the link idle); a suspended node stalls melbad inside writei.
        std::fs::write(
            root.join("config/wireplumber/wireplumber.conf.d/50-nosuspend.conf"),
            "wireplumber.settings = { [\"session.suspend-timeout-seconds\"] = 0 }\n",
        )
        .unwrap();
        let media = root.join("media");
        // Seven playable rows: the first four are the served queue, the
        // last three back the enqueue tests so every row the daemon may
        // reach during playback actually decodes (unplayable stream: URIs
        // stall the daemon in a sandbox with no network).
        let names = [
            "alpha.wav",
            "bravo.wav",
            "char lie.wav",
            "déjà vu.wav",
            "echo.wav",
            "foxtrot.wav",
            "golf.wav",
        ];
        let freqs = [220.0, 330.0, 440.0, 550.0, 260.0, 370.0, 490.0];
        let files: Vec<PathBuf> = names
            .iter()
            .zip(freqs)
            .map(|(name, f)| {
                let path = media.join(name);
                write_wav(&path, f, 10.0);
                path
            })
            .collect();
        Self { root, files }
    }

    fn child_env(&self, cmd: &mut Command, bus_address: &str) {
        cmd.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("DBUS_SESSION_BUS_ADDRESS", bus_address)
            .env("HOME", self.root.join("home"))
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_STATE_HOME", self.root.join("state"))
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("XDG_DATA_HOME", self.root.join("data"))
            .env("XDG_RUNTIME_DIR", self.root.join("runtime"))
            .env_remove("PULSE_SERVER")
            .env_remove("PIPEWIRE_REMOTE")
            .env_remove("PIPEWIRE_RUNTIME_DIR");
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Private `PipeWire` + `wireplumber` pair so `pipewire` ALSA streams link to
/// the sandbox's null sink. Kill on drop.
struct AudioStack {
    pipewire: Child,
    wireplumber: Child,
}

impl AudioStack {
    fn spawn(sandbox: &Sandbox, bus_address: &str) -> Self {
        let mut pw = Command::new("pipewire");
        sandbox.child_env(&mut pw, bus_address);
        let log = std::fs::File::create(sandbox.root.with_extension("pw.log")).unwrap();
        let pipewire = pw
            .stdout(Stdio::null())
            .stderr(Stdio::from(log))
            .spawn()
            .expect("pipewire must be runnable for the melbad e2e");
        wait_for(|| sandbox.root.join("runtime/pipewire-0").exists());
        // `policy` keeps stream linking and default-node selection but
        // loads no hardware monitors: the sandbox cannot see, suspend, or
        // play through the user's real devices.
        let mut wp = Command::new("wireplumber");
        wp.arg("-p").arg("policy");
        sandbox.child_env(&mut wp, bus_address);
        let log = std::fs::File::create(sandbox.root.with_extension("wp.log")).unwrap();
        let wireplumber = wp
            .stdout(Stdio::null())
            .stderr(Stdio::from(log))
            .spawn()
            .expect("wireplumber must be runnable for the melbad e2e");
        // Streams opened before wireplumber has adopted the sink link in a
        // degraded mode (the sink then drains a ~100 ms period every few
        // seconds and melbad starves inside writei). Wait for both the
        // null node and the wireplumber client, then give the session
        // manager a moment to finish its setup.
        wait_for(|| {
            let mut dump = Command::new("pw-dump");
            sandbox.child_env(&mut dump, bus_address);
            dump.output().is_ok_and(|o| {
                let out = String::from_utf8_lossy(&o.stdout);
                out.contains("null-sink") && out.contains("wireplumber")
            })
        });
        std::thread::sleep(Duration::from_millis(1500));
        Self {
            pipewire,
            wireplumber,
        }
    }
}

impl Drop for AudioStack {
    fn drop(&mut self) {
        let _ = self.wireplumber.kill();
        let _ = self.pipewire.kill();
        let _ = self.wireplumber.wait();
        let _ = self.pipewire.wait();
    }
}

struct MelbadProc {
    child: Child,
    sandbox: Sandbox,
}

impl MelbadProc {
    /// `--paused` so the queue loads without playback; `--device pipewire`
    /// opens the ALSA pipewire plugin, which connects to the sandbox's own
    /// `$XDG_RUNTIME_DIR/pipewire-0` (never the user's socket).
    fn spawn(melbad: &Path, sandbox: Sandbox, bus_address: &str) -> Self {
        let mut cmd = Command::new(melbad);
        cmd.arg("serve")
            .arg("--device")
            .arg("pipewire")
            .arg("--paused");
        for file in &sandbox.files[..4] {
            cmd.arg(file);
        }
        sandbox.child_env(&mut cmd, bus_address);
        // stderr lands next to the sandbox root so it survives cleanup for
        // post-mortem debugging.
        let log = sandbox.root.with_extension("log");
        let child = cmd
            .stdout(Stdio::null())
            .stderr(Stdio::from(std::fs::File::create(&log).unwrap()))
            .spawn()
            .expect("melbad must start on the private bus");
        Self { child, sandbox }
    }
}

impl Drop for MelbadProc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
#[ignore = "needs MELBA_TUI_MELBAD=/abs/path/to/melbad plus dbus-daemon"]
fn melbad_e2e() {
    let melbad = std::env::var("MELBA_TUI_MELBAD")
        .expect("MELBA_TUI_MELBAD must name the built melbad binary");
    let melbad = PathBuf::from(&melbad);
    assert!(melbad.is_absolute(), "MELBA_TUI_MELBAD must be absolute");
    assert!(melbad.exists(), "{melbad:?} does not exist");

    status_log(); // install the capture logger before any warn can fire
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let real_state_path = home
        .as_ref()
        .map(|h| h.join(".local/state/melba/queue.json"));
    let real_config_path = home.as_ref().map(|h| h.join(".config/melba/config.json"));
    let real_state = real_state_path.as_deref().and_then(sha256);
    let real_config = real_config_path.as_deref().and_then(sha256);

    let bus = TestBus::spawn();
    let sandbox = Sandbox::new();
    let _audio = AudioStack::spawn(&sandbox, &bus.address);
    let expected_files: Vec<String> = sandbox
        .files
        .iter()
        .map(|p| crate::backend::melbad::track_uri(&p.to_string_lossy()))
        .collect();
    let mut proc = MelbadProc::spawn(&melbad, sandbox, &bus.address);
    let mut backend = Melbad::with_address(&bus.address);
    wait_for(|| {
        backend
            .playlist_info()
            .is_ok_and(|q| q.unwrap_or_default().len() == 4)
    });

    // --- status/queue mapping: four rows, normalized file:// uris ---
    let queue = backend.playlist_info().unwrap().unwrap();
    assert_eq!(queue.len(), 4);
    for (i, song) in queue.iter().enumerate() {
        assert_eq!(song.file, expected_files[i], "row {i} uri");
        assert!(song.file.starts_with("file://"));
    }
    let status = backend.get_status().unwrap();
    assert_eq!(status.playlistlength, 4);
    assert_eq!(status.song, Some(0));
    assert_eq!(status.state, State::Pause);

    // --- play: Position advances >= 1.5 s over ~2 s wall time ---
    backend.play().unwrap();
    let t0 = Instant::now();
    let p0 = backend.get_status().unwrap().elapsed;
    // The first post-Play snapshot can lag the real start by a poll
    // interval, so give the advance a 3 s window for the >=1.5 s check.
    std::thread::sleep(Duration::from_secs(3));
    let s1 = backend.get_status().unwrap();
    assert_eq!(s1.state, State::Play);
    let advanced = s1.elapsed.saturating_sub(p0);
    assert!(
        advanced >= Duration::from_millis(1500),
        "Position advanced {advanced:?} in {:?} wall time",
        t0.elapsed()
    );
    eprintln!(
        "melbad reports: codec={:?} audio={:?} sink={:?} verdict={:?}",
        s1.codec, s1.audio, s1.sink, s1.verdict
    );

    // From here on, queue-mutation assertions run while the daemon is
    // Paused/Stopped: melbad's paused inner loop applies rx commands
    // immediately, whereas the playing loop may be gated by the null sink's
    // write cadence. Playing-state assertions run first, while the freshly
    // opened stream is known to pace in real time.
    // --- next/prev while playing ---
    backend.next().unwrap();
    wait_for(|| backend.get_status().unwrap().song == Some(1));
    backend.prev().unwrap();
    wait_for(|| backend.get_status().unwrap().song == Some(0));

    // --- play_pos: upcoming row via MelbaPlayQueued, played row via GoTo ---
    backend.play_pos(2).unwrap();
    wait_for(|| backend.get_status().unwrap().song == Some(2));
    backend.play_pos(0).unwrap();
    wait_for(|| backend.get_status().unwrap().song == Some(0));

    // --- delete while playing: upcoming row goes, track keeps playing ---
    let playing = backend.get_current_song().unwrap().unwrap().file;
    let len = backend.playlist_info().unwrap().unwrap().len();
    backend.delete_from_queue(vec![(len - 1) as u32]).unwrap();
    wait_for(|| backend.playlist_info().unwrap().unwrap().len() == len - 1);
    assert_eq!(
        backend.get_current_song().unwrap().unwrap().file,
        playing,
        "playing song survived an upcoming-row delete"
    );
    wait_for(|| backend.get_status().unwrap().state == State::Play);
    let before_len = backend.playlist_info().unwrap().unwrap().len();
    // deleting the playing row is refused, queue unchanged
    let idx = backend.get_status().unwrap().song.unwrap() as u32;
    backend.delete_from_queue(vec![idx]).unwrap();
    assert_eq!(backend.playlist_info().unwrap().unwrap().len(), before_len);
    assert_eq!(backend.get_current_song().unwrap().unwrap().file, playing);

    // --- pause/resume; position holds while paused ---
    backend.pause(true).unwrap();
    wait_for(|| backend.get_status().unwrap().state == State::Pause);
    let paused_pos = backend.get_status().unwrap().elapsed;
    std::thread::sleep(Duration::from_millis(400));
    let still = backend.get_status().unwrap().elapsed;
    assert!(
        still.saturating_sub(paused_pos) < Duration::from_millis(300),
        "position advanced while paused"
    );
    backend.pause(false).unwrap();
    wait_for(|| backend.get_status().unwrap().state == State::Play);
    backend.pause(true).unwrap();
    wait_for(|| backend.get_status().unwrap().state == State::Pause);

    // --- absolute + relative seek (paused: applied to position at once) ---
    backend.seek_current(ValueChange::Set(2)).unwrap();
    wait_for(|| {
        let pos = backend.get_status().unwrap().elapsed;
        pos >= Duration::from_millis(1500) && pos <= Duration::from_millis(3500)
    });
    let pos = backend.get_status().unwrap().elapsed;
    backend.seek_current(ValueChange::Increase(1)).unwrap();
    wait_for(|| backend.get_status().unwrap().elapsed > pos);
    let pos2 = backend.get_status().unwrap().elapsed;
    backend.seek_current(ValueChange::Decrease(2)).unwrap();
    wait_for(|| backend.get_status().unwrap().elapsed < pos2);

    // --- play_next + enqueue_multiple(RelativeAdd(0)) land in order ---
    backend.play_next(&expected_files[3]).unwrap();
    wait_for(|| {
        backend
            .playlist_info()
            .unwrap()
            .unwrap()
            .get(1)
            .is_some_and(|s| s.file == expected_files[3])
    });
    let extra: Vec<Enqueue> = expected_files[4..7]
        .iter()
        .map(|u| Enqueue::Song { uri: u.clone() })
        .collect();
    backend
        .enqueue_multiple(extra, None, Some(QueuePosition::RelativeAdd(0)), false)
        .unwrap();
    wait_for(|| {
        let q = backend.playlist_info().unwrap().unwrap();
        q.len() >= 7
            && q[1..4].iter().map(|s| s.file.clone()).collect::<Vec<_>>() == expected_files[4..7]
    });

    // --- swap a<b and a>b (MPD two-move swap) ---
    let before: Vec<String> = backend
        .playlist_info()
        .unwrap()
        .unwrap()
        .iter()
        .map(|s| s.file.clone())
        .collect();
    backend.swap_in_queue(0, 2).unwrap();
    wait_for(|| {
        let q: Vec<String> = backend
            .playlist_info()
            .unwrap()
            .unwrap()
            .iter()
            .map(|s| s.file.clone())
            .collect();
        q[0] == before[2] && q[2] == before[0] && q[1] == before[1]
    });
    let swapped: Vec<String> = backend
        .playlist_info()
        .unwrap()
        .unwrap()
        .iter()
        .map(|s| s.file.clone())
        .collect();
    backend.swap_in_queue(2, 0).unwrap();
    wait_for(|| {
        let q: Vec<String> = backend
            .playlist_info()
            .unwrap()
            .unwrap()
            .iter()
            .map(|s| s.file.clone())
            .collect();
        q[0] == swapped[2] && q[2] == swapped[0] && q[1] == swapped[1]
    });

    // --- stopped delete: rows above/at idx load exactly via LoadQueue ---
    backend.stop().unwrap();
    wait_for(|| backend.get_status().unwrap().state == State::Stop);
    let before_len = backend.playlist_info().unwrap().unwrap().len();
    let idx = backend.get_status().unwrap().song.unwrap_or(0);
    if idx >= 1 {
        backend.delete_from_queue(vec![0]).unwrap();
        wait_for(|| backend.playlist_info().unwrap().unwrap().len() == before_len - 1);
    }

    // --- volume / shuffle / repeat readback ---
    backend.set_volume(Volume::new(40)).unwrap();
    wait_for(|| *backend.get_status().unwrap().volume.value() == 40);
    backend.volume(ValueChange::Increase(5)).unwrap();
    wait_for(|| *backend.get_status().unwrap().volume.value() == 45);
    backend.random(true).unwrap();
    wait_for(|| backend.get_status().unwrap().random);
    backend.random(false).unwrap();
    wait_for(|| !backend.get_status().unwrap().random);
    for mode in [RepeatMode::All, RepeatMode::One, RepeatMode::Off] {
        backend.set_repeat(mode).unwrap();
        wait_for(|| backend.get_status().unwrap().repeat == mode);
    }

    // --- clear empties the queue ---
    backend.clear_queue().unwrap();
    wait_for(|| backend.playlist_info().unwrap().unwrap().is_empty());

    // --- lifecycle: MPRIS Quit -> not running; restart -> reconnect ---
    let bus_conn = SyncConnection::new_address(&bus.address).unwrap();
    let proxy = bus_conn.with_proxy(BUS_NAME, "/org/mpris/MediaPlayer2", Duration::from_secs(2));
    let _: () = proxy
        .method_call("org.mpris.MediaPlayer2", "Quit", ())
        .unwrap();
    let marker = status_log_since(0).len();
    // The queue is already empty after the clear stage, so poll for the
    // disconnect warning itself — and keep calling get_status so the
    // backend's rate-limited poll notices the lost name owner.
    wait_for(|| {
        let _ = backend.get_status();
        status_log_since(marker)
            .iter()
            .any(|m| m.contains("melbad is not running"))
    });
    assert!(backend.play().is_err());
    let _ = proc.child.wait();

    // Restart on the same bus: the queue restores from melbad's own state.
    let marker = status_log_since(0).len();
    let mut cmd = Command::new(&melbad);
    cmd.arg("serve")
        .arg("--device")
        .arg("pipewire")
        .arg("--paused");
    proc.sandbox.child_env(&mut cmd, &bus.address);
    let log = proc.sandbox.root.with_extension("log");
    proc.child = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::from(std::fs::File::create(&log).unwrap()))
        .spawn()
        .unwrap();
    wait_for(|| {
        let _ = backend.get_status();
        status_log_since(marker)
            .iter()
            .any(|m| m.contains("melbad is running"))
    });
    // The restarted daemon reports data again: enqueue lands and reads back.
    backend
        .enqueue_multiple(
            vec![Enqueue::Song {
                uri: expected_files[0].clone(),
            }],
            None,
            None,
            false,
        )
        .unwrap();
    wait_for(|| {
        backend
            .playlist_info()
            .unwrap()
            .unwrap()
            .iter()
            .any(|s| s.file == expected_files[0])
    });

    drop(proc); // kills melbad; sandbox removes the temp dirs
    assert_eq!(
        real_state_path.as_deref().and_then(sha256),
        real_state,
        "real queue.json changed"
    );
    assert_eq!(
        real_config_path.as_deref().and_then(sha256),
        real_config,
        "real config.json changed"
    );
}
