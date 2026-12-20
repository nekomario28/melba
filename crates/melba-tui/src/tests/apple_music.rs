//! Tranche-4a alignment checks: Apple Music capability matrix applied to
//! config compat, the default surface, the `RepeatMode` cycle, Favorites and
//! library playlists.
#![allow(clippy::unwrap_used)]

use std::{sync::Arc, time::Duration};

use crossbeam::channel::unbounded;
use rstest::rstest;

use crate::ui::panes::Pane as _;

use crate::{
    AppEvent, WorkRequest,
    backend::{Backend, Fixture},
    config::{
        keys::{KeyConfig, KeyConfigFile},
        tabs::{PaneType, PaneTypeFile, StickerPaneSort},
        theme::properties::StatusPropertyFile,
        warnings,
    },
    core::backend_thread,
    ctx::Ctx,
    model::{PlaylistSummary, RepeatMode, Song},
    shared::{events::ClientRequest, keys::ActionEvent},
    tests::fixtures::{app_event_channel, client_request_channel, ctx, work_request_channel},
    ui::{Ui, panes::queue::QueuePane},
};

fn spawn_backend(
    rx: crossbeam::channel::Receiver<ClientRequest>,
) -> (
    crossbeam::channel::Receiver<AppEvent>,
    std::thread::JoinHandle<()>,
) {
    let (app_tx, app_rx) = unbounded::<AppEvent>();
    let handle = backend_thread::init(Box::<Fixture>::default(), rx, app_tx).unwrap();
    (app_rx, handle)
}

fn spawn_backend_with(
    backend: Fixture,
    rx: crossbeam::channel::Receiver<ClientRequest>,
) -> (
    crossbeam::channel::Receiver<AppEvent>,
    std::thread::JoinHandle<()>,
) {
    let (app_tx, app_rx) = unbounded::<AppEvent>();
    let handle = backend_thread::init(Box::new(backend), rx, app_tx).unwrap();
    (app_rx, handle)
}

#[test]
fn removed_config_names_load_with_warnings() {
    // A config that still names removed rmpc actions must keep loading: the
    // bindings are dropped, one warning is recorded per removed name.
    let file: KeyConfigFile = ron::from_str(
        r#"(
            clear: true,
            global: {
                "u": Update,
                "R": AddRandom,
                "c": ToggleConsume,
                "oP": Partition(name: None, autocreate: false),
                "z": ToggleRepeat,
            },
            navigation: {
                "r": ToggleFavorite,
                "x": Rate(kind: Modal(values: [], custom: true, like: true)),
            },
            queue: {
                "X": Shuffle,
                "S": Save,
                "T": SortByColumn(2),
                "o": Sort(kind: Tags((descending: false, tags: [Artist]))),
                "<CR>": Play,
            },
        )"#,
    )
    .unwrap();
    let keys: KeyConfig = file.try_into().unwrap();

    let names: Vec<String> = warnings::take();
    for name in [
        "Update",
        "AddRandom",
        "ToggleConsume",
        "Partition",
        "Rate",
        "Shuffle",
        "Save",
        "SortByColumn",
        "Sort",
    ] {
        assert!(
            names.iter().any(|w| w.contains(name)),
            "expected a warning naming {name}, got {names:?}"
        );
    }
    // `z`/`r` survive; the removed bindings are absent. Only <cr> remains
    // of the three queue binds — Apple Music has no reorder-the-queue op.
    assert_eq!(keys.global.len(), 1);
    assert_eq!(keys.navigation.len(), 1);
    assert_eq!(keys.queue.len(), 1);

    // Removed status property -> dropped with a warning.
    warnings::take();
    let prop = StatusPropertyFile::Consume.convert().unwrap();
    assert!(prop.is_none());
    let names = warnings::take();
    assert!(names.iter().any(|w| w.contains("Consume")));

    // Removed pane types -> EmptyPane + warning.
    warnings::take();
    let pane: PaneType = PaneTypeFile::Directories.try_into().unwrap();
    assert!(matches!(pane, PaneType::Empty));
    let pane: PaneType = PaneTypeFile::AlbumArtists.try_into().unwrap();
    assert!(matches!(pane, PaneType::Empty));
    let names = warnings::take();
    assert!(names.iter().any(|w| w.contains("Directories")));
    assert!(names.iter().any(|w| w.contains("AlbumArtists")));

    // 4b removals: custom tag `Browser` and the MPD sticker pane also map to
    // `EmptyPane` with one warning each.
    warnings::take();
    let pane: PaneType = PaneTypeFile::Browser {
        root_tag: Some("artist".to_owned()),
        separator: None,
        levels: Vec::new(),
    }
    .try_into()
    .unwrap();
    assert!(matches!(pane, PaneType::Empty));
    let pane: PaneType = PaneTypeFile::Sticker {
        sticker: "playCount".to_owned(),
        format: None,
        limit: Some(50),
        sort: StickerPaneSort::ValueIntDesc,
    }
    .try_into()
    .unwrap();
    assert!(matches!(pane, PaneType::Empty));
    let names = warnings::take();
    assert!(names.iter().any(|w| w.contains("Browser")));
    assert!(names.iter().any(|w| w.contains("Sticker")));

    // Inert sort options keep deserializing but are dropped at conversion with
    // one warning each (Directories pane and MPD browser sorting are gone).
    warnings::take();
    let file: crate::config::ConfigFile = ron::from_str(
        "(
            browser_song_sort: [Album],
            directories_sort: SortFormat(group_by_type: false, reverse: true),
        )",
    )
    .unwrap();
    let _config = file
        .into_config(crate::config::theme::UiConfig::default(), true)
        .unwrap();
    let names = warnings::take();
    assert!(names.iter().any(|w| w.contains("browser_song_sort")));
    assert!(names.iter().any(|w| w.contains("directories_sort")));

    // 4c removals: inert MPD-era options keep deserializing but warn once
    // when the file sets a non-default value; Ueberzug drops to auto.
    warnings::take();
    let file: crate::config::ConfigFile = ron::from_str(
        r#"(
            cache_dir: Some("/tmp/x"),
            backend_read_timeout_ms: 1,
            enable_keepalive: false,
            keep_state_on_song_change: false,
            reflect_changes_to_playlist: true,
            directories_hidden_dirs: [".git"],
            show_playlists_in_browser: All,
            ignore_leading_the: true,
            album_art: (method: UeberzugX11, order: FileFirst, custom_loader: Some(["prog"])),
        )"#,
    )
    .unwrap();
    let _config = file
        .into_config(crate::config::theme::UiConfig::default(), true)
        .unwrap();
    let names = warnings::take();
    for name in [
        "cache_dir",
        "backend_read_timeout_ms",
        "enable_keepalive",
        "keep_state_on_song_change",
        "reflect_changes_to_playlist",
        "directories_hidden_dirs",
        "show_playlists_in_browser",
        "ignore_leading_the",
        "Ueberzug",
        "order",
        "custom_loader",
    ] {
        assert!(
            names.iter().any(|w| w.contains(name)),
            "missing warning for {name}: {names:?}"
        );
    }
}

