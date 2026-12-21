//! Tranche 4c behavior tests: synced/unsynced/instrumental lyrics, album-art
//! encoders, the image worker, and the `artists` config wiring.
#![allow(clippy::unwrap_used)]

use std::{sync::Arc, time::Duration};

use crossbeam::channel::{Receiver, Sender};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use rstest::rstest;

use crate::{
    AppEvent,
    backend::{Backend, Fixture, QueryResult},
    config::{
        Config,
        album_art::{HorizontalAlign, VerticalAlign},
        artists::{AlbumDisplayMode, AlbumSortMode},
        keys::actions::CommonAction,
        tabs::PaneType,
    },
    model::{AlbumSummary, LyricLine, Lyrics, State},
    shared::events::{ClientRequest, WorkDone, WorkRequest},
    tests::fixtures::{app_event_channel, client_request_channel, ctx, work_request_channel},
    ui::{
        UiEvent,
        image::{
            Backend as ImageBackend, block::Block, iterm2::Iterm2, kitty::Kitty, sixel::Sixel,
        },
        panes::{
            Pane,
            album_art::AlbumArtPane,
            lyrics::{LYRICS, LyricsPane},
            tag_browser::TagBrowserPane,
        },
    },
};

fn line(at_ms: Option<u32>, text: &str) -> LyricLine {
    LyricLine {
        at_ms,
        text: text.to_owned(),
    }
}

fn synced_lyrics() -> Lyrics {
    Lyrics {
        synced: true,
        instrumental: false,
        lines: vec![
            line(Some(2_000), "first invented line"),
            line(Some(4_000), "second invented line"),
            line(Some(6_000), "third invented line"),
        ],
    }
}

#[test]
fn active_line_boundaries() {
    let l = synced_lyrics();
    assert_eq!(l.active_line(1_000), None, "before the first line");
    assert_eq!(l.active_line(2_000), Some(0), "exactly at a line start");
    assert_eq!(l.active_line(3_999), Some(0));
    assert_eq!(l.active_line(4_000), Some(1));
    assert_eq!(l.active_line(60_000), Some(2), "after the last line");

    let unsynced = Lyrics {
        synced: false,
        ..synced_lyrics()
    };
    assert_eq!(unsynced.active_line(4_000), None);
}

fn render_pane(
    pane: &mut impl Pane,
    ctx: &crate::ctx::Ctx,
    width: u16,
    height: u16,
) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| pane.render(frame, frame.area(), ctx).unwrap())
        .unwrap();
    terminal
        .backend()
        .buffer()
        .content()
        .chunks(width as usize)
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
        .collect()
}

#[rstest]
fn synced_lyrics_center_current_line(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) {
    let mut ctx = ctx(
        app_event_channel,
        work_request_channel,
        client_request_channel,
    );
    ctx.status.state = State::Play;
    ctx.status.elapsed = Duration::from_millis(4_500);

    let mut pane = LyricsPane::new(&ctx);
    pane.on_query_finished(
        LYRICS,
        QueryResult::Lyrics {
            uri: String::new(),
            lyrics: Some(synced_lyrics()),
        },
        true,
        &ctx,
    )
    .unwrap();

    let rows = render_pane(&mut pane, &ctx, 80, 20);
    let middle = (20 - 1) / 2;
    assert!(
        rows[middle].contains("second invented line"),
        "current line should be centered on the middle row, got {rows:?}"
    );
    assert!(rows[middle - 1].contains("first invented line"));
    assert!(rows[middle + 1].contains("third invented line"));
}

