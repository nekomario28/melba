//! Backend boundary: the synchronous client the client-request thread owns,
//! replacing rmpc's `crate::backend::Backend`. `Fixture` is the slice-2
//! implementation; `Melbad` (D-Bus/MPRIS) lands in slice 3.
pub(crate) mod catalog;
pub mod fixture;
pub mod melbad;
pub(crate) use catalog::{Catalog, CatalogLane};

use std::collections::{HashMap, HashSet};

use crate::{
    config::tabs::PaneType,
    model::{
        AlbumSummary, ArtistSummary, BackendEvent, Delete, Lyrics, PlaylistSummary, QueuePosition,
        RepeatMode, SearchKind, SearchResults, SearchScope, Song, State, Status, ValueChange,
        Volume,
    },
    shared::version::Version,
};
use anyhow::Result;

pub use fixture::Fixture;
pub use melbad::{DaemonLifecycle, Melbad};

/// Everything a pane is allowed to ask the playback backend for. Method names
/// mirror the upstream `MpdClient` surface so ported `ctx.query`/`ctx.command`
/// callbacks read near-verbatim; only what Melba can answer is here.
#[allow(unused)]
pub trait Backend {
    /// A second backend instance serving [`Lane::Catalog`] requests on its
    /// own thread. `None` sends catalog-lane requests to the player thread.
    /// The returned backend shares state with `self` and refuses player
    /// operations (a routing bug, not a user state).
    fn catalog_lane(&mut self) -> Option<Box<dyn Backend + Send>> {
        None
    }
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
    /// Upstream `get_status_and_current_song`; provided method so backends
    /// only implement the two reads.
    fn get_status_and_current_song(&mut self) -> Result<(Status, Option<Song>)> {
        Ok((self.get_status()?, self.get_current_song()?))
    }