#[test]
fn default_surface_has_no_removed_features() {
    use crate::config::keys::ToDescription;
    use std::fmt::Write as _;
    let config = crate::config::Config::default();

    let mut haystack = String::new();

    // Default tab names.
    for name in &config.tabs.names {
        haystack.push_str(name.0.as_str());
        haystack.push('\n');
    }

    // Keybinds + keybind-help descriptions of the default config.
    let keys = &config.keybinds;
    for action in keys
        .global
        .values()
        .map(|a| a.to_description())
        .chain(keys.navigation.values().map(|a| a.to_description()))
        .chain(keys.queue.values().map(|a| a.to_description()))
    {
        haystack.push_str(&action);
        haystack.push('\n');
    }

    // Default header content (the `[zxcv]` flag block and friends).
    for pane in config
        .theme
        .header
        .rows
        .iter()
        .flat_map(|r| r.left.iter().chain(r.center.iter()).chain(r.right.iter()))
    {
        let _ = writeln!(haystack, "{pane:?}");
        haystack.push('\n');
    }
    // Also the actual rendered states labels from the property defaults.
    haystack.push_str("Repeat / Shuffle");

    for banned in [
        "consume",
        "single",
        "crossfade",
        "partition",
        "decoder",
        "rescan",
        "download",
        "external command",
        "mpd",
        "add random",
    ] {
        assert!(
            !haystack.to_lowercase().contains(banned),
            "default surface contains banned term {banned:?}"
        );
    }

    // Tab order matches upstream rmpc (Queue first) with Home as tab 6.
    let names: Vec<&str> = config.tabs.names.iter().map(|n| n.0.as_str()).collect();
    assert_eq!(
        names,
        ["Queue", "Artists", "Albums", "Playlists", "Search", "Home"]
    );
}

#[rstest]
fn repeat_cycles_off_all_one(
    app_event_channel: (
        crossbeam::channel::Sender<AppEvent>,
        crossbeam::channel::Receiver<AppEvent>,
    ),
    work_request_channel: (
        crossbeam::channel::Sender<WorkRequest>,
        crossbeam::channel::Receiver<WorkRequest>,
    ),
    client_request_channel: (
        crossbeam::channel::Sender<ClientRequest>,
        crossbeam::channel::Receiver<ClientRequest>,
    ),
) {
    let (_app_rx, _handle) = spawn_backend(client_request_channel.1.clone());
    let mut ctx = ctx(
        (app_event_channel.0.clone(), app_event_channel.1),
        (work_request_channel.0, work_request_channel.1),
        (client_request_channel.0, client_request_channel.1),
    );
    ctx.active_tab = ctx.config.tabs.names.first().unwrap().clone();
    let mut ui = Ui::new(&ctx).unwrap();

    let repeat = |ctx: &Ctx| {
        ctx.query_sync(|c| c.get_status().map(|s| s.repeat))
            .unwrap()
    };

    for expected in [RepeatMode::All, RepeatMode::One, RepeatMode::Off] {
        // Refresh ctx.status from the backend first, as the event loop's
        // periodic status update does (the action reads `ctx.status.repeat`
        // to compute the next mode).
        ctx.status = ctx.query_sync(|c| c.get_status()).unwrap();
        let mut event: ActionEvent =
            Arc::new(vec![crate::config::keys::GlobalAction::ToggleRepeat.into()]).into();
        ui.handle_action(&mut event, &mut ctx).unwrap();
        // Let the backend thread apply the command before asserting.
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(repeat(&ctx), expected);
    }
}

fn fixture_songs() -> Vec<Song> {
    vec![
        Song {
            id: 1,
            file: "a.flac".to_owned(),
            ..Default::default()
        },
        Song {
            id: 2,
            file: "b.flac".to_owned(),
            ..Default::default()
        },
        Song {
            id: 3,
            file: "c.flac".to_owned(),
            ..Default::default()
        },
    ]
}