#[rstest]
fn clicking_synced_lyric_seeks_with_millisecond_precision(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) {
    let client_rx = client_request_channel.1.clone();
    let mut ctx = ctx(
        app_event_channel,
        work_request_channel,
        client_request_channel,
    );
    ctx.status.state = State::Play;
    ctx.status.duration = Duration::from_secs(120);
    ctx.status.elapsed = Duration::from_millis(44_800);

    let sub_second_lyrics = Lyrics {
        synced: true,
        instrumental: false,
        lines: vec![
            line(Some(42_200), "previous line"),
            line(Some(45_650), "clicked sub-second line"),
            line(Some(49_100), "following line"),
        ],
    };

    let mut pane = LyricsPane::new(&ctx);
    pane.on_query_finished(
        LYRICS,
        QueryResult::Lyrics {
            uri: String::new(),
            lyrics: Some(sub_second_lyrics),
        },
        true,
        &ctx,
    )
    .unwrap();

    let rows = render_pane(&mut pane, &ctx, 80, 5);
    let middle = (5 - 1) / 2;
    assert!(rows[middle].contains("previous line"));
    assert!(rows[middle + 1].contains("clicked sub-second line"));

    // Click the sub-second line directly below the active row.
    pane.handle_mouse_event(
        crate::shared::mouse_event::MouseEvent {
            x: 10,
            y: (middle + 1) as u16,
            kind: crate::shared::mouse_event::MouseEventKind::LeftClick,
        },
        &ctx,
    )
    .unwrap();

    // Optimistic render must immediately center the clicked line.
    let rows_after = render_pane(&mut pane, &ctx, 80, 5);
    assert!(
        rows_after[middle].contains("clicked sub-second line"),
        "clicked lyric should immediately become active, got {rows_after:?}"
    );

    // Execute the queued backend command against a Fixture and verify exact
    // millisecond seek (45_650ms), NOT integer-second truncated 45_000ms.
    let mut fixture = crate::backend::Fixture::default();
    fixture.pause(true).unwrap();
    while let Ok(req) = client_rx.try_recv() {
        if let crate::backend::BackendRequest::Command(cmd) = req {
            (cmd.callback)(&mut fixture).unwrap();
        }
    }
    assert_eq!(
        fixture.get_status().unwrap().elapsed,
        Duration::from_millis(45_650)
    );
}

#[rstest]
fn unsynced_lyrics_render_and_scroll(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) {
    let ctx = ctx(
        app_event_channel,
        work_request_channel,
        client_request_channel,
    );
    let lyrics = Lyrics {
        synced: false,
        instrumental: false,
        lines: (0..30)
            .map(|i| line(None, &format!("plain line {i}")))
            .collect(),
    };

    let mut pane = LyricsPane::new(&ctx);
    pane.on_query_finished(
        LYRICS,
        QueryResult::Lyrics {
            uri: String::new(),
            lyrics: Some(lyrics),
        },
        true,
        &ctx,
    )
    .unwrap();

    let rows = render_pane(&mut pane, &ctx, 80, 20);
    assert!(rows[0].contains("plain line 0"));

    let mut ctx = ctx;
    let mut down: crate::shared::keys::ActionEvent =
        Arc::new(vec![CommonAction::Down.into()]).into();
    pane.handle_action(&mut down, &mut ctx).unwrap();
    let rows = render_pane(&mut pane, &ctx, 80, 20);
    assert!(
        rows[0].contains("plain line 1"),
        "scroll should move content, got {rows:?}"
    );
}

#[rstest]
fn instrumental_and_missing_lyrics_render(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) {
    let ctx = ctx(
        app_event_channel,
        work_request_channel,
        client_request_channel,
    );
    let mut pane = LyricsPane::new(&ctx);

    let instrumental = Lyrics {
        synced: false,
        instrumental: true,
        lines: Vec::new(),
    };
    pane.on_query_finished(
        LYRICS,
        QueryResult::Lyrics {
            uri: String::new(),
            lyrics: Some(instrumental),
        },
        true,
        &ctx,
    )
    .unwrap();
    let rows = render_pane(&mut pane, &ctx, 80, 20);
    let middle = (20 - 1) / 2;
    assert!(rows[middle].contains("Instrumental"), "got {rows:?}");

    pane.on_query_finished(
        LYRICS,
        QueryResult::Lyrics {
            uri: String::new(),
            lyrics: None,
        },
        true,
        &ctx,
    )
    .unwrap();
    let rows = render_pane(&mut pane, &ctx, 80, 20);
    assert!(
        rows.iter().all(|r| r.trim().is_empty()),
        "empty state should be blank, got {rows:?}"
    );
}

