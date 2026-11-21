// Derived from rmpc rmpc/src/ctx.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: `Client`/MPD APIs -> `&mut dyn crate::backend::Backend`;
// Adapted: `favorites` map + generation counters added for optimistic favorite toggles; `refresh_favorites`/`merge_favorite_states`/`set_favorites_optimistic` are Melba-side.
// stickers, partitions/outputs, local-lrc index and yt-dlp manager removed
// (excluded scope). `ctx.command` closures keep the upstream
// (Sender<AppEvent>, client) signature so ported call sites stay verbatim.
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    ops::AddAssign,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use bon::bon;
use crossbeam::channel::{SendError, Sender};

use crate::{
    AppEvent, BackendCommand, BackendQuery, QueryResult, WorkRequest,
    backend::{Backend, FAVORITES_UPDATE},
    config::{
        Config,
        tabs::{PaneType, TabName},
    },
    core::scheduler::{Scheduler, time_provider::DefaultTimeProvider},
    model::{Song, State, Status},
    shared::{events::ClientRequest, keys::KeyResolver, ring_vec::RingVec, version::Version},
    ui::{StatusMessage, input::InputManager},
};

#[derive(derive_more::Debug)]
pub struct Ctx {
    pub(crate) backend_version: Version,
    pub config: std::sync::Arc<Config>,
    pub(crate) status: Status,
    #[cfg(test)]
    pub(crate) current_song: Option<Song>,
    #[cfg(not(test))]
    current_song: Option<Song>,
    pub(crate) queue: Vec<Song>,
    pub(crate) active_tab: TabName,
    /// Backend-reported capability names (fixture: empty; melbad fills it).
    pub(crate) supported_commands: HashSet<String>,
    pub(crate) db_update_start: Option<Instant>,
    #[debug(skip)]
    pub(crate) app_event_sender: Sender<AppEvent>,
    #[debug(skip)]
    pub(crate) work_sender: Sender<WorkRequest>,
    #[debug(skip)]
    pub(crate) client_request_sender: Sender<ClientRequest>,
    /// `Lane::Catalog` requests; identical to `client_request_sender` when the
    /// backend offers no catalog lane (e.g. a `catalog_lane()` -> None).
    pub(crate) catalog_request_sender: Sender<ClientRequest>,
    pub(crate) needs_render: Cell<bool>,
    pub(crate) rendered_frames: u64,
    #[debug(skip)]
    pub(crate) scheduler: Scheduler<(Sender<AppEvent>, Sender<ClientRequest>), DefaultTimeProvider>,
    pub(crate) messages: RingVec<10, StatusMessage>,
    pub(crate) last_status_update: Instant,
    pub(crate) song_played: Option<Duration>,
    pub(crate) input: InputManager,
    pub(crate) key_resolver: KeyResolver,
    pub(crate) cached_queue_time_total: Duration,
    /// Known favorite state per song uri. Entries carry a generation so an
    /// `is_favorite` answer issued before the user's optimistic toggle can
    /// not overwrite it ("the interface is optimistic" -- Melba GUI rule).
    pub(crate) favorites: RefCell<HashMap<String, FavoriteEntry>>,
    pub(crate) favorites_generation: Cell<u64>,
}

/// One favorite-state entry in `Ctx::favorites`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FavoriteEntry {
    favorite: bool,
    generation: u64,
}

#[bon]
impl Ctx {
    pub fn try_new(
        client: &mut dyn Backend,
        config: Config,
        app_event_sender: Sender<AppEvent>,
        work_sender: Sender<WorkRequest>,
        client_request_sender: Sender<ClientRequest>,
        catalog_request_sender: Option<Sender<ClientRequest>>,
        mut scheduler: Scheduler<(Sender<AppEvent>, Sender<ClientRequest>), DefaultTimeProvider>,
    ) -> Result<Self> {
        let catalog_request_sender =
            catalog_request_sender.unwrap_or_else(|| client_request_sender.clone());
        let backend_version = client.version();
        let supported_commands: HashSet<String> = client.supported_commands();
        log::info!(
            "Backend reports version {backend_version}; capabilities: {supported_commands:?}"
        );

        let status = client.get_status()?;
        let queue = client.playlist_info()?.unwrap_or_default();
        let current_song = client.get_current_song()?;
        let cached_queue_time_total = queue.iter().filter_map(|s| s.duration).sum();

        log::trace!(config:? = config; "Resolved config");

        let key_resolver = KeyResolver::new(&config);

        let active_tab = config
            .tabs
            .names
            .first()
            .context("Expected at least one tab")?
            .clone();
        scheduler.start();
        Ok(Self {
            backend_version,
            config: std::sync::Arc::new(config),
            status,
            queue,
            current_song,
            active_tab,
            supported_commands,
            db_update_start: None,
            app_event_sender,
            work_sender,
            scheduler,
            client_request_sender,
            catalog_request_sender,
            needs_render: Cell::new(false),
            rendered_frames: 0,
            messages: RingVec::default(),
            song_played: None,
            last_status_update: Instant::now(),
            input: InputManager::default(),
            key_resolver,
            cached_queue_time_total,
            favorites: RefCell::new(HashMap::new()),
            favorites_generation: Cell::new(0),
        })
    }

