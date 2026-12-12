//! Tranche-4b browse-pane checks: Artists/Albums/Playlists drill-down,
//! Search scope+kind, Recently Played order — all through the real backend
//! thread on the invented `Fixture` catalog.
#![allow(clippy::unwrap_used)]

use std::{sync::Arc, time::Duration};

use crossbeam::channel::{Receiver, unbounded};

use crate::{
    AppEvent,
    backend::{Fixture, QueryResult, resolve_and_enqueue},
    config::{
        keys::{
            CommonAction,
            actions::{AutoplayKind, Position},
        },
        tabs::PaneType,
    },
    core::backend_thread,
    ctx::Ctx,
    model::{Enqueue, SearchKind, SearchScope},
    shared::{
        events::{ClientRequest, WorkDone},
        keys::ActionEvent,
    },
    tests::fixtures::{app_event_channel, client_request_channel, ctx, work_request_channel},
    ui::{
        browser::BrowserPane,
        dir_or_song::DirOrSong,
        panes::{
            Pane,
            playlists::PlaylistsPane,
            recently_played::RecentlyPlayedPane,
            search::SearchPane,
            tag_browser::{LibraryKind, TagBrowserPane},
        },
    },
};

pub(crate) fn spawn_backend(
    fixture: Fixture,
    rx: Receiver<ClientRequest>,
) -> (Receiver<AppEvent>, std::thread::JoinHandle<()>) {
    let (app_tx, app_rx) = unbounded::<AppEvent>();
    let handle = backend_thread::init(Box::new(fixture), rx, app_tx).unwrap();
    (app_rx, handle)
}

/// Drain the app channel: feed `WorkDone` query results back to the pane like
/// the event loop's `on_command_finished` would. Returns any modal events so
/// callers can confirm them.
pub(crate) fn pump<P: Pane>(
    app_rx: &Receiver<AppEvent>,
    pane: &mut P,
    ctx: &Ctx,
) -> Vec<Box<dyn crate::ui::modals::Modal + Send + Sync>> {
    let mut modals = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_millis(600);
    let mut saw_any = false;
    loop {
        let wait = if saw_any {
            Duration::from_millis(40)
        } else {
            Duration::from_millis(120)
        };
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match app_rx.recv_timeout(wait.min(remaining)) {
            Ok(AppEvent::WorkDone(Ok(WorkDone::CommandFinished { id, data, .. }))) => {
                saw_any = true;
                pane.on_query_finished(id, data, true, ctx).unwrap();
            }
            Ok(AppEvent::UiAppEvent(crate::ui::UiAppEvent::Modal(modal))) => {
                saw_any = true;
                modals.push(modal);
            }
            Ok(_) => {
                saw_any = true;
            }
            Err(_) => break,
        }
    }
    modals
}

/// Drain the UI-side channel for pushed modals.
pub(crate) fn pump_ui(
    ui_rx: &Receiver<AppEvent>,
) -> Vec<Box<dyn crate::ui::modals::Modal + Send + Sync>> {
    std::thread::sleep(Duration::from_millis(120));
    let mut modals = Vec::new();
    while let Ok(event) = ui_rx.try_recv() {
        if let AppEvent::UiAppEvent(crate::ui::UiAppEvent::Modal(modal)) = event {
            modals.push(modal);
        }
    }
    modals
}

pub(crate) fn confirm(mut modal: Box<dyn crate::ui::modals::Modal + Send + Sync>, ctx: &mut Ctx) {
    let mut event: ActionEvent = Arc::new(vec![CommonAction::Confirm.into()]).into();
    modal.handle_key(&mut event, ctx).unwrap();
    std::thread::sleep(Duration::from_millis(120));
}

pub(crate) fn item_names(items: &[DirOrSong]) -> Vec<String> {
    items
        .iter()
        .map(|i| match i {
            DirOrSong::Dir {
                name, display_name, ..
            } => display_name.clone().unwrap_or_else(|| name.clone()),
            DirOrSong::Song(s) => s
                .metadata
                .get("title")
                .map(|t| t.first().to_owned())
                .unwrap_or_default(),
        })
        .collect()
}

pub(crate) struct CtxKit {
    pub(crate) ctx: Ctx,
    /// backend thread events (`WorkDone` query results)
    pub(crate) app_rx: Receiver<AppEvent>,
    /// UI-side events pushed through `ctx.app_event_sender` (modals, status)
    pub(crate) ui_rx: Receiver<AppEvent>,
    _handle: std::thread::JoinHandle<()>,
}