#[rstest]
fn song_changed_replaces_in_flight_lyrics_query(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) {
    let mut ctx = ctx(
        app_event_channel,
        work_request_channel,
        client_request_channel.clone(),
    );
    ctx.status.state = State::Play;
    ctx.current_song = Fixture::default()
        .playlist_info()
        .unwrap()
        .unwrap()
        .into_iter()
        .next();

    let pane = LyricsPane::new(&ctx);
    let rx = client_request_channel.1;

    let mut ev = UiEvent::SongChanged;
    let mut pane = pane;
    pane.on_event(&mut ev, true, &ctx).unwrap();
    pane.on_event(&mut ev, true, &ctx).unwrap();

    let mut queries = 0;
    while let Ok(ClientRequest::Query(q)) = rx.try_recv() {
        assert_eq!(q.id, LYRICS);
        assert_eq!(q.replace_id, Some(LYRICS));
        assert_eq!(q.target, Some(PaneType::Lyrics));
        queries += 1;
    }
    assert_eq!(queries, 2);
}

// --- album art ---

fn fixture_png() -> Vec<u8> {
    let mut fixture = Fixture::default();
    let song = fixture
        .playlist_info()
        .unwrap()
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    fixture.album_art(&song).unwrap().unwrap()
}

fn tiny_ctx(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) -> crate::ctx::Ctx {
    let mut ctx = ctx(
        app_event_channel,
        work_request_channel,
        client_request_channel,
    );
    ctx.config = Arc::new(Config::default());
    ctx
}

fn max_size() -> crate::config::Size {
    crate::config::Size {
        width: 1200,
        height: 1200,
    }
}

#[rstest]
fn kitty_encoder_wraps_kitty_escapes(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) {
    let ctx = tiny_ctx(
        app_event_channel,
        work_request_channel,
        client_request_channel,
    );
    let data = Kitty::create_data(
        &fixture_png(),
        ratatui::layout::Rect::new(0, 0, 10, 10),
        max_size(),
        HorizontalAlign::default(),
        VerticalAlign::default(),
    )
    .unwrap();
    let mut buf = Vec::new();
    Kitty.display(&mut buf, data, &ctx).unwrap();
    if !*crate::tmux::IS_TMUX {
        assert!(
            buf.starts_with(b"\x1b_G"),
            "kitty output should start with the _G escape"
        );
    }
    assert!(buf.windows(2).any(|w| w == b"_G"));
}

#[rstest]
fn sixel_encoder_wraps_dcs_escapes(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) {
    let ctx = tiny_ctx(
        app_event_channel,
        work_request_channel,
        client_request_channel,
    );
    let data = Sixel::create_data(
        &fixture_png(),
        ratatui::layout::Rect::new(0, 0, 10, 10),
        max_size(),
        HorizontalAlign::default(),
        VerticalAlign::default(),
    )
    .unwrap();
    let mut buf = Vec::new();
    Sixel.display(&mut buf, data, &ctx).unwrap();
    if !*crate::tmux::IS_TMUX {
        assert!(
            buf.windows(2).any(|w| w == b"\x1bP"),
            "sixel output should contain the DCS escape"
        );
        assert!(
            buf.windows(2).any(|w| w == b"\x1b\\"),
            "sixel output should contain the ST terminator"
        );
    }
    assert_ne!(buf, Vec::<u8>::new());
}

#[rstest]
fn iterm2_encoder_wraps_1337_escapes(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) {
    let ctx = tiny_ctx(
        app_event_channel,
        work_request_channel,
        client_request_channel,
    );
    let data = Iterm2::create_data(
        &fixture_png(),
        ratatui::layout::Rect::new(0, 0, 10, 10),
        max_size(),
        HorizontalAlign::default(),
        VerticalAlign::default(),
    )
    .unwrap();
    let mut buf = Vec::new();
    Iterm2.display(&mut buf, data, &ctx).unwrap();
    if !*crate::tmux::IS_TMUX {
        assert!(
            buf.windows(11).any(|w| w == b"\x1b]1337;File"),
            "iterm2 output should contain the 1337 File escape"
        );
        assert!(
            buf.windows(2).any(|w| w == b"\x1b\\"),
            "iterm2 output should contain the ST terminator"
        );
    }
}

