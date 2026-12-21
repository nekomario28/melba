// Derived from rmpc rmpc/src/ui/panes/queue.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: `crate::model`/`crate::backend` replace `rmpc_mpd`; deleted server-playlist menu entries and the AddToPlaylist query handlers;
// Adapted: `Rate`/like -> `ToggleFavorite` (favorites backend); `Save` remapped to
// Apple Music library playlists via `add_to_playlist_or_show_modal`; DeleteFromPlaylist
// and ExternalCommand removed; range shuffle (marked subset) removed;
// Adapted: id-based `play_id`/`delete_from_queue` map onto the Backend trait; marked-item moves use sequential `swap_in_queue`
// Adapted: instead of MPD `move` with a position range, marked-item moves send `swap_in_queue` per step; queue sort removed (no Apple Music equivalent).
// Adapted: `ToggleFavorite` optimistic via `ctx.favorites`; `SaveKind::{Modal,Playlist}` pass `duplicates_strategy` through to `add_to_playlist_or_show_modal`/`add_to_named_playlist`.
use std::collections::HashSet;

use super::Pane;
use crate::{
    backend::resolve_and_enqueue,
    config::{
        keys::{
            CommonAction, QueueActions,
            actions::{AddKind, AutoplayKind, CopyContent, CopyContentsKind, SaveKind},
        },
        theme::{
            AlbumSeparator,
            properties::{Property, SongProperty},
        },
    },
    ctx::Ctx,
    model::{BackendEvent, Enqueue, Song},
    shared::{
        clipboard::Clipboard,
        events::AppEvent,
        ext::{btreeset_ranges::BTreeSetRanges, rect::RectExt},
        id::{self, Id},
        keys::ActionEvent,
        macros::{modal, status_error, status_info},
        mouse_event::{MouseEvent, MouseEventKind, calculate_scrollbar_position},
        song_ext::SongsExt,
    },
    ui::{
        UiEvent,
        dirstack::{self, Dir, DirStackItem},
        input::InputResultEvent,
        modals::{
            confirm_modal::{Action, ConfirmModal},
            info_list_modal::{InfoListModal, SongCtx},
            menu::{
                add_to_named_playlist, add_to_playlist_or_show_modal, create_add_modal,
                create_copy_to_clipboard_modal, modal::MenuModal,
            },
        },
        song_ext::SongExt as _,
        widgets::virtualized_table::VirtualizedTable,
    },
};
use anyhow::Result;
use enum_map::{Enum, EnumMap, enum_map};
use itertools::Itertools;
use ratatui::{
    Frame,
    layout::Flex,
    prelude::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::{Block, Row, TableState},
};

#[derive(Debug)]
pub struct QueuePane {
    queue: Dir<Song, TableState>,
    column_widths: Vec<Constraint>,
    column_formats: Vec<Property<SongProperty>>,
    areas: EnumMap<Areas, Rect>,
    should_center_cursor_on_current: bool,
    highlight_id: Id,
    highlight_enabled: bool,
    new_album_indices: HashSet<usize>,
}

#[derive(Debug, Enum)]
enum Areas {
    Table,
    Scrollbar,
    FilterArea,
}

/// Ensures every `IgnoreBackendEvent` sent before a queue mutation is paired
/// with `UnIgnoreBackendEvent` even if a backend call returns `Err`.
struct UnignoreGuard {
    tx: crossbeam::channel::Sender<AppEvent>,
    ev: BackendEvent,
}

impl Drop for UnignoreGuard {
    fn drop(&mut self) {
        let _ = self.tx.send(AppEvent::UnIgnoreBackendEvent(self.ev));
    }
}

impl QueuePane {
    /// Order queue rows to reflect `melbad`'s real upcoming playback order
    /// (`melba:nextIndices`) when Shuffle is active: already-played/other rows
    /// first, then the current song, followed by every upcoming track in exact
    /// playback order. When Shuffle is off, preserves raw queue order verbatim.
    fn ordered_queue(ctx: &Ctx) -> Vec<Song> {
        if !ctx.status.random || ctx.status.next_indices.is_empty() || ctx.queue.is_empty() {
            return ctx.queue.clone();
        }
        let len = ctx.queue.len();
        let mut placed = vec![false; len];
        let current_idx = ctx.status.song.filter(|&i| i < len);
        if let Some(i) = current_idx {
            placed[i] = true;
        }
        let mut upcoming = Vec::with_capacity(ctx.status.next_indices.len());
        for &idx in &ctx.status.next_indices {
            if idx < len && !placed[idx] {
                placed[idx] = true;
                upcoming.push(ctx.queue[idx].clone());
            }
        }
        let mut out = Vec::with_capacity(len);
        for (idx, song) in ctx.queue.iter().enumerate() {
            if !placed[idx] {
                out.push(song.clone());
            }
        }
        if let Some(i) = current_idx {
            out.push(ctx.queue[i].clone());
        }
        out.extend(upcoming);
        out
    }

    fn current_display_index(&self, ctx: &Ctx) -> Option<usize> {
        let id = ctx.status.songid?;
        self.queue.items.iter().position(|song| song.id == id)
    }

    pub fn new(ctx: &Ctx) -> Self {
        let (column_widths, column_formats) = Self::init(ctx);

        let mut s = Self {
            queue: Dir::new(Self::ordered_queue(ctx)),
            column_widths,
            column_formats,
            areas: enum_map! {
                _ => Rect::default(),
            },
            should_center_cursor_on_current: ctx.config.center_current_song_on_change,
            highlight_id: id::new(),
            highlight_enabled: true,
            new_album_indices: HashSet::new(),
        };

        s.recalculate_album_indices();
        s.highlight_timeout(ctx);

        s
    }