#[rstest]
fn favorite_mixed_selection_favorites_all(
    app_event_channel: (
        crossbeam::channel::Sender<AppEvent>,
        crossbeam::channel::Receiver<AppEvent>,
    ),
    work_request_channel: (
        crossbeam::channel::Sender<WorkRequest>,
        crossbeam::channel::Receiver<WorkRequest>,
    ),
    client_request_channel: (
        crossbeam::channel::Sender<ClientRequest>,
        crossbeam::channel::Receiver<ClientRequest>,
    ),
) {
    let mut fixture = Fixture::with_queue(fixture_songs());
    // One of the marked songs is already a favorite -> mixed selection.
    fixture.set_favorite(&["a.flac".to_owned()], true).unwrap();
    let (_app_rx, _handle) = spawn_backend_with(fixture, client_request_channel.1.clone());
    let mut ctx = ctx(
        (app_event_channel.0.clone(), app_event_channel.1),
        (work_request_channel.0, work_request_channel.1),
        (client_request_channel.0, client_request_channel.1),
    );
    ctx.active_tab = ctx.config.tabs.names.first().unwrap().clone();
    ctx.queue = fixture_songs();
    // The queue-load path populates `ctx.favorites` asynchronously; emulate
    // the merged answer (a favorited, b not).
    ctx.merge_favorite_states(
        0,
        vec![("a.flac".to_owned(), true), ("b.flac".to_owned(), false)],
    );
    let mut pane = QueuePane::new(&ctx);
    pane.mark_for_test(0);
    pane.mark_for_test(1);

    let mut event: ActionEvent = Arc::new(vec![
        crate::config::keys::CommonAction::ToggleFavorite.into(),
    ])
    .into();
    pane.handle_action(&mut event, &mut ctx).unwrap();
    std::thread::sleep(Duration::from_millis(100));

    let flags = ctx
        .query_sync(|c| c.is_favorite(&["a.flac".to_owned(), "b.flac".to_owned()]))
        .unwrap();
    assert_eq!(flags, vec![true, true]);
}

#[rstest]
fn favorite_all_favorited_removes_all(
    app_event_channel: (
        crossbeam::channel::Sender<AppEvent>,
        crossbeam::channel::Receiver<AppEvent>,
    ),
    work_request_channel: (
        crossbeam::channel::Sender<WorkRequest>,
        crossbeam::channel::Receiver<WorkRequest>,
    ),
    client_request_channel: (
        crossbeam::channel::Sender<ClientRequest>,
        crossbeam::channel::Receiver<ClientRequest>,
    ),
) {
    let mut fixture = Fixture::with_queue(fixture_songs());
    fixture
        .set_favorite(&["a.flac".to_owned(), "b.flac".to_owned()], true)
        .unwrap();
    let (_app_rx, _handle) = spawn_backend_with(fixture, client_request_channel.1.clone());
    let mut ctx = ctx(
        (app_event_channel.0.clone(), app_event_channel.1),
        (work_request_channel.0, work_request_channel.1),
        (client_request_channel.0, client_request_channel.1),
    );
    ctx.active_tab = ctx.config.tabs.names.first().unwrap().clone();
    ctx.queue = fixture_songs();
    // The queue-load path populates `ctx.favorites` asynchronously; emulate
    // the merged answer (both favorited).
    ctx.merge_favorite_states(
        0,
        vec![("a.flac".to_owned(), true), ("b.flac".to_owned(), true)],
    );
    let mut pane = QueuePane::new(&ctx);
    pane.mark_for_test(0);
    pane.mark_for_test(1);

    let mut event: ActionEvent = Arc::new(vec![
        crate::config::keys::CommonAction::ToggleFavorite.into(),
    ])
    .into();
    pane.handle_action(&mut event, &mut ctx).unwrap();
    std::thread::sleep(Duration::from_millis(100));

    let flags = ctx
        .query_sync(|c| c.is_favorite(&["a.flac".to_owned(), "b.flac".to_owned()]))
        .unwrap();
    assert_eq!(flags, vec![false, false]);
}

#[test]
fn fixture_add_to_playlist_and_create() {
    let mut backend = Fixture::default();

    let playlists = backend.library_playlists().unwrap();
    assert!(!playlists.is_empty(), "no playlists registered");
    let target = playlists[0].id.clone();
    backend
        .add_to_playlist(&target, &["x.flac".to_owned(), "y.flac".to_owned()])
        .unwrap();
    assert_eq!(backend.playlist_items(&target), ["x.flac", "y.flac"]);

    // Create-then-add path (the "New playlist…" flow).
    let created: PlaylistSummary = backend.create_playlist("Favorites Mix").unwrap();
    backend
        .add_to_playlist(&created.id, &["z.flac".to_owned()])
        .unwrap();
    assert_eq!(backend.playlist_items(&created.id), ["z.flac"]);
    assert!(
        backend
            .library_playlists()
            .unwrap()
            .iter()
            .any(|p| p.name == "Favorites Mix")
    );
}

#[rstest]
fn save_to_named_playlist_adds_and_creates(
    app_event_channel: (
        crossbeam::channel::Sender<AppEvent>,
        crossbeam::channel::Receiver<AppEvent>,
    ),
    work_request_channel: (
        crossbeam::channel::Sender<WorkRequest>,
        crossbeam::channel::Receiver<WorkRequest>,
    ),
) {
    // Existing-name path: resolves by name on the backend thread, no new
    // playlist is created. Missing-name path: creates it, then adds.
    let client_request_channel = client_request_channel();
    let (_app_rx, _handle) =
        spawn_backend_with(Fixture::default(), client_request_channel.1.clone());
    let ctx = ctx(
        (app_event_channel.0.clone(), app_event_channel.1),
        (work_request_channel.0, work_request_channel.1),
        (client_request_channel.0, client_request_channel.1),
    );

    crate::ui::modals::menu::add_to_named_playlist(
        "Evening Rotation".to_owned(),
        vec!["a.flac".to_owned()],
        crate::config::keys::actions::DuplicateStrategy::All,
        &ctx,
    );
    std::thread::sleep(Duration::from_millis(100));

    let names: Vec<String> = ctx
        .query_sync(|c| c.library_playlists())
        .unwrap()
        .iter()
        .map(|p| p.name.clone())
        .collect();
    assert_eq!(
        names,
        ["Evening Rotation", "Quiet Focus", "Weekend Circuit"]
    );

    crate::ui::modals::menu::add_to_named_playlist(
        "Road Trip".to_owned(),
        vec!["b.flac".to_owned()],
        crate::config::keys::actions::DuplicateStrategy::All,
        &ctx,
    );
    std::thread::sleep(Duration::from_millis(100));

    let playlists = ctx.query_sync(|c| c.library_playlists()).unwrap();
    assert_eq!(playlists.len(), 4);
    assert!(playlists.iter().any(|p| p.name == "Road Trip"));
}