#[rstest]
fn encoders_do_not_panic_on_degenerate_areas(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) {
    let _ctx = tiny_ctx(
        app_event_channel,
        work_request_channel,
        client_request_channel,
    );
    let png = fixture_png();
    for area in [
        ratatui::layout::Rect::new(0, 0, 0, 0),
        ratatui::layout::Rect::new(0, 0, 1, 1),
    ] {
        let _ = Block::create_data(
            &png,
            area,
            max_size(),
            HorizontalAlign::default(),
            VerticalAlign::default(),
        );
        let _ = Kitty::create_data(
            &png,
            area,
            max_size(),
            HorizontalAlign::default(),
            VerticalAlign::default(),
        );
        let _ = Sixel::create_data(
            &png,
            area,
            max_size(),
            HorizontalAlign::default(),
            VerticalAlign::default(),
        );
        let _ = Iterm2::create_data(
            &png,
            area,
            max_size(),
            HorizontalAlign::default(),
            VerticalAlign::default(),
        );
    }
}

#[test]
fn image_worker_roundtrip() {
    let (work_tx, work_rx) = crossbeam::channel::unbounded::<WorkRequest>();
    let (event_tx, event_rx) = crossbeam::channel::unbounded::<AppEvent>();
    let handle = crate::core::image_worker::init(work_rx, event_tx).unwrap();

    work_tx
        .send(WorkRequest::ResizeImage(Box::new(|| {
            Ok(crate::ui::image::facade::EncodeData::Empty)
        })))
        .unwrap();

    match event_rx.recv_timeout(Duration::from_secs(5)).unwrap() {
        AppEvent::WorkDone(Ok(WorkDone::ImageResized { data })) => {
            assert!(data.is_ok());
        }
        other => panic!("expected ImageResized, got {other:?}"),
    }
    drop(work_tx);
    handle.join().unwrap();
}

#[rstest]
fn album_art_pane_queries_art_on_before_show(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) {
    let rx = client_request_channel.1.clone();
    let mut ctx = ctx(
        app_event_channel,
        work_request_channel,
        client_request_channel,
    );
    ctx.status.state = State::Play;
    ctx.current_song = Fixture::default()
        .playlist_info()
        .unwrap()
        .unwrap()
        .into_iter()
        .next();
    let mut pane = AlbumArtPane::new(&ctx);

    pane.before_show(&ctx).unwrap();
    match rx.recv_timeout(Duration::from_millis(100)).unwrap() {
        ClientRequest::Query(q) => {
            assert_eq!(q.id, "album_art");
            assert_eq!(q.replace_id, Some("album_art"));
            assert_eq!(q.target, Some(PaneType::AlbumArt));
        }
        other => panic!("expected album art query, got {other:?}"),
    }
}

// --- artists config wiring ---

