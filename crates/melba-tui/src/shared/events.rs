// Derived from rmpc rmpc/src/shared/events.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: lrc/ytdlp/IPC/sticker work variants removed (excluded scope);
// Mpd* types map to crate::backend (BackendQuery/BackendCommand/QueryResult/
// BackendRequest); IdleEvent -> model::BackendEvent.
use std::time::Duration;

use crossterm::event::KeyEvent;
use serde::{Deserialize, Serialize};

use super::mouse_event::MouseEvent;
use crate::{
    backend::QueryResult,
    config::{Config, Size, keys::Key, tabs::PaneType, theme::UiConfig},
    shared::keys::ActionEvent,
    ui::{UiAppEvent, UiEvent},
};

pub use crate::backend::BackendRequest;

/// Request envelope to the client thread; counterpart of `ClientRequest`.
/// Lives in `crate::backend` next to the types it wraps.
#[allow(unused)]
pub type ClientRequest = BackendRequest;

/// Worker-thread request; upstream `WorkRequest` minus the excluded
/// subsystems (local lrc index, yt-dlp, MPD `Command`, external album-art
/// loaders). `ResizeImage` runs image decode/resize/encode off the UI thread
/// for the album-art facade.
pub enum WorkRequest {
    ResizeImage(
        Box<dyn FnOnce() -> anyhow::Result<crate::ui::image::facade::EncodeData> + Send + Sync>,
    ),
}

#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // the instances are short lived events, its fine.
pub enum WorkDone {
    CommandFinished {
        id: &'static str,
        target: Option<PaneType>,
        data: QueryResult,
    },
    ImageResized {
        data: anyhow::Result<crate::ui::image::facade::EncodeData>,
    },
    None,
}

// The instances are short lived events, boxing would most likely only hurt
// here.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, strum::EnumDiscriminants)]
pub enum AppEvent {
    /// Run a follow-up closure on the UI thread (catalog-lane fetch results
    /// land here); errors surface as status errors.
    RunOnUi(UiCallback),
    UserKeyInput(KeyEvent),
    UserMouseInput(MouseEvent),
    KeyTimeout,
    ActionResolved(ActionEvent),
    InsertModeFlush((Option<ActionEvent>, Vec<Key>)),
    Status(String, Level, Duration),
    InfoModal {
        message: Vec<String>,
        title: Option<String>,
        size: Option<Size>,
        replacement_id: Option<String>,
    },
    Log(Vec<u8>),
    BackendEvent(crate::model::BackendEvent),
    RequestRender,
    Resized {
        columns: u16,
        rows: u16,
    },
    ResizedDebounced {
        columns: u16,
        rows: u16,
    },
    WorkDone(Result<WorkDone, anyhow::Error>),
    UiAppEvent(UiAppEvent),
    UiEvent(UiEvent),
    Reconnected,
    LostConnection,
    TmuxHook {
        hook: String,
    },
    ConfigChanged {
        config: Box<Config>,
        keep_old_theme: bool,
    },
    ThemeChanged {
        theme: Box<UiConfig>,
    },
    RemoteSwitchTab {
        tab_name: String,
    },
    IgnoreBackendEvent(crate::model::BackendEvent),
    UnIgnoreBackendEvent(crate::model::BackendEvent),
    ReconcileBackendEvent(crate::model::BackendEvent),
    FocusGained,
}

#[derive(Debug, Clone, Serialize, Deserialize, Copy, Eq, Hash, PartialEq)]
pub enum Level {
    Trace,
    Debug,
    Warn,
    Error,
    Info,
}

impl Level {
    pub fn to_log(self) -> log::Level {
        match self {
            Level::Trace => log::Level::Trace,
            Level::Debug => log::Level::Debug,
            Level::Warn => log::Level::Warn,
            Level::Error => log::Level::Error,
            Level::Info => log::Level::Info,
        }
    }
}

/// `RunOnUi` payload: a boxed UI-thread closure (not `Debug`).
pub struct UiCallback(pub Box<dyn FnOnce(&crate::Ctx) -> anyhow::Result<()> + Send + Sync>);

impl std::fmt::Debug for UiCallback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UiCallback(..)")
    }
}