    /// Known favorite state for `uri`, if it was queried or toggled.
    pub(crate) fn is_favorite(&self, uri: &str) -> Option<bool> {
        self.favorites.borrow().get(uri).map(|e| e.favorite)
    }

    /// `SongProperty::Favorite` display text shared by every ctx-aware song
    /// property path (header/property panes, queue table, browser rows):
    /// the configured symbol when the uri is a known favorite, empty when
    /// unknown or not favorite.
    pub(crate) fn favorite_marker(&self, uri: &str, symbol: &str) -> String {
        if self.is_favorite(uri) == Some(true) {
            symbol.to_owned()
        } else {
            String::new()
        }
    }

    fn next_favorites_generation(&self) -> u64 {
        let generation = self.favorites_generation.get() + 1;
        self.favorites_generation.replace(generation);
        generation
    }

    /// Optimistically record `favorite` for `uris` (writes a fresh
    /// generation so already-in-flight answers lose to it).
    pub(crate) fn set_favorites_optimistic(&self, uris: &[String], favorite: bool) {
        let generation = self.next_favorites_generation();
        let mut favorites = self.favorites.borrow_mut();
        for uri in uris {
            favorites.insert(
                uri.clone(),
                FavoriteEntry {
                    favorite,
                    generation,
                },
            );
        }
    }

    /// Ask the backend for the favorite state of `uris`. The answer merges
    /// through `merge_favorite_states`.
    pub(crate) fn request_favorite_states(&self, uris: Vec<String>) {
        if uris.is_empty() {
            return;
        }
        let generation = self.next_favorites_generation();
        self.query().id(FAVORITES_UPDATE).query(move |client| {
            Ok(QueryResult::FavoriteStates {
                generation,
                entries: client
                    .is_favorite(&uris)?
                    .into_iter()
                    .zip(uris)
                    .map(|(fav, uri)| (uri, fav))
                    .collect(),
            })
        });
    }

    /// Merge an `is_favorite` answer; an answer issued before a newer
    /// optimistic write (`generation` order) is dropped for those uris.
    pub(crate) fn merge_favorite_states(&self, generation: u64, entries: Vec<(String, bool)>) {
        // Later writes (optimistic toggles or new requests) must outrank any
        // answer seen so far, so keep the counter at or above this merge.
        if generation > self.favorites_generation.get() {
            self.favorites_generation.replace(generation);
        }
        let mut favorites = self.favorites.borrow_mut();
        for (uri, favorite) in entries {
            match favorites.get(&uri) {
                Some(entry) if entry.generation > generation => {}
                _ => {
                    favorites.insert(
                        uri,
                        FavoriteEntry {
                            favorite,
                            generation,
                        },
                    );
                }
            }
        }
    }

    /// Favorite-state refresh after a Database event: re-ask for every uri
    /// the map already knows plus the current queue.
    pub(crate) fn refresh_favorites(&self) {
        let mut uris: Vec<String> = self.favorites.borrow().keys().cloned().collect();
        uris.extend(self.queue.iter().map(|s| s.file.clone()));
        uris.sort();
        uris.dedup();
        self.request_favorite_states(uris);
    }

    /// Queue refresh path shared with the event loop: replaces the queue and
    /// recomputes the cached total duration rendered in the queue header.
    pub(crate) fn set_queue(&mut self, queue: Vec<Song>) {
        self.queue = queue;
        self.cached_queue_time_total = self.queue.iter().filter_map(|s| s.duration).sum();
    }

    // TODO: Error comes from crossebeam, try to remove later if it gets solved
    // upstream
    #[allow(clippy::result_large_err)]
    pub(crate) fn render(&self) -> Result<(), SendError<AppEvent>> {
        if self.needs_render.get() {
            return Ok(());
        }

        self.needs_render.replace(true);
        self.app_event_sender.send(AppEvent::RequestRender)
    }

    pub(crate) fn finish_frame(&mut self) {
        self.needs_render.replace(false);
        self.rendered_frames.add_assign(1);
    }

    /// Test-only: blocking UI-thread query. Production call sites must not
    /// wait on the backend — use [`catalog_then`](Self::catalog_then) or the
    /// query/command channels instead.
    #[cfg(test)]
    pub(crate) fn query_sync<T: Send + Sync + 'static>(
        &self,
        on_done: impl FnOnce(&mut dyn Backend) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (tx, rx) = crossbeam::channel::bounded(1);
        let query = crate::backend::BackendQuerySync {
            callback: Box::new(|client| Ok(QueryResult::Any(Box::new((on_done)(client)?)))),
            tx,
        };