#[rstest]
fn artists_config_sorts_and_formats_album_level(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) {
    use crate::ui::browser::BrowserPane;
    let mut ctx = ctx(
        app_event_channel,
        work_request_channel,
        client_request_channel,
    );
    let mut config = Config::default();
    config.artists.album_sort_by = AlbumSortMode::Name;
    config.artists.album_display_mode = AlbumDisplayMode::NameOnly;
    ctx.config = Arc::new(config);

    let mut pane = TagBrowserPane::new(
        crate::ui::panes::tag_browser::LibraryKind::Artists,
        PaneType::Artists,
        &ctx,
    );
    let artist = crate::model::ArtistSummary {
        id: "a-1".to_owned(),
        name: "Test Artist".to_owned(),
        catalog_id: Some("a-1".to_owned()),
    };
    pane.on_query_finished(
        "init",
        QueryResult::ArtistList {
            data: vec![artist],
            path: None,
        },
        true,
        &ctx,
    )
    .unwrap();

    let albums = vec![
        AlbumSummary {
            id: "al-1".to_owned(),
            name: "Zebra".to_owned(),
            artist: "Test Artist".to_owned(),
            year: Some(2020),
            track_count: 4,
            catalog_id: Some("al-1".to_owned()),
            release_kind: None,
        },
        AlbumSummary {
            id: "al-2".to_owned(),
            name: "Apple".to_owned(),
            artist: "Test Artist".to_owned(),
            year: Some(2019),
            track_count: 4,
            catalog_id: Some("al-2".to_owned()),
            release_kind: None,
        },
    ];
    pane.on_query_finished(
        "fetch_albums",
        QueryResult::AlbumList {
            data: albums,
            path: Some(crate::ui::dirstack::Path::new().join("a-1")),
        },
        true,
        &ctx,
    )
    .unwrap();

    let album_dir_path = crate::ui::dirstack::Path::new().join("a-1");
    let names: Vec<String> = pane
        .stack()
        .get(&album_dir_path)
        .expect("album dir")
        .items
        .iter()
        .map(|item| match item {
            crate::ui::dir_or_song::DirOrSong::Dir { display_name, .. } => {
                display_name.clone().unwrap_or_default()
            }
            crate::ui::dir_or_song::DirOrSong::Song(s) => s.file.clone(),
        })
        .collect();
    // Name sort -> Apple first; NameOnly display -> no year suffix.
    assert_eq!(names, vec!["Apple".to_string(), "Zebra".to_string()]);
}

#[rstest]
fn stale_lyrics_response_is_dropped_and_current_response_triggers_render(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) {
    let app_rx = app_event_channel.1.clone();
    let mut ctx = ctx(
        app_event_channel,
        work_request_channel,
        client_request_channel,
    );
    ctx.status.state = State::Play;
    ctx.status.elapsed = Duration::from_millis(500);
    ctx.set_current_song(Some(crate::model::Song {
        id: 1,
        file: "stream:track-b".to_owned(),
        ..Default::default()
    }));

    let mut pane = LyricsPane::new(&ctx);
    let track_b_lyrics = Lyrics {
        synced: true,
        instrumental: false,
        lines: vec![line(Some(0), "track B active line")],
    };
    pane.on_query_finished(
        LYRICS,
        QueryResult::Lyrics {
            uri: "stream:track-b".to_owned(),
            lyrics: Some(track_b_lyrics),
        },
        true,
        &ctx,
    )
    .unwrap();
    // Accepting lyrics must request a render immediately.
    assert!(
        matches!(app_rx.try_recv(), Ok(AppEvent::RequestRender)),
        "lyrics arrival must request a UI render"
    );

    // Out-of-order slow response for the previous track must be dropped.
    let stale_a_lyrics = Lyrics {
        synced: true,
        instrumental: false,
        lines: vec![line(Some(0), "stale track A line")],
    };
    pane.on_query_finished(
        LYRICS,
        QueryResult::Lyrics {
            uri: "stream:track-a".to_owned(),
            lyrics: Some(stale_a_lyrics),
        },
        true,
        &ctx,
    )
    .unwrap();

    let rows = render_pane(&mut pane, &ctx, 60, 5);
    let middle = (5 - 1) / 2;
    assert!(
        rows[middle].contains("track B active line"),
        "stale track-a response must not overwrite track-b lyrics, got {rows:?}"
    );
    assert!(
        !rows.iter().any(|r| r.contains("stale track A line")),
        "stale track-a text must never render, got {rows:?}"
    );
}

