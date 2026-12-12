//! Tranche-4d checks: `ctx.favorites` map population/optimism, the Home pane
//! sections and catalog artist page, and the add-to-playlist duplicate
//! strategies. All through the real backend thread on the invented `Fixture`.
#![allow(clippy::unwrap_used)]

use std::{sync::Arc, time::Duration};

use ratatui::{Terminal, backend::TestBackend};

use crate::{
    AppEvent,
    backend::{Fixture, QueryResult},
    config::keys::{CommonAction, actions::DuplicateStrategy},
    model::SearchScope,
    shared::{events::WorkDone, keys::ActionEvent},
    tests::browse_panes::{CtxKit, confirm, item_names, kit, pump, pump_ui},
    ui::{
        browser::BrowserPane,
        panes::{Pane, home::HomePane, search::SearchPane},
    },
};

/// Drain `app_rx`: merge `FavoriteStates` answers like the event loop does,
/// and return every other `CommandFinished` result for the caller.
fn pump_favorites(
    app_rx: &crossbeam::channel::Receiver<AppEvent>,
    ctx: &crate::ctx::Ctx,
) -> Vec<QueryResult> {
    std::thread::sleep(Duration::from_millis(120));
    let mut results = Vec::new();
    while let Ok(event) = app_rx.try_recv() {
        if let AppEvent::WorkDone(Ok(WorkDone::CommandFinished { data, .. })) = event {
            match data {
                QueryResult::FavoriteStates {
                    generation,
                    entries,
                } => ctx.merge_favorite_states(generation, entries),
                other => results.push(other),
            }
        }
    }
    results
}

#[rstest::rstest]
fn favorites_populate_and_column_renders() {
    let CtxKit {
        mut ctx, app_rx, ..
    } = kit(Fixture::default());
    ctx.queue = ctx
        .query_sync(|c| c.playlist_info())
        .unwrap()
        .unwrap_or_default();

    // The queue-load path asks for every queue song's favorite state.
    ctx.request_favorite_states(ctx.queue.iter().map(|s| s.file.clone()).collect());
    pump_favorites(&app_rx, &ctx);

    assert_eq!(ctx.is_favorite("stream:1001"), Some(true));
    assert_eq!(ctx.is_favorite("stream:1002"), Some(false));
    assert_eq!(ctx.is_favorite("unknown"), None);

    // The queue table's first column shows the heart only for favorites.
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let mut pane = crate::ui::panes::queue::QueuePane::new(&ctx);
    terminal
        .draw(|f| pane.render(f, f.area(), &ctx).unwrap())
        .unwrap();
    let lines: Vec<String> = terminal
        .backend()
        .buffer()
        .content()
        .chunks(80)
        .map(|row| row.iter().map(|c| c.symbol()).collect::<String>())
        .collect();
    let hearts: Vec<&String> = lines.iter().filter(|l| l.contains('♥')).collect();
    assert_eq!(hearts.len(), 1, "exactly the favorited song shows ♥");
    assert!(
        lines
            .iter()
            .any(|l| l.contains('♥') && l.contains("stream:1001")
                || l.contains('♥') && l.contains("Aurora Lines"))
    );
}

#[rstest::rstest]
fn favorites_stale_answer_does_not_revert_toggle() {
    let CtxKit { ctx, .. } = kit(Fixture::default());
    let uri = "stream:1003".to_owned();

    // Backend answer (generation 1): not favorited.
    ctx.merge_favorite_states(1, vec![(uri.clone(), false)]);
    assert_eq!(ctx.is_favorite(&uri), Some(false));

    // User favorites: optimistic write (generation 2).
    ctx.set_favorites_optimistic(std::slice::from_ref(&uri), true);
    assert_eq!(ctx.is_favorite(&uri), Some(true));

    // A stale answer issued before the toggle must not flicker it back.
    ctx.merge_favorite_states(1, vec![(uri.clone(), false)]);
    assert_eq!(ctx.is_favorite(&uri), Some(true));

    // A newer answer (issued after) still applies.
    ctx.merge_favorite_states(3, vec![(uri.clone(), false)]);
    assert_eq!(ctx.is_favorite(&uri), Some(false));
}

