// Derived from rmpc rmpc/src/core/input.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
use std::time::Duration;

use crossbeam::channel::Sender;
use crossterm::event::Event;

use crate::{
    shared::{events::AppEvent, mouse_event::MouseEventTracker},
    ui::UiEvent,
};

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