        if let Err(err) = self
            .client_request_sender
            .send(ClientRequest::QuerySync(query))
        {
            log::error!(error:? = err; "Failed to send query request");
            anyhow::bail!("Failed to send sync query request");
        }

        if let QueryResult::Any(any) = rx.recv()? {
            // The backend thread boxes callback failures as
            // `QueryResult::Any(Box::new(err))`; surface the real error before
            // falling back to the success-type downcast.
            let any = match any.downcast::<anyhow::Error>() {
                Ok(err) => return Err((*err).context("sync query failed")),
                Err(any) => any,
            };
            if let Ok(val) = any.downcast::<T>() {
                return Ok(*val);
            }
            anyhow::bail!("Received unknown type answer for sync query request");
        }

        anyhow::bail!("Received unknown QueryResult for sync query request");
    }

    #[builder(finish_fn(name = query))]
    pub(crate) fn query(
        &self,
        #[builder(finish_fn)] on_done: impl FnOnce(&mut dyn Backend) -> Result<QueryResult>
        + Send
        + 'static,
        id: &'static str,
        target: Option<PaneType>,
        replace_id: Option<&'static str>,
        /// `Some(Lane::Catalog)` routes this to the catalog lane (see
        /// `Lane`); anything else defaults to the player lane.
        lane: Option<crate::backend::Lane>,
    ) {
        let query = BackendQuery {
            id,
            target,
            replace_id,
            lane: lane.unwrap_or(crate::backend::Lane::Player),
            callback: Box::new(on_done),
        };
        let sender = match query.lane {
            crate::backend::Lane::Player => &self.client_request_sender,
            crate::backend::Lane::Catalog => &self.catalog_request_sender,
        };
        if let Err(err) = sender.send(ClientRequest::Query(query)) {
            log::error!(error:? = err; "Failed to send query request");
        }
    }

    /// Upstream closure signature preserved: panes write
    /// `ctx.command(|_app_event_sender, client| ...)`.
    pub(crate) fn command(
        &self,
        callback: impl FnOnce(&Sender<AppEvent>, &mut dyn Backend) -> Result<()> + Send + 'static,
    ) {
        let app_event_sender = self.app_event_sender.clone();
        let command = BackendCommand {
            callback: Box::new(move |client| callback(&app_event_sender, client)),
        };
        if let Err(err) = self
            .client_request_sender
            .send(ClientRequest::Command(command))
        {
            log::error!(error:? = err; "Failed to send command request");
        }
    }

    /// Same as [`command`](Self::command) but routed to the catalog lane —
    /// the home for pure Apple Music reads and writes so they never block
    /// transport or queue edits behind them.
    pub(crate) fn catalog_command(
        &self,
        callback: impl FnOnce(&Sender<AppEvent>, &mut dyn Backend) -> Result<()> + Send + 'static,
    ) {
        let app_event_sender = self.app_event_sender.clone();
        let command = BackendCommand {
            callback: Box::new(move |client| callback(&app_event_sender, client)),
        };
        if let Err(err) = self
            .catalog_request_sender
            .send(ClientRequest::Command(command))
        {
            log::error!(error:? = err; "Failed to send command request");
        }
    }

    /// Fetch on the catalog lane, then run `then` on the UI thread via
    /// `AppEvent::RunOnUi`. Replaces `query_sync` for Apple Music reads so
    /// the UI never waits on the network; errors go through the command
    /// error path (`surface_error`, so `SignInRequired` still warns once).
    pub(crate) fn catalog_then<T: Send + Sync + 'static>(
        &self,
        fetch: impl FnOnce(&mut dyn Backend) -> Result<T> + Send + 'static,
        then: impl FnOnce(&Ctx, T) -> Result<()> + Send + Sync + 'static,
    ) {
        self.catalog_command(move |tx, client| {
            let value = fetch(client)?;
            let tx = tx.clone();
            tx.send(AppEvent::RunOnUi(crate::shared::events::UiCallback(
                Box::new(move |ctx| (then)(ctx, value)),
            )))?;
            Ok(())
        });
    }

    pub(crate) fn set_current_song(&mut self, song: Option<Song>) {
        self.current_song = song;
    }

    pub(crate) fn current_song(&self) -> Option<&Song> {
        if self.status.state == State::Stop {
            return None;
        }
        self.current_song.as_ref()
    }

    pub(crate) fn current_song_index(&self) -> Option<usize> {
        if self.status.state == State::Stop {
            return None;
        }
        self.status.song
    }
}