#[rstest::rstest]
fn favorites_refresh_covers_known_and_queue_uris() {
    let CtxKit {
        mut ctx, app_rx, ..
    } = kit(Fixture::default());
    ctx.queue = ctx
        .query_sync(|c| c.playlist_info())
        .unwrap()
        .unwrap_or_default();
    ctx.set_favorites_optimistic(&["stream:1020".to_owned()], true);

    ctx.refresh_favorites();
    let entries = pump_favorites(&app_rx, &ctx);
    assert!(entries.is_empty(), "only FavoriteStates results expected");
    // Known uri re-asked (fixture truth: 1020 is not favorited) plus every
    // queue uri now has state.
    assert_eq!(ctx.is_favorite("stream:1020"), Some(false));
    assert_eq!(ctx.is_favorite("stream:1001"), Some(true));
    assert_eq!(ctx.is_favorite("stream:1005"), Some(false));
}

#[rstest::rstest]
fn home_sections_and_drill() {
    let CtxKit { ctx, app_rx, .. } = kit(Fixture::default());
    let mut pane = HomePane::new(&ctx);
    pane.before_show(&ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);

    assert_eq!(
        item_names(&pane.stack().current().items),
        [
            "Liked Songs",
            "Made for you",
            "Recently played",
            "Your top songs",
            "Your top artists",
            "Recommended for you",
        ]
    );

    // "Liked Songs" -> the fixture's favorited songs.
    pane.open(false, &ctx).unwrap();
    let mut liked = item_names(&pane.stack().current().items);
    liked.sort();
    assert_eq!(liked.len(), 2);
    pane.stack_mut().leave();
}

#[rstest::rstest]
fn home_made_for_you_and_top_artists() {
    let CtxKit {
        mut ctx, app_rx, ..
    } = kit(Fixture::default());
    let mut pane = HomePane::new(&ctx);
    pane.before_show(&ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);

    // "Made for you" (index 1) -> two invented playlists -> their songs.
    let mut down: ActionEvent = Arc::new(vec![CommonAction::Down.into()]).into();
    pane.handle_action(&mut down, &mut ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);
    pane.open(false, &ctx).unwrap();
    pane.fetch_data_internal(&ctx).unwrap();
    assert_eq!(
        item_names(&pane.stack().current().items),
        ["Morning Blend", "Deep Focus Mix"]
    );
    pump(&app_rx, &mut pane, &ctx);
    pane.open(false, &ctx).unwrap();
    let mfy_songs = item_names(&pane.stack().current().items);
    assert_eq!(mfy_songs.len(), 3, "made-for-you playlist has three songs");
    pane.stack_mut().leave();
    pane.stack_mut().leave();

    // "Your top artists" -> artists incl. catalog-only Static Choir.
    while pane
        .stack()
        .current()
        .selected()
        .is_none_or(|i| item_names(std::slice::from_ref(i)) != ["Your top artists".to_owned()])
    {
        let mut down: ActionEvent = Arc::new(vec![CommonAction::Down.into()]).into();
        pane.handle_action(&mut down, &mut ctx).unwrap();
    }
    pump(&app_rx, &mut pane, &ctx);
    pane.open(false, &ctx).unwrap();
    let artists = item_names(&pane.stack().current().items);
    assert!(artists.contains(&"Static Choir".to_owned()));

    // Catalog artist -> "Top songs"/"Albums" groups -> album -> its songs.
    while pane
        .stack()
        .current()
        .selected()
        .is_some_and(|i| item_names(std::slice::from_ref(i)) != ["Static Choir".to_owned()])
    {
        let mut down: ActionEvent = Arc::new(vec![CommonAction::Down.into()]).into();
        pane.handle_action(&mut down, &mut ctx).unwrap();
    }
    pane.open(false, &ctx).unwrap();
    assert_eq!(
        item_names(&pane.stack().current().items),
        ["Top songs", "Albums", "Similar artists"]
    );
    // "Albums" group -> catalog albums -> album songs.
    let mut down: ActionEvent = Arc::new(vec![CommonAction::Down.into()]).into();
    pane.handle_action(&mut down, &mut ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);
    pane.open(false, &ctx).unwrap();
    pane.fetch_data_internal(&ctx).unwrap();
    assert_eq!(
        item_names(&pane.stack().current().items),
        ["Noise Garden (2025)"]
    );
    pump(&app_rx, &mut pane, &ctx);
    pane.open(false, &ctx).unwrap();
    assert_eq!(
        item_names(&pane.stack().current().items),
        ["Noise Garden", "Choir Static"]
    );

    // Back to artist groups -> "Similar artists" -> recursive artist page.
    pane.stack_mut().leave();
    pane.stack_mut().leave();
    let mut down: ActionEvent = Arc::new(vec![CommonAction::Down.into()]).into();
    pane.handle_action(&mut down, &mut ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);
    pane.open(false, &ctx).unwrap();
    let similar = item_names(&pane.stack().current().items);
    assert!(
        !similar.is_empty() && !similar.contains(&"Static Choir".to_owned()),
        "similar artists should list other catalog artists: {similar:?}"
    );
    pane.open(false, &ctx).unwrap();
    assert_eq!(
        item_names(&pane.stack().current().items),
        ["Top songs", "Albums", "Similar artists"]
    );
}

