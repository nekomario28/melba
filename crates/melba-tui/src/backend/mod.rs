//! Backend boundary: the synchronous client the client-request thread owns,
//! replacing rmpc's `crate::backend::Backend`. `Fixture` is the slice-2
//! implementation; `Melbad` (D-Bus/MPRIS) lands in slice 3.
pub mod fixture;

use std::collections::{HashMap, HashSet};

use anyhow::Result;

use crate::{
    config::tabs::PaneType,
    model::{OnOffOneshot, QueuePosition, Song, State, Status, ValueChange, Volume},
    shared::version::Version,
};

pub use fixture::Fixture;

/// Everything a pane is allowed to ask the playback backend for. Method names
/// mirror the upstream `MpdClient` surface so ported `ctx.query`/`ctx.command`
/// callbacks read near-verbatim; only what Melba can answer is here.
#[allow(unused)]
pub trait Backend {
    /// Protocol-ish version string used by panes that gate features on it.
    fn version(&self) -> Version;

    /// Capability names the backend advertises (MPD `commands` equivalent).
    /// Fixture reports an empty set; melbad fills it in slice 3.
    fn supported_commands(&self) -> HashSet<String> {
        HashSet::new()
    }

    // --- reads ---
    fn get_status(&mut self) -> Result<Status>;
    fn get_current_song(&mut self) -> Result<Option<Song>>;
    fn playlist_info(&mut self) -> Result<Option<Vec<Song>>>;
    fn lyrics(&mut self, song: &Song) -> Result<Option<String>> {
        let _ = song;
        Ok(None)
    }
    /// Bytes of an image for the album-art pane; `None` renders the fallback.
    fn album_art(&mut self, song: &Song) -> Result<Option<Vec<u8>>> {
        let _ = song;
        Ok(None)
    }

    // --- transport ---
    fn play(&mut self) -> Result<()>;
    fn play_pos(&mut self, pos: usize) -> Result<()>;
    fn pause(&mut self, pause: bool) -> Result<()>;
    fn toggle_pause(&mut self) -> Result<()>;
    fn stop(&mut self) -> Result<()>;
    fn next(&mut self) -> Result<()>;
    fn prev(&mut self) -> Result<()>;
    fn seek_current(&mut self, value: ValueChange) -> Result<()>;

    // --- options ---
    fn volume(&mut self, change: ValueChange) -> Result<()>;
    fn set_volume(&mut self, volume: Volume) -> Result<()>;
    fn repeat(&mut self, enabled: bool) -> Result<()>;
    fn random(&mut self, enabled: bool) -> Result<()>;
    fn single(&mut self, single: OnOffOneshot) -> Result<()>;
    fn consume(&mut self, consume: OnOffOneshot) -> Result<()>;

    // --- queue ---
    fn delete_from_queue(&mut self, songs: Vec<u32>) -> Result<()>;
    fn move_in_queue(&mut self, from: usize, to: usize) -> Result<()>;
    /// MPD `swap` semantics: exchange the songs at two queue positions.
    /// Out-of-range positions are a no-op `Ok(())`, like `move_in_queue`.
    fn swap_in_queue(&mut self, a: usize, b: usize) -> Result<()>;
    fn add_to_queue(&mut self, file: &str, position: Option<QueuePosition>) -> Result<()>;
    fn play_next(&mut self, file: &str) -> Result<()>;
    fn clear_queue(&mut self) -> Result<()>;
    fn shuffle_queue(&mut self) -> Result<()>;
}

/// Result of an async backend query; counterpart of upstream `QueryResult`.
/// The `Any` variant round-trips `query_sync` payloads.
#[derive(Debug)]
#[allow(dead_code)]
pub enum QueryResult {
    Status(Status),
    Queue(Vec<Song>),
    CurrentSong(Option<Song>),
    Lyrics(Option<String>),
    AlbumArt(Option<Vec<u8>>),
    Any(Box<dyn std::any::Any + Send + Sync>),
}

/// Async query sent to the client thread; counterpart of upstream `BackendQuery`.
pub struct BackendQuery {
    pub id: &'static str,
    pub target: Option<PaneType>,
    pub replace_id: Option<&'static str>,
    #[allow(clippy::type_complexity)]
    pub callback: Box<dyn FnOnce(&mut dyn Backend) -> Result<QueryResult> + Send>,
}

/// Blocking query; counterpart of upstream `BackendQuerySync`.
pub struct BackendQuerySync {
    #[allow(clippy::type_complexity)]
    pub callback: Box<dyn FnOnce(&mut dyn Backend) -> Result<QueryResult> + Send>,
    pub tx: crossbeam::channel::Sender<QueryResult>,
}

/// Fire-and-forget backend command; counterpart of upstream `MpdCommand`.
/// Closures capture their own event sender (see `ctx.command`), so the
/// signature takes only the backend.
pub struct BackendCommand {
    #[allow(clippy::type_complexity)]
    pub callback: Box<dyn FnOnce(&mut dyn Backend) -> Result<()> + Send>,
}

/// Request envelope to the client thread; counterpart of `ClientRequest`.
#[derive(Debug)]
#[allow(unused)]
pub enum BackendRequest {
    Query(BackendQuery),
    QuerySync(BackendQuerySync),
    Command(BackendCommand),
}

impl std::fmt::Debug for BackendQuery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackendQuery")
            .field("id", &self.id)
            .field("target", &self.target)
            .field("replace_id", &self.replace_id)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for BackendQuerySync {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackendQuerySync").finish()
    }
}

impl std::fmt::Debug for BackendCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackendCommand").finish()
    }
}

/// Convenience builder for the metadata maps fixtures and the Melbad backend
/// populate (`HashMap<String, MetadataTag>` from `key -> value` pairs).
#[allow(unused)]
pub fn metadata(pairs: &[(&str, &str)]) -> HashMap<String, crate::model::MetadataTag> {
    pairs
        .iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                crate::model::MetadataTag::Single(v.to_string()),
            )
        })
        .collect()
}

/// Track-state helpers shared by backends.
#[allow(unused)]
pub fn state_from_str(s: &str) -> State {
    match s {
        "Playing" => State::Play,
        "Paused" => State::Pause,
        _ => State::Stop,
    }
}

/// Grouped list items for song/file previews; counterpart of upstream
/// `rmpc/src/shared/mpd_query.rs::PreviewGroup`.
#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct PreviewGroup {
    pub name: Option<&'static str>,
    pub items: Vec<ratatui::widgets::ListItem<'static>>,
    pub header_style: Option<ratatui::style::Style>,
}

impl PreviewGroup {
    pub fn new(name: Option<&'static str>, header_style: Option<ratatui::style::Style>) -> Self {
        Self {
            name,
            items: Vec::new(),
            header_style,
        }
    }

    pub fn push(&mut self, item: ratatui::widgets::ListItem<'static>) {
        self.items.push(item);
    }
}
