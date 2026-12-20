// Derived from rmpc rmpc/src/ui/panes/property.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
use anyhow::Result;
use either::Either;
use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    text::Line,
};

use super::Pane;
use crate::{
    config::theme::properties::{Property, PropertyKind, PropertyKindOrText, StatusProperty},
    ctx::Ctx,
    shared::{
        keys::ActionEvent,
        mouse_event::{MouseEvent, MouseEventKind},
    },
    ui::widgets::scrolling_line::ScrollingLine,
};

#[derive(Debug)]
pub struct PropertyPane<'content> {
    content: &'content Vec<Property<PropertyKind>>,
    align: Alignment,
    scroll_speed: u64,
}

/// Interactive action triggered by clicking a header `PropertyPane`
/// (transport controls `⏮`/`⏸`/`▶`/`⏭` and playback modes `↻`/`⇄`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderClickAction {
    PrevTrack,
    TogglePause,
    NextTrack,
    CycleRepeat,
    ToggleShuffle,
}

impl<'content> PropertyPane<'content> {
    pub fn new(
        content: &'content Vec<Property<PropertyKind>>,
        align: Alignment,
        scroll_speed: u64,
        _ctx: &Ctx,
    ) -> Self {
        Self {
            content,
            align,
            scroll_speed,
        }
    }

    /// Detect clicks on interactive header transport/mode controls without
    /// mutating `Ctx` inside a `for_each_pane` borrow.
    pub fn click_action(&self, area: Rect, event: MouseEvent) -> Option<HeaderClickAction> {
        if !area.contains(event.into())
            || !matches!(
                event.kind,
                MouseEventKind::LeftClick | MouseEventKind::DoubleClick
            )
        {
            return None;
        }

        for prop in self.content {
            match &prop.kind {
                PropertyKindOrText::Property(PropertyKind::Status(StatusProperty::Repeat {
                    ..
                })) => return Some(HeaderClickAction::CycleRepeat),
                PropertyKindOrText::Property(PropertyKind::Status(StatusProperty::Random {
                    ..
                })) => return Some(HeaderClickAction::ToggleShuffle),
                PropertyKindOrText::Property(PropertyKind::Status(StatusProperty::State {
                    ..
                })) => return Some(HeaderClickAction::TogglePause),
                PropertyKindOrText::Text(t) if t.contains('⏮') => {
                    return Some(HeaderClickAction::PrevTrack);
                }
                PropertyKindOrText::Text(t) if t.contains('⏭') => {
                    return Some(HeaderClickAction::NextTrack);
                }
                _ => {}
            }
        }
        None
    }
}

impl Pane for PropertyPane<'_> {
    fn render(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx) -> Result<()> {
        let song = ctx.current_song();

        let line = Line::from(self.content.iter().fold(Vec::new(), |mut acc, val| {
            match val.as_span(
                song,
                ctx,
                &ctx.config.theme.format_tag_separator,
                ctx.config.theme.multiple_tag_resolution_strategy,
            ) {
                Some(Either::Left(span)) => acc.push(span),
                Some(Either::Right(ref mut spans)) => acc.append(spans),
                None => {}
            }
            acc
        }));

        let scrolling_line = ScrollingLine::builder()
            .scroll_speed(self.scroll_speed)
            .align(self.align)
            .line(line)
            .progress(ctx.status.elapsed)
            .build();
        frame.render_widget(scrolling_line, area);

        Ok(())
    }

    fn handle_action(&mut self, _event: &mut ActionEvent, _ctx: &mut Ctx) -> Result<()> {
        Ok(())
    }
}
