// Derived from rmpc rmpc/src/shared/terminal/mod.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
use std::sync::{LazyLock, OnceLock};

use crate::shared::env::ENV;
use anyhow::Result;
use crossterm::{
    event::{
        DisableFocusChange, DisableMouseCapture, EnableFocusChange, EnableMouseCapture,
        KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};

use crate::{
    config::album_art::{ImageMethod, ImageMethodFile},
    shared::terminal::{crossterm_backend::CrosstermLockingBackend, tty::Tty},
    tmux::IS_TMUX,
};

mod crossterm_backend;
mod emulator;
mod features;
mod tty;

pub use emulator::Emulator;
pub use features::ImageBackend;
pub use tty::{TtyReader, TtyWriter};

pub struct Terminal {
    tty: Tty,
    emulator: Emulator,
    kitty_keyboard_protocol: bool,
    kitty_graphics: LazyLock<bool>,
    pub sixel: LazyLock<bool>,
    pub resolved_backend: OnceLock<ImageMethod>,
    zellij: bool,
}

pub static TERMINAL: LazyLock<Terminal> = LazyLock::new(Terminal::init);

impl Terminal {
    pub fn init() -> Self {
        let zellij = ENV.var("ZELLIJ").is_ok_and(|v| !v.is_empty());
        let kitty_keyboard_protocol = features::detect_kitty_keyboard()
            .inspect_err(
                |err| log::error!(err:?; "Failed to determine kitty keyboard protocol support"),
            )
            .unwrap_or_default();
        let emulator = Emulator::detect()
            .inspect_err(|err| log::error!(err:?; "Failed to detect terminal emulator"))
            .unwrap_or_default();
        let sixel: LazyLock<_> = LazyLock::new(|| {
            features::detect_sixel()
                .inspect_err(|err| log::error!(err:?; "Failed to determine sixel support"))
                .unwrap_or_default()
        });
        let kitty_graphics: LazyLock<_> = LazyLock::new(|| {
            features::detect_kitty_graphics()
                .inspect_err(|err| log::error!(err:?; "Failed to determine kitty graphics support"))
                .unwrap_or_default()
        });
        let resolved_backend = OnceLock::new();

        Terminal {
            tty: Tty::new(),
            emulator,
            kitty_keyboard_protocol,
            kitty_graphics,
            sixel,
            zellij,
            resolved_backend,
        }
    }

    pub fn reader(&self) -> TtyReader {
        self.tty.reader()
    }

    pub fn writer(&self) -> TtyWriter {
        self.tty.writer()
    }

    pub fn emulator(&self) -> Emulator {
        self.emulator
    }

    pub fn keyboard_protocol_kitty(&self) -> bool {
        self.kitty_keyboard_protocol
    }

    pub fn zellij(&self) -> bool {
        self.zellij
    }

    pub fn resolve_image_backend(&self, requested_backend: ImageMethodFile) -> ImageMethod {
        let result = match requested_backend {
            // Ueberzug is excluded scope; the file variants are dropped at
            // conversion with a compat warning so they cannot reach here.
            ImageMethodFile::UeberzugWayland | ImageMethodFile::UeberzugX11 => {
                self.autodetect_image_backend().into()
            }
            ImageMethodFile::Iterm2 => ImageMethod::Iterm2,
            ImageMethodFile::Kitty => ImageMethod::Kitty,
            ImageMethodFile::Sixel => ImageMethod::Sixel,
            ImageMethodFile::Block => ImageMethod::Block,
            ImageMethodFile::None => ImageMethod::None,
            ImageMethodFile::Auto if self.zellij => {
                log::debug!(requested_backend:?; "Zellij detected, disabling image backend");
                ImageMethod::None
            }
            ImageMethodFile::Auto => self.autodetect_image_backend().into(),
        };

        self.resolved_backend.get_or_init(|| result);
        log::debug!(requested_backend:?, resolved_backend:? = result, tmux = *IS_TMUX; "Resolved image backend");

        result
    }

    pub fn autodetect_image_backend(&self) -> ImageBackend {
        use ImageBackend as B;

        let mut all_backends = vec![B::Kitty, B::Iterm2, B::Sixel];

        match self.emulator {
            // Modern Konsole supports Sixel (advertised via DA1 `;4c`) and
            // iTerm2 inline images, whereas its Kitty implementation lacks
            // Unicode placeholders (`U=1`). Prefer verified Sixel over iTerm2
            // (and both over Block).
            Emulator::Konsole => all_backends = vec![B::Sixel, B::Iterm2],
            // These mostly support just Iterm2. Since Iterm2 does not have (to
            // my knowledge) a proper way to reliably test for support we have
            // to explicitly list terminals that are supposed to use Iterm2.
            Emulator::WezTerm => all_backends.retain(|b| matches!(b, B::Iterm2 | B::Sixel)),
            Emulator::VSCode => all_backends.retain(|b| matches!(b, B::Iterm2)),
            Emulator::Tabby => all_backends.retain(|b| matches!(b, B::Iterm2)),
            Emulator::Iterm2 => all_backends.retain(|b| matches!(b, B::Iterm2)),
            // All other terminals use full feature detection so Iterm2 should
            // be removed from tested backends.
            _ => all_backends.retain(|b| !matches!(b, B::Iterm2)),
        }

        for backend in all_backends {
            if self.is_backend_supported(backend) {
                return backend;
            }
        }

        // Use Block as a fallback as that should work pretty much anywhere
        return ImageBackend::Block;
    }

    fn is_backend_supported(&self, backend: ImageBackend) -> bool {
        match backend {
            ImageBackend::Kitty => *self.kitty_graphics,
            // Iterm2 does not have feature deteciton, assume it is supported if
            // it is asked for.
            ImageBackend::Iterm2 => true,
            ImageBackend::Sixel => *self.sixel,
            // Block should be supported everywhere.
            ImageBackend::Block => true,
        }
    }

    pub fn try_restore(enable_mouse: bool, enable_focus_events: bool) -> std::io::Result<()> {
        fn restore_to<W: std::io::Write>(
            out: &mut W,
            enable_mouse: bool,
            enable_focus_events: bool,
        ) -> std::io::Result<()> {
            if enable_mouse {
                execute!(out, DisableMouseCapture)?;
            }
            if enable_focus_events {
                execute!(out, DisableFocusChange)?;
            }
            if TERMINAL.kitty_keyboard_protocol {
                execute!(out, PopKeyboardEnhancementFlags)?;
            }
            disable_raw_mode()?;
            execute!(out, LeaveAlternateScreen)?;
            let _ = out.flush();
            Ok(())
        }

        // Never block on the stdout Mutex during restore: a panic while the
        // main thread holds the lock inside `terminal.draw` would otherwise
        // self-deadlock the panic hook and leave the terminal in raw mode.
        let writer = TERMINAL.writer();
        if let Some(mut buf) = writer.try_lock() {
            restore_to(&mut *buf, enable_mouse, enable_focus_events)
        } else {
            let mut fallback = std::io::stdout();
            restore_to(&mut fallback, enable_mouse, enable_focus_events)
        }
    }

    pub fn restore(enable_mouse: bool, enable_focus_events: bool) {
        if let Err(err) = Self::try_restore(enable_mouse, enable_focus_events) {
            eprintln!("Failed to restore terminal state after panic: {err}");
        }
    }

    pub fn setup(
        enable_mouse: bool,
        enable_focus_events: bool,
    ) -> Result<ratatui::Terminal<CrosstermLockingBackend>> {
        let original_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            Self::restore(enable_mouse, enable_focus_events);
            original_hook(info);
        }));

        enable_raw_mode()?;
        let mut writer = TERMINAL.writer();
        execute!(writer, EnterAlternateScreen)?;
        if enable_mouse {
            execute!(writer, EnableMouseCapture)?;
        }
        if enable_focus_events {
            execute!(writer, EnableFocusChange)?;
        }

        if TERMINAL.kitty_keyboard_protocol {
            execute!(
                writer,
                PushKeyboardEnhancementFlags(
                    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                        | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS,
                )
            )?;
        }
        let mut terminal = ratatui::Terminal::new(CrosstermLockingBackend::new(writer))?;
        terminal.clear()?;
        Ok(terminal)
    }
}