    pub fn init(ctx: &Ctx) -> (Vec<Constraint>, Vec<Property<SongProperty>>) {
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

    fn recalculate_album_indices(&mut self) {
        self.new_album_indices = self
            .queue
            .items
            .as_slice()
            .to_album_ranges()
            .map(|range| range.end.saturating_sub(1))
            .collect();
    }

    /// Rebuild the displayed queue from `ctx.queue` + `ctx.status.next_indices`,
    /// update viewport dimensions, and keep cursor selection and marks anchored.
    fn sync_queue(&mut self, ctx: &Ctx, reset_filter: bool) {
        let prev_selected = self.queue.selected().map(|s| (s.id, s.file.clone()));
        let prev_idx = self.queue.selected_idx();
        let prev_marked: Vec<(u32, String)> = if reset_filter {
            Vec::new()
        } else {
            self.queue
                .marked()
                .iter()
                .filter_map(|&idx| self.queue.items.get(idx))
                .map(|s| (s.id, s.file.clone()))
                .collect()
        };
        if reset_filter {
            self.queue.filter_active = false;
            self.queue.unmark_all();
        }
        self.queue.items = Self::ordered_queue(ctx);
        self.recalculate_album_indices();
        self.queue.state.set_content_and_viewport_len(
            self.queue.len(),
            self.areas[Areas::Table].height as usize,
        );
        if self.queue.is_empty() {
            self.queue.select_idx_opt(None, 0);
            self.queue.unmark_all();
            return;
        }
        let max_idx = self.queue.len() - 1;
        let to_select = prev_selected
            .and_then(|(id, file)| {
                self.queue
                    .items
                    .iter()
                    .position(|s| s.id == id && s.file == file)
            })
            .or_else(|| prev_idx.map(|i| i.min(max_idx)))
            .or_else(|| self.current_display_index(ctx))
            .or(Some(0));
        self.queue.select_idx_opt(to_select, ctx.config.scrolloff);
        if !reset_filter {
            let mut remapped = std::collections::BTreeSet::new();
            for (id, file) in prev_marked {
                if let Some(pos) = self
                    .queue
                    .items
                    .iter()
                    .position(|s| s.id == id && s.file == file)
                {
                    remapped.insert(pos);
                }
            }
            *self.queue.marked_mut() = remapped;
        }
    }

    fn highlight_timeout(&mut self, ctx: &Ctx) {
        if let Some(delay) = ctx.config.queue_disable_current_item_style_timeout_ms {
            self.highlight_enabled = true;
            ctx.scheduler
                .schedule_replace(self.highlight_id, delay, |(tx, _)| {
                    tx.send(AppEvent::UiEvent(UiEvent::DisableQueueHighlight))?;
                    Ok(())
                });
        }
    }

    fn enqueue_items(&self, all: bool) -> (Vec<Enqueue>, Option<usize>) {
        let hovered = self.queue.selected().map(|s| s.file.as_str());
        self.items(all)
            .fold((Vec::new(), None), |mut acc, (idx, song)| {
                let path = song.file.clone();
                if hovered.as_ref().is_some_and(|hovered| hovered == &path) {
                    acc.1 = Some(idx);
                }

                acc.0.push(Enqueue::Song { uri: path });

                acc
            })
    }

    #[cfg(test)]
    pub(crate) fn mark_for_test(&mut self, idx: usize) {
        self.queue.marked_mut().insert(idx);
    }

    fn items<'a>(&'a self, all: bool) -> Box<dyn Iterator<Item = (usize, &'a Song)> + 'a> {
        if all {
            Box::new(self.queue.items.iter().enumerate())
        } else if self.queue.marked().is_empty() {
            if let Some((idx, item)) = self.queue.selected_with_idx() {
                Box::new(std::iter::once((idx, item)))
            } else {
                Box::new(std::iter::empty::<(usize, &Song)>())
            }
        } else {
            Box::new(
                self.queue
                    .marked()
                    .iter()
                    .map(|idx| (*idx, &self.queue.items[*idx])),
            )
        }
    }

    fn open_context_menu(&mut self, ctx: &Ctx) {
        let selected_song = self.queue.selected().cloned();
        let selected_song_id = selected_song.as_ref().map(|s| s.id);
        let queue_items: Vec<String> = self.queue.items.iter().map(|s| s.file.clone()).collect();
        let selected_items: Vec<String> = self
            .items(false)
            .map(|(_, song)| song.file.clone())
            .collect();

        let current_song_idx = ctx.status.song;
        let modal = MenuModal::new(ctx)
            .list_section(ctx, |mut section| {
                section.add_item("Play  (Enter)", move |ctx| {
                    if let Some(id) = selected_song_id {
                        ctx.command(move |_, client| {
                            client.play_id(id)?;
                            Ok(())
                        });
                    }
                    Ok(())
                });
                if let Some(id) = selected_song_id
                    && let Some(cur) = current_song_idx
                    && id as usize != cur
                {
                    let from = id as usize;
                    let to = if from < cur { cur } else { cur + 1 };
                    section.add_item("Play next", move |ctx| {
                        ctx.command(move |_, client| {
                            client.move_in_queue(from, to)?;
                            Ok(())
                        });
                        Ok(())
                    });
                }
                section.add_item("Show info  (i)", move |ctx| {
                    if let Some(song) = selected_song {
                        modal!(
                            ctx,
                            InfoListModal::builder()
                                .items(SongCtx(&song, ctx))
                                .title("Song info")
                                .column_widths(&[30, 70])
                                .build()
                        );
                    }
                    Ok(())
                });
                let fav_uris = selected_items.clone();
                if !fav_uris.is_empty() {
                    section.add_item("Toggle favorite  (r)", move |ctx| {
                        let favorite = fav_uris.iter().any(|u| ctx.is_favorite(u) != Some(true));
                        ctx.toggle_favorites(fav_uris.clone(), favorite);
                        Ok(())
                    });
                }
                Some(section)
            })
            .list_section(ctx, |mut section| {
                // Apple Music: add the selected/marked songs to a library
                // playlist, or save the whole queue as a new playlist.
                section.add_item("Add to playlist", move |ctx| {
                    if !selected_items.is_empty() {
                        add_to_playlist_or_show_modal(
                            selected_items,
                            crate::config::keys::actions::DuplicateStrategy::default(),
                            ctx,
                        );
                    }
                    Ok(())
                });
                section.add_item("Save queue as playlist", move |ctx| {
                    let items = queue_items.clone();
                    modal!(
                        ctx,
                        crate::ui::modals::input_modal::InputModal::new(ctx)
                            .title("Create new playlist")
                            .confirm_label("Save")
                            .input_label("Playlist name:")
                            .on_confirm(move |ctx, value| {
                                let name = value.to_owned();
                                let items = items.clone();
                                ctx.catalog_command(move |_, client| {
                                    let playlist = client.create_playlist(&name)?;
                                    client.add_to_playlist(&playlist.id, &items)?;
                                    crate::status_info!("Added to playlist {name}");
                                    Ok(())
                                });
                                Ok(())
                            })
                    );
                    Ok(())
                });
                Some(section)
            })
            .list_section(ctx, |section| {
                let section = section
                    .item("Remove  (d)", move |ctx| {
                        if let Some(id) = selected_song_id {
                            ctx.command(move |_, client| {
                                client.delete_from_queue(vec![id])?;
                                Ok(())
                            });
                        }
                        Ok(())
                    })
                    .item("Clear queue  (D)", |ctx| {
                        ctx.command(|_, client| {
                            client.clear_queue()?;
                            Ok(())
                        });
                        Ok(())
                    });
                Some(section)
            })
            .list_section(ctx, |section| {
                let section = section.item("Cancel  (Esc)", |_ctx| Ok(()));
                Some(section)
            })
            .build();

        modal!(ctx, modal);
    }
}

impl Pane for QueuePane {
    fn render(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx) -> anyhow::Result<()> {
        let Ctx { config, .. } = ctx;
        self.calculate_areas(area, ctx)?;

        let filter_text = self.queue.filter_text(self.areas[Areas::Table].width, ctx);

        let table_block = {
            let border_style = config.as_border_style();
            let mut b = Block::default().border_style(border_style);
            if self.areas[Areas::FilterArea].height == 0
                && let Some(ref title) = filter_text
            {
                b = b.title(title.clone());
            }
            b
        };

        self.queue.state.set_content_and_viewport_len(
            self.queue.len(),
            self.areas[Areas::Table].height as usize,
        );

        let widths = Layout::horizontal(self.column_widths.as_slice())
            .flex(Flex::Start)
            .spacing(1)
            .split(self.areas[Areas::Table]);

        let formats = &config.theme.song_table_format;

        let marker_symbol_len = config.theme.symbols.marker.chars().count();

        let current_song_id = ctx.current_song().map(|s| s.id);
        let marked = std::mem::take(self.queue.marked_mut());
        let filter = ctx.input.value(self.queue.filter_buffer_id);
        let selected_idx = self.queue.selected_idx();

        let table = VirtualizedTable::new(&self.queue.items)
            .column_widths(self.column_widths.clone())
            .map_fn(|idx, song| {
                let is_currently_playing_song = current_song_id.is_some_and(|v| v == song.id);
                let is_under_cursor = selected_idx.is_some_and(|i| i == idx);

                let is_marked = marked.contains(&idx);
                let matches_filter = is_currently_playing_song
                    || if self.queue.filter_active {
                        song.matches_formats(self.column_formats.as_slice(), &filter, ctx)
                    } else {
                        Default::default()
                    };

                let columns = (0..formats.len()).map(|i| {
                    let mut max_len: usize = widths[i].width.into();
                    // We have to subtract marker symbol length from max len in
                    // order to make space for the marker
                    // symbol in case we are in the first column of the table
                    // and the song is marked.
                    if is_marked && i == 0 {
                        max_len = max_len.saturating_sub(marker_symbol_len);
                    }
                    let format = &formats[i];

                    let mut line = if let Some(speed) = format.scroll_speed {
                        song.as_line_scrolling(
                            &format.prop,
                            max_len,
                            &config.theme.format_tag_separator,
                            config.theme.multiple_tag_resolution_strategy,
                            speed,
                            ctx,
                        )
                    } else {
                        song.as_line_ellipsized(
                            &format.prop,
                            max_len,
                            &config.theme.symbols,
                            &config.theme.format_tag_separator,
                            config.theme.multiple_tag_resolution_strategy,
                            ctx,
                        )
                    }
                    .unwrap_or_default()
                    .alignment(formats[i].alignment.into());

                    if is_marked && i == 0 {
                        let marker_style =
                            dirstack::marker_style(ctx, is_under_cursor, matches_filter);
                        let marker_span = Span::styled(&config.theme.symbols.marker, marker_style);

                        line.spans.splice(..0, std::iter::once(marker_span));
                    }

                    line
                });

                let mut row = QueueRow::default();
                if matches_filter {
                    row.cell_style = Some(config.theme.highlighted_item_style);
                }
                if is_under_cursor && self.highlight_enabled {
                    row.cursor_style = Some(config.theme.current_item_style);
                }

                let sep = ctx.config.theme.song_table_album_separator;
                if self.new_album_indices.contains(&idx)
                    && matches!(sep, AlbumSeparator::Underline)
                    && idx != self.queue.items.len().saturating_sub(1)
                {
                    row.underlined = true;
                }

                row.into_row(columns)
            });

        frame.render_widget(table_block, self.areas[Areas::Table]);
        frame.render_stateful_widget(table, self.areas[Areas::Table], &mut self.queue.state);

        let _ = std::mem::replace(self.queue.marked_mut(), marked);

        if let Some(scrollbar) = config.as_styled_scrollbar()
            && self.areas[Areas::Scrollbar].width > 0
        {
            frame.render_stateful_widget(
                scrollbar,
                self.areas[Areas::Scrollbar],
                self.queue.state.as_scrollbar_state_ref(),
            );
        }

        if let Some(filter_text) = filter_text
            && self.areas[Areas::FilterArea].height > 0
        {
            frame.render_widget(
                Line::from(filter_text).style(
                    config
                        .theme
                        .text_color
                        .map(|c| Style::default().fg(c))
                        .unwrap_or_default(),
                ),
                self.areas[Areas::FilterArea],
            );
        }

        Ok(())
    }

