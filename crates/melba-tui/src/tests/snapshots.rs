//! Full-`Ui` render snapshots on ratatui's `TestBackend` with deterministic
//! invented data (no fixture demo songs, no wall-clock values). Rewrite with
//! `MELBA_TUI_UPDATE_SNAPSHOTS=1 cargo test snapshots`; otherwise the first
//! differing row fails the test with a readable diff.

use std::{collections::HashMap, path::PathBuf, time::Duration};

use chrono::{DateTime, TimeZone, Utc};
use rstest::rstest;

use crate::{
    ctx::Ctx,
    model::{MetadataTag, Song, State, Status},
    tests::fixtures::{ctx, terminal},
    ui::{
        Ui, UiAppEvent,
        modals::{
            confirm_modal::{Action, ConfirmModal},
            keybinds::KeybindsModal,
        },
    },
};

#[allow(clippy::unwrap_used)]
fn fixed_last_modified() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2024, 5, 5, 5, 5, 5).unwrap()
}

fn invented_song(id: u32, title: &str, artist: &str, album: &str, track: &str) -> Song {
    let metadata: HashMap<String, MetadataTag> = [
        ("title", title),
        ("artist", artist),
        ("album", album),
        ("track", track),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), MetadataTag::Single(v.to_owned())))
    .collect();

    Song {
        id,
        file: format!("library/{artist}/{album}/{track} - {title}.flac"),
        duration: Some(Duration::from_secs(180 + u64::from(id) * 30)),
        metadata,
        last_modified: fixed_last_modified(),
        added: Some(fixed_last_modified()),
    }
}

fn invented_queue() -> Vec<Song> {
    vec![
        invented_song(11, "Aurora Lines", "Cassia", "Northern Fields", "01"),
        invented_song(12, "Meadow Static", "Cassia", "Northern Fields", "02"),
        invented_song(13, "Copper Veins", "The Quiet Meridian", "Low Tide", "03"),
        invented_song(14, "Glass Meridian", "The Quiet Meridian", "Low Tide", "04"),
        invented_song(
            15,
            "Paper Satellites",
            "Vesper Alder",
            "Late Arrivals",
            "05",
        ),
    ]
}

fn fixed_status() -> Status {
    Status {
        volume: crate::model::Volume::new(42),
        state: State::Play,
        elapsed: Duration::from_secs(73),
        duration: Duration::from_secs(210),
        playlistlength: 5,
        song: Some(0),
        songid: Some(11),
        ..Status::default()
    }
}

pub(crate) fn seeded_ctx(mut ctx: Ctx) -> Ctx {
    ctx.active_tab = ctx
        .config
        .tabs
        .names
        .first()
        .expect("a default tab")
        .clone();
    ctx.set_queue(invented_queue());
    ctx.status = fixed_status();
    ctx.current_song = ctx.queue.first().cloned();
    ctx
}

fn buffer_lines(terminal: &ratatui::Terminal<ratatui::backend::TestBackend>) -> Vec<String> {
    terminal
        .backend()
        .buffer()
        .content()
        .chunks(terminal.backend().buffer().area().width as usize)
        .map(|row| {
            row.iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

fn snapshot_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/tests/snapshots")
        .join(format!("{name}.txt"))
}

#[allow(clippy::unwrap_used)]
fn assert_snapshot(name: &str, actual: &[String]) {
    let path = snapshot_path(name);
    if std::env::var("MELBA_TUI_UPDATE_SNAPSHOTS").is_ok() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, actual.join("\n") + "\n").unwrap();
        return;
    }

    let expected = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!("missing snapshot {path:?}; run with MELBA_TUI_UPDATE_SNAPSHOTS=1")
    });
    let expected_lines: Vec<&str> = expected.lines().collect();

    if expected_lines != actual {
        let first_diff = expected_lines
            .iter()
            .zip(actual.iter())
            .enumerate()
            .find(|(_, (e, a))| e != a)
            .map_or_else(
                || {
                    format!(
                        "line counts differ: expected {} got {}",
                        expected_lines.len(),
                        actual.len()
                    )
                },
                |(i, (e, a))| format!("row {i}: expected {e:?} got {a:?}"),
            );
        panic!("snapshot {name} mismatch: {first_diff}");
    }
}

