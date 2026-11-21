// Derived from rmpc rmpc/src/ui/mod.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: tranche-3a subset -- input machinery, render substrate
// (widgets/dirstack/panes/tab_screen), StatusMessage/UiEvent enums and style
// helpers. Modals and the `Ui`/`App` shell land in tranche 3b
// (specs/melba-tui/plan.md).
pub mod dir_or_song;
pub mod dirstack;
pub mod input;
pub mod panes;
pub mod song_ext;
pub mod tab_screen;
pub mod widgets;

use ratatui::style::{Color, Style};

use crate::{
    config::{Config, tabs::TabName, theme::level_styles::LevelStyles},
    shared::{events::Level, id::Id},
};

pub const FILTER_PREFIX: &str = "[FILTER]:";

#[derive(Debug, Clone, PartialEq)]
pub struct StatusMessage {
    pub message: String,
    pub level: Level,
    pub created: std::time::Instant,
    pub timeout: std::time::Duration,
}

impl StatusMessage {
    pub fn new(message: impl Into<String>, level: Level, timeout: std::time::Duration) -> Self {
        Self {
            message: message.into(),
            level,
            created: std::time::Instant::now(),
            timeout,
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self.level, Level::Error)
    }
}

#[derive(Debug)]
#[allow(dead_code)]
pub enum UiAppEvent {
    PopModal(Id),
    PopConfigErrorModal,
    ChangeTab(TabName),
    // Modal(Box<dyn Modal + Send + Sync>) arrives with the modals tranche.
}

#[derive(Debug)]
#[allow(dead_code)]
pub enum UiEvent {
    Player,
    QueueChanged,
    Database,
    Output,
    StoredPlaylist,
    LogAdded(Vec<u8>),
    ModalOpened,
    ModalClosed,
    Exit,
    SongChanged,
    Reconnected,
    TabChanged(TabName),
    Displayed,
    Hidden,
    ConfigChanged,
    PlaybackStateChanged,
    DisableQueueHighlight,
}

#[derive(Debug)]
#[allow(dead_code)] // consumed by the Ui shell in tranche 3b
pub enum KeyHandleResult {
    None,
    Quit,
}

impl From<&Level> for Color {
    fn from(value: &Level) -> Self {
        match value {
            Level::Info => Color::Blue,
            Level::Warn => Color::Yellow,
            Level::Error => Color::Red,
            Level::Debug => Color::LightGreen,
            Level::Trace => Color::Magenta,
        }
    }
}

impl Level {
    pub fn into_style(self, config: &LevelStyles) -> Style {
        match self {
            Level::Trace => config.trace,
            Level::Debug => config.debug,
            Level::Warn => config.warn,
            Level::Error => config.error,
            Level::Info => config.info,
        }
    }
}

impl Config {
    #[allow(dead_code)] // consumed by the Ui shell in tranche 3b
    fn next_screen(&self, current_screen: &TabName) -> TabName {
        let names = &self.tabs.names;
        names
            .iter()
            .enumerate()
            .find(|(_, s)| *s == current_screen)
            .and_then(|(idx, _)| names.get((idx + 1) % names.len()))
            .unwrap_or(current_screen)
            .clone()
    }

    #[allow(dead_code)]
    fn prev_screen(&self, current_screen: &TabName) -> TabName {
        let names = &self.tabs.names;
        self.tabs
            .names
            .iter()
            .enumerate()
            .find(|(_, s)| *s == current_screen)
            .and_then(|(idx, _)| {
                names.get((if idx == 0 { names.len() - 1 } else { idx - 1 }) % names.len())
            })
            .unwrap_or(current_screen)
            .clone()
    }

    pub(crate) fn as_border_style(&self) -> ratatui::style::Style {
        self.theme.borders_style
    }

    pub(crate) fn as_focused_border_style(&self) -> ratatui::style::Style {
        self.theme.highlight_border_style
    }

    pub(crate) fn as_text_style(&self) -> ratatui::style::Style {
        self.theme
            .text_color
            .map(|color| Style::default().fg(color))
            .unwrap_or_default()
    }

    #[allow(dead_code)] // consumed by browser/list panes in tranche 4
    pub(crate) fn as_styled_scrollbar(&self) -> Option<ratatui::widgets::Scrollbar<'_>> {
        let scrollbar = self.theme.scrollbar.as_ref()?;
        let symbols = &scrollbar.symbols;
        Some(
            ratatui::widgets::Scrollbar::default()
                .orientation(ratatui::widgets::ScrollbarOrientation::VerticalRight)
                .track_symbol(if symbols[0].is_empty() {
                    None
                } else {
                    Some(&symbols[0])
                })
                .thumb_symbol(&scrollbar.symbols[1])
                .begin_symbol(if symbols[2].is_empty() {
                    None
                } else {
                    Some(&symbols[2])
                })
                .end_symbol(if symbols[3].is_empty() {
                    None
                } else {
                    Some(&symbols[3])
                })
                .track_style(scrollbar.track_style)
                .begin_style(scrollbar.ends_style)
                .end_style(scrollbar.ends_style)
                .thumb_style(scrollbar.thumb_style),
        )
    }
}