#[rstest::rstest]
fn search_catalog_artist_shows_groups() {
    let CtxKit { ctx, app_rx, .. } = kit(Fixture::default());
    let mut pane = SearchPane::new(&ctx);

    pane.set_filters_for_test(SearchScope::Catalog, crate::model::SearchKind::Artists);
    pane.set_query_for_test("choir", &ctx);
    pane.run_search_for_test(&ctx);
    pump(&app_rx, &mut pane, &ctx);
    assert_eq!(pane.results_for_test().len(), 1);

    pane.drill_at_for_test(0, &ctx);
    pump(&app_rx, &mut pane, &ctx);
    let items: Vec<String> = pane
        .results_for_test()
        .iter()
        .map(|i| i.display_name())
        .collect();
    assert_eq!(
        items,
        [
            "Top songs",
            "Noise Garden",
            "Choir Static",
            "Albums",
            "Static Choir -- Noise Garden (2025)",
            "Similar artists",
            "Cassia Vale",
            "The Quiet Array",
        ]
    );

    // Library-scope artist keeps the flat library-albums behavior.
    pane.set_filters_for_test(SearchScope::Library, crate::model::SearchKind::Artists);
    pane.set_query_for_test("cassia", &ctx);
    pane.run_search_for_test(&ctx);
    pump(&app_rx, &mut pane, &ctx);
    pane.drill_at_for_test(0, &ctx);
    pump(&app_rx, &mut pane, &ctx);
    assert!(
        pane.results_for_test()
            .iter()
            .all(|i| !matches!(i, crate::ui::panes::search::SearchItem::Section(_))),
        "library artist must not produce section groups"
    );
}

#[rstest::rstest]
fn duplicate_strategies() {
    use crate::ui::modals::menu::add_to_named_playlist;
    // "Quiet Focus" (pl-2) already contains stream:1014 and stream:1015.
    let dups = vec!["stream:1014".to_owned()];
    let new = vec!["stream:1001".to_owned()];

    // All: duplicates added again.
    {
        let CtxKit { ctx, .. } = kit(Fixture::default());
        let mut uris = dups.clone();
        uris.extend(new.clone());
        add_to_named_playlist(
            "Quiet Focus".into(),
            uris.clone(),
            DuplicateStrategy::All,
            &ctx,
        );
        std::thread::sleep(Duration::from_millis(120));
        let items = ctx.query_sync(|c| c.playlist_songs("pl-2")).unwrap();
        assert_eq!(items.len(), 4, "All adds the duplicate uri again");
    }

    // NonDuplicate: only the missing song lands.
    {
        let CtxKit { ctx, .. } = kit(Fixture::default());
        let mut uris = dups.clone();
        uris.extend(new.clone());
        add_to_named_playlist(
            "Quiet Focus".into(),
            uris,
            DuplicateStrategy::NonDuplicate,
            &ctx,
        );
        std::thread::sleep(Duration::from_millis(120));
        let items = ctx.query_sync(|c| c.playlist_songs("pl-2")).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items.last().unwrap().file, "stream:1001");
    }

    // None: nothing is added when a duplicate exists.
    {
        let CtxKit { ctx, .. } = kit(Fixture::default());
        let mut uris = dups.clone();
        uris.extend(new.clone());
        add_to_named_playlist("Quiet Focus".into(), uris, DuplicateStrategy::None, &ctx);
        std::thread::sleep(Duration::from_millis(120));
        let items = ctx.query_sync(|c| c.playlist_songs("pl-2")).unwrap();
        assert_eq!(items.len(), 2, "None strategy must not add anything");
    }
}