    fn calculate_areas(&mut self, area: Rect, ctx: &Ctx) -> Result<()> {
        let Ctx { config, .. } = ctx;

        let scrollbar_area_width: u16 = config.theme.scrollbar.is_some().into();

        let [table_area, scrollbar_area] = Layout::horizontal([
            Constraint::Percentage(100),
            Constraint::Length(scrollbar_area_width),
        ])
        .areas(area);

        let mut table_area = if self.queue.filter_active {
            self.areas[Areas::FilterArea] =
                Rect::new(table_area.x, table_area.y, table_area.width, 1);
            table_area.shrink_from_top(1)
        } else {
            self.areas[Areas::FilterArea] = Rect::default();
            table_area
        };

        // Create 1 column space between the table and the scrollbar
        table_area.width = table_area.width.saturating_sub(1);

        self.areas[Areas::Table] = table_area;
        self.areas[Areas::Scrollbar] = scrollbar_area;

        Ok(())
    }

    fn before_show(&mut self, ctx: &Ctx) -> Result<()> {
        self.sync_queue(ctx, false);

        if self.should_center_cursor_on_current {
            let to_select = self
                .current_display_index(ctx)
                .or(self.queue.selected_idx())
                .or(Some(0));
            self.queue.select_idx_opt(to_select, usize::MAX);
            self.should_center_cursor_on_current = false;
        } else if !self.queue.is_empty() {
            let to_select = self
                .queue
                .selected_idx()
                .or_else(|| self.current_display_index(ctx))
                .or(Some(0));
            self.queue.select_idx_opt(to_select, usize::MAX);
        }

        self.highlight_timeout(ctx);

        Ok(())
    }