fn render_ui(
    ui: &mut Ui,
    ctx: &mut Ctx,
    terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>,
) -> Vec<String> {
    let size = terminal.backend().buffer().area();
    ui.before_show(*size, ctx).expect("before_show");
    terminal
        .draw(|frame| ui.render(frame, ctx).expect("render"))
        .expect("draw");
    buffer_lines(terminal)
}

#[rstest]
fn default_tab_120x40(ctx: Ctx, terminal: ratatui::Terminal<ratatui::backend::TestBackend>) {
    let mut ctx = seeded_ctx(ctx);
    let mut terminal = terminal;
    terminal.backend_mut().resize(120, 40);
    let mut ui = Ui::new(&ctx).expect("ui");
    let lines = render_ui(&mut ui, &mut ctx, &mut terminal);
    assert_snapshot("default_tab_120x40", &lines);
}

#[rstest]
fn default_tab_80x24(ctx: Ctx, terminal: ratatui::Terminal<ratatui::backend::TestBackend>) {
    let mut ctx = seeded_ctx(ctx);
    let mut terminal = terminal;
    terminal.backend_mut().resize(80, 24);
    let mut ui = Ui::new(&ctx).expect("ui");
    let lines = render_ui(&mut ui, &mut ctx, &mut terminal);
    assert_snapshot("default_tab_80x24", &lines);
}

#[rstest]
fn keybinds_modal_120x40(ctx: Ctx, terminal: ratatui::Terminal<ratatui::backend::TestBackend>) {
    let mut ctx = seeded_ctx(ctx);
    let mut terminal = terminal;
    terminal.backend_mut().resize(120, 40);
    let mut ui = Ui::new(&ctx).expect("ui");
    ui.on_ui_app_event(
        UiAppEvent::Modal(Box::new(KeybindsModal::new(&mut ctx))),
        &mut ctx,
    )
    .expect("keybinds modal");
    let lines = render_ui(&mut ui, &mut ctx, &mut terminal);
    assert_snapshot("keybinds_modal_120x40", &lines);
}

#[rstest]
fn confirm_clear_modal_120x40(
    ctx: Ctx,
    terminal: ratatui::Terminal<ratatui::backend::TestBackend>,
) {
    let mut ctx = seeded_ctx(ctx);
    let mut terminal = terminal;
    terminal.backend_mut().resize(120, 40);
    let mut ui = Ui::new(&ctx).expect("ui");
    ui.on_ui_app_event(
        UiAppEvent::Modal(Box::new(
            ConfirmModal::builder()
                .ctx(&ctx)
                .message(vec![
                    "Are you sure you want to clear the queue?",
                    "This action cannot be undone.",
                ])
                .action(Action::Single {
                    on_confirm: Box::new(|_ctx| Ok(())),
                    confirm_label: Some("Clear"),
                    cancel_label: None,
                })
                .size((45, 6))
                .build(),
        )),
        &mut ctx,
    )
    .expect("confirm modal");
    let lines = render_ui(&mut ui, &mut ctx, &mut terminal);
    assert_snapshot("confirm_clear_modal_120x40", &lines);
}

#[rstest]
fn tiny_20x5(ctx: Ctx, terminal: ratatui::Terminal<ratatui::backend::TestBackend>) {
    let mut ctx = seeded_ctx(ctx);
    let mut terminal = terminal;
    terminal.backend_mut().resize(20, 5);
    let mut ui = Ui::new(&ctx).expect("ui");
    let lines = render_ui(&mut ui, &mut ctx, &mut terminal);
    assert_snapshot("tiny_20x5", &lines);
}

fn invented_album(
    id: &str,
    name: &str,
    artist: &str,
    year: u16,
    tracks: usize,
) -> crate::model::AlbumSummary {
    crate::model::AlbumSummary {
        id: id.to_owned(),
        name: name.to_owned(),
        artist: artist.to_owned(),
        year: Some(year),
        track_count: tracks,
        catalog_id: Some(id.to_owned()),
        release_kind: None,
    }
}

/// Feed a backend query result to the pane the way the event loop does.
fn deliver(
    ui: &mut Ui,
    ctx: &mut Ctx,
    id: &'static str,
    target: crate::config::tabs::PaneType,
    data: crate::backend::QueryResult,
) {
    ui.on_command_finished(id, Some(target), data, ctx)
        .expect("on_command_finished");
}

