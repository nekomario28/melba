// Derived from rmpc rmpc/src/core/input.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use crossbeam::channel::Sender;
use crossterm::event::Event;

use crate::{
    shared::{events::AppEvent, mouse_event::MouseEventTracker},
    ui::UiEvent,
};

static TERMINATION_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Install async-signal-safe handlers for `SIGINT`, `SIGTERM`, and `SIGHUP` so
/// external kills cleanly restore raw mode/alternate screen and release the
/// shared `melbad` frontend lease instead of leaving the terminal broken.
pub fn install_signal_handlers() {
    #[cfg(unix)]
    {
        use std::ffi::c_int;

        const SIGHUP: c_int = 1;
        const SIGINT: c_int = 2;
        const SIGTERM: c_int = 15;

        extern "C" fn on_signal(_sig: c_int) {
            TERMINATION_REQUESTED.store(true, Ordering::Release);
        }

        unsafe extern "C" {
            fn signal(sig: c_int, handler: extern "C" fn(c_int)) -> usize;
        }

        // SAFETY: `on_signal` only performs an atomic store (`AtomicBool::store`),
        // which is async-signal-safe on POSIX targets.
        unsafe {
            signal(SIGINT, on_signal);
            signal(SIGTERM, on_signal);
            signal(SIGHUP, on_signal);
        }
    }
}

pub fn init(event_tx: Sender<AppEvent>) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("input".to_owned())
        .spawn(move || input_poll_task(&event_tx))
}

fn input_poll_task(event_tx: &Sender<AppEvent>) {
    // Sometimes in there are inputs left in the buffer(because of tmux maybe?)
    // before starting to read inputs (from reading terminal sequences), this
    // results in random stuff happening in the program. Simply drain them.
    drain_crossterm_events();

    let mut mouse_event_tracker = MouseEventTracker::default();
    loop {
        if TERMINATION_REQUESTED.load(Ordering::Acquire) {
            log::info!("Termination signal received; exiting cleanly");
            let _ = event_tx.send(AppEvent::UiEvent(UiEvent::Exit));
            break;
        }
        match crossterm::event::poll(Duration::from_millis(250)) {
            Ok(true) => match crossterm::event::read() {
                Ok(Event::Mouse(mouse)) => {
                    if let Some(ev) = mouse_event_tracker.track_and_get(mouse)
                        && let Err(err) = event_tx.send(AppEvent::UserMouseInput(ev))
                    {
                        log::error!(error:? = err; "Failed to send user mouse input");
                    }
                }
                Ok(Event::Key(key)) => {
                    if let Err(err) = event_tx.send(AppEvent::UserKeyInput(key)) {
                        log::error!(error:? = err; "Failed to send user input");
                    }
                }
                Ok(Event::Resize(columns, rows)) => {
                    if let Err(err) = event_tx.send(AppEvent::Resized { columns, rows }) {
                        log::error!(error:? = err; "Failed to render request after resize");
                    }
                }
                Ok(Event::FocusGained) => {
                    if let Err(err) = event_tx.send(AppEvent::FocusGained) {
                        log::error!(error:? = err; "Failed to send focus gained");
                    }
                }
                Ok(ev) => {
                    log::warn!(ev:?; "Unexpected event");
                }
                Err(err) => {
                    if is_terminal_closed(&err) {
                        log::info!(error:? = err; "Terminal input closed; exiting");
                        let _ = event_tx.send(AppEvent::UiEvent(UiEvent::Exit));
                        break;
                    }
                    log::warn!(error:? = err; "Failed to read input event");
                }
            },
            Ok(_) => {}
            Err(err) => {
                if is_terminal_closed(&err) {
                    log::info!(error:? = err; "Terminal poll closed; exiting");
                    let _ = event_tx.send(AppEvent::UiEvent(UiEvent::Exit));
                    break;
                }
                log::warn!(error:? = err; "Error when polling for event");
            }
        }
    }
}

fn is_terminal_closed(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::BrokenPipe
    ) || matches!(err.raw_os_error(), Some(5 | 9))
}

fn drain_crossterm_events() {
    while crossterm::event::poll(Duration::from_millis(0)).unwrap_or(false) {
        let _ = crossterm::event::read();
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Error, ErrorKind};

    use super::is_terminal_closed;

    #[test]
    fn terminal_closed_recognizes_eof_broken_pipe_eio_and_ebadf() {
        assert!(is_terminal_closed(&Error::from(ErrorKind::UnexpectedEof)));
        assert!(is_terminal_closed(&Error::from(ErrorKind::BrokenPipe)));
        assert!(is_terminal_closed(&Error::from_raw_os_error(5)));
        assert!(is_terminal_closed(&Error::from_raw_os_error(9)));
        assert!(!is_terminal_closed(&Error::from(ErrorKind::Interrupted)));
        assert!(!is_terminal_closed(&Error::from(ErrorKind::WouldBlock)));
    }
}