    /// Backend events accumulated since the last drain (the Melba
    /// replacement for MPD idle events). The backend thread polls this after
    /// every request and every timeout tick.
    fn take_events(&mut self) -> Vec<BackendEvent> {
        Vec::new()
    }
    fn playlist_info(&mut self) -> Result<Option<Vec<Song>>>;
    /// `mk.lyrics` (Apple synced lyrics, LRCLIB fallback) in slice 4.
    fn lyrics(&mut self, song: &Song) -> Result<Option<Lyrics>> {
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
    /// MPD `playid` equivalent: play the queue entry with the given song id.
    /// Unknown ids are a no-op `Ok(())`.
    fn play_id(&mut self, id: u32) -> Result<()>;
    fn pause(&mut self, pause: bool) -> Result<()>;
    fn toggle_pause(&mut self) -> Result<()>;
    fn stop(&mut self) -> Result<()>;
    fn next(&mut self) -> Result<()>;
    fn prev(&mut self) -> Result<()>;
    fn seek_current(&mut self, value: ValueChange) -> Result<()>;
    /// Millisecond-precision absolute seek so synced-lyric clicks and progress
    /// bar seeks never truncate sub-second timestamps back to the previous line.
    fn seek_current_ms(&mut self, position_ms: u64) -> Result<()> {
        self.seek_current(ValueChange::Set(
            u32::try_from(position_ms / 1000).unwrap_or(u32::MAX),
        ))
    }

    // --- options ---
    fn volume(&mut self, change: ValueChange) -> Result<()>;
    fn set_volume(&mut self, volume: Volume) -> Result<()>;
    /// Set the loop mode (`Cmd::SetLoop(0/1/2)`); the UI cycles
    /// `RepeatMode::cycle()` before calling this.
    fn set_repeat(&mut self, mode: RepeatMode) -> Result<()>;
    /// Apple Music shuffle toggle (upstream `random`).
    fn random(&mut self, enabled: bool) -> Result<()>;

    // --- favorites / library playlists ---
    /// Whether each uri is favorited (library added + loved), in order.
    fn is_favorite(&mut self, uris: &[String]) -> Result<Vec<bool>>;
    /// Favorite (`true`) or unfavorite each uri.
    fn set_favorite(&mut self, uris: &[String], favorite: bool) -> Result<()>;
    /// The user's library playlists for pickers/modals.
    fn library_playlists(&mut self) -> Result<Vec<PlaylistSummary>>;
    /// Add song uris to a library playlist by id.
    fn add_to_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()>;
    /// Create a new library playlist and return its summary.
    fn create_playlist(&mut self, name: &str) -> Result<PlaylistSummary>;

    /// Songs of a library playlist (`PlaylistItems` worker request).
    fn playlist_songs(&mut self, playlist_id: &str) -> Result<Vec<Song>>;
    /// Remove songs from a library playlist (`RemoveFromPlaylist`).
    fn remove_from_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()>;
    /// Delete a library playlist (`mk.playlist_delete`).
    fn delete_playlist(&mut self, playlist_id: &str) -> Result<()>;

    // --- library browse / search / history ---

    /// The user's library artists (`/me/library/artists`, `FollowedArtists`).
    fn library_artists(&mut self) -> Result<Vec<ArtistSummary>>;
    /// The user's library albums (`/me/library/albums`, `SavedAlbums`).
    fn library_albums(&mut self) -> Result<Vec<AlbumSummary>>;
    /// Albums of one library artist. Melba has no library-artist->albums read
    /// today; backends derive it by filtering `library_albums` by artist.
    fn library_artist_albums(&mut self, artist: &ArtistSummary) -> Result<Vec<AlbumSummary>>;
    /// Songs of one album (`AlbumTracks` worker request).
    fn album_songs(&mut self, album_id: &str) -> Result<Vec<Song>>;
    /// Catalog/library search (`Search` worker request).
    fn search(
        &mut self,
        query: &str,
        scope: SearchScope,
        kind: SearchKind,
    ) -> Result<SearchResults>;
    /// Listening history, most recent first (`RecentlyPlayed`).
    fn recently_played(&mut self, limit: usize) -> Result<Vec<Song>>;

    // --- home / catalog reads (Apple Music sections rmpc lacks) ---

    /// Library songs the user favorited/loved (`SavedTracks`).
    fn liked_songs(&mut self) -> Result<Vec<Song>>;
    /// Catalog "Made for you" playlists (`MadeForYou`). Their ids are
    /// accepted by `playlist_songs` like library playlist ids.
    fn made_for_you(&mut self) -> Result<Vec<PlaylistSummary>>;
    /// The user's top artists (`TopArtists`); may include catalog artists
    /// that are not in the library.
    fn top_artists(&mut self) -> Result<Vec<ArtistSummary>>;
    /// Catalog artist page, top-songs group (`ArtistTopTracks`).
    fn artist_top_songs(&mut self, artist_id: &str) -> Result<Vec<Song>>;
    /// Catalog artist page, albums group (`ArtistAlbums`, catalog).
    fn artist_albums(&mut self, artist_id: &str) -> Result<Vec<AlbumSummary>>;
    /// Similar catalog artists (`/artists/{id}/view/similar-artists`).
    fn similar_artists(&mut self, artist_id: &str) -> Result<Vec<ArtistSummary>> {
        let _ = artist_id;
        Ok(Vec::new())
    }
    /// Batch-hydrate full Apple Music metadata (title, artist, album, duration,
    /// artwork) for queued `stream:<id>` / `preview:<id>` URIs.
    fn hydrate_songs(&mut self, uris: &[String]) -> Result<HashMap<String, Song>> {
        let _ = uris;
        Ok(HashMap::new())
    }

    /// Which of `uris` are already present in the playlist
    /// (`CheckPlaylistDuplicates`); order of the input is preserved.
    fn playlist_duplicates(&mut self, playlist_id: &str, uris: &[String]) -> Result<Vec<String>>;

    /// Upstream `MpdClientExt::delete_multiple` adapted: executes each
    /// `Delete` against library playlists.
    fn delete_multiple(&mut self, items: Vec<Delete>) -> Result<()> {
        for item in items {
            match item {
                Delete::Playlist { id } => self.delete_playlist(&id)?,
                Delete::PlaylistItems { playlist_id, uris } => {
                    self.remove_from_playlist(&playlist_id, &uris)?;
                }
            }
        }
        Ok(())
    }

    // --- queue ---
    fn delete_from_queue(&mut self, songs: Vec<u32>) -> Result<()>;
    fn move_in_queue(&mut self, from: usize, to: usize) -> Result<()>;
    /// MPD `swap` semantics: exchange the songs at two queue positions.
    /// Out-of-range positions are a no-op `Ok(())`, like `move_in_queue`.
    fn swap_in_queue(&mut self, a: usize, b: usize) -> Result<()>;
    fn add_to_queue(&mut self, file: &str, position: Option<QueuePosition>) -> Result<()>;
    fn play_next(&mut self, file: &str) -> Result<()>;
    /// Insert `files` immediately after the current track in forward order,
    /// preserving shuffle plans when the backend supports atomic `MelbaPlayNext`.
    fn play_next_batch(&mut self, files: &[String]) -> Result<()> {
        for uri in files.iter().rev() {
            self.add_to_queue(uri, Some(QueuePosition::RelativeAdd(0)))?;
        }
        Ok(())
    }
    fn clear_queue(&mut self) -> Result<()>;

    /// Play a queue entry by position, tolerating a stale index the way
    /// upstream `play_position_safe` does (backend raced queue edits).
    fn play_position_safe(&mut self, pos: usize) -> Result<()> {
        if let Err(err) = self.play_pos(pos) {
            log::warn!(error:? = err; "Failed to autoplay song");
        }
        Ok(())
    }

    /// Resolve albums, playlists, and artists in `items` into concrete song
    /// URIs. Safe to run on `Lane::Catalog` so `Lane::Player` never blocks on
    /// `MusicKit` HTTP fetches. Returns `(resolved_uris, failed_item_count)`.
    fn resolve_enqueue_uris(&mut self, items: &[crate::model::Enqueue]) -> (Vec<String>, usize) {
        use crate::model::Enqueue;

        let mut errors = 0usize;
        let mut uris = Vec::new();
        for item in items {
            match item {
                Enqueue::Song { uri } => uris.push(uri.clone()),
                Enqueue::Album { id } => match self.album_songs(id) {
                    Ok(songs) => uris.extend(songs.into_iter().map(|s| s.file)),
                    Err(err) => {
                        log::warn!(err:?; "Failed to resolve album for enqueue");
                        errors += 1;
                    }
                },
                Enqueue::Playlist { id } => match self.playlist_songs(id) {
                    Ok(songs) => uris.extend(songs.into_iter().map(|s| s.file)),
                    Err(err) => {
                        log::warn!(err:?; "Failed to resolve playlist for enqueue");
                        errors += 1;
                    }
                },
                Enqueue::Artist { id } => {
                    let albums = self.library_artists().and_then(|artists| {
                        artists
                            .iter()
                            .find(|a| &a.id == id)
                            .map_or_else(|| Ok(Vec::new()), |a| self.library_artist_albums(a))
                    });
                    // Catalog artists (e.g. from Home "Your top artists")
                    // resolve through the catalog artist page instead.
                    let albums = match albums {
                        Ok(albums) if albums.is_empty() => self.artist_albums(id),
                        other => other,
                    };
                    match albums {
                        Ok(albums) if !albums.is_empty() => {
                            for album in &albums {
                                if let Ok(songs) = self.album_songs(&album.id) {
                                    uris.extend(songs.into_iter().map(|s| s.file));
                                }
                            }
                        }
                        Ok(_) => match self.artist_top_songs(id) {
                            Ok(songs) => uris.extend(songs.into_iter().map(|s| s.file)),
                            Err(err) => {
                                log::warn!(err:?; "Failed to resolve artist top songs for enqueue");
                                errors += 1;
                            }
                        },
                        Err(err) => {
                            log::warn!(err:?; "Failed to resolve artist for enqueue");
                            errors += 1;
                        }
                    }
                }
            }
        }
        (uris, errors)
    }

    /// Append multiple song URIs to the end of the queue in order.
    fn append_to_queue(&mut self, files: &[String]) -> Result<()> {
        for uri in files {
            self.add_to_queue(uri, None)?;
        }
        Ok(())
    }

    /// Replace the queue with `files` in order and optionally start playback at
    /// `autoplay_idx`.
    fn replace_queue(&mut self, files: &[String], autoplay_idx: Option<usize>) -> Result<()> {
        self.clear_queue()?;
        for uri in files {
            self.add_to_queue(uri, None)?;
        }
        if let Some(idx) = autoplay_idx {
            self.play_position_safe(idx)?;
        }
        Ok(())
    }

    /// Upstream `MpdClientExt::enqueue_multiple` adapted: `Enqueue::Song`
    /// maps onto `add_to_queue`; `Enqueue::Album`/`Playlist`/`Artist` resolve to
    /// their songs first so replacements and appends can be batched atomically
    /// and Play-next preserves forward track order.
    fn enqueue_multiple(
        &mut self,
        items: Vec<crate::model::Enqueue>,
        autoplay_idx: Option<usize>,
        position: Option<crate::model::QueuePosition>,
        replace: bool,
    ) -> Result<()> {
        use crate::model::QueuePosition;

        if items.is_empty() {
            return Ok(());
        }
        let should_reverse = match position {
            Some(QueuePosition::RelativeAdd(_)) => true,
            Some(QueuePosition::RelativeSub(_)) => false,
            Some(QueuePosition::Absolute(_)) => true,
            None => false,
        };

        let items_len = items.len();
        let (mut uris, mut errors) = self.resolve_enqueue_uris(&items);

        if uris.is_empty() {
            if errors > 0 {
                crate::status_info!("No items added to the queue, an error occurred");
            } else {
                crate::status_warn!("No songs found to enqueue");
            }
            return Ok(());
        }

        let song_count = uris.len();
        if replace {
            self.replace_queue(&uris, autoplay_idx)?;
        } else if position.is_none() {
            self.append_to_queue(&uris)?;
            if let Some(autoplay_idx) = autoplay_idx {
                self.play_position_safe(autoplay_idx)?;
            }
        } else if matches!(position, Some(QueuePosition::RelativeAdd(0))) {
            self.play_next_batch(&uris)?;
            if let Some(autoplay_idx) = autoplay_idx {
                self.play_position_safe(autoplay_idx)?;
            }
        } else {
            if should_reverse {
                uris.reverse();
            }
            for uri in &uris {
                if let Err(err) = self.add_to_queue(uri, position) {
                    log::error!(error:? = err; "Failed to add item to the queue");
                    errors += 1;
                }
            }
            if let Some(autoplay_idx) = autoplay_idx {
                self.play_position_safe(autoplay_idx)?;
            }
        }

        if errors == 0 {
            if replace && autoplay_idx.is_some() {
                if song_count == 1 {
                    crate::status_info!("Playing 1 song");
                } else {
                    crate::status_info!("Playing {song_count} songs");
                }
            } else if song_count == 1 {
                crate::status_info!("Added 1 song to the queue");
            } else {
                crate::status_info!("Added {song_count} songs to the queue");
            }
        } else if items_len == 1 {
            crate::status_info!("No items added to the queue, an error occurred");
        } else {
            crate::status_info!(
                "Added {} items to the queue, {} errors occurred",
                items_len.saturating_sub(errors),
                errors
            );
        }

        Ok(())
    }
}

/// Result of an async backend query; counterpart of upstream `QueryResult`.
/// The `Any` variant round-trips `query_sync` payloads.
#[derive(Debug)]
pub enum QueryResult {
    /// Payload for `GLOBAL_STATUS_UPDATE`: status + current-song snapshot and
    /// the backend event that triggered it (upstream `MpdQueryResult::Status`).
    Status(Box<StatusUpdate>),
    Queue(Vec<Song>),
    SongsList {
        data: Vec<Song>,
        path: Option<crate::ui::dirstack::Path>,
    },
    ArtistList {
        data: Vec<ArtistSummary>,
        path: Option<crate::ui::dirstack::Path>,
    },
    AlbumList {
        data: Vec<AlbumSummary>,
        path: Option<crate::ui::dirstack::Path>,
    },
    PlaylistList {
        data: Vec<PlaylistSummary>,
        path: Option<crate::ui::dirstack::Path>,
    },
    RecentlyPlayedList(Vec<Song>),
    /// Catalog artist page groups: top songs + catalog albums + similar artists
    /// fetched in one query.
    ArtistPage {
        top_songs: Vec<Song>,
        albums: Vec<AlbumSummary>,
        similar_artists: Vec<ArtistSummary>,
        path: Option<crate::ui::dirstack::Path>,
    },
    SearchList(Box<SearchResults>),
    CurrentSong(Option<Song>),
    /// Async `is_favorite` answers merged into `ctx.favorites`; `gen`
    /// orders answers against optimistic writes (see `Ctx::favorites`).
    FavoriteStates {
        generation: u64,
        entries: Vec<(String, bool)>,
    },
    /// Batch-hydrated Apple Music track metadata keyed by URI (`stream:<id>`).
    HydratedSongs(HashMap<String, Song>),
    /// `playlist_duplicates` answer consumed by the Ask-strategy confirm
    /// modal (see `menu::add_to_playlist_checked`).
    DuplicateCheck(Box<DuplicateCheck>),
    Lyrics {
        uri: String,
        lyrics: Option<crate::model::Lyrics>,
    },
    AlbumArt {
        uri: String,
        data: Option<Vec<u8>>,
    },
    /// Delivered when an album-art fetch errored so `AlbumArtPane` clears the
    /// previous track's cover and drops its dedup key to allow a later retry.
    AlbumArtFailed {
        uri: String,
    },
    /// Wraps a catalog-lane result with a pane-owned generation counter so
    /// out-of-order responses from the parallel catalog pool are discarded.
    Generated {
        generation: u64,
        inner: Box<QueryResult>,
    },
    Any(Box<dyn std::any::Any + Send + Sync>),
}

/// Result of a `playlist_duplicates` check, delivered to the UI so it can
/// decide between adding and asking (`DuplicateStrategy::Ask`). `playlist_id`
/// is `None` when the target playlist does not exist yet and must be created.
#[derive(Debug)]
pub struct DuplicateCheck {
    pub playlist_id: Option<String>,
    pub playlist_name: String,
    pub uris: Vec<String>,
    pub duplicates: Vec<String>,
}

/// Payload of `QueryResult::Status` (boxed to keep the enum small). Melba-side
/// shape; upstream `MpdQueryResult::Status` carried the same fields inline.
#[derive(Debug)]
pub struct StatusUpdate {
    pub status: Status,
    pub current_song: Option<Song>,
    pub source_event: Option<BackendEvent>,
}

/// Async query sent to the client thread; counterpart of upstream `BackendQuery`.
pub struct BackendQuery {
    pub id: &'static str,
    pub target: Option<PaneType>,
    pub replace_id: Option<&'static str>,
    /// Which backend thread answers this query (see [`Lane`]).
    pub lane: Lane,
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
            .field("lane", &self.lane)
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

/// The music-user-token is missing (or was refused, `expired`). Sign-in is
/// `melbad auth open`; the TUI only ever reads the shared session files.
/// Surfaces once per session as a status warning — later occurrences
/// debug-log — and the once-flag resets on the next successful `/v1/me`
/// call (see [`note_sign_in_ok`]), so a fresh sign-in can warn again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignInRequired {
    pub expired: bool,
}

impl std::fmt::Display for SignInRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.expired {
            write!(
                f,
                "Apple Music sign-in expired; sign in again with `melbad auth open`"
            )
        } else {
            write!(f, "Sign in to Apple Music with `melbad auth open`")
        }
    }
}

