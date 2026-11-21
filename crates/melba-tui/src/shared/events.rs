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
    config::{Config, Size, cli::Command, keys::Key, tabs::PaneType, theme::UiConfig},
    shared::keys::ActionEvent,
    ui::{UiAppEvent, UiEvent},
};

pub use crate::backend::BackendRequest;

/// Request envelope to the client thread; counterpart of `ClientRequest`.
/// Lives in `crate::backend` next to the types it wraps.
#[allow(unused)]
pub(crate) type ClientRequest = BackendRequest;

/// Worker-thread request; counterpart of upstream `WorkRequest` minus the
/// excluded subsystems (local lrc index, yt-dlp). Image-resize work returns
/// with the facade in the UI tranche.
#[allow(unused)]
pub(crate) enum WorkRequest {
    Command(Command),
    LoadAlbumArt {
        file: String,
        loader: std::sync::Arc<Vec<String>>,
    },
}

#[derive(Debug)]
pub enum LoadAlbumArtResult {
    Loaded { file: String, data: Vec<u8> },
    DisplayDefault { file: String },
    Fallback { file: String },
    Failure { file: String, message: String },
}

#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // the instances are short lived events, its fine.
pub(crate) enum WorkDone {
    CommandFinished {
        id: &'static str,
        target: Option<PaneType>,
        data: QueryResult,
    },
    AlbumArtLoaded {
        result: LoadAlbumArtResult,
    },
    None,
}

// The instances are short lived events, boxing would most likely only hurt
// here.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, strum::EnumDiscriminants)]
pub(crate) enum AppEvent {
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
#[allow(dead_code)]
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