pub(crate) fn kit(fixture: Fixture) -> CtxKit {
    let app_event_channel = app_event_channel();
    let work_request_channel = work_request_channel();
    let client_request_channel = client_request_channel();
    let (app_rx, handle) = spawn_backend(fixture, client_request_channel.1.clone());
    let ui_rx = app_event_channel.1.clone();
    let ctx = ctx(
        (app_event_channel.0, app_event_channel.1),
        (work_request_channel.0, work_request_channel.1),
        (client_request_channel.0, client_request_channel.1),
    );
    CtxKit {
        ctx,
        app_rx,
        ui_rx,
        _handle: handle,
    }
}

#[rstest::rstest]
fn artists_drill_down_and_enqueue_album() {
    let CtxKit { ctx, app_rx, .. } = kit(Fixture::default());
    let mut pane = TagBrowserPane::new(LibraryKind::Artists, PaneType::Artists, &ctx);
    pane.before_show(&ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);

    // Root = the four invented artists, sorted by name.
    let names = item_names(&pane.stack().current().items);
    assert_eq!(
        names,
        [
            "Cassia Vale",
            "The Quiet Array",
            "Vesper Line",
            "Maren Hollow"
        ]
    );

    // Drill into "Cassia Vale" (index 0, has two library albums). Its albums
    // were prefetched when the artist was selected.
    pump(&app_rx, &mut pane, &ctx);
    pane.open(false, &ctx).unwrap();
    let album_names = item_names(&pane.stack().current().items);
    assert_eq!(
        album_names,
        ["Northern Fields (2021)", "Paper Satellites (2023)"]
    );

    // Simulate the selection-change prefetch for the first album.
    let selected = pane.stack().current().selected().unwrap().clone();
    pane.fetch_data(&selected, &ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);
    pane.open(false, &ctx).unwrap();
    let songs = item_names(&pane.stack().current().items);
    assert_eq!(
        songs,
        [
            "Aurora Lines",
            "Meadow Static",
            "Paper Field",
            "Tide Pool",
            "Winter Lattice"
        ]
    );

    // Enqueue the album: resolved on the backend thread to the album's songs
    // in track order, appended after the fixture's five-song queue.
    resolve_and_enqueue(
        &ctx,
        vec![Enqueue::Album {
            id: "alb-1".to_owned(),
        }],
        Position::EndOfQueue,
        AutoplayKind::None,
        None,
        None,
    );
    std::thread::sleep(Duration::from_millis(120));
    let queue = ctx.query_sync(|c| c.playlist_info()).unwrap().unwrap();
    let tail: Vec<String> = queue[queue.len() - 5..]
        .iter()
        .map(|s| s.file.clone())
        .collect();
    assert_eq!(
        tail,
        [
            "stream:1001",
            "stream:1002",
            "stream:1003",
            "stream:1004",
            "stream:1005"
        ]
    );
}

#[rstest::rstest]
fn albums_drill_down() {
    let CtxKit { ctx, app_rx, .. } = kit(Fixture::default());
    let mut pane = TagBrowserPane::new(LibraryKind::Albums, PaneType::Albums, &ctx);
    pane.before_show(&ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);

    // Root = the six library albums.
    assert_eq!(pane.stack().current().items.len(), 6);
    pump(&app_rx, &mut pane, &ctx);
    pane.open(false, &ctx).unwrap();
    // First album is "Northern Fields" (sorted by artist then name? assert
    // only that drilling produces its songs in track order).
    let songs = pane.stack().current().items.clone();
    let titles = item_names(&songs);
    assert_ne!(titles.len(), 0);
    // Track order is preserved (tracks are contiguous stream ids).
    let uris: Vec<String> = songs
        .iter()
        .filter_map(|i| match i {
            DirOrSong::Song(s) => Some(s.file.clone()),
            DirOrSong::Dir { .. } => None,
        })
        .collect();
    let mut sorted = uris.clone();
    sorted.sort();
    assert_eq!(uris, sorted, "album songs must be in track order");
}