    fn resize(&mut self, _area: Rect, ctx: &Ctx) -> Result<()> {
        self.queue.state.set_content_and_viewport_len(
            self.queue.len(),
            self.areas[Areas::Table].height as usize,
        );
        let to_select = self
            .queue
            .selected_idx()
            .or_else(|| self.current_display_index(ctx))
            .or(Some(0));
        self.queue.select_idx_opt(to_select, ctx.config.scrolloff);
        ctx.render()?;
        Ok(())
    }

    fn on_event(&mut self, event: &mut UiEvent, is_visible: bool, ctx: &Ctx) -> Result<()> {
        match event {
            UiEvent::Database => {
                self.sync_queue(ctx, true);
                ctx.render()?;
            }
            UiEvent::QueueChanged => {
                self.sync_queue(ctx, false);
                ctx.render()?;
            }
            UiEvent::SongChanged => {
                if self.queue.len() == ctx.queue.len() {
                    self.queue.state.set_content_and_viewport_len(
                        self.queue.len(),
                        self.areas[Areas::Table].height as usize,
                    );
                } else {
                    self.sync_queue(ctx, false);
                }
                if let Some(idx) = self.current_display_index(ctx)
                    && ctx.config.select_current_song_on_change
                {
                    match (is_visible, ctx.config.center_current_song_on_change) {
                        (true, true) => {
                            self.queue.select_idx(idx, usize::MAX);
                        }
                        (false, true) => {
                            self.queue.select_idx(idx, usize::MAX);
                            self.should_center_cursor_on_current = true;
                        }
                        (true, false) | (false, false) => {
                            self.queue.select_idx(idx, ctx.config.scrolloff);
                        }
                    }

                    ctx.render()?;
                }
            }
            UiEvent::Reconnected => {
                self.before_show(ctx)?;
            }
            UiEvent::ConfigChanged => {
                let (column_widths, column_formats) = Self::init(ctx);
                self.column_formats = column_formats;
                self.column_widths = column_widths;
            }
            UiEvent::DisableQueueHighlight => {
                self.highlight_enabled = false;
                ctx.render()?;
            }
            _ => {}
        }

        Ok(())
    }

