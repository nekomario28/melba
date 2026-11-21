// Derived from rmpc rmpc/src/ui/panes/queue_header.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: `rmpc_mpd` -> `crate::model`; `QueuePane::init` inlined (queue pane lands in 3b); MPD command-list sort -> per-swap `Backend::swap_in_queue`; sticker column resolves via `default`.
use std::{cmp::Ordering, collections::HashMap};

use crate::model::Song;
use anyhow::Result;
use itertools::Itertools;
use ratatui::{
    Frame,
    layout::{Constraint, Flex, Layout, Rect},
    widgets::{Row, Table},
};

use crate::{
    config::theme::properties::{Property, PropertyKindOrText, SongProperty},
    ctx::Ctx,
    shared::{
        cmp::StringCompare,
        keys::ActionEvent,
        mouse_event::{MouseEvent, MouseEventKind},
    },
    ui::{UiEvent, panes::Pane, song_ext::SongExt as _},
};

#[derive(Debug)]
pub struct QueueHeaderPane {
    area: Rect,
    column_widths: Vec<Constraint>,
    column_formats: Vec<Property<SongProperty>>,
    song: Song,
}

impl QueueHeaderPane {
    pub fn new(ctx: &Ctx) -> Self {
        let (column_widths, column_formats) = Self::init(ctx);
        Self {
            area: Rect::default(),
            column_widths,
            column_formats,
            song: Song::default(),
        }
    }

    /// `QueuePane::init` upstream; moved here because the queue pane lands in
    /// tranche 3b while the header needs the same column config now.
    fn init(ctx: &Ctx) -> (Vec<Constraint>, Vec<Property<SongProperty>>) {
        (
            ctx.config
                .theme
                .song_table_format
                .iter()
                // This 0 is fine - song_table_format should never have the Ratio constraint
                .map(|v| v.width.into_constraint(0))
                .collect_vec(),
            ctx.config
                .theme
                .song_table_format
                .iter()
                .map(|v| v.prop.clone())
                .collect_vec(),
        )
    }

    pub fn calculate_swaps<T>(evald: &[(u32, T)], ctx: &Ctx) -> Result<Vec<(usize, usize)>> {
        let mut current: Vec<u32> = ctx.queue.iter().map(|s| s.id).collect();
        let mut index: HashMap<u32, usize> =
            current.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        let mut swaps = Vec::new();

        for i in 0..current.len() {
            let target_id = evald[i].0;
            if current[i] == target_id {
                continue; // already at the correct position
            }

            let j = *index
                .get(&target_id)
                .ok_or_else(|| anyhow::anyhow!("desired contains an ID not present in current"))?;

            swaps.push((i, j));

            let ai = current[i];
            current.swap(i, j);

            index.insert(ai, j);
            index.insert(target_id, i);
        }

        Ok(swaps)
    }

    pub fn sort_by_column(
        column_formats: &[Property<SongProperty>],
        idx: usize,
        ctx: &Ctx,
    ) -> Result<()> {
        if let Some(format) = column_formats.get(idx) {
            let mut evald = Self::evaluate_content(format, ctx);
            let cmp = StringCompare::builder().fold_case(true).build();
            let is_non_decreasing = evald.is_sorted_by(|(_, a), (_, b)| {
                matches!(
                    cmp.compare(a.as_ref(), b.as_ref()),
                    Ordering::Less | Ordering::Equal
                )
            });

            if is_non_decreasing {
                evald.sort_by(|(_, a), (_, b)| cmp.compare(a.as_ref(), b.as_ref()).reverse());
            } else {
                evald.sort_by(|(_, a), (_, b)| cmp.compare(a.as_ref(), b.as_ref()));
            }

            let swaps = Self::calculate_swaps(evald.as_slice(), ctx)?;

            ctx.command(move |_, client| {
                // Upstream batches the swaps in an MPD command list; the
                // Backend surface exposes the equivalent exchange op.
                for swap in swaps {
                    client.swap_in_queue(swap.0, swap.1)?;
                }
                Ok(())
            });
        } else {
            log::error!("Invalid column index for sorting: {idx}");
        }

        Ok(())
    }