#[rstest]
fn artists_drilled_120x40(ctx: Ctx, terminal: ratatui::Terminal<ratatui::backend::TestBackend>) {
    use crate::{
        backend::QueryResult, config::tabs::PaneType, model::ArtistSummary, ui::dirstack::Path,
    };
    let mut ctx = seeded_ctx(ctx);
    ctx.active_tab = "Artists".into();
    let mut terminal = terminal;
    terminal.backend_mut().resize(120, 40);
    let mut ui = Ui::new(&ctx).expect("ui");

    deliver(
        &mut ui,
        &mut ctx,
        "init",
        PaneType::Artists,
        QueryResult::ArtistList {
            data: vec![
                ArtistSummary {
                    id: "ar-1".into(),
                    name: "Cassia".into(),
                    catalog_id: Some("ar-1".into()),
                },
                ArtistSummary {
                    id: "ar-2".into(),
                    name: "The Quiet Meridian".into(),
                    catalog_id: Some("ar-2".into()),
                },
                ArtistSummary {
                    id: "ar-3".into(),
                    name: "Vesper Alder".into(),
                    catalog_id: Some("ar-3".into()),
                },
            ],
            path: None,
        },
    );
    deliver(
        &mut ui,
        &mut ctx,
        "fetch_albums",
        PaneType::Artists,
        QueryResult::AlbumList {
            data: vec![
                invented_album("al-1", "Northern Fields", "Cassia", 2021, 5),
                invented_album("al-2", "Paper Satellites", "Cassia", 2023, 3),
            ],
            path: Some(Path::from("ar-1".to_owned())),
        },
    );
    // Open artist dir, then album dir.
    for _ in 0..2 {
        crate::ui::browser::BrowserPane::open(&mut ui.panes.artists, false, &ctx).expect("open");
    }
    deliver(
        &mut ui,
        &mut ctx,
        "fetch_songs",
        PaneType::Artists,
        QueryResult::SongsList {
            data: invented_queue()[..2].to_vec(),
            path: Some(Path::from("ar-1".to_owned()).join("al-1")),
        },
    );
    crate::ui::browser::BrowserPane::open(&mut ui.panes.artists, false, &ctx).expect("enter album");

    let lines = render_ui(&mut ui, &mut ctx, &mut terminal);
    assert_snapshot("artists_drilled_120x40", &lines);
}

#[rstest]
fn search_results_120x40(ctx: Ctx, terminal: ratatui::Terminal<ratatui::backend::TestBackend>) {
    use crate::{
        backend::QueryResult,
        config::tabs::PaneType,
        model::{SearchKind, SearchResults, SearchScope},
    };
    let mut ctx = seeded_ctx(ctx);
    ctx.active_tab = "Search".into();
    let mut terminal = terminal;
    terminal.backend_mut().resize(120, 40);
    let mut ui = Ui::new(&ctx).expect("ui");

    ui.panes.search.set_query_for_test("aurora", &ctx);
    ui.panes
        .search
        .set_filters_for_test(SearchScope::Library, SearchKind::Songs);
    deliver(
        &mut ui,
        &mut ctx,
        "search",
        PaneType::Search,
        QueryResult::SearchList(Box::new(SearchResults {
            songs: invented_queue()[..3].to_vec(),
            ..Default::default()
        })),
    );

    let lines = render_ui(&mut ui, &mut ctx, &mut terminal);
    assert_snapshot("search_results_120x40", &lines);
}

