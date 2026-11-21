// Tranche-2 subset of upstream ui/mod.rs: input machinery + the event enums
// panes and ctx share. Pane/modal/widget modules and the `Ui`/`App` shell
// land in the UI tranche (specs/melba-tui/plan.md).
pub mod input;

use crate::{
    config::tabs::TabName,
    shared::{events::Level, id::Id},
};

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