#[rstest::rstest]
fn duplicate_ask_modal_choices() {
    use crate::ui::modals::menu::{add_to_named_playlist, resolve_duplicate_check};

    // Ask + "Add all" (first button): every uri lands.
    {
        let CtxKit {
            mut ctx,
            app_rx,
            ui_rx,
            ..
        } = kit(Fixture::default());
        add_to_named_playlist(
            "Quiet Focus".into(),
            vec!["stream:1014".to_owned(), "stream:1001".to_owned()],
            DuplicateStrategy::Ask,
            &ctx,
        );
        std::thread::sleep(Duration::from_millis(120));
        let mut checks = Vec::new();
        while let Ok(AppEvent::WorkDone(Ok(WorkDone::CommandFinished { data, .. }))) =
            app_rx.try_recv()
        {
            if let QueryResult::DuplicateCheck(check) = data {
                checks.push(*check);
            }
        }
        let check = checks.into_iter().next().expect("a duplicate check ran");
        assert_eq!(check.duplicates, ["stream:1014"]);
        resolve_duplicate_check(check, &ctx);
        let modals = pump_ui(&ui_rx);
        assert_eq!(modals.len(), 1, "Ask shows the confirm modal");
        confirm(modals.into_iter().next().unwrap(), &mut ctx);
        let items = ctx.query_sync(|c| c.playlist_songs("pl-2")).unwrap();
        assert_eq!(items.len(), 4, "Add all added both uris");
    }

    // Ask + "Skip duplicates" (second button): only the missing uri lands.
    {
        let CtxKit {
            mut ctx,
            app_rx,
            ui_rx,
            ..
        } = kit(Fixture::default());
        add_to_named_playlist(
            "Quiet Focus".into(),
            vec!["stream:1014".to_owned(), "stream:1001".to_owned()],
            DuplicateStrategy::Ask,
            &ctx,
        );
        std::thread::sleep(Duration::from_millis(120));
        let mut checks = Vec::new();
        while let Ok(AppEvent::WorkDone(Ok(WorkDone::CommandFinished { data, .. }))) =
            app_rx.try_recv()
        {
            if let QueryResult::DuplicateCheck(check) = data {
                checks.push(*check);
            }
        }
        resolve_duplicate_check(checks.into_iter().next().unwrap(), &ctx);
        let modal = pump_ui(&ui_rx).into_iter().next().unwrap();
        // Move to "Skip duplicates", then confirm.
        let mut right: ActionEvent = Arc::new(vec![CommonAction::Right.into()]).into();
        let mut modal = modal;
        modal.handle_key(&mut right, &mut ctx).unwrap();
        confirm(modal, &mut ctx);
        let items = ctx.query_sync(|c| c.playlist_songs("pl-2")).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items.last().unwrap().file, "stream:1001");
    }

    // Ask + Cancel (Close): nothing lands.
    {
        let CtxKit {
            mut ctx,
            app_rx,
            ui_rx,
            ..
        } = kit(Fixture::default());
        add_to_named_playlist(
            "Quiet Focus".into(),
            vec!["stream:1014".to_owned(), "stream:1001".to_owned()],
            DuplicateStrategy::Ask,
            &ctx,
        );
        std::thread::sleep(Duration::from_millis(120));
        let mut checks = Vec::new();
        while let Ok(AppEvent::WorkDone(Ok(WorkDone::CommandFinished { data, .. }))) =
            app_rx.try_recv()
        {
            if let QueryResult::DuplicateCheck(check) = data {
                checks.push(*check);
            }
        }
        resolve_duplicate_check(checks.into_iter().next().unwrap(), &ctx);
        let modal = pump_ui(&ui_rx).into_iter().next().unwrap();
        let mut close: ActionEvent = Arc::new(vec![CommonAction::Close.into()]).into();
        let mut modal = modal;
        modal.handle_key(&mut close, &mut ctx).unwrap();
        let items = ctx.query_sync(|c| c.playlist_songs("pl-2")).unwrap();
        assert_eq!(items.len(), 2, "Cancel adds nothing");
    }

    // Ask with no duplicates: adds directly, no modal.
    {
        let CtxKit {
            ctx, app_rx, ui_rx, ..
        } = kit(Fixture::default());
        add_to_named_playlist(
            "Quiet Focus".into(),
            vec!["stream:1001".to_owned()],
            DuplicateStrategy::Ask,
            &ctx,
        );
        std::thread::sleep(Duration::from_millis(120));
        while let Ok(AppEvent::WorkDone(Ok(WorkDone::CommandFinished { data, .. }))) =
            app_rx.try_recv()
        {
            if let QueryResult::DuplicateCheck(check) = data {
                resolve_duplicate_check(*check, &ctx);
            }
        }
        assert!(
            pump_ui(&ui_rx).is_empty(),
            "no modal when nothing is duplicated"
        );
        let items = ctx.query_sync(|c| c.playlist_songs("pl-2")).unwrap();
        assert_eq!(items.len(), 3);
    }
}

