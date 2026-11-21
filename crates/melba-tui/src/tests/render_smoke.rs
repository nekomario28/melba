//! Headless render smoke test: the default-config layout + every default tab
//! render through `TabScreen`/`SizedPaneOrSplit` + `PaneContainer` on
//! ratatui's `TestBackend` without panicking, including degenerate sizes and
//! unported pane types (`EmptyPane` fallback). Mirrors `Ui::render`'s
//! dispatch (`TabContent` -> active tab screen), which lands with `Ui` in tranche 3b.

use std::{collections::HashMap, time::Duration};

use rstest::rstest;

use crate::{
    ctx::Ctx,
    model::{Song, State, Status},
    tests::fixtures::ctx,
    ui::{
        panes::{Pane as _, PaneContainer, Panes, pane_call},
        tab_screen::TabScreen,
    },
};

fn buffer_text(terminal: &ratatui::Terminal<ratatui::backend::TestBackend>) -> String {
    terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect()
}

#[rstest]
#[allow(clippy::unwrap_used)]
fn renders_all_default_tabs(mut ctx: Ctx) {
    let song = Song {
        id: 0,
        file: "smoke.mp3".to_owned(),
        duration: Some(Duration::from_secs(123)),
        metadata: HashMap::from([
            ("title".to_string(), "Smoke Title".into()),
            ("artist".to_string(), "Smoke Artist".into()),
        ]),
        last_modified: chrono::Utc::now(),
        added: None,
    };
    ctx.status = Status {
        state: State::Play,
        elapsed: Duration::from_secs(20),
        duration: Duration::from_secs(123),
        song: Some(0),
        songid: Some(0),
        ..Default::default()
    };
    ctx.current_song = Some(song.clone());
    ctx.queue = vec![song];

    let mut panes = PaneContainer::new(&ctx).unwrap();
    let names = ctx.config.tabs.names.clone();

    for (width, height) in [(100u16, 30u16), (40, 10), (1, 1)] {
        let backend = ratatui::backend::TestBackend::new(width, height);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        let mut all_text = String::new();

        for name in &names {
            ctx.active_tab = name.clone();
            let mut screen = TabScreen::new(ctx.config.tabs.tabs[name].panes.clone()).unwrap();
            let layout = ctx.config.theme.layout.clone();
            terminal
                .draw(|frame| {
                    let area = frame.area();
                    layout
                        .for_each_pane_custom_data(
                            area,
                            frame,
                            &mut |pane, pane_area, block, block_area, _bg, frame| {
                                match panes.get_mut(&pane.pane, &ctx)? {
                                    Panes::TabContent => {
                                        screen.render(&mut panes, frame, pane_area, &ctx)?;
                                    }
                                    mut instance => {
                                        pane_call!(instance, render(frame, pane_area, &ctx))?;
                                    }
                                }
                                frame.render_widget(block, block_area);
                                Ok(())
                            },
                            &mut |block, block_area, _bg, frame| {
                                frame.render_widget(block, block_area);
                                Ok(())
                            },
                            &ctx,
                        )
                        .unwrap();
                })
                .unwrap();
            all_text.push_str(&buffer_text(&terminal));
        }

        if (width, height) == (100, 30) {
            assert!(
                all_text.contains("Smoke Title"),
                "no rendered layout showed the current song title"
            );
            for name in &names {
                assert!(
                    all_text.contains(name.as_ref()),
                    "tab name {name} missing from tabs pane"
                );
            }
        }
    }
}