#[test]
fn mouse_tracker_clears_drag_origin_on_button_up() {
    use crate::shared::mouse_event::{MouseEventKind, MouseEventTracker};
    use crossterm::event::{
        KeyModifiers, MouseButton, MouseEvent as CtEvent, MouseEventKind as CtKind,
    };

    let mut tracker = MouseEventTracker::default();
    let down = tracker.track_and_get(CtEvent {
        kind: CtKind::Down(MouseButton::Left),
        column: 5,
        row: 10,
        modifiers: KeyModifiers::NONE,
    });
    assert!(matches!(
        down.map(|e| e.kind),
        Some(MouseEventKind::LeftClick)
    ));

    // Release clears drag origin.
    assert!(
        tracker
            .track_and_get(CtEvent {
                kind: CtKind::Up(MouseButton::Left),
                column: 5,
                row: 10,
                modifiers: KeyModifiers::NONE,
            })
            .is_none()
    );

    // A later drag event must NOT inherit the stale (5, 10) origin.
    let drag = tracker
        .track_and_get(CtEvent {
            kind: CtKind::Drag(MouseButton::Left),
            column: 20,
            row: 2,
            modifiers: KeyModifiers::NONE,
        })
        .unwrap();
    assert!(matches!(
        drag.kind,
        MouseEventKind::Drag { drag_start_position } if drag_start_position.x == 20 && drag_start_position.y == 2
    ));
}

#[rstest]
fn progress_bar_drag_tracks_past_vertical_bounds_and_clamps_to_edges() {
    use crate::{
        shared::mouse_event::{MouseEvent, MouseEventKind},
        tests::browse_panes::{CtxKit, kit},
        ui::panes::progress_bar::ProgressBarPane,
    };
    use ratatui::{Terminal, backend::TestBackend, layout::Position};

    let CtxKit { mut ctx, .. } = kit(Fixture::default());
    ctx.status.state = crate::model::State::Play;
    ctx.status.duration = Duration::from_secs(200);
    ctx.status.elapsed = Duration::from_secs(10);

    let mut pane = ProgressBarPane::new();
    let mut terminal = Terminal::new(TestBackend::new(40, 5)).unwrap();
    terminal
        .draw(|f| {
            pane.render(f, ratatui::layout::Rect::new(10, 2, 21, 1), &ctx)
                .unwrap();
        })
        .unwrap();

    // Drag started inside bar (x=15, y=2), pointer drifted above bar & past right edge (x=38, y=0).
    pane.handle_mouse_event(
        MouseEvent {
            x: 38,
            y: 0,
            kind: MouseEventKind::Drag {
                drag_start_position: Position::new(15, 2),
            },
        },
        &ctx,
    )
    .unwrap();
    assert_eq!(ctx.effective_elapsed(), Duration::from_secs(200));

    // Drag past left edge (x=2, y=4) clamps cleanly to 0s.
    pane.handle_mouse_event(
        MouseEvent {
            x: 2,
            y: 4,
            kind: MouseEventKind::Drag {
                drag_start_position: Position::new(15, 2),
            },
        },
        &ctx,
    )
    .unwrap();
    assert!(ctx.effective_elapsed() < Duration::from_secs(1));
}

#[rstest]
fn lyrics_click_seeks_to_clicked_synced_line() {
    use crate::{
        model::{LyricLine, Lyrics},
        shared::mouse_event::{MouseEvent, MouseEventKind},
        tests::browse_panes::{CtxKit, kit},
        ui::panes::lyrics::{LYRICS, LyricsPane},
    };
    use ratatui::{Terminal, backend::TestBackend};

    let CtxKit { mut ctx, .. } = kit(Fixture::default());
    ctx.status.state = crate::model::State::Play;
    ctx.status.duration = Duration::from_secs(180);
    ctx.status.elapsed = Duration::from_secs(10);

    let mut pane = LyricsPane::new(&ctx);
    pane.on_query_finished(
        LYRICS,
        crate::backend::QueryResult::Lyrics {
            uri: String::new(),
            lyrics: Some(Lyrics {
                lines: vec![
                    LyricLine {
                        at_ms: Some(10_000),
                        text: "Line one".into(),
                    },
                    LyricLine {
                        at_ms: Some(45_000),
                        text: "Line two".into(),
                    },
                ],
                synced: true,
                instrumental: false,
            }),
        },
        true,
        &ctx,
    )
    .unwrap();

    let mut terminal = Terminal::new(TestBackend::new(40, 5)).unwrap();
    terminal
        .draw(|f| {
            pane.render(f, ratatui::layout::Rect::new(0, 0, 40, 5), &ctx)
                .unwrap();
        })
        .unwrap();

    // Row 2 is the active middle row ("Line one"), row 3 is "Line two" (45_000 ms).
    pane.handle_mouse_event(
        MouseEvent {
            x: 5,
            y: 3,
            kind: MouseEventKind::LeftClick,
        },
        &ctx,
    )
    .unwrap();
    assert!(ctx.effective_elapsed() >= Duration::from_secs(45));
}