#[rstest]
#[allow(clippy::unwrap_used)]
fn lyrics_synced_80x20(ctx: Ctx, terminal: ratatui::Terminal<ratatui::backend::TestBackend>) {
    use crate::{
        backend::QueryResult,
        model::{LyricLine, Lyrics},
        ui::panes::{
            Pane,
            lyrics::{LYRICS, LyricsPane},
        },
    };
    let mut ctx = seeded_ctx(ctx);
    ctx.status.elapsed = Duration::from_millis(4_500);
    let mut terminal = terminal;
    terminal.backend_mut().resize(80, 20);

    let lyrics = Lyrics {
        synced: true,
        instrumental: false,
        lines: vec![
            LyricLine {
                at_ms: Some(0),
                text: "quiet static on the morning line".to_owned(),
            },
            LyricLine {
                at_ms: Some(4_000),
                text: "copper wires bend beneath the frost".to_owned(),
            },
            LyricLine {
                at_ms: Some(8_000),
                text: "a lantern flickers out at sea".to_owned(),
            },
        ],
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
    .expect("lyrics query");

    terminal
        .draw(|frame| pane.render(frame, frame.area(), &ctx).expect("render"))
        .expect("draw");
    assert_snapshot("lyrics_synced_80x20", &buffer_lines(&terminal));
}

#[rstest]
#[allow(clippy::unwrap_used, clippy::used_underscore_binding)]
fn block_art_40x20(ctx: Ctx, _terminal: ratatui::Terminal<ratatui::backend::TestBackend>) {
    use crate::{
        backend::Backend as _,
        config::{
            Size,
            album_art::{HorizontalAlign, VerticalAlign},
        },
        ui::image::{Backend as _, block::Block},
    };
    // Deterministic ansi256 path regardless of the host's COLORTERM.
    unsafe { std::env::set_var("COLORTERM", "") };
    let ctx = ctx;

    let mut fixture = crate::backend::Fixture::default();
    let song = fixture
        .playlist_info()
        .unwrap()
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let png = crate::backend::Backend::album_art(&mut fixture, &song)
        .unwrap()
        .unwrap();

    let data = Block::create_data(
        &png,
        ratatui::layout::Rect::new(0, 0, 40, 20),
        Size::default(),
        HorizontalAlign::Center,
        VerticalAlign::Center,
    )
    .expect("encode");
    let mut buf = Vec::new();
    Block.display(&mut buf, data, &ctx).expect("display");

    // Escape the ANSI bytes so the snapshot stays a readable text diff.
    let text = String::from_utf8_lossy(&buf)
        .replace('\x1b', "<ESC>")
        .lines()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert_snapshot("block_art_40x20", &text);
}

#[rstest]
fn home_root_120x40(ctx: Ctx, terminal: ratatui::Terminal<ratatui::backend::TestBackend>) {
    let mut ctx = seeded_ctx(ctx);
    ctx.active_tab = "Home".into();
    let mut terminal = terminal;
    terminal.backend_mut().resize(120, 40);
    let mut ui = Ui::new(&ctx).expect("ui");
    let lines = render_ui(&mut ui, &mut ctx, &mut terminal);
    assert_snapshot("home_root_120x40", &lines);
}

#[rstest]
fn home_drilled_120x40(ctx: Ctx, terminal: ratatui::Terminal<ratatui::backend::TestBackend>) {
    use crate::{backend::QueryResult, config::tabs::PaneType, ui::dirstack::Path};
    let mut ctx = seeded_ctx(ctx);
    ctx.active_tab = "Home".into();
    let mut terminal = terminal;
    terminal.backend_mut().resize(120, 40);
    let mut ui = Ui::new(&ctx).expect("ui");
    ui.before_show(*terminal.backend().buffer().area(), &mut ctx)
        .expect("before_show");

    deliver(
        &mut ui,
        &mut ctx,
        "home_fetch_songs",
        PaneType::Home,
        QueryResult::SongsList {
            data: invented_queue()[..3].to_vec(),
            path: Some(Path::from("liked".to_owned())),
        },
    );
    crate::ui::browser::BrowserPane::open(&mut ui.panes.home, false, &ctx).expect("open section");

    let lines = render_ui(&mut ui, &mut ctx, &mut terminal);
    assert_snapshot("home_drilled_120x40", &lines);
}

#[rstest]
fn queue_tab_120x40(ctx: Ctx, terminal: ratatui::Terminal<ratatui::backend::TestBackend>) {
    let mut ctx = seeded_ctx(ctx);
    ctx.active_tab = "Queue".into();
    // Mark one queue song favorite so the first column shows the heart.
    ctx.set_favorites_optimistic(std::slice::from_ref(&ctx.queue[0].file), true);
    let mut terminal = terminal;
    terminal.backend_mut().resize(120, 40);
    let mut ui = Ui::new(&ctx).expect("ui");
    let lines = render_ui(&mut ui, &mut ctx, &mut terminal);
    assert_snapshot("queue_tab_120x40", &lines);
}
