// Derived from rmpc rmpc/src/ui/panes/volume.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: `MpdClient`/`Bound`/`ValueChange` -> `crate::model`.
use crate::model::{Bound, ValueChange};
use anyhow::{Ok, Result};
use ratatui::{Frame, prelude::Rect};

use super::Pane;
use crate::{
    config::tabs::VolumeType,
    ctx::Ctx,
    shared::{
        keys::ActionEvent,
        mouse_event::{MouseEvent, MouseEventKind},
    },
};

#[derive(Debug)]
pub struct VolumePane {
    area: Rect,
    config: VolumeType,
}

impl VolumePane {
    pub fn new(config: VolumeType) -> Self {
        Self {
            area: Rect::default(),
            config,
        }
    }
}

impl Pane for VolumePane {
    fn render(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx) -> anyhow::Result<()> {
        self.area = area;

        match &self.config {
            VolumeType::Slider(config) => {
                if area.height < 1 || area.width < 1 {
                    return Ok(());
                }

                let symbols = &config.symbols;
                let filled_len = (f64::from(area.width - 1) * f64::from(*ctx.status.volume.value())
                    / 100.0)
                    .round() as u16;

                for i in 0..area.width {
                    let style = if i <= filled_len && filled_len > 0 {
                        config.filled_style
                    } else {
                        config.track_style
                    };

                    let (c, style) = if let Some(sym) = &config.symbols.start
                        && i == 0
                    {
                        (sym, style)
                    } else if i < filled_len {
                        (&symbols.filled, style)
                    } else if let Some(sym) = &config.symbols.end
                        && i == area.width - 1
                    {
                        (sym, style)
                    } else if i == filled_len {
                        (&symbols.thumb, config.thumb_style)
                    } else {
                        (&symbols.track, style)
                    };

                    frame.buffer_mut().set_string(area.x + i, area.y, c, style);
                }
            }
            VolumeType::VerticalSlider(config) => {
                if area.height < 1 || area.width < 1 {
                    return Ok(());
                }

                let symbols = &config.symbols;
                let filled_len =
                    (f64::from(area.height - 1) * f64::from(*ctx.status.volume.value()) / 100.0)
                        .round() as u16;

                for i in 0..area.height {
                    let inv_i = area.height - 1 - i;

                    let style = if inv_i <= filled_len && filled_len > 0 {
                        config.filled_style
                    } else {
                        config.track_style
                    };

                    let (c, style) = if let Some(sym) = &config.symbols.start
                        && i == 0
                    {
                        (sym, style)
                    } else if inv_i < filled_len {
                        (&symbols.filled, style)
                    } else if let Some(sym) = &config.symbols.end
                        && i == area.height - 1
                    {
                        (sym, style)
                    } else if inv_i == filled_len {
                        (&symbols.thumb, config.thumb_style)
                    } else {
                        (&symbols.track, style)
                    };

                    frame.buffer_mut().set_string(area.x, area.y + i, c, style);
                }
            }
        }

        Ok(())
    }

    fn before_show(&mut self, _ctx: &Ctx) -> Result<()> {
        Ok(())
    }