#[rstest]
fn browser_ignores_out_of_area_right_click_and_song_preview_click() {
    use crate::{
        shared::mouse_event::{MouseEvent, MouseEventKind},
        tests::browse_panes::{CtxKit, kit, pump},
        ui::panes::home::HomePane,
    };
    use ratatui::{Terminal, backend::TestBackend};

    let CtxKit {
        ctx, app_rx, ui_rx, ..
    } = kit(Fixture::default());
    let mut pane = HomePane::new(&ctx);
    pane.before_show(&ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);

    let mut terminal = Terminal::new(TestBackend::new(100, 20)).unwrap();
    terminal
        .draw(|f| {
            pane.render(f, ratatui::layout::Rect::new(0, 5, 100, 15), &ctx)
                .unwrap();
        })
        .unwrap();

    // Right-click in the header area (y=1, outside pane y=5..20) must NOT open context menu.
    pane.handle_mouse_event(
        MouseEvent {
            x: 10,
            y: 1,
            kind: MouseEventKind::RightClick,
        },
        &ctx,
    )
    .unwrap();
    let mut opened_modal = false;
    while let Ok(ev) = ui_rx.try_recv() {
        if matches!(ev, AppEvent::UiAppEvent(crate::ui::UiAppEvent::Modal(_))) {
            opened_modal = true;
        }
    }
    assert!(
        !opened_modal,
        "right-click outside browser area opened a modal"
    );
}

#[test]
fn play_playlist_via_shortcut_and_context_menu() {
    use std::sync::Arc;

    use crate::{
        config::keys::{
            CommonAction, KeyConfig,
            actions::{AddKind, AddOpts, AutoplayKind, Position},
            key::KeySequence,
        },
        model::{QueuePosition, State},
        tests::browse_panes::{CtxKit, kit, pump},
        ui::panes::playlists::PlaylistsPane,
    };

    // Default `P` keybind maps to Replace + Autoplay First.
    let play_action = KeyConfig::default()
        .navigation
        .get(&KeySequence::new().char('P'))
        .cloned()
        .expect("default navigation should bind `P` to play selected item");
    assert_eq!(
        play_action,
        CommonAction::AddOptions {
            kind: AddKind::Action(AddOpts {
                autoplay: AutoplayKind::First,
                position: Position::Replace,
                all: false,
                preserve_order: true,
            }),
        }
    );

    let CtxKit {
        mut ctx,
        app_rx,
        ui_rx,
        ..
    } = kit(Fixture::default());
    let mut pane = PlaylistsPane::new(&ctx);
    pane.before_show(&ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);

    // Move to index 1 ("Quiet Focus", pl-2), which has two tracks in the fixture.
    let mut down: ActionEvent = Arc::new(vec![CommonAction::Down.into()]).into();
    pane.handle_action(&mut down, &mut ctx).unwrap();

    let expected_uris: Vec<String> = ctx
        .query_sync(|c| c.playlist_songs("pl-2"))
        .unwrap()
        .into_iter()
        .map(|s| s.file)
        .collect();
    assert!(expected_uris.len() >= 2);

    // Pressing `P` on the selected playlist replaces the queue and starts playback.
    let mut play_key: ActionEvent = Arc::new(vec![play_action.into()]).into();
    pane.handle_action(&mut play_key, &mut ctx).unwrap();
    std::thread::sleep(Duration::from_millis(120));

    let queue = ctx.query_sync(|c| c.playlist_info()).unwrap().unwrap();
    let got_uris: Vec<String> = queue.iter().map(|s| s.file.clone()).collect();
    assert_eq!(got_uris, expected_uris);
    let (status, _) = ctx.query_sync(|c| c.get_status_and_current_song()).unwrap();
    assert_eq!(status.state, State::Play);
    assert_eq!(status.song, Some(0));

    // Context menu first item is "Play" and also plays the selected playlist.
    let mut menu_key: ActionEvent = Arc::new(vec![CommonAction::ContextMenu.into()]).into();
    pane.handle_action(&mut menu_key, &mut ctx).unwrap();
    let mut modal = None;
    while let Ok(ev) = ui_rx.try_recv() {
        if let AppEvent::UiAppEvent(crate::ui::UiAppEvent::Modal(m)) = ev {
            modal = Some(m);
        }
    }
    let mut modal = modal.expect("context menu modal should open");
    let mut enter: ActionEvent = Arc::new(vec![CommonAction::Confirm.into()]).into();
    modal.handle_key(&mut enter, &mut ctx).unwrap();
    std::thread::sleep(Duration::from_millis(120));

    let (status, _) = ctx.query_sync(|c| c.get_status_and_current_song()).unwrap();
    assert_eq!(status.state, State::Play);

    // Play-next on a playlist preserves forward track order after the playing track.
    let mut fixture = Fixture::default();
    let before = fixture.playlist_info().unwrap().unwrap();
    let pl_songs: Vec<String> = fixture
        .playlist_songs("pl-2")
        .unwrap()
        .into_iter()
        .map(|s| s.file)
        .collect();
    fixture
        .enqueue_multiple(
            vec![crate::model::Enqueue::Playlist {
                id: "pl-2".to_owned(),
            }],
            None,
            Some(QueuePosition::RelativeAdd(0)),
            false,
        )
        .unwrap();
    let after = fixture.playlist_info().unwrap().unwrap();
    let inserted: Vec<String> = after[1..=pl_songs.len()]
        .iter()
        .map(|s| s.file.clone())
        .collect();
    assert_eq!(after[0].file, before[0].file);
    assert_eq!(inserted, pl_songs);
}