    fn handle_mouse_event(&mut self, event: MouseEvent, ctx: &Ctx) -> Result<()> {
        let position = event.into();

        if let Some(scrollbar_area) = self.scrollbar_area()
            && ctx.config.theme.scrollbar.is_some()
            && matches!(
                event.kind,
                MouseEventKind::LeftClick | MouseEventKind::Drag { .. }
            )
            && let Some(perc) = calculate_scrollbar_position(event, scrollbar_area)
        {
            self.queue.state.scroll_to(perc, ctx.config.scrolloff);
            ctx.render()?;
            return Ok(());
        }

        if !self.areas[Areas::Table].contains(position) {
            return Ok(());
        }

        match event.kind {
            MouseEventKind::LeftClick if self.areas[Areas::Table].contains(event.into()) => {
                let clicked_row: usize = event.y.saturating_sub(self.areas[Areas::Table].y).into();
                if let Some(idx) = self.queue.state.get_at_rendered_row(clicked_row) {
                    self.queue.select_idx(idx, ctx.config.scrolloff);

                    ctx.render()?;
                }
            }
            MouseEventKind::LeftClick => {}
            MouseEventKind::DoubleClick if self.areas[Areas::Table].contains(event.into()) => {
                let clicked_row: usize = event.y.saturating_sub(self.areas[Areas::Table].y).into();

                if let Some(idx) = self.queue.state.get_at_rendered_row(clicked_row)
                    && let Some(song) = self.queue.items.get(idx)
                {
                    let id = song.id;
                    self.queue.select_idx(idx, ctx.config.scrolloff);
                    ctx.command(move |_, client| {
                        client.play_id(id)?;
                        Ok(())
                    });
                    ctx.render()?;
                }
            }
            MouseEventKind::DoubleClick => {}
            MouseEventKind::MiddleClick if self.areas[Areas::Table].contains(event.into()) => {
                let clicked_row: usize = event.y.saturating_sub(self.areas[Areas::Table].y).into();

                if let Some(selected_song) = self
                    .queue
                    .state
                    .get_at_rendered_row(clicked_row)
                    .and_then(|idx| self.queue.items.get(idx))
                {
                    let id = selected_song.id;
                    ctx.command(move |_, client| {
                        client.delete_from_queue(vec![id])?;
                        Ok(())
                    });
                }
            }
            MouseEventKind::MiddleClick => {}
            MouseEventKind::ScrollDown if self.areas[Areas::Table].contains(event.into()) => {
                self.queue
                    .scroll_down(ctx.config.scroll_amount, ctx.config.scrolloff);
                ctx.render()?;
            }
            MouseEventKind::ScrollDown => {}
            MouseEventKind::ScrollUp if self.areas[Areas::Table].contains(event.into()) => {
                self.queue
                    .scroll_up(ctx.config.scroll_amount, ctx.config.scrolloff);
                ctx.render()?;
            }
            MouseEventKind::ScrollUp => {}
            MouseEventKind::RightClick if self.areas[Areas::Table].contains(event.into()) => {
                let clicked_row: usize = event.y.saturating_sub(self.areas[Areas::Table].y).into();
                if let Some(idx) = self.queue.state.get_at_rendered_row(clicked_row) {
                    self.queue.select_idx(idx, ctx.config.scrolloff);

                    ctx.render()?;
                }
                self.open_context_menu(ctx);
            }
            MouseEventKind::RightClick => {}
            MouseEventKind::Drag { .. } => {}
        }

        self.highlight_timeout(ctx);

        Ok(())
    }

    fn on_query_finished(
        &mut self,
        _id: &'static str,
        _data: crate::backend::QueryResult,
        _is_visible: bool,
        _ctx: &Ctx,
    ) -> Result<()> {
        // The AddToPlaylist/AddToPlaylistMultiple query ids only existed for
        // server playlists, which melba-tui does not support.
        Ok(())
    }

    fn handle_insert_mode(&mut self, kind: InputResultEvent, ctx: &mut Ctx) -> Result<()> {
        match kind {
            InputResultEvent::Push => {
                self.queue
                    .recalculate_matched_items(self.column_formats.as_slice(), ctx);
                self.queue
                    .jump_first_matching(self.column_formats.as_slice(), ctx);
            }
            InputResultEvent::Pop => {
                self.queue
                    .recalculate_matched_items(self.column_formats.as_slice(), ctx);
            }
            InputResultEvent::Confirm => {}
            InputResultEvent::Cancel => {
                self.queue.set_filter_active(false);
                ctx.input.clear_buffer(self.queue.filter_buffer_id);
            }
            InputResultEvent::NoChange => {}
        }

        self.highlight_timeout(ctx);
        ctx.render()?;
        Ok(())
    }