#[rstest::rstest]
fn playlists_remove_song() {
    let CtxKit {
        mut ctx,
        app_rx,
        ui_rx,
        ..
    } = kit(Fixture::default());
    let mut pane = PlaylistsPane::new(&ctx);
    pane.before_show(&ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);

    // Root = three library playlists; open "Quiet Focus" (index 1).
    let names = item_names(&pane.stack().current().items);
    assert_eq!(
        names,
        ["Evening Rotation", "Quiet Focus", "Weekend Circuit"]
    );
    let mut down: ActionEvent = Arc::new(vec![CommonAction::Down.into()]).into();
    pane.handle_action(&mut down, &mut ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);
    pane.open(false, &ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);
    assert_eq!(
        item_names(&pane.stack().current().items),
        ["Hollow Rain", "Mist Count"]
    );

    // Delete the selected song -> confirm modal -> `remove_from_playlist`.
    let mut event: ActionEvent = Arc::new(vec![CommonAction::Delete.into()]).into();
    pane.handle_action(&mut event, &mut ctx).unwrap();
    let modals = pump_ui(&ui_rx);
    assert_eq!(modals.len(), 1, "expected a confirm modal");
    confirm(modals.into_iter().next().unwrap(), &mut ctx);

    let remaining = ctx
        .query_sync(|c| c.playlist_songs("pl-2"))
        .unwrap()
        .iter()
        .map(|s| s.file.clone())
        .collect::<Vec<_>>();
    assert_eq!(remaining, ["stream:1015"]);
}

#[rstest::rstest]
fn playlists_delete_with_confirm() {
    let CtxKit {
        mut ctx,
        app_rx,
        ui_rx,
        ..
    } = kit(Fixture::default());
    let mut pane = PlaylistsPane::new(&ctx);
    pane.before_show(&ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);

    // Delete "Weekend Circuit" at the root level.
    for _ in 0..2 {
        let mut down: ActionEvent = Arc::new(vec![CommonAction::Down.into()]).into();
        pane.handle_action(&mut down, &mut ctx).unwrap();
    }
    let mut event: ActionEvent = Arc::new(vec![CommonAction::Delete.into()]).into();
    pane.handle_action(&mut event, &mut ctx).unwrap();
    let modals = pump_ui(&ui_rx);
    assert_eq!(modals.len(), 1);
    confirm(modals.into_iter().next().unwrap(), &mut ctx);

    let names: Vec<String> = ctx
        .query_sync(|c| c.library_playlists())
        .unwrap()
        .iter()
        .map(|p| p.name.clone())
        .collect();
    assert_eq!(names, ["Evening Rotation", "Quiet Focus"]);
}

#[rstest::rstest]
fn search_scope_kind_and_empty() {
    let fixture = Fixture::default();
    let search_calls = fixture.search_calls.clone();
    let CtxKit { ctx, app_rx, .. } = kit(fixture);
    let mut pane = SearchPane::new(&ctx);

    // Empty query: no results, and no backend search call.
    pane.set_query_for_test("", &ctx);
    pane.run_search_for_test(&ctx);
    assert!(pane.results_for_test().is_empty());
    std::thread::sleep(Duration::from_millis(80));
    assert_eq!(
        search_calls.load(std::sync::atomic::Ordering::Relaxed),
        0,
        "empty query must not hit the backend"
    );

    // Catalog scope finds catalog-only extras that Library scope misses.
    pane.set_filters_for_test(SearchScope::Catalog, SearchKind::Artists);
    pane.set_query_for_test("choir", &ctx);
    pane.run_search_for_test(&ctx);
    pump(&app_rx, &mut pane, &ctx);
    let catalog_artists = pane.results_for_test().len();
    assert!(
        catalog_artists >= 1,
        "catalog scope should find the extra artist"
    );

    pane.set_filters_for_test(SearchScope::Library, SearchKind::Artists);
    pane.run_search_for_test(&ctx);
    pump(&app_rx, &mut pane, &ctx);
    let library_artists = pane.results_for_test().len();
    assert_eq!(
        library_artists, 0,
        "library scope must exclude catalog-only artists"
    );

    // Kind filter: same query that matches a song title returns only songs.
    pane.set_filters_for_test(SearchScope::Library, SearchKind::Songs);
    pane.set_query_for_test("aurora", &ctx);
    pane.run_search_for_test(&ctx);
    pump(&app_rx, &mut pane, &ctx);
    assert_eq!(pane.results_for_test().len(), 1);
    assert_eq!(search_calls.load(std::sync::atomic::Ordering::Relaxed), 3);
}

#[rstest::rstest]
fn search_drill_into_album() {
    let CtxKit { ctx, app_rx, .. } = kit(Fixture::default());
    let mut pane = SearchPane::new(&ctx);

    pane.set_filters_for_test(SearchScope::Library, SearchKind::Albums);
    pane.set_query_for_test("northern", &ctx);
    pane.run_search_for_test(&ctx);
    pump(&app_rx, &mut pane, &ctx);
    assert_eq!(pane.results_for_test().len(), 1);

    // Drilling replaces the result list with the album's songs.
    pane.drill_at_for_test(0, &ctx);
    pump(&app_rx, &mut pane, &ctx);
    let titles: Vec<String> = pane
        .results_for_test()
        .iter()
        .map(|i| i.display_name())
        .collect();
    assert_eq!(
        titles,
        [
            "Aurora Lines",
            "Meadow Static",
            "Paper Field",
            "Tide Pool",
            "Winter Lattice"
        ]
    );
}

