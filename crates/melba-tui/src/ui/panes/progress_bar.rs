// Derived from rmpc rmpc/src/ui/panes/progress_bar.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: `MpdClient`/`State`/`ValueChange` -> `crate::model`.
use std::time::Duration;

use crate::model::State;
use anyhow::Result;
use ratatui::{Frame, prelude::Rect, widgets::Paragraph};

use super::Pane;
use crate::{
    ctx::Ctx,
    shared::{
        keys::ActionEvent,
        mouse_event::{MouseEvent, MouseEventKind},
    },
    ui::widgets::progress_bar::ProgressBar,
};

#[derive(Debug)]
pub struct ProgressBarPane {
    area: Rect,
}

impl ProgressBarPane {
    pub fn new() -> Self {
        Self {
            area: Rect::default(),
        }
    }
}

impl Pane for ProgressBarPane {
    fn render(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx) -> anyhow::Result<()> {
        self.area = area;

        match ctx.messages.last() {
            Some(status) if status.created.elapsed() < status.timeout => {
                let status_bar = Paragraph::new(status.message.clone())
                    .alignment(ratatui::prelude::Alignment::Center)
                    .style(status.level.into_style(&ctx.config.theme.level_styles));
                frame.render_widget(status_bar, self.area);
            }
            _ => {
                let bar_cfg = &ctx.config.theme.progress_bar;
                let elapsed = ctx.effective_elapsed();
                let value = if ctx.status.duration == Duration::ZERO {
                    0.0
                } else {
                    (elapsed.as_secs_f32() / ctx.status.duration.as_secs_f32()).clamp(0.0, 1.0)
                };
                let bar = ProgressBar::builder()
                    .elapsed_style(bar_cfg.elapsed_style)
                    .thumb_style(bar_cfg.thumb_style)
                    .track_style(bar_cfg.track_style)
                    .start_char(&bar_cfg.symbols[0])
                    .elapsed_char(&bar_cfg.symbols[1])
                    .thumb_char(&bar_cfg.symbols[2])
                    .track_char(&bar_cfg.symbols[3])
                    .end_char(&bar_cfg.symbols[4])
                    .use_track_when_empty(ctx.config.theme.progress_bar.use_track_when_empty)
                    .value(value)
                    .build();

                frame.render_widget(bar, self.area);
            }
        }

        Ok(())
    }

    fn before_show(&mut self, _ctx: &Ctx) -> Result<()> {
        Ok(())
    }

    fn handle_mouse_event(&mut self, event: MouseEvent, ctx: &Ctx) -> Result<()> {
        let in_bar = match event.kind {
            MouseEventKind::Drag {
                drag_start_position,
            } => self.area.contains(drag_start_position),
            _ => self.area.contains(event.into()),
        };
        if !in_bar {
            return Ok(());
        }

        match event.kind {
            MouseEventKind::LeftClick
            | MouseEventKind::DoubleClick
            | MouseEventKind::Drag { .. }
                if matches!(ctx.status.state, State::Play | State::Pause)
                    && self.area.width > 0
                    && ctx.status.duration > Duration::ZERO =>
            {
                let max_x = self.area.right().saturating_sub(1);
                let clamped_x = event.x.clamp(self.area.x, max_x);
                let denom = f32::from(self.area.width.saturating_sub(1).max(1));
                let ratio =
                    (f32::from(clamped_x.saturating_sub(self.area.x)) / denom).clamp(0.0, 1.0);
                let target = ctx.status.duration.mul_f32(ratio);
                let target_ms = u64::try_from(target.as_millis()).unwrap_or(u64::MAX);
                ctx.seek_optimistic(target);
                ctx.command(move |_, client| {
                    client.seek_current_ms(target_ms)?;
                    Ok(())
                });
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
                if matches!(ctx.status.state, State::Play | State::Pause)
                    && ctx.status.duration > Duration::ZERO =>
            {
                let step = Duration::from_secs(5);
                let cur = ctx.effective_elapsed();
                let target = match event.kind {
                    MouseEventKind::ScrollUp => cur.saturating_add(step).min(ctx.status.duration),
                    _ => cur.saturating_sub(step),
                };
                let target_ms = u64::try_from(target.as_millis()).unwrap_or(u64::MAX);
                ctx.seek_optimistic(target);
                ctx.command(move |_, client| {
                    client.seek_current_ms(target_ms)?;
                    Ok(())
                });
            }
            _ => {}
        }

        Ok(())
    }

    fn handle_action(&mut self, _event: &mut ActionEvent, _ctx: &mut Ctx) -> Result<()> {
        Ok(())
    }
}
