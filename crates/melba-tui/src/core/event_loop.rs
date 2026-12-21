// Derived from rmpc rmpc/src/core/event_loop.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: `crate::model`/`crate::backend` replace `rmpc_mpd` (IdleEvent -> BackendEvent,
// Adapted: queue updates and song changes also request `is_favorite` states into `ctx.favorites`; `BackendEvent::Database` refreshes them.
// MpdQueryResult -> QueryResult); removed tmux hooks, on_song_change/on_exit/on_resize
// external commands, lyrics watcher/index, yt-dlp, album art, IPC/remote and sticker
// fetch branches; `ClientRequest` -> `BackendRequest` via `ctx.query()`.
use std::{
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use crossbeam::channel::{Receiver, RecvTimeoutError};
use enum_map::{EnumMap, enum_map};
use ratatui::{Terminal, layout::Rect, prelude::Backend as RatatuiBackend};

use crate::{
    AppEvent,
    backend::{
        FAVORITES_UPDATE, GLOBAL_QUEUE_HYDRATE, GLOBAL_QUEUE_UPDATE, GLOBAL_STATUS_UPDATE,
        GLOBAL_VOLUME_UPDATE, QueryResult, run_status_update,
    },
    config::Config,
    ctx::Ctx,
    model::{BackendEvent, State},
    shared::{
        events::WorkDone,
        ext::error::ErrorExt,
        id::{self, Id},
        keys::KeyResolver,
        macros::{status_error, status_warn},
    },
    ui::{KeyHandleResult, StatusMessage, Ui, UiAppEvent, UiEvent, modals::info_modal::InfoModal},
};

static ON_RESIZE_SCHEDULE_ID: LazyLock<Id> = LazyLock::new(id::new);

pub fn init<B: RatatuiBackend + std::io::Write + Send + 'static>(
    ctx: Ctx,
    event_rx: Receiver<AppEvent>,
    terminal: Terminal<B>,
) -> std::io::Result<std::thread::JoinHandle<Terminal<B>>> {
    std::thread::Builder::new()
        .name("main".to_owned())
        .spawn(move || main_task(ctx, event_rx, terminal))
}