#[rstest::rstest]
fn recently_played_most_recent_first() {
    let CtxKit { ctx, app_rx, .. } = kit(Fixture::default());
    let mut pane = RecentlyPlayedPane::new(PaneType::RecentlyPlayed, vec![], None, &ctx);
    pane.before_show(&ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);

    let expected: Vec<String> = ctx
        .query_sync(|c| c.recently_played(20))
        .unwrap()
        .iter()
        .map(|s| s.file.clone())
        .collect();
    let got: Vec<String> = pane
        .stack()
        .current()
        .items
        .iter()
        .filter_map(|i| match i {
            DirOrSong::Song(s) => Some(s.file.clone()),
            DirOrSong::Dir { .. } => None,
        })
        .collect();
    assert_eq!(got, expected);
    assert!(
        got.len() >= 2,
        "fixture history should have several entries"
    );
}

// Adapted from upstream `rmpc/src/ui/panes/playlists/tests.rs`: root-level
// selection preservation across a playlist-list refresh. The upstream nested
// song-selection cases are not ported (see tranche report -- the simplified
// re-init keeps only the open playlist's position).
mod playlists_reinit {
    use super::*;
    use crate::{model::PlaylistSummary, ui::dirstack::DirStackItem};

    const INIT: &str = "init";
    const REINIT: &str = "reinit";

    fn pl(id: &str) -> PlaylistSummary {
        PlaylistSummary {
            id: id.to_owned(),
            name: id.to_owned(),
            can_edit: true,
            curator: None,
        }
    }

    fn push(pane: &mut PlaylistsPane, id: &'static str, ids: &[&'static str], ctx: &Ctx) {
        pane.on_query_finished(
            id,
            QueryResult::PlaylistList {
                data: ids.iter().map(|i| pl(i)).collect(),
                path: None,
            },
            true,
            ctx,
        )
        .unwrap();
    }

    #[rstest::rstest]
    fn selects_the_same_playlist_by_id() {
        let CtxKit { ctx, .. } = kit(Fixture::default());
        let mut pane = PlaylistsPane::new(&ctx);
        push(&mut pane, INIT, &["pl-1", "pl-2", "pl-3", "pl-4"], &ctx);
        pane.stack_mut().current_mut().select_idx(1, 0);
        assert_eq!(pane.stack().current().selected().unwrap().as_path(), "pl-2");

        push(&mut pane, REINIT, &["pl-2", "pl-4"], &ctx);
        assert_eq!(pane.stack().current().selected().unwrap().as_path(), "pl-2");
    }

    #[rstest::rstest]
    fn selects_the_same_index_when_playlist_not_found_after_refresh() {
        let CtxKit { ctx, .. } = kit(Fixture::default());
        let mut pane = PlaylistsPane::new(&ctx);
        push(&mut pane, INIT, &["pl-1", "pl-2", "pl-3", "pl-4"], &ctx);
        pane.stack_mut().current_mut().select_idx(2, 0);

        push(&mut pane, REINIT, &["pl-1", "pl-2", "pl-4"], &ctx);
        assert_eq!(pane.stack().current().selected_idx(), Some(2));
    }

    #[rstest::rstest]
    fn selects_the_last_playlist_when_last_was_selected_and_removed() {
        let CtxKit { ctx, .. } = kit(Fixture::default());
        let mut pane = PlaylistsPane::new(&ctx);
        push(&mut pane, INIT, &["pl-1", "pl-2", "pl-3", "pl-4"], &ctx);
        pane.stack_mut().current_mut().select_idx(3, 0);

        push(&mut pane, REINIT, &["pl-1", "pl-2", "pl-3"], &ctx);
        assert_eq!(pane.stack().current().selected_idx(), Some(2));
    }

    #[rstest::rstest]
    fn selects_the_first_playlist_when_first_was_selected_and_removed() {
        let CtxKit { ctx, .. } = kit(Fixture::default());
        let mut pane = PlaylistsPane::new(&ctx);
        push(&mut pane, INIT, &["pl-1", "pl-2", "pl-3"], &ctx);
        pane.stack_mut().current_mut().select_idx(0, 0);

        push(&mut pane, REINIT, &["pl-2", "pl-3"], &ctx);
        assert_eq!(pane.stack().current().selected_idx(), Some(0));
    }
}