    pub fn evaluate_content(format: &Property<SongProperty>, ctx: &Ctx) -> Vec<(u32, String)> {
        match &format.kind {
            PropertyKindOrText::Text(_) => {
                // Do nothing, everything is a constant text
                Vec::new()
            }
            // Stickers are excluded scope; resolve via `default` like the
            // generic arms (a sticker column sorts as empty strings).
            PropertyKindOrText::Sticker(_)
            | PropertyKindOrText::Property(_)
            | PropertyKindOrText::Group(_)
            | PropertyKindOrText::Transform(_) => ctx
                .queue
                .iter()
                .map(|song| {
                    (
                        song.id,
                        format
                            .as_string(
                                Some(song),
                                "",
                                ctx.config.theme.multiple_tag_resolution_strategy,
                                ctx,
                            )
                            .unwrap_or_default(),
                    )
                })
                .collect_vec(),
        }
    }
}

impl Pane for QueueHeaderPane {
    fn render(&mut self, frame: &mut Frame, mut area: Rect, ctx: &Ctx) -> Result<()> {
        // Reserve space for the queue scrollbar and padding on the right
        area.width = area.width.saturating_sub(2);
        self.area = area;

        let widths = Layout::horizontal(self.column_widths.as_slice())
            .flex(Flex::Start)
            .spacing(1)
            .split(self.area);

        let header = ctx
            .config
            .theme
            .song_table_format
            .iter()
            .enumerate()
            .map(|(idx, format)| {
                let max_len: usize = widths[idx].width.into();
                self.song
                    .as_line_ellipsized(
                        &format.label,
                        max_len,
                        &ctx.config.theme.symbols,
                        &ctx.config.theme.format_tag_separator,
                        ctx.config.theme.multiple_tag_resolution_strategy,
                        ctx,
                    )
                    .unwrap_or_default()
                    .alignment(format.alignment.into())
            })
            .collect_vec();
        let header_table = Table::new(std::iter::once(Row::new(header)), &self.column_widths);
        frame.render_widget(header_table, self.area);

        Ok(())
    }

    fn handle_action(&mut self, _event: &mut ActionEvent, _ctx: &mut Ctx) -> Result<()> {
        Ok(())
    }

    fn handle_mouse_event(&mut self, event: MouseEvent, ctx: &Ctx) -> Result<()> {
        let position = event.into();

        if !self.area.contains(position) {
            return Ok(());
        }

        match event.kind {
            MouseEventKind::LeftClick | MouseEventKind::DoubleClick => {
                if self.area.contains(event.into()) {
                    let widths = Layout::horizontal(self.column_widths.as_slice())
                        .flex(Flex::Start)
                        .spacing(1)
                        .split(self.area);
                    if let Some(header_idx) = widths.iter().position(|w| w.contains(position)) {
                        Self::sort_by_column(self.column_formats.as_slice(), header_idx, ctx)?;
                    }
                    ctx.render()?;
                }
            }
            MouseEventKind::MiddleClick => {}
            MouseEventKind::RightClick => {}
            MouseEventKind::ScrollDown => {}
            MouseEventKind::ScrollUp => {}
            MouseEventKind::Drag { .. } => {}
        }

        Ok(())
    }

    fn on_event(&mut self, event: &mut UiEvent, _is_visible: bool, ctx: &Ctx) -> Result<()> {
        match event {
            UiEvent::ConfigChanged => {
                let (column_widths, column_formats) = Self::init(ctx);
                self.column_formats = column_formats;
                self.column_widths = column_widths;
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use rstest::rstest;

    use super::QueueHeaderPane;
    use crate::{
        backend::{Backend, fixture::Fixture},
        ctx::Ctx,
        model::Song,
        tests::fixtures::ctx,
    };

    fn song(id: u32) -> Song {
        Song {
            id,
            file: format!("{id}.mp3"),
            ..Default::default()
        }
    }

    /// `calculate_swaps` emits position *exchanges* (MPD `swap`). Applying
    /// them through `swap_in_queue` must reproduce the target order; a
    /// remove+insert (`move_in_queue`) diverges on any non-adjacent swap.
    #[rstest]
    fn swap_in_queue_applies_calculated_swaps(mut ctx: Ctx) {
        // current order 1,2,3,4; target 3,2,1,4 requires the non-adjacent
        // exchange (0, 2)
        ctx.queue = vec![song(1), song(2), song(3), song(4)];
        let mut fixture = Fixture::with_queue(ctx.queue.clone());
        let evald: Vec<(u32, ())> = vec![(3, ()), (2, ()), (1, ()), (4, ())];

        let swaps = QueueHeaderPane::calculate_swaps(&evald, &ctx).unwrap();
        assert_eq!(swaps, vec![(0, 2)]);

        for (a, b) in swaps {
            fixture.swap_in_queue(a, b).unwrap();
        }

        let ids: Vec<u32> = fixture
            .playlist_info()
            .unwrap()
            .unwrap()
            .iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(ids, vec![3, 2, 1, 4]);
    }
}