fn main_task<B: RatatuiBackend + std::io::Write>(
    mut ctx: Ctx,
    event_rx: Receiver<AppEvent>,
    mut terminal: Terminal<B>,
) -> Terminal<B> {
    let mut size = terminal.size().expect("To be able to get terminal size");
    let area = Rect::new(0, 0, size.width, size.height);
    let mut ui = Ui::new(&ctx).expect("UI to be created correctly");
    let event_receiver = event_rx;
    let mut render_wanted = false;
    let max_fps = f64::from(ctx.config.max_fps);
    let mut min_frame_duration = Duration::from_secs_f64(1f64 / max_fps);
    let mut last_render = std::time::Instant::now()
        .checked_sub(Duration::from_secs(10))
        .unwrap_or_else(std::time::Instant::now);
    let mut connected = true;
    ui.before_show(area, &mut ctx)
        .expect("Initial render init to succeed");
    if !ctx.queue.is_empty() {
        ctx.request_queue_hydration();
        ctx.request_favorite_states(ctx.queue.iter().map(|s| s.file.clone()).collect());
    }
    // Pre-warm library lists on the 4-worker catalog pool so switching to
    // Artists (2), Albums (3), or Playlists (4) renders instantaneously.
    ctx.catalog_command(|_, client| {
        let _ = client.library_playlists();
        Ok(())
    });
    ctx.catalog_command(|_, client| {
        let _ = client.library_artists();
        Ok(())
    });
    ctx.catalog_command(|_, client| {
        let _ = client.library_albums();
        Ok(())
    });
    let mut update_loop_guard = None;
    let mut _update_db_loop_guard = None;
    let mut events_to_ignore: EnumMap<BackendEvent, usize> = EnumMap::default();
    let mut reconcile_pending: EnumMap<BackendEvent, bool> = EnumMap::default();
    let reconcile_id: EnumMap<BackendEvent, Id> = enum_map! { _ => id::new() };

    match ctx.status.state {
        State::Play => {
            // Start update loop since a song is playing on startup
            update_loop_guard = ctx
                .config
                .status_update_interval_ms
                .map(Duration::from_millis)
                .map(|interval| {
                    ctx.scheduler.repeated(interval, |t| {
                        run_status_update(t);
                        Ok(())
                    })
                });

            ctx.song_played = Some(ctx.status.elapsed);
        }
        State::Pause => {
            ctx.song_played = Some(ctx.status.elapsed);
        }
        State::Stop => {}
    }

    loop {
        let now = std::time::Instant::now();

        let event = if render_wanted {
            match event_receiver.recv_timeout(
                min_frame_duration
                    .checked_sub(now - last_render)
                    .unwrap_or(Duration::ZERO),
            ) {
                Ok(v) => Some(v),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => None,
            }
        } else {
            event_receiver.recv().ok()
        };

        if let Some(event) = event {
            match event {
                AppEvent::IgnoreBackendEvent(ev) => {
                    events_to_ignore[ev] += 1;
                    if reconcile_pending[ev] {
                        ctx.scheduler.cancel(reconcile_id[ev]);
                        reconcile_pending[ev] = false;
                    }
                }
                AppEvent::UnIgnoreBackendEvent(ev) => {
                    let prev = events_to_ignore[ev];
                    events_to_ignore[ev] = prev.saturating_sub(1);
                    if prev > 0 && events_to_ignore[ev] == 0 {
                        reconcile_pending[ev] = true;
                        let timeout = Duration::from_millis(100);
                        ctx.scheduler.schedule_replace(
                            reconcile_id[ev],
                            timeout,
                            move |(tx, _)| {
                                tx.send(AppEvent::ReconcileBackendEvent(ev))
                                    .map_err(|err| anyhow::anyhow!(err))
                            },
                        );
                    }
                }
                AppEvent::ReconcileBackendEvent(ev) => {
                    reconcile_pending[ev] = false;
                    handle_backend_event(ev, &ctx);
                }
                AppEvent::ConfigChanged {
                    config: new_config,
                    keep_old_theme,
                } => {
                    let mut new_config = new_config;
                    if keep_old_theme {
                        new_config.theme = ctx.config.theme.clone();
                    }

                    if let Err(err) = new_config.validate() {
                        status_error!(error:? = err; "Cannot change config, invalid value: '{err}'");
                        continue;
                    }

                    new_config.active_panes =
                        Config::calc_active_panes(&new_config.tabs.tabs, &new_config.theme.layout);
                    ctx.config = Arc::new(*new_config);
                    let max_fps = f64::from(ctx.config.max_fps);
                    min_frame_duration = Duration::from_secs_f64(1f64 / max_fps);

                    // Update keybinds
                    ctx.key_resolver = KeyResolver::new(&ctx.config);

                    if let Err(err) = ui.on_event(UiEvent::ConfigChanged, &mut ctx) {
                        log::error!(error:? = err; "UI failed to handle config changed event");
                        continue;
                    }

                    // Need to clear the terminal to avoid artifacts from
                    // stale content
                    if let Err(err) = terminal.clear() {
                        log::error!(error:? = err; "Failed to clear terminal after config change");
                        continue;
                    }

                    render_wanted = true;
                }
                AppEvent::ThemeChanged { theme } => {
                    let mut config = ctx.config.as_ref().clone();
                    config.theme = *theme;
                    if let Err(err) = config.validate() {
                        status_error!(error:? = err; "Cannot change theme, invalid config: '{err}'");
                        continue;
                    }

                    config.tabs = match config
                        .original_tabs_definition
                        .clone()
                        .convert(&config.theme.components, &config.theme.border_symbol_sets)
                    {
                        Ok(v) => v,
                        Err(err) => {
                            status_error!(error:? = err; "Cannot change theme, failed to convert tabs: '{err}'");
                            continue;
                        }
                    };

                    config.active_panes =
                        Config::calc_active_panes(&config.tabs.tabs, &config.theme.layout);
                    ctx.config = Arc::new(config);

                    if let Err(err) = ui.on_event(UiEvent::ConfigChanged, &mut ctx) {
                        log::error!(error:? = err; "UI failed to handle config changed event");
                    }

                    if let Err(err) = terminal.clear() {
                        log::error!(error:? = err; "Failed to clear terminal after config change");
                        continue;
                    }
                    render_wanted = true;
                }
                AppEvent::UserKeyInput(key) => {
                    if key.modifiers == crossterm::event::KeyModifiers::CONTROL
                        && matches!(key.code, crossterm::event::KeyCode::Char('c' | 'C'))
                    {
                        if let Err(err) = ui.on_event(UiEvent::Exit, &mut ctx) {
                            log::error!(error:? = err; "UI failed to handle quit event");
                        }
                        break;
                    }
                    ctx.key_resolver.handle_key_event(key.into(), &ctx);
                    render_wanted = true;
                }
                AppEvent::UserMouseInput(ev) => match ui.handle_mouse_event(ev, &mut ctx) {
                    Ok(()) => {}
                    Err(err) => {
                        status_error!(err:?; "Error: {}", err.to_status());
                        render_wanted = true;
                    }
                },
                AppEvent::ActionResolved(mut action) => {
                    match ui.handle_action(&mut action, &mut ctx) {
                        Ok(KeyHandleResult::None) => continue,
                        Ok(KeyHandleResult::Quit) => {
                            if let Err(err) = ui.on_event(UiEvent::Exit, &mut ctx) {
                                log::error!(error:? = err; "UI failed to handle quit event");
                            }
                            break;
                        }
                        Err(err) => {
                            status_error!(err:?; "Error: {}", err.to_status());
                            render_wanted = true;
                        }
                    }
                }
                AppEvent::InsertModeFlush((mut action, buf)) => {
                    if let Err(err) = ui.handle_insert_mode(action.as_mut(), &buf, &mut ctx) {
                        log::error!(error:? = err, action:?, buf:?; "UI failed to handle insert mode flush");
                    }
                    render_wanted = true;
                }
                AppEvent::KeyTimeout => {
                    log::debug!("Key timeout reached, handling queued keys");
                    ctx.key_resolver.handle_timeout(&ctx);
                    render_wanted = true;
                }
                AppEvent::Status(mut message, level, timeout) => {
                    ctx.messages.push(StatusMessage {
                        level,
                        timeout,
                        message: std::mem::take(&mut message),
                        created: std::time::Instant::now(),
                    });

                    render_wanted = true;
                    // Send delayed render event to make the status message
                    // disappear
                    ctx.scheduler
                        .schedule(timeout, |(tx, _)| Ok(tx.send(AppEvent::RequestRender)?));
                }
                AppEvent::InfoModal {
                    message,
                    title,
                    size,
                    replacement_id: id,
                } => {
                    if let Err(err) = ui.on_ui_app_event(
                        UiAppEvent::Modal(Box::new(
                            InfoModal::builder()
                                .ctx(&ctx)
                                .maybe_title(title)
                                .maybe_size(size)
                                .maybe_replacement_id(id)
                                .message(message)
                                .build(),
                        )),
                        &mut ctx,
                    ) {
                        log::error!(error:? = err; "UI failed to handle modal event");
                    }
                }
                AppEvent::Log(msg) => {
                    if let Err(err) = ui.on_event(UiEvent::LogAdded(msg), &mut ctx) {
                        log::error!(error:? = err; "UI failed to handle log event");
                    }
                }
                AppEvent::BackendEvent(event) => {
                    if events_to_ignore[event] > 0 || reconcile_pending[event] {
                        log::debug!(event:?; "Ignoring backend event due to previous ignore request");
                        continue;
                    }

                    handle_backend_event(event, &ctx);
                    if let Ok(ev) = event.try_into()
                        && let Err(err) = ui.on_event(ev, &mut ctx)
                    {
                        status_error!(error:? = err, event:?; "UI failed to handle backend event, event: '{:?}', error: '{}'", event, err.to_status());
                    }
                    render_wanted = true;
                }
                AppEvent::RunOnUi(f) => {
                    if let Err(err) = f.0(&ctx) {
                        crate::status_error!("{err}");
                    }
                    ctx.needs_render.replace(true);
                }
                AppEvent::RequestRender => {
                    render_wanted = true;
                }
                AppEvent::UiEvent(UiEvent::Exit) => {
                    if let Err(err) = ui.on_event(UiEvent::Exit, &mut ctx) {
                        log::error!(error:? = err; "UI failed to handle quit event");
                    }
                    break;
                }
                AppEvent::UiEvent(ev) => {
                    if let Err(err) = ui.on_event(ev, &mut ctx) {
                        log::error!(error:? = err; "UI failed to handle ui event");
                    }
                    render_wanted = true;
                }
                AppEvent::WorkDone(Ok(result)) => match result {
                    WorkDone::ImageResized { data } => {
                        let event = match data {
                            Ok(data) => UiEvent::ImageEncoded { data },
                            Err(err) => UiEvent::ImageEncodeFailed { err },
                        };
                        if let Err(err) = ui.on_event(event, &mut ctx) {
                            log::error!(error:? = err; "UI failed to handle image encode result");
                        }
                    }
                    WorkDone::CommandFinished { id, target, data } => match (id, target, data) {
                        (GLOBAL_STATUS_UPDATE, None, QueryResult::Status(update)) => {
                            let crate::backend::StatusUpdate {
                                status,
                                current_song: new_current_song,
                                ..
                            } = *update;
                            let prev_song_key = ctx.current_song_key();
                            let prev_art_url = ctx.current_art_url();
                            let previous_state = ctx.status.state;
                            let previous_next_indices = ctx.status.next_indices.clone();
                            let previous_random = ctx.status.random;
                            let current_updating_db = ctx.status.updating_db;
                            let reported_elapsed = status.elapsed;
                            ctx.status = status;
                            ctx.reconcile_seek(reported_elapsed);
                            let mut song_changed = false;
                            let queue_order_changed = ctx.status.next_indices
                                != previous_next_indices
                                || ctx.status.random != previous_random;

                            let mut start_render_loop = || {
                                _update_db_loop_guard = Some(ctx.scheduler.repeated(
                                    Duration::from_millis(250),
                                    |(tx, _)| {
                                        tx.send(AppEvent::RequestRender)?;
                                        Ok(())
                                    },
                                ));
                            };
                            match (current_updating_db, ctx.status.updating_db) {
                                (None, Some(_)) => {
                                    // update of db started
                                    ctx.db_update_start = Some(std::time::Instant::now());
                                    start_render_loop();
                                }
                                (Some(_), Some(_)) if ctx.db_update_start.is_none() => {
                                    ctx.db_update_start = Some(std::time::Instant::now());
                                    start_render_loop();
                                }
                                (Some(_), None) => {
                                    // update of db ended
                                    ctx.db_update_start = None;
                                    _update_db_loop_guard = None;
                                }
                                _ => {}
                            }

                            if previous_state != ctx.status.state
                                && let Err(err) =
                                    ui.on_event(UiEvent::PlaybackStateChanged, &mut ctx)
                            {
                                status_error!(error:? = err; "UI failed to handle playback state changed event, error: '{}'", err.to_status());
                            }

                            match ctx.status.state {
                                State::Play => {
                                    if previous_state == State::Play
                                        && let Some(played) = &mut ctx.song_played
                                    {
                                        *played += ctx.last_status_update.elapsed();
                                    }
                                    if update_loop_guard.is_none() {
                                        update_loop_guard = ctx
                                            .config
                                            .status_update_interval_ms
                                            .map(Duration::from_millis)
                                            .map(|interval| {
                                                ctx.scheduler.repeated(interval, |t| {
                                                    run_status_update(t);
                                                    Ok(())
                                                })
                                            });
                                    }
                                }
                                State::Pause => {
                                    update_loop_guard = None;
                                }
                                State::Stop => {
                                    song_changed = true;
                                    ctx.clear_pending_seek();
                                    ctx.song_played = None;
                                    update_loop_guard = None;
                                }
                            }

                            ctx.set_current_song(new_current_song);

                            let new_song_key = ctx.current_song_key();
                            let new_art_url = ctx.current_art_url();
                            if new_song_key != prev_song_key {
                                song_changed = true;
                                ctx.clear_pending_seek();
                                ctx.song_played = new_song_key.as_ref().map(|_| Duration::ZERO);
                            }

                            if queue_order_changed
                                && let Err(err) = ui.on_event(UiEvent::QueueChanged, &mut ctx)
                            {
                                status_error!(error:? = err; "UI failed to handle queue order update, error: '{}'", err.to_status());
                            }
                            if song_changed
                                && let Err(err) = ui.on_event(UiEvent::SongChanged, &mut ctx)
                            {
                                status_error!(error:? = err; "UI failed to handle idle event, error: '{}'", err.to_status());
                            } else if !song_changed
                                && new_art_url != prev_art_url
                                && let Err(err) = ui.on_event(UiEvent::ArtworkChanged, &mut ctx)
                            {
                                status_error!(error:? = err; "UI failed to handle artwork update, error: '{}'", err.to_status());
                            }
                            // Self-heal queue drift if status reports a different queue length
                            // (e.g. a playlist event was missed during reconnect or edit race).
                            if ctx.status.playlistlength as usize != ctx.queue.len()
                                && events_to_ignore[BackendEvent::Playlist] == 0
                                && !reconcile_pending[BackendEvent::Playlist]
                            {
                                ctx.query()
                                    .id(GLOBAL_QUEUE_UPDATE)
                                    .replace_id("playlist")
                                    .query(move |client| {
                                        Ok(QueryResult::Queue(
                                            client.playlist_info()?.unwrap_or_default(),
                                        ))
                                    });
                            }

                            ctx.last_status_update = Instant::now();
                            render_wanted = true;
                        }
                        (GLOBAL_VOLUME_UPDATE, None, QueryResult::Any(_)) => {
                            render_wanted = true;
                        }
                        (
                            FAVORITES_UPDATE,
                            None,
                            QueryResult::FavoriteStates {
                                generation,
                                entries,
                            },
                        ) => {
                            if ctx.merge_favorite_states(generation, entries)
                                && let Err(err) = ui.on_event(UiEvent::FavoritesChanged, &mut ctx)
                            {
                                status_error!(error:? = err; "Ui failed to handle favorites update, error: '{}'", err.to_status());
                            }
                            render_wanted = true;
                        }
                        (GLOBAL_QUEUE_UPDATE, None, QueryResult::Queue(queue)) => {
                            let prev_song_key = ctx.current_song_key();
                            let prev_art_url = ctx.current_art_url();
                            ctx.request_favorite_states(
                                queue.iter().map(|s| s.file.clone()).collect(),
                            );
                            ctx.set_queue(queue);
                            ctx.request_queue_hydration();
                            render_wanted = true;
                            log::debug!(len = ctx.queue.len(); "Queue updated");
                            if let Err(err) = ui.on_event(UiEvent::QueueChanged, &mut ctx) {
                                status_error!(error:? = err; "Ui failed to handle queue changed event, error: '{}'", err.to_status());
                            }
                            if ctx.current_song_key() != prev_song_key {
                                ctx.clear_pending_seek();
                                if let Err(err) = ui.on_event(UiEvent::SongChanged, &mut ctx) {
                                    status_error!(error:? = err; "Ui failed to handle song changed after queue update, error: '{}'", err.to_status());
                                }
                            } else if ctx.current_art_url() != prev_art_url
                                && let Err(err) = ui.on_event(UiEvent::ArtworkChanged, &mut ctx)
                            {
                                status_error!(error:? = err; "Ui failed to handle artwork update after queue update, error: '{}'", err.to_status());
                            }
                        }
                        (GLOBAL_QUEUE_HYDRATE, None, QueryResult::HydratedSongs(hydrated)) => {
                            let prev_art_url = ctx.current_art_url();
                            if ctx.merge_hydrated_songs(&hydrated) {
                                render_wanted = true;
                                if let Err(err) = ui.on_event(UiEvent::QueueChanged, &mut ctx) {
                                    status_error!(error:? = err; "Ui failed to handle hydrated queue event, error: '{}'", err.to_status());
                                }
                                if ctx.current_art_url() != prev_art_url
                                    && let Err(err) = ui.on_event(UiEvent::ArtworkChanged, &mut ctx)
                                {
                                    status_error!(error:? = err; "Ui failed to handle artwork update after hydration, error: '{}'", err.to_status());
                                }
                            }
                        }
                        (id, target, data) => {
                            if let Err(err) = ui.on_command_finished(id, target, data, &mut ctx) {
                                log::error!(error:? = err; "UI failed to handle command finished event");
                            }
                        }
                    },
                    WorkDone::None => {}
                },
                AppEvent::WorkDone(Err(err)) => match crate::backend::surface_error(&err) {
                    crate::backend::ErrorSurface::Warn(message) => {
                        status_warn!("{message}");
                    }
                    crate::backend::ErrorSurface::Debug => {
                        log::debug!(error:? = err; "Repeated unavailable-capability error");
                    }
                    crate::backend::ErrorSurface::Error => {
                        status_error!("{}", err);
                    }
                },
                AppEvent::Resized { columns, rows } => {
                    ctx.scheduler.schedule_replace(
                        *ON_RESIZE_SCHEDULE_ID,
                        Duration::from_millis(500),
                        move |(tx, _)| {
                            tx.send(AppEvent::ResizedDebounced { columns, rows })?;
                            Ok(())
                        },
                    );
                    render_wanted = true;
                }
                AppEvent::ResizedDebounced { columns, rows } => {
                    if let Err(err) = ui.resize(Rect::new(0, 0, columns, rows), &ctx) {
                        log::error!(error:? = err, event:?; "UI failed to handle resize event");
                    }

                    if let Err(err) = terminal.clear() {
                        log::error!(error:? = err; "Failed to clear terminal after a resize");
                    }
                    render_wanted = true;
                }
                AppEvent::FocusGained => match terminal.size() {
                    Ok(new_size) => {
                        if size != new_size {
                            ctx.scheduler.schedule_replace(
                                *ON_RESIZE_SCHEDULE_ID,
                                Duration::from_millis(500),
                                move |(tx, _)| {
                                    tx.send(AppEvent::ResizedDebounced {
                                        columns: new_size.width,
                                        rows: new_size.height,
                                    })?;
                                    Ok(())
                                },
                            );
                            render_wanted = true;
                        }

                        size = new_size;
                    }
                    Err(err) => {
                        status_error!(error:? = err; "Unable to refresh terminal size after focus gain");
                    }
                },
                AppEvent::UiAppEvent(event) => match ui.on_ui_app_event(event, &mut ctx) {
                    Ok(()) => {}
                    Err(err) => {
                        status_error!(err:?; "Error: {}", err.to_status());
                        render_wanted = true;
                    }
                },
                AppEvent::Reconnected => {
                    // Clear any stale ignore counters / pending reconciles so
                    // reconnect never remains muted after an earlier error.
                    for (ev, count) in &mut events_to_ignore {
                        *count = 0;
                        if reconcile_pending[ev] {
                            ctx.scheduler.cancel(reconcile_id[ev]);
                            reconcile_pending[ev] = false;
                        }
                    }
                    for ev in [
                        BackendEvent::Player,
                        BackendEvent::Playlist,
                        BackendEvent::Options,
                    ] {
                        handle_backend_event(ev, &ctx);
                    }
                    if let Err(err) = ui.on_event(UiEvent::Reconnected, &mut ctx) {
                        log::error!(error:? = err, event:?; "UI failed to handle resize event");
                    }
                    log::info!(
                        "Reconnected to backend version {}; capabilities: {:?}",
                        ctx.backend_version,
                        ctx.supported_commands
                    );
                    status_warn!("melba-tui reconnected to the backend and will reinitialize");
                    connected = true;
                }
                AppEvent::LostConnection => {
                    if ctx.status.state != State::Stop {
                        update_loop_guard = None;
                        ctx.status.state = State::Stop;
                    }
                    if connected {
                        status_error!(
                            "melba-tui lost connection to the backend and will try to reconnect"
                        );
                    }
                    connected = false;
                }
            }
        }
        if render_wanted {
            let till_next_frame =
                min_frame_duration.saturating_sub(now.duration_since(last_render));
            if till_next_frame != Duration::ZERO {
                continue;
            }
            terminal
                .draw(|frame| {
                    if let Err(err) = ui.render(frame, &mut ctx) {
                        log::error!(error:? = err; "Failed to render a frame");
                    }
                })
                .expect("Expected render to succeed");

            ctx.finish_frame();
            last_render = now;
            render_wanted = false;
        }
    }

    terminal
}