impl std::error::Error for SignInRequired {}

/// Which backend thread a request runs on. Apple Music calls take hundreds
/// of milliseconds, so pure catalog reads/writes run on their own lane and
/// cannot stall transport or queue edits behind them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    /// The default lane: playback, transport and every queue mutation.
    Player,
    /// Pure Apple Music reads and writes (library, search, home, playlists,
    /// favorites, duplicate checks, lyrics, artwork).
    Catalog,
}

/// How a backend error is surfaced to the status bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorSurface {
    /// First [`SignInRequired`] this session: show the message as a warning.
    Warn(String),
    /// A repeat [`SignInRequired`]: log only.
    Debug,
    /// Anything else: a real error.
    Error,
}

static WARNED_SIGN_IN: std::sync::OnceLock<std::sync::Mutex<HashSet<bool>>> =
    std::sync::OnceLock::new();

/// A `/v1/me` call just succeeded: the user token on disk is good, so a
/// later [`SignInRequired`] may warn once again instead of staying at
/// debug level forever.
pub fn note_sign_in_ok() {
    if let Some(warned) = WARNED_SIGN_IN.get() {
        warned.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

/// Classifies a backend error for the status bar; [`SignInRequired`] warns
/// exactly once per session (subsequent ones debug-log only).
pub fn surface_error(err: &anyhow::Error) -> ErrorSurface {
    let Some(required) = err.downcast_ref::<SignInRequired>() else {
        return ErrorSurface::Error;
    };
    let warned = WARNED_SIGN_IN.get_or_init(|| std::sync::Mutex::new(HashSet::new()));
    let mut warned = warned.lock().unwrap_or_else(|e| e.into_inner());
    if warned.insert(required.expired) {
        ErrorSurface::Warn(required.to_string())
    } else {
        ErrorSurface::Debug
    }
}

/// Track-state helpers shared by backends.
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

/// Two-stage enqueue helper: if `items` contains any `Album`, `Playlist`, or
/// `Artist`, resolve them into concrete song URIs on `Lane::Catalog` first so
/// `Lane::Player` never blocks on `MusicKit` HTTP fetches, then send the plain
/// `Enqueue::Song` list to `Lane::Player`.
pub(crate) fn enqueue_on_catalog_then_player(
    ctx: &crate::ctx::Ctx,
    items: Vec<crate::model::Enqueue>,
    autoplay_idx: Option<usize>,
    position: Option<crate::model::QueuePosition>,
    replace: bool,
) {
    use crate::model::Enqueue;

    if items.is_empty() {
        return;
    }
    if items
        .iter()
        .all(|item| matches!(item, Enqueue::Song { .. }))
    {
        ctx.command(move |_, client| {
            client.enqueue_multiple(items, autoplay_idx, position, replace)?;
            Ok(())
        });
        return;
    }
    let player_tx = ctx.client_request_sender.clone();
    ctx.catalog_command(move |_, client| {
        let (uris, errors) = client.resolve_enqueue_uris(&items);
        if uris.is_empty() {
            if errors > 0 {
                crate::status_info!("No items added to the queue, an error occurred");
            } else {
                crate::status_warn!("No songs found to enqueue");
            }
            return Ok(());
        }
        let resolved: Vec<Enqueue> = uris.into_iter().map(|uri| Enqueue::Song { uri }).collect();
        let command = BackendCommand {
            callback: Box::new(move |client| {
                client.enqueue_multiple(resolved, autoplay_idx, position, replace)?;
                Ok(())
            }),
        };
        if let Err(err) = player_tx.send(crate::shared::events::ClientRequest::Command(command)) {
            log::error!(error:? = err; "Failed to send resolved enqueue command");
        }
        Ok(())
    });
}

/// Upstream `MpdClientExt::resolve_and_enqueue` (a static helper that takes
/// `&Ctx`): resolves `AddOpts` into a queue position + autoplay index and
/// enqueues via `enqueue_on_catalog_then_player`.
pub(crate) fn resolve_and_enqueue(
    ctx: &crate::ctx::Ctx,
    items: Vec<crate::model::Enqueue>,
    position: crate::config::keys::actions::Position,
    autoplay: crate::config::keys::actions::AutoplayKind,
    current_song_idx: Option<usize>,
    hovered_song_idx: Option<usize>,
) {
    use crate::config::keys::actions::AddOpts;

    let opts = AddOpts {
        autoplay,
        position,
        all: false,
        preserve_order: true,
    };
    let replace = matches!(position, crate::config::keys::actions::Position::Replace);
    let (autoplay_idx, position) = match opts.autoplay_idx_and_queue_position(
        &ctx.queue,
        current_song_idx,
        hovered_song_idx,
    ) {
        Ok(v) => v,
        Err(err) => {
            crate::status_warn!("{}", err);
            return;
        }
    };

    enqueue_on_catalog_then_player(ctx, items, autoplay_idx, position, replace);
}

/// Query ids for the periodic global updates (upstream
/// `shared/mpd_query.rs`); sticker/outputs/external-command ids have no Melba
/// equivalent and are omitted.
pub const GLOBAL_STATUS_UPDATE: &str = "global_status_update";
/// Id of the ctx-level `is_favorite` queries (target `None`, merged into
/// `ctx.favorites` in the event loop).
pub const FAVORITES_UPDATE: &str = "favorites_update";
pub const GLOBAL_VOLUME_UPDATE: &str = "global_volume_update";
pub const GLOBAL_QUEUE_UPDATE: &str = "global_queue_update";
pub const GLOBAL_QUEUE_HYDRATE: &str = "global_queue_hydrate";

/// Upstream `run_status_update` scheduler callback: enqueues the global
/// status query on the backend thread.
pub(crate) fn run_status_update(
    (_, client_tx): &(
        crossbeam::channel::Sender<crate::AppEvent>,
        crossbeam::channel::Sender<crate::shared::events::ClientRequest>,
    ),
) {
    crate::try_skip!(
        client_tx.send(BackendRequest::Query(BackendQuery {
            id: GLOBAL_STATUS_UPDATE,
            target: None,
            replace_id: Some("status"),
            lane: Lane::Player,
            callback: Box::new(move |client| {
                let (status, current_song) = client.get_status_and_current_song()?;
                Ok(QueryResult::Status(Box::new(StatusUpdate {
                    status,
                    current_song,
                    source_event: None,
                })))
            }),
        })),
        "Failed to send status update query"
    );
}