#[rstest]
fn album_art_drops_stale_response_and_refreshes_on_artwork_changed(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) {
    use crate::{
        shared::album_art::ALBUM_ART,
        ui::{UiEvent, panes::album_art::AlbumArtPane},
    };

    let work_rx = work_request_channel.1.clone();
    let client_rx = client_request_channel.1.clone();
    let mut ctx = ctx(
        app_event_channel,
        work_request_channel,
        client_request_channel,
    );
    let mut cfg = (*ctx.config).clone();
    cfg.album_art.method = crate::config::album_art::ImageMethod::Block;
    ctx.config = Arc::new(cfg);
    ctx.status.state = State::Play;
    ctx.set_current_song(Some(crate::model::Song {
        id: 0,
        file: "stream:track-1".to_owned(),
        ..Default::default()
    }));

    let mut pane = AlbumArtPane::new(&ctx);
    pane.calculate_areas(ratatui::prelude::Rect::new(0, 0, 20, 10), &ctx)
        .unwrap();
    pane.before_show(&ctx).unwrap();
    // Drain initial fetch (no art_url yet).
    assert!(client_rx.try_recv().is_ok());

    // A stale AlbumArt response for a different URI must be ignored (no ResizeImage).
    pane.on_query_finished(
        ALBUM_ART,
        QueryResult::AlbumArt {
            uri: "stream:other-track".to_owned(),
            data: Some(vec![1, 2, 3, 4]),
        },
        true,
        &ctx,
    )
    .unwrap();
    assert!(
        work_rx.try_recv().is_err(),
        "stale album art response must not trigger image encode"
    );

    // Late-arriving art_url for the SAME track URI + UiEvent::ArtworkChanged
    // must trigger a fresh fetch instead of being deduplicated away.
    let mut hydrated = crate::model::Song {
        id: 0,
        file: "stream:track-1".to_owned(),
        ..Default::default()
    };
    hydrated.metadata.insert(
        "art_url".to_owned(),
        "https://example.invalid/cover.jpg".to_owned().into(),
    );
    ctx.set_current_song(Some(hydrated));
    pane.on_event(&mut UiEvent::ArtworkChanged, true, &ctx)
        .unwrap();
    assert!(
        client_rx.try_recv().is_ok(),
        "ArtworkChanged with new art_url on the same track must re-fetch cover"
    );

    // When hidden, SongChanged clears cached key so returning re-fetches even
    // for the same URI.
    pane.on_event(&mut UiEvent::SongChanged, false, &ctx)
        .unwrap();
    pane.before_show(&ctx).unwrap();
    assert!(
        client_rx.try_recv().is_ok(),
        "hidden SongChanged must invalidate cached art key for next before_show"
    );

    // AlbumArtFailed for the current URI must clear last_art_key so the next
    // before_show retries fetching instead of staying stuck on stale artwork.
    pane.on_query_finished(
        ALBUM_ART,
        QueryResult::AlbumArtFailed {
            uri: "stream:track-1".to_owned(),
        },
        true,
        &ctx,
    )
    .unwrap();
    pane.before_show(&ctx).unwrap();
    assert!(
        client_rx.try_recv().is_ok(),
        "AlbumArtFailed must reset cached art key so subsequent show retries"
    );
}

#[test]
fn sixel_encoder_handles_all_256_colors_in_one_band() {
    use image::{DynamicImage, Rgba, RgbaImage};
    // 256 distinct colors across a single 6-row band exercises slot 255.
    let mut img = RgbaImage::new(256, 6);
    for x in 0..256u32 {
        let px = Rgba([(x * 7) as u8, (x * 13) as u8, (x * 29) as u8, 255]);
        for y in 0..6u32 {
            img.put_pixel(x, y, px);
        }
    }
    let mut png = Vec::new();
    DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let encoded = Sixel::create_data(
        &png,
        ratatui::prelude::Rect::new(0, 0, 32, 6),
        crate::config::Size {
            width: 256,
            height: 6,
        },
        HorizontalAlign::default(),
        VerticalAlign::default(),
    )
    .unwrap();
    let mut out = Vec::new();
    let app_ch = crossbeam::channel::unbounded();
    let work_ch = crossbeam::channel::unbounded();
    let client_ch = crossbeam::channel::unbounded();
    let ctx = ctx(app_ch, work_ch, client_ch);
    Sixel.display(&mut out, encoded, &ctx).unwrap();
    assert!(out.windows(2).any(|w| w == b"\x1bP"));
    assert!(out.windows(2).any(|w| w == b"\x1b\\"));
}

#[test]
fn kitty_placeholder_grid_clamps_oversized_areas_without_panicking() {
    let mut out = Vec::new();
    crate::ui::image::kitty::create_unicode_placeholder_grid(
        &mut out,
        None,
        ratatui::prelude::Rect::new(0, 0, 400, 400),
    )
    .unwrap();
    assert_ne!(out.len(), 0);
}