    fn handle_action(&mut self, event: &mut ActionEvent, ctx: &mut Ctx) -> Result<()> {
        if let Some(action) = event.claim_queue() {
            match action {
                QueueActions::Delete if !self.queue.marked().is_empty() => {
                    let ids = self
                        .queue
                        .marked()
                        .iter()
                        .filter_map(|idx| self.queue.items.get(*idx).map(|s| s.id))
                        .collect_vec();
                    ctx.command(move |_, client| {
                        client.delete_from_queue(ids)?;
                        Ok(())
                    });
                    self.queue.marked_mut().clear();
                    status_info!("Marked songs removed from queue");
                    ctx.render()?;
                }
                QueueActions::Delete => {
                    if let Some(song) = self.queue.selected() {
                        let id = song.id;
                        ctx.command(move |_, client| {
                            client.delete_from_queue(vec![id])?;
                            Ok(())
                        });
                    } else {
                        status_error!("No song selected");
                    }
                }
                QueueActions::DeleteAll => {
                    modal!(
                        ctx,
                        ConfirmModal::builder()
                            .ctx(ctx)
                            .message(vec![
                                "Are you sure you want to clear the queue?",
                                "This action cannot be undone."
                            ])
                            .action(Action::Single {
                                on_confirm: Box::new(|ctx| {
                                    ctx.command(|_, client| client.clear_queue());
                                    Ok(())
                                }),
                                confirm_label: Some("Clear"),
                                cancel_label: None,
                            })
                            .size((45, 6))
                            .build()
                    );
                }
                QueueActions::Play => {
                    if let Some(selected_song) = self.queue.selected() {
                        let id = selected_song.id;
                        ctx.command(move |_, client| {
                            client.play_id(id)?;
                            Ok(())
                        });
                    }
                }
                QueueActions::JumpToCurrent => {
                    if let Some((idx, _)) = ctx.status.songid.and_then(|id| {
                        self.queue
                            .items
                            .iter()
                            .enumerate()
                            .find(|(_, song)| song.id == id)
                    }) {
                        let scrolloff = if self
                            .queue
                            .selected_with_idx()
                            .is_some_and(|(i, _)| i == idx)
                        {
                            usize::MAX
                        } else {
                            ctx.config.scrolloff
                        };
                        self.queue.select_idx(idx, scrolloff);
                        ctx.render()?;
                    } else {
                        status_info!("No song is currently playing");
                    }
                }

                QueueActions::SelectAlbum => {
                    if let Some(selected_idx) = self.queue.selected_idx() {
                        let mut album_ranges = self.queue.items.as_slice().to_album_ranges();

                        if let Some(range) = album_ranges.find(|r| r.contains(&selected_idx)) {
                            for idx in range {
                                self.queue.state.toggle_mark(idx);
                            }
                            ctx.render()?;
                        }
                    }
                }
            }
        } else if let Some(action) = event.claim_common().map(|v| v.to_owned()) {
            match action {
                CommonAction::Up => {
                    if !self.queue.is_empty() {
                        self.queue
                            .prev(ctx.config.scrolloff, ctx.config.wrap_navigation);
                    }

                    ctx.render()?;
                }
                CommonAction::Down => {
                    if !self.queue.is_empty() {
                        self.queue
                            .next(ctx.config.scrolloff, ctx.config.wrap_navigation);
                    }

                    ctx.render()?;
                }
                CommonAction::MoveUp if !self.queue.marked().is_empty() => {
                    if self.queue.is_empty() {
                        return Ok(());
                    }

                    if let Some(0) = self.queue.marked().first() {
                        return Ok(());
                    }

                    let shuffled = ctx.status.random;
                    let ranges = self.queue.marked().ranges().collect_vec();
                    for range in ranges {
                        let moves = range.clone().collect_vec();
                        let mut raw_swaps = Vec::with_capacity(moves.len());
                        for idx in &moves {
                            let new_idx = idx.saturating_sub(1);
                            let raw_a = self.queue.items[*idx].id as usize;
                            let raw_b = self.queue.items[new_idx].id as usize;
                            raw_swaps.push((raw_a, raw_b));
                            self.queue.items.swap(*idx, new_idx);
                            // Keep optimistic ids aligned with the raw swap for subsequent steps.
                            let id_a = self.queue.items[*idx].id;
                            let id_b = self.queue.items[new_idx].id;
                            self.queue.items[*idx].id = id_b;
                            self.queue.items[new_idx].id = id_a;
                        }

                        if !shuffled {
                            ctx.app_event_sender
                                .send(AppEvent::IgnoreBackendEvent(BackendEvent::Playlist))?;
                        }
                        ctx.command(move |tx, client| {
                            let _guard = (!shuffled).then(|| UnignoreGuard {
                                tx: tx.clone(),
                                ev: BackendEvent::Playlist,
                            });
                            for (a, b) in raw_swaps {
                                client.swap_in_queue(a, b)?;
                            }
                            Ok(())
                        });
                    }

                    if let Some(start) = self.queue.marked().first() {
                        let new_idx = start.saturating_sub(1);
                        self.queue.select_idx(new_idx, ctx.config.scrolloff);
                    }

                    let mut new_marked = self
                        .queue
                        .marked()
                        .iter()
                        .map(|i| i.saturating_sub(1))
                        .collect();
                    std::mem::swap(self.queue.marked_mut(), &mut new_marked);

                    ctx.render()?;
                    return Ok(());
                }
                CommonAction::MoveDown if !self.queue.marked().is_empty() => {
                    if self.queue.is_empty() {
                        return Ok(());
                    }

                    if let Some(last_idx) = self.queue.marked().last()
                        && *last_idx == self.queue.len() - 1
                    {
                        return Ok(());
                    }

                    let shuffled = ctx.status.random;
                    let ranges = self.queue.marked().ranges().rev().collect_vec();
                    for range in ranges {
                        let moves = range.clone().rev().collect_vec();
                        let mut raw_swaps = Vec::with_capacity(moves.len());
                        for idx in &moves {
                            let new_idx = idx.saturating_add(1);
                            let raw_a = self.queue.items[*idx].id as usize;
                            let raw_b = self.queue.items[new_idx].id as usize;
                            raw_swaps.push((raw_a, raw_b));
                            self.queue.items.swap(*idx, new_idx);
                            let id_a = self.queue.items[*idx].id;
                            let id_b = self.queue.items[new_idx].id;
                            self.queue.items[*idx].id = id_b;
                            self.queue.items[new_idx].id = id_a;
                        }

                        if !shuffled {
                            ctx.app_event_sender
                                .send(AppEvent::IgnoreBackendEvent(BackendEvent::Playlist))?;
                        }
                        ctx.command(move |tx, client| {
                            let _guard = (!shuffled).then(|| UnignoreGuard {
                                tx: tx.clone(),
                                ev: BackendEvent::Playlist,
                            });
                            for (a, b) in raw_swaps {
                                client.swap_in_queue(a, b)?;
                            }
                            Ok(())
                        });
                    }

                    if let Some(start) = self.queue.marked().last() {
                        let new_idx = start.saturating_add(1);
                        self.queue.select_idx(new_idx, ctx.config.scrolloff);
                    }

                    let mut new_marked = self
                        .queue
                        .marked()
                        .iter()
                        .map(|i| i.saturating_add(1))
                        .collect();
                    std::mem::swap(self.queue.marked_mut(), &mut new_marked);

                    ctx.render()?;
                    return Ok(());
                }
                CommonAction::MoveUp => {
                    if self.queue.is_empty() {
                        return Ok(());
                    }

                    let Some(idx) = self.queue.selected_idx() else {
                        return Ok(());
                    };

                    if idx == 0 {
                        return Ok(());
                    }

                    let new_idx = idx.saturating_sub(1);
                    let raw_a = self.queue.items[idx].id as usize;
                    let raw_b = self.queue.items[new_idx].id as usize;
                    let shuffled = ctx.status.random;
                    if !shuffled {
                        ctx.app_event_sender
                            .send(AppEvent::IgnoreBackendEvent(BackendEvent::Playlist))?;
                    }
                    ctx.command(move |tx, client| {
                        let _guard = (!shuffled).then(|| UnignoreGuard {
                            tx: tx.clone(),
                            ev: BackendEvent::Playlist,
                        });
                        client.swap_in_queue(raw_a, raw_b)?;
                        Ok(())
                    });
                    self.queue.select_idx(new_idx, ctx.config.scrolloff);
                    self.queue.items.swap(idx, new_idx);
                    ctx.render()?;
                }
                CommonAction::MoveDown => {
                    if self.queue.is_empty() {
                        return Ok(());
                    }

                    let Some(idx) = self.queue.selected_idx() else {
                        return Ok(());
                    };

                    let new_idx = (idx + 1).min(self.queue.len() - 1);
                    if new_idx == idx {
                        return Ok(());
                    }
                    let raw_a = self.queue.items[idx].id as usize;
                    let raw_b = self.queue.items[new_idx].id as usize;
                    let shuffled = ctx.status.random;
                    if !shuffled {
                        ctx.app_event_sender
                            .send(AppEvent::IgnoreBackendEvent(BackendEvent::Playlist))?;
                    }
                    ctx.command(move |tx, client| {
                        let _guard = (!shuffled).then(|| UnignoreGuard {
                            tx: tx.clone(),
                            ev: BackendEvent::Playlist,
                        });
                        client.swap_in_queue(raw_a, raw_b)?;
                        Ok(())
                    });
                    self.queue.select_idx(new_idx, ctx.config.scrolloff);
                    self.queue.items.swap(idx, new_idx);
                    ctx.render()?;
                }
                CommonAction::DownHalf => {
                    if !self.queue.is_empty() {
                        self.queue.next_half_viewport(ctx.config.scrolloff);
                    }

                    ctx.render()?;
                }
                CommonAction::UpHalf => {
                    if !self.queue.is_empty() {
                        self.queue.prev_half_viewport(ctx.config.scrolloff);
                    }

                    ctx.render()?;
                }
                CommonAction::PageDown => {
                    if !self.queue.is_empty() {
                        self.queue.next_viewport(ctx.config.scrolloff);
                    }

                    ctx.render()?;
                }
                CommonAction::PageUp => {
                    if !self.queue.is_empty() {
                        self.queue.prev_viewport(ctx.config.scrolloff);
                    }

                    ctx.render()?;
                }
                CommonAction::Bottom => {
                    if !self.queue.is_empty() {
                        self.queue.last();
                    }

                    ctx.render()?;
                }
                CommonAction::Top => {
                    if !self.queue.is_empty() {
                        self.queue.first();
                    }

                    ctx.render()?;
                }
                CommonAction::ScrollFocusedToTop => {
                    if !self.queue.is_empty() {
                        self.queue.scroll_focused_to_top(ctx.config.scrolloff);
                    }

                    ctx.render()?;
                }
                CommonAction::ScrollFocusedToMiddle => {
                    if !self.queue.is_empty() {
                        self.queue.scroll_focused_to_middle(ctx.config.scrolloff);
                    }

                    ctx.render()?;
                }
                CommonAction::ScrollFocusedToBottom => {
                    if !self.queue.is_empty() {
                        self.queue.scroll_focused_to_bottom(ctx.config.scrolloff);
                    }

                    ctx.render()?;
                }
                CommonAction::Right => {}
                CommonAction::Left => {}
                CommonAction::EnterSearch => {
                    ctx.input.insert_mode(self.queue.filter_buffer_id);
                    ctx.input.clear_buffer(self.queue.filter_buffer_id);
                    self.queue.set_filter_active(true);

                    ctx.render()?;
                }
                CommonAction::NextResult => {
                    self.queue
                        .jump_next_matching(self.column_formats.as_slice(), ctx);

                    ctx.render()?;
                }
                CommonAction::PreviousResult => {
                    self.queue
                        .jump_previous_matching(self.column_formats.as_slice(), ctx);

                    ctx.render()?;
                }
                CommonAction::Select => {
                    if self.queue.selected().is_some() {
                        self.queue.toggle_mark_selected();
                        self.queue
                            .next(ctx.config.scrolloff, ctx.config.wrap_navigation);

                        ctx.render()?;
                    }
                }
                CommonAction::InvertSelection => {
                    self.queue.invert_marked();

                    ctx.render()?;
                }
                CommonAction::CopyToClipboard {
                    kind: CopyContentsKind::Content(content),
                } => {
                    let items = self.items(content.all);
                    let (sep, format) = match &content.content {
                        CopyContent::DisplayedValue => (" ", &self.column_formats),
                        CopyContent::Metadata(props) => ("", props),
                    };

                    let content = items
                        .map(|(_, song)| <Song as DirStackItem>::format(song, format, sep, ctx))
                        .join("\n");

                    Clipboard::from(content).write_with_status();
                }
                CommonAction::CopyToClipboard {
                    kind: CopyContentsKind::Modal(opts),
                } => {
                    let column_formats = self.column_formats.clone();

                    let items = self.items(false).map(|(_, b)| b.clone()).collect_vec();
                    let all_items = if opts.iter().any(|opt| opt.1.all) {
                        self.items(true).map(|(_, b)| b.clone()).collect_vec()
                    } else {
                        Vec::new()
                    };

                    let modal = create_copy_to_clipboard_modal(
                        &opts,
                        column_formats,
                        items,
                        all_items,
                        " ",
                        "",
                        ctx,
                    );

                    modal!(ctx, modal);
                }
                CommonAction::Close if !self.queue.marked().is_empty() => {
                    self.queue.marked_mut().clear();
                    ctx.render()?;
                }
                CommonAction::AddOptions {
                    kind: AddKind::Action(options),
                } => {
                    let (enqueue, _hovered_song_idx) = self.enqueue_items(options.all);

                    if !enqueue.is_empty() {
                        resolve_and_enqueue(
                            ctx,
                            enqueue,
                            options.position,
                            AutoplayKind::None,
                            None,
                            None,
                        );
                        self.queue.marked_mut().clear();
                    }
                }
                CommonAction::AddOptions {
                    kind: AddKind::Modal(items),
                } => {
                    let opts = items
                        .into_iter()
                        .map(|(label, mut opts)| {
                            opts.autoplay = AutoplayKind::None;
                            let (enqueue, hovered_song_idx) = self.enqueue_items(opts.all);
                            (label, opts, (enqueue, hovered_song_idx))
                        })
                        .collect_vec();

                    modal!(ctx, create_add_modal(opts, ctx));
                    self.queue.marked_mut().clear();
                }
                CommonAction::ShowInfo => {
                    if let Some(selected_song) = self.queue.selected() {
                        modal!(
                            ctx,
                            InfoListModal::builder()
                                .items(SongCtx(selected_song, ctx))
                                .title("Song info")
                                .column_widths(&[30, 70])
                                .build()
                        );
                    } else {
                        status_error!("No song selected");
                    }
                }
                CommonAction::Delete => {}
                CommonAction::Rename => {}
                CommonAction::Close => {}
                CommonAction::FocusInput => {}
                CommonAction::Confirm => {} // queue has its own binding for
                // play
                CommonAction::PaneDown => {}
                CommonAction::PaneUp => {}
                CommonAction::PaneRight => {}
                CommonAction::PaneLeft => {}
                CommonAction::ContextMenu => {
                    self.open_context_menu(ctx);
                }
                CommonAction::ToggleFavorite => {
                    // Apple Music heart: if everything in the selection is
                    // already favorited, unfavorite all; otherwise favorite all.
                    let uris: Vec<String> = self
                        .items(false)
                        .map(|(_, song)| song.file.clone())
                        .collect();
                    if uris.is_empty() {
                        crate::status_warn!("No songs to favorite");
                    } else {
                        let favorite = uris.iter().any(|u| ctx.is_favorite(u) != Some(true));
                        ctx.toggle_favorites(uris, favorite);
                    }
                }
                CommonAction::Save {
                    kind: _,
                    current: true,
                } => {
                    event.abandon();
                }
                CommonAction::Save {
                    kind:
                        SaveKind::Modal {
                            all,
                            duplicates_strategy,
                        },
                    current: false,
                } => {
                    let uris: Vec<String> =
                        self.items(all).map(|(_, song)| song.file.clone()).collect();
                    if !uris.is_empty() {
                        add_to_playlist_or_show_modal(uris, duplicates_strategy, ctx);
                    }
                }
                CommonAction::Save {
                    kind:
                        SaveKind::Playlist {
                            name,
                            all,
                            duplicates_strategy,
                        },
                    current: false,
                } => {
                    // Named playlist: resolve by name; create it when missing
                    // (upstream created it implicitly on first add).
                    let uris: Vec<String> =
                        self.items(all).map(|(_, song)| song.file.clone()).collect();
                    if uris.is_empty() {
                        crate::status_warn!("No songs to add to a playlist");
                    } else {
                        let name = name.clone();
                        add_to_named_playlist(name, uris, duplicates_strategy, ctx);
                    }
                }
                CommonAction::DeleteFromPlaylist { .. } => {
                    // Queue is not a playlist; removal is a no-op here.
                }
            }
        } else if let Some(action) = event.claim_global() {
            let _ = action;
            event.abandon();
        }

        self.highlight_enabled = true;

        self.highlight_timeout(ctx);

        Ok(())
    }
}

impl QueuePane {
    fn scrollbar_area(&self) -> Option<Rect> {
        let area = self.areas[Areas::Scrollbar];
        if area.width > 0 { Some(area) } else { None }
    }
}

#[derive(Default)]
struct QueueRow {
    cell_style: Option<Style>,
    cursor_style: Option<Style>,
    underlined: bool,
}

impl QueueRow {
    fn into_row<'a>(self, cells: impl Iterator<Item = Line<'a>>) -> Row<'a> {
        let mut row_style = Style::default();

        if let Some(style) = self.cell_style {
            row_style = row_style.patch(style);
        }

        if let Some(cursor) = self.cursor_style {
            row_style = row_style.patch(cursor);
        }

        if self.underlined {
            row_style = row_style.underlined();
        }

        let row = Row::new(
            cells
                .map(|mut line| {
                    if let Some(style) = self.cell_style {
                        line.style = line.style.patch(style);
                        for span in &mut line.spans {
                            span.style = span.style.patch(style);
                        }
                    }
                    if let Some(cursor) = self.cursor_style {
                        line.style = line.style.patch(cursor);
                        for span in &mut line.spans {
                            span.style = span.style.patch(cursor);
                        }
                    }
                    line
                })
                .collect::<Vec<_>>(),
        );

        row.style(row_style)
    }
}