fn handle_backend_event(event: BackendEvent, ctx: &Ctx) {
    match event {
        BackendEvent::Mixer | BackendEvent::Options | BackendEvent::Player => {
            ctx.query()
                .id(GLOBAL_STATUS_UPDATE)
                .replace_id("status")
                .query(move |client| {
                    let (status, current_song) = client.get_status_and_current_song()?;
                    Ok(QueryResult::Status(Box::new(
                        crate::backend::StatusUpdate {
                            status,
                            current_song,
                            source_event: Some(event),
                        },
                    )))
                });
        }
        BackendEvent::Playlist => {
            ctx.query()
                .id(GLOBAL_QUEUE_UPDATE)
                .replace_id("playlist")
                .query(move |client| {
                    Ok(QueryResult::Queue(
                        client.playlist_info()?.unwrap_or_default(),
                    ))
                });

            // Do not replace because we want to update the status as well;
            // the current song position may change during queue
            // update (shuffle, move, ...)
            ctx.query()
                .id(GLOBAL_STATUS_UPDATE)
                .replace_id("status_from_playlist")
                .query(move |client| {
                    let (status, current_song) = client.get_status_and_current_song()?;
                    Ok(QueryResult::Status(Box::new(
                        crate::backend::StatusUpdate {
                            status,
                            current_song,
                            source_event: Some(BackendEvent::Playlist),
                        },
                    )))
                });
        }
        BackendEvent::StoredPlaylist => {}
        BackendEvent::Database => {
            ctx.query()
                .id(GLOBAL_STATUS_UPDATE)
                .replace_id("status")
                .query(move |client| {
                    let (status, current_song) = client.get_status_and_current_song()?;
                    Ok(QueryResult::Status(Box::new(
                        crate::backend::StatusUpdate {
                            status,
                            current_song,
                            source_event: Some(BackendEvent::Database),
                        },
                    )))
                });
        }
    }
}