    fn handle_mouse_event(&mut self, event: MouseEvent, ctx: &Ctx) -> Result<()> {
        match event.kind {
            MouseEventKind::LeftClick
            | MouseEventKind::DoubleClick
            | MouseEventKind::Drag { .. } => {
                let in_bar = match event.kind {
                    MouseEventKind::Drag {
                        drag_start_position,
                    } => self.area.contains(drag_start_position),
                    _ => self.area.contains(event.into()),
                };
                if !in_bar {
                    return Ok(());
                }
                // Avoid division by zero (if width or height is set to 0)
                match &self.config {
                    VolumeType::Slider(_) if self.area.width == 0 => return Ok(()),
                    VolumeType::VerticalSlider(_) if self.area.height == 0 => return Ok(()),
                    _ => {}
                }

                let volume_ratio = match &self.config {
                    VolumeType::Slider(_) => {
                        let max_x = self.area.right().saturating_sub(1);
                        let x = event.x.clamp(self.area.x, max_x);
                        let denom = f32::from(self.area.width.saturating_sub(1).max(1));
                        f32::from(x.saturating_sub(self.area.x)) / denom
                    }
                    VolumeType::VerticalSlider(_) => {
                        let max_y = self.area.bottom().saturating_sub(1);
                        let y = event.y.clamp(self.area.y, max_y);
                        let denom = f32::from(self.area.height.saturating_sub(1).max(1));
                        1.0 - f32::from(y.saturating_sub(self.area.y)) / denom
                    }
                };
                // Safe conversion: clamped to 0-100 range and rounded, so cast
                // is always valid
                let new_volume = (volume_ratio * 100.0).clamp(0.0, 100.0).round() as u32;

                ctx.command(move |_, client| {
                    client.volume(ValueChange::Set(new_volume))?;
                    Ok(())
                });

                ctx.render()?;
            }
            MouseEventKind::ScrollUp => {
                if !self.area.contains(event.into()) {
                    return Ok(());
                }
                let volume_step = ctx.config.volume_step.into();
                ctx.command(move |_, client| {
                    client.volume(ValueChange::Increase(volume_step))?;
                    Ok(())
                });
            }
            MouseEventKind::ScrollDown => {
                if !self.area.contains(event.into()) {
                    return Ok(());
                }
                let volume_step = ctx.config.volume_step.into();
                ctx.command(move |_, client| {
                    client.volume(ValueChange::Decrease(volume_step))?;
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crate::model::Volume;
    use ratatui::{Terminal, backend::TestBackend, prelude::Rect};
    use rstest::rstest;

    use crate::{
        config::{
            tabs::VolumeType,
            theme::volume_slider::{Symbols, VolumeSliderConfig},
        },
        ctx::Ctx,
        tests::fixtures::{ctx, terminal},
        ui::panes::{Pane, volume::VolumePane},
    };

    fn pane() -> VolumePane {
        VolumePane::new(VolumeType::Slider(VolumeSliderConfig {
            symbols: Symbols {
                start: Some("♪".to_owned()),
                filled: "█".to_owned(),
                thumb: "●".to_owned(),
                track: "─".to_owned(),
                end: Some("♪".to_owned()),
            },
            ..Default::default()
        }))
    }

    #[rstest]
    fn volume_zero_is_correct(mut terminal: Terminal<TestBackend>, mut ctx: Ctx) {
        let mut pane = pane();
        ctx.status.volume = Volume::new(0);

        let buf = terminal
            .draw(|frame| {
                pane.render(frame, Rect::new(0, 0, 5, 1), &ctx).unwrap();
            })
            .unwrap()
            .buffer;

        assert_eq!(buf[(0, 0)].symbol(), "♪");
        assert_eq!(buf[(1, 0)].symbol(), "─");
        assert_eq!(buf[(2, 0)].symbol(), "─");
        assert_eq!(buf[(3, 0)].symbol(), "─");
        assert_eq!(buf[(4, 0)].symbol(), "♪");
    }

    #[rstest]
    fn volume_max_is_correct(mut terminal: Terminal<TestBackend>, mut ctx: Ctx) {
        let mut pane = pane();
        ctx.status.volume = Volume::new(100);

        let buf = terminal
            .draw(|frame| {
                pane.render(frame, Rect::new(0, 0, 5, 1), &ctx).unwrap();
            })
            .unwrap()
            .buffer;

        assert_eq!(buf[(0, 0)].symbol(), "♪");
        assert_eq!(buf[(1, 0)].symbol(), "█");
        assert_eq!(buf[(2, 0)].symbol(), "█");
        assert_eq!(buf[(3, 0)].symbol(), "█");
        assert_eq!(buf[(4, 0)].symbol(), "♪");
    }

    #[rstest]
    fn volume_half_is_correct(mut terminal: Terminal<TestBackend>, mut ctx: Ctx) {
        let mut pane = pane();
        ctx.status.volume = Volume::new(50);

        let buf = terminal
            .draw(|frame| {
                pane.render(frame, Rect::new(0, 0, 5, 1), &ctx).unwrap();
            })
            .unwrap()
            .buffer;

        assert_eq!(buf[(0, 0)].symbol(), "♪");
        assert_eq!(buf[(1, 0)].symbol(), "█");
        assert_eq!(buf[(2, 0)].symbol(), "●");
        assert_eq!(buf[(3, 0)].symbol(), "─");
        assert_eq!(buf[(4, 0)].symbol(), "♪");
    }

    #[rstest]
    fn volume_click_ratio_lands_thumb_on_exact_clicked_column(mut ctx: Ctx) {
        let width: u16 = 19;
        let last_idx = width - 1;
        for col in 0..=last_idx {
            let ratio = f32::from(col) / f32::from(last_idx);
            let vol = (ratio * 100.0).clamp(0.0, 100.0).round() as u32;
            ctx.status.volume = Volume::new(vol);
            let mut pane = VolumePane::new(VolumeType::Slider(VolumeSliderConfig {
                symbols: crate::config::theme::volume_slider::Symbols {
                    start: None,
                    filled: "━".to_string(),
                    thumb: "╸".to_string(),
                    track: "━".to_string(),
                    end: None,
                },
                ..Default::default()
            }));
            let backend = TestBackend::new(width, 1);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal
                .draw(|frame| {
                    pane.render(frame, Rect::new(0, 0, width, 1), &ctx).unwrap();
                })
                .unwrap();
            let buf = terminal.backend().buffer();
            assert_eq!(
                buf[(col, 0)].symbol(),
                "╸",
                "clicking volume col {col}/{last_idx} (vol={vol}%) must place thumb at col {col}"
            );
        }
    }
}