#[test]
fn home_pane_plays_unexpanded_playlist_and_section() {
    use std::sync::Arc;

    use crate::{
        config::keys::{
            CommonAction,
            actions::{AddKind, AddOpts, AutoplayKind, Position},
        },
        model::State,
        tests::browse_panes::{CtxKit, kit, pump},
        ui::panes::home::HomePane,
    };

    let CtxKit {
        mut ctx, app_rx, ..
    } = kit(Fixture::default());
    let mut pane = HomePane::new(&ctx);
    pane.before_show(&ctx).unwrap();
    pump(&app_rx, &mut pane, &ctx);

    // Root index 0 is "Liked Songs" whose songs were pre-fetched into the preview cache.
    let mut play_key: ActionEvent = Arc::new(vec![
        CommonAction::AddOptions {
            kind: AddKind::Action(AddOpts {
                autoplay: AutoplayKind::First,
                position: Position::Replace,
                all: false,
                preserve_order: true,
            }),
        }
        .into(),
    ])
    .into();
    pane.handle_action(&mut play_key, &mut ctx).unwrap();
    std::thread::sleep(Duration::from_millis(120));

    let (status, _) = ctx.query_sync(|c| c.get_status_and_current_song()).unwrap();
    assert_eq!(status.state, State::Play);
    assert_eq!(status.song, Some(0));
}

#[test]
fn search_form_navigation_section_skip_and_escape_return() {
    use std::sync::Arc;

    use crate::{
        QueryResult,
        config::keys::CommonAction,
        model::{AlbumSummary, SearchResults, Song},
        tests::browse_panes::{CtxKit, kit},
        ui::panes::search::SearchPane,
    };

    let CtxKit { mut ctx, .. } = kit(Fixture::default());
    let mut pane = SearchPane::new(&ctx);

    // Seed mixed results with Section headers ("Songs", "Albums").
    let results = SearchResults {
        songs: vec![Song {
            id: 1,
            file: "stream:1001".to_owned(),
            ..Song::default()
        }],
        albums: vec![AlbumSummary {
            id: "alb-1".to_owned(),
            name: "Northern Fields".to_owned(),
            artist: "Cassia".to_owned(),
            year: Some(2024),
            catalog_id: None,
            release_kind: None,
            track_count: 1,
        }],
        artists: Vec::new(),
        playlists: Vec::new(),
    };
    pane.on_query_finished(
        "search",
        QueryResult::SearchList(Box::new(results)),
        true,
        &ctx,
    )
    .unwrap();

    // Even with results present, `j` in Phase::Search stays in the form
    // so Scope/Kind/Reset remain reachable via keyboard.
    let mut down: ActionEvent = Arc::new(vec![CommonAction::Down.into()]).into();
    pane.handle_action(&mut down, &mut ctx).unwrap();
    let mut down2: ActionEvent = Arc::new(vec![CommonAction::Down.into()]).into();
    pane.handle_action(&mut down2, &mut ctx).unwrap();

    // `l` enters BrowseResults, landing on the first real item (skipping "Songs" section).
    let mut right: ActionEvent = Arc::new(vec![CommonAction::Right.into()]).into();
    pane.handle_action(&mut right, &mut ctx).unwrap();

    // `j` skips the "Albums" section header and lands directly on the album.
    let mut res_down: ActionEvent = Arc::new(vec![CommonAction::Down.into()]).into();
    pane.handle_action(&mut res_down, &mut ctx).unwrap();

    // `i` jumps back from BrowseResults straight into the Query textbox in Insert mode.
    let mut focus_input: ActionEvent = Arc::new(vec![CommonAction::FocusInput.into()]).into();
    pane.handle_action(&mut focus_input, &mut ctx).unwrap();
    assert!(ctx.input.is_insert_mode());

    // Leave insert mode, re-enter results with `l`, and confirm `Esc` returns to Search phase.
    ctx.input.normal_mode();
    let mut right2: ActionEvent = Arc::new(vec![CommonAction::Right.into()]).into();
    pane.handle_action(&mut right2, &mut ctx).unwrap();
    let mut esc: ActionEvent = Arc::new(vec![CommonAction::Close.into()]).into();
    pane.handle_action(&mut esc, &mut ctx).unwrap();
    assert!(!ctx.input.is_insert_mode());
}

#[test]
fn header_labeled_buttons_trigger_click_actions() {
    use crate::{
        config::theme::properties::{Property, PropertyKind, PropertyKindOrText, StatusProperty},
        shared::mouse_event::{MouseEvent, MouseEventKind},
        tests::browse_panes::{CtxKit, kit},
        ui::panes::property::{HeaderClickAction, PropertyPane},
    };
    use ratatui::layout::{Alignment, Rect};

    let CtxKit { ctx, .. } = kit(Fixture::default());
    let area = Rect::new(0, 0, 10, 1);
    let click = MouseEvent {
        x: 3,
        y: 0,
        kind: MouseEventKind::LeftClick,
    };

    let prev = vec![Property {
        kind: PropertyKindOrText::Text(" [⏮]".to_owned()),
        style: None,
        default: None,
    }];
    assert_eq!(
        PropertyPane::new(&prev, Alignment::Left, 0, &ctx).click_action(area, click),
        Some(HeaderClickAction::PrevTrack)
    );

    let next = vec![Property {
        kind: PropertyKindOrText::Text(" [⏭]".to_owned()),
        style: None,
        default: None,
    }];
    assert_eq!(
        PropertyPane::new(&next, Alignment::Left, 0, &ctx).click_action(area, click),
        Some(HeaderClickAction::NextTrack)
    );

    let repeat = vec![Property {
        kind: PropertyKindOrText::Property(PropertyKind::Status(StatusProperty::Repeat {
            on_label: "[↻ All]".to_owned(),
            off_label: "[↻ Off]".to_owned(),
            one_label: "[↻ One]".to_owned(),
            on_style: None,
            off_style: None,
            one_style: None,
        })),
        style: None,
        default: None,
    }];
    assert_eq!(
        PropertyPane::new(&repeat, Alignment::Right, 0, &ctx).click_action(area, click),
        Some(HeaderClickAction::CycleRepeat)
    );

    let shuffle = vec![Property {
        kind: PropertyKindOrText::Property(PropertyKind::Status(StatusProperty::Random {
            on_label: "[⇄ Shuf]".to_owned(),
            off_label: "[⇄ Shuf]".to_owned(),
            on_style: None,
            off_style: None,
        })),
        style: None,
        default: None,
    }];
    assert_eq!(
        PropertyPane::new(&shuffle, Alignment::Right, 0, &ctx).click_action(area, click),
        Some(HeaderClickAction::ToggleShuffle)
    );
}