/// Apple Music has no file-path/last-modified concepts: the song preview and
/// the info modal must not list them.
#[rstest::rstest]
fn song_info_surfaces_hide_file_rows() {
    use crate::ui::dirstack::DirStackItem as _;
    let CtxKit { ctx, .. } = kit(Fixture::default());
    let mut song = ctx.query_sync(|c| c.recently_played(1)).unwrap().remove(0);
    song.added = Some(chrono::Utc::now());

    let preview = song.to_file_preview(&ctx);
    let text = format!("{preview:?}");
    for forbidden in ["File", "Filename", "Last Modified"] {
        assert!(!text.contains(forbidden), "preview leaks {forbidden}");
    }
    assert!(text.contains("Added"), "preview keeps the Added row");

    let kvs = crate::ui::modals::info_list_modal::KeyValues::from(
        crate::ui::modals::info_list_modal::SongCtx(&song, &ctx),
    );
    let text = format!("{kvs:?}");
    for forbidden in ["File", "Filename", "Last Modified"] {
        assert!(!text.contains(forbidden), "info modal leaks {forbidden}");
    }
}

/// The default header's `artist_and_album` component shows the heart marker
/// for the current song when (and only when) `ctx.favorites` knows it.
#[rstest::rstest]
fn header_favorite_marker_follows_ctx() {
    use crate::{
        config::tabs::{PaneType, SizedPaneOrSplit},
        ui::widgets::header::PropertyTemplates,
    };
    let CtxKit { mut ctx, .. } = kit(Fixture::default());
    ctx.set_queue(ctx.query_sync(|c| c.liked_songs()).unwrap());
    ctx.status.state = crate::model::State::Play;
    ctx.current_song = Some(ctx.queue[0].clone());
    let song = ctx.current_song().unwrap().clone();
    let uri = song.file.clone();

    let SizedPaneOrSplit::Pane(pane) = &ctx.config.theme.components["artist_and_album"] else {
        panic!("artist_and_album must stay a Property pane");
    };
    let PaneType::Property { content, .. } = &pane.pane else {
        panic!("artist_and_album must stay a Property pane");
    };
    let templates = PropertyTemplates::new(content);

    let line = templates.format(Some(&song), &ctx, &ctx.config);
    assert!(
        !line.spans.iter().any(|s| s.content.contains('\u{2665}')),
        "no heart before the song is a known favorite"
    );

    ctx.set_favorites_optimistic(std::slice::from_ref(&uri), true);
    let line = templates.format(Some(&song), &ctx, &ctx.config);
    assert!(
        line.spans.iter().any(|s| s.content.contains('\u{2665}')),
        "heart shown once the song is favorite"
    );
}