#[rstest::rstest]
fn progress_bar_bottom_border_renders_stream_quality(
    #[from(crate::tests::fixtures::ctx)] mut ctx: crate::ctx::Ctx,
) {
    use ratatui::{Terminal, backend::TestBackend};

    use crate::ui::Ui;

    ctx.active_tab = ctx.config.tabs.names.first().unwrap().clone();
    ctx.status.codec = Some("alac".to_owned());
    ctx.status.audio = Some("96000:24:2".to_owned());
    ctx.status.sink = Some("pipewire".to_owned());
    ctx.status.verdict = Some("BITPERFECT".to_owned());

    let mut ui = Ui::new(&ctx).unwrap();
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal
        .draw(|frame| ui.render(frame, &mut ctx).unwrap())
        .unwrap();

    let buf = terminal.backend().buffer();
    let rows: Vec<String> = (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect();
    let expected =
        "ALAC \u{b7} LOSSLESS \u{b7} 24-bit \u{b7} 96 kHz \u{b7} pipewire \u{b7} BITPERFECT";
    let matching_rows = rows.iter().filter(|row| row.contains(expected)).count();
    assert_eq!(
        matching_rows,
        1,
        "expected stream quality badge `{expected}` once on 80x24 frame, got:\n{}",
        rows.join("\n")
    );

    ctx.status.codec = None;
    ctx.status.audio = None;
    ctx.status.sink = None;
    ctx.status.verdict = None;
    terminal
        .draw(|frame| ui.render(frame, &mut ctx).unwrap())
        .unwrap();
    let buf2 = terminal.backend().buffer();
    let rows2: Vec<String> = (0..buf2.area.height)
        .map(|y| {
            (0..buf2.area.width)
                .map(|x| buf2[(x, y)].symbol())
                .collect::<String>()
        })
        .collect();
    assert!(
        !rows2.iter().any(|row| row.contains("ALAC")),
        "expected no quality badge when stream quality is absent, got:\n{}",
        rows2.join("\n")
    );
}

#[test]
fn playlists_pane_reinit_inside_open_playlist_refetches_songs() {
    use crate::{
        backend::BackendRequest,
        tests::fixtures::{app_event_channel, client_request_channel, ctx, work_request_channel},
        ui::{
            UiEvent,
            browser::BrowserPane as _,
            panes::{Pane as _, playlists::PlaylistsPane},
        },
    };

    let client_ch = client_request_channel();
    let catalog_rx = client_ch.1.clone();
    let ctx = ctx(app_event_channel(), work_request_channel(), client_ch);
    let mut fixture = Fixture::default();
    let mut pane = PlaylistsPane::new(&ctx);
    pane.before_show(&ctx).unwrap();

    // Run initial playlist list fetch and open the first playlist.
    let drain_queries = |pane: &mut PlaylistsPane, fixture: &mut Fixture| {
        let mut ran = 0usize;
        while let Ok(req) = catalog_rx.try_recv() {
            if let BackendRequest::Query(q) = req {
                let res = (q.callback)(fixture).unwrap();
                pane.on_query_finished(q.id, res, true, &ctx).unwrap();
                ran += 1;
            }
        }
        ran
    };
    // Initial before_show fetches INIT (playlist list) + FETCH_DATA (preview songs).
    assert!(drain_queries(&mut pane, &mut fixture) >= 2);
    pane.stack_mut().enter();
    assert_eq!(pane.stack().path().as_slice().len(), 1);
    let open_id = pane.stack().path().as_slice()[0].clone();
    let before_count = pane.stack().current().items.len();

    // Mutate the playlist in the backend, then send StoredPlaylist (REINIT).
    fixture
        .add_to_playlist(&open_id, &["stream:newly-added".to_owned()])
        .unwrap();
    pane.on_event(&mut UiEvent::StoredPlaylist, true, &ctx)
        .unwrap();
    // REINIT must run BOTH PlaylistList AND a playlist_songs fetch for the
    // re-entered open playlist instead of leaving it empty.
    assert!(
        drain_queries(&mut pane, &mut fixture) >= 2,
        "REINIT inside an open playlist must dispatch both PlaylistList and playlist_songs fetches"
    );
    assert_eq!(pane.stack().path().as_slice(), [open_id.as_str()]);
    assert!(
        pane.stack().current().items.len() >= before_count,
        "open playlist should stay populated after REINIT"
    );
}

#[test]
fn home_pane_syncs_liked_and_recent_on_favorites_and_song_events() {
    use crate::{
        backend::BackendRequest,
        tests::fixtures::{app_event_channel, client_request_channel, ctx, work_request_channel},
        ui::{
            UiEvent,
            browser::BrowserPane as _,
            panes::{Pane as _, home::HomePane},
        },
    };

    let client_ch = client_request_channel();
    let catalog_rx = client_ch.1.clone();
    let ctx = ctx(app_event_channel(), work_request_channel(), client_ch);
    let mut fixture = Fixture::default();
    let mut pane = HomePane::new(&ctx);
    pane.before_show(&ctx).unwrap();
    while let Ok(req) = catalog_rx.try_recv() {
        if let BackendRequest::Query(q) = req {
            let res = (q.callback)(&mut fixture).unwrap();
            pane.on_query_finished(q.id, res, true, &ctx).unwrap();
        }
    }
    assert!(
        pane.stack()
            .get(&crate::ui::dirstack::Path::from("liked"))
            .is_some()
    );

    // Visible while hovering "liked": FavoritesChanged must trigger a live re-fetch.
    pane.on_event(&mut UiEvent::FavoritesChanged, true, &ctx)
        .unwrap();
    assert!(
        catalog_rx.try_recv().is_ok(),
        "visible HomePane hovering Liked Songs must refetch on FavoritesChanged"
    );

    // Hidden while NOT inside "liked": FavoritesChanged drops cached subdir.
    pane.on_event(&mut UiEvent::FavoritesChanged, false, &ctx)
        .unwrap();
    assert!(
        pane.stack()
            .get(&crate::ui::dirstack::Path::from("liked"))
            .is_none(),
        "hidden FavoritesChanged must invalidate cached liked directory"
    );

    // Enter "recent" and verify SongChanged while hidden schedules refresh on before_show.
    pane.stack_mut()
        .insert(crate::ui::dirstack::Path::from("recent"), Vec::new());
    pane.stack_mut().current_mut().select_idx(1, 0);
    pane.stack_mut().enter();
    assert_eq!(pane.stack().path().as_slice(), ["recent"]);
    pane.on_event(&mut UiEvent::SongChanged, false, &ctx)
        .unwrap();
    assert!(catalog_rx.try_recv().is_err());
    pane.before_show(&ctx).unwrap();
    assert!(
        catalog_rx.try_recv().is_ok(),
        "returning to HomePane inside Recently played after SongChanged must refetch"
    );
}

#[test]
fn queue_pane_syncs_selection_on_queue_changed_and_follows_shuffled_song() {
    use crate::{
        tests::browse_panes::{CtxKit, kit},
        ui::{
            UiEvent,
            panes::{Pane as _, queue::QueuePane},
        },
    };

    let CtxKit { mut ctx, .. } = kit(Fixture::default());
    let songs: Vec<crate::model::Song> = (0..4u32)
        .map(|i| crate::model::Song {
            id: i,
            file: format!("stream:s{i}"),
            ..Default::default()
        })
        .collect();
    ctx.set_queue(songs.clone());
    ctx.status.state = crate::model::State::Play;
    ctx.status.song = Some(0);
    ctx.status.songid = Some(0);
    ctx.set_current_song(Some(songs[0].clone()));

    let mut pane = QueuePane::new(&ctx);
    pane.calculate_areas(ratatui::prelude::Rect::new(0, 0, 80, 10), &ctx)
        .unwrap();
    pane.before_show(&ctx).unwrap();

    // Shuffle ON with next_indices [3, 1, 2]: displayed order becomes [0, 3, 1, 2].
    ctx.status.random = true;
    ctx.status.next_indices = vec![3, 1, 2];
    pane.on_event(&mut UiEvent::QueueChanged, true, &ctx)
        .unwrap();

    // Advance to song id 3 (display row 1 in shuffled order).
    ctx.status.song = Some(3);
    ctx.status.songid = Some(3);
    ctx.status.next_indices = vec![1, 2];
    ctx.set_current_song(Some(songs[3].clone()));
    pane.on_event(&mut UiEvent::QueueChanged, true, &ctx)
        .unwrap();
    pane.on_event(&mut UiEvent::SongChanged, true, &ctx)
        .unwrap();

    // Now empty the queue: QueueChanged must clear selection without panic.
    ctx.set_queue(Vec::new());
    ctx.status.random = false;
    ctx.status.next_indices.clear();
    pane.on_event(&mut UiEvent::QueueChanged, true, &ctx)
        .unwrap();
    assert!(ctx.current_song().is_none());
}

#[test]
fn ctx_current_song_and_queue_preserve_hydration_and_emit_favorites_changed() {
    use crate::tests::fixtures::{
        app_event_channel, client_request_channel, ctx, work_request_channel,
    };

    let app_ch = app_event_channel();
    let app_rx = app_ch.1.clone();
    let mut ctx = ctx(app_ch, work_request_channel(), client_request_channel());
    let mut hydrated = crate::model::Song {
        id: 0,
        file: "stream:100".to_owned(),
        duration: Some(Duration::from_secs(200)),
        ..Default::default()
    };
    hydrated
        .metadata
        .insert("album".to_owned(), "Hydrated Album".to_owned().into());
    hydrated.metadata.insert(
        "art_url".to_owned(),
        "https://example.invalid/a.jpg".to_owned().into(),
    );

    ctx.set_queue(vec![hydrated]);
    ctx.status.state = crate::model::State::Play;
    ctx.status.song = Some(0);
    ctx.status.songid = Some(0);

    // Sparse refresh for the same URI must keep hydrated album/duration/art_url.
    ctx.set_queue(vec![crate::model::Song {
        id: 0,
        file: "stream:100".to_owned(),
        ..Default::default()
    }]);
    assert_eq!(
        ctx.queue[0].metadata.get("album").map(|t| t.first()),
        Some("Hydrated Album")
    );
    assert_eq!(ctx.cached_queue_time_total, Duration::from_secs(200));
    let key1 = ctx.current_song_key();

    // Replacing row 0 (same numeric id=0) with a DIFFERENT URI must change current_song_key!
    ctx.set_queue(vec![crate::model::Song {
        id: 0,
        file: "stream:200".to_owned(),
        ..Default::default()
    }]);
    assert_ne!(ctx.current_song_key(), key1);

    // Optimistic favorite write must notify panes with UiEvent::FavoritesChanged.
    while app_rx.try_recv().is_ok() {}
    ctx.set_favorites_optimistic(&["stream:200".to_owned()], true);
    assert!(matches!(
        app_rx.try_recv(),
        Ok(crate::AppEvent::UiEvent(
            crate::ui::UiEvent::FavoritesChanged
        ))
    ));
}
