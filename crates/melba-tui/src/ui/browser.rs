// Derived from rmpc rmpc/src/ui/browser.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: sticker/rating actions replaced by ToggleFavorite; server-playlist save/delete replaced by library playlists (`add_to_named_playlist`/`add_to_playlist_or_show_modal`/`delete_from_playlist`); ExternalCommand, `MpdDelete` positions and `Enqueue::File/Find` removed (`Enqueue::Song/Album/Playlist`, `Delete`); `Client` -> `dyn Backend`, `MpdQueryResult` -> `QueryResult`.
// Adapted: `ToggleFavorite` now updates `ctx.favorites` optimistically (no UI-thread `is_favorite`); `Save` paths pass `duplicates_strategy` through to the playlist-duplicate check.
use std::collections::HashMap;

use anyhow::Result;
use enum_map::EnumMap;
use itertools::Itertools;
use ratatui::{prelude::Rect, widgets::ListState};

use crate::{
    backend::{Backend, resolve_and_enqueue},
    config::keys::{
        CommonAction,
        actions::{
            AddKind, AutoplayKind, CopyContent, CopyContentsKind, DeleteKind, Position, SaveKind,
        },
    },
    ctx::Ctx,
    model::{Delete, Enqueue, Song},
    shared::{
        clipboard::Clipboard,
        keys::ActionEvent,
        macros::{modal, status_info, status_warn},
        mouse_event::{MouseEvent, MouseEventKind, calculate_scrollbar_position},
    },
    ui::{
        dirstack::{DirStack, DirStackItem, WalkDirStackItem},
        input::InputResultEvent,
        modals::{
            confirm_modal::{Action, ConfirmModal},
            input_modal::InputModal,
            menu::{
                add_to_named_playlist, add_to_playlist_or_show_modal, create_add_modal,
                create_copy_to_clipboard_modal, modal::MenuModal,
            },
        },
        panes::Pane,
        widgets::browser::BrowserArea,
    },
};

#[derive(Debug, Clone, Copy)]
pub enum MoveDirection {
    Up,
    Down,
}

#[allow(unused)]
pub(crate) trait BrowserPane<T>: Pane
where
    T: DirStackItem + std::fmt::Debug + Clone + Send + Sync + 'static,
{
    fn stack(&self) -> &DirStack<T, ListState>;
    fn stack_mut(&mut self) -> &mut DirStack<T, ListState>;
    fn browser_areas(&self) -> EnumMap<BrowserArea, Rect>;
    fn scrollbar_area(&self) -> Option<Rect> {
        let areas = self.browser_areas();
        let scrollbar = areas[BrowserArea::Scrollbar];
        if scrollbar.width > 0 {
            Some(scrollbar)
        } else {
            None
        }
    }
    fn open(&mut self, autoplay: bool, ctx: &Ctx) -> Result<()> {
        let Some(selected) = self.stack().current().selected() else {
            log::error!("Failed to move deeper inside dir. Current value is None");
            return Ok(());
        };

        if selected.is_file() {
            let (items, hovered_song_idx) = self.enqueue(
                self.stack()
                    .current()
                    .items
                    .iter()
                    // Only add songs here in case the directory contains combination of
                    // directories, playlists and songs to be able to use autoplay from the
                    // hovered song properly.
                    .filter(|item| item.is_file()),
            );
            if !items.is_empty() {
                let (position, autoplay) = if autoplay {
                    (Position::Replace, AutoplayKind::Hovered)
                } else {
                    (Position::EndOfQueue, AutoplayKind::None)
                };

                resolve_and_enqueue(ctx, items, position, autoplay, None, hovered_song_idx);
            }
        } else {
            self.stack_mut().enter();
            ctx.render()?;
        }

        Ok(())
    }
    fn list_songs_in_item(
        &self,
        item: T,
    ) -> impl FnOnce(&mut dyn Backend) -> Result<Vec<Song>> + Send + Sync + Clone + 'static;

    fn list_songs_in_items(
        &self,
        all: bool,
    ) -> impl FnOnce(&mut dyn Backend) -> Result<Vec<Song>> + Send + Sync + Clone + 'static {
        let list_songs_fns = self
            .items(all)
            .map(|(_, item)| self.list_songs_in_item(item.to_owned()))
            .collect_vec();
        |client| {
            let song_paths: Vec<_> = list_songs_fns
                .into_iter()
                .map(|cb| -> Result<_> { cb(client) })
                .collect::<Result<Vec<Vec<_>>>>()?
                .into_iter()
                .flatten()
                .collect();

            Ok(song_paths)
        }
    }
    fn fetch_data(&self, selected: &T, ctx: &Ctx) -> Result<()>;
    fn fetch_data_internal(&mut self, ctx: &Ctx) -> Result<()> {
        // Only fetch directories not yet populated; an already-fetched empty
        // directory (e.g. an empty playlist or Liked Songs) is `Some(&[])` and
        // must not trigger an infinite refetch loop.
        if self.stack().next_dir_items().is_none()
            && let Some(selected) = self.stack().current().selected()
            && !selected.is_file()
        {
            self.fetch_data(selected, ctx)
        } else {
            Ok(())
        }
    }
    fn enqueue<'a>(&self, items: impl Iterator<Item = &'a T>) -> (Vec<Enqueue>, Option<usize>) {
        let path = self.stack().path();
        let hovered = self.stack().current().selected();
        let (items, idx) = items
            .flat_map(|item| item.walk(self.stack(), path.clone()))
            .enumerate()
            .fold((Vec::new(), None), |mut acc, (idx, item)| {
                let filename = item.as_path().to_owned();
                if let Some(hovered) = hovered
                    && hovered.is_file()
                    && hovered.as_path() == filename
                {
                    acc.1 = Some(idx);
                }
                acc.0.push(Enqueue::Song { uri: filename });

                acc
            });

        (items, idx)
    }
    // Panes that enqueue directories override this to expand them into their
    // songs, ordered the way the pane displays them. Others pass through.
    fn resolve_enqueue(&self, items: Vec<Enqueue>, _ctx: &Ctx) -> Result<Vec<Enqueue>> {
        Ok(items)
    }
    fn show_info(&self, item: &T, ctx: &Ctx) -> Result<()> {
        Ok(())
    }

    fn initial_playlist_name(&self, all: bool) -> Option<String> {
        if all {
            return self.stack().path().current_dir().map(|v| v.to_owned());
        }

        if !self.stack().current().marked().is_empty() {
            None
        } else if let Some(selected) = self.stack().current().selected()
            && !selected.is_file()
        {
            Some(selected.as_path().to_owned())
        } else {
            None
        }
    }

    fn delete<'a>(&self, item: impl Iterator<Item = (usize, &'a T)>) -> Vec<Delete> {
        Vec::new()
    }

    /// The library playlist this pane is currently inside, if any (the
    /// Playlists pane overrides this). `DeleteFromPlaylist` removes the
    /// selected songs from it.
    fn current_playlist_id(&self) -> Option<String> {
        None
    }
    fn can_rename(&self, item: &T) -> bool {
        false
    }
    fn can_create_empty_playlist(&self) -> bool {
        false
    }
    fn rename(item: &T, ctx: &Ctx) -> Result<()> {
        Ok(())
    }
    fn move_selected(&mut self, direction: MoveDirection, ctx: &Ctx) -> Result<()> {
        Ok(())
    }

    fn handle_insert_mode(&mut self, kind: InputResultEvent, ctx: &mut Ctx) -> Result<()> {
        let song_format = ctx.config.theme.browser_song_format.0.as_slice();
        let config = &ctx.config;
        match kind {
            InputResultEvent::Push => {
                self.stack_mut()
                    .current_mut()
                    .jump_first_matching(song_format, ctx);
                self.stack_mut()
                    .current_mut()
                    .recalculate_matched_items(song_format, ctx);
                self.fetch_data_internal(ctx);
            }
            InputResultEvent::Pop => {
                self.stack_mut()
                    .current_mut()
                    .recalculate_matched_items(song_format, ctx);
            }
            InputResultEvent::Confirm => {}
            InputResultEvent::NoChange => {}
            InputResultEvent::Cancel => {
                self.stack_mut().current_mut().set_filter_active(false);
                ctx.input
                    .clear_buffer(self.stack().current().filter_buffer_id);
                self.fetch_data_internal(ctx);
            }
        }
        ctx.render()?;
        Ok(())
    }

    fn handle_global_action(&mut self, event: &mut ActionEvent, ctx: &Ctx) -> Result<()> {
        let Some(action) = event.claim_global() else {
            return Ok(());
        };

        let config = &ctx.config;
        match &action {
            _ => {
                event.abandon();
            }
        }

        Ok(())
    }

    /// checks if a mouse click is on the scrollbar area and also handles
    /// scrollbar interactions
    fn handle_scrollbar_interaction(&mut self, event: MouseEvent, ctx: &Ctx) -> Result<bool> {
        let areas = self.browser_areas();
        let Some(scrollbar_area) = self.scrollbar_area() else {
            return Ok(false);
        };

        if !matches!(
            event.kind,
            MouseEventKind::LeftClick | MouseEventKind::Drag { .. }
        ) {
            return Ok(false);
        }

        if let Some(perc) = calculate_scrollbar_position(event, scrollbar_area) {
            let current = self
                .stack_mut()
                .current_mut()
                .selected_with_idx()
                .map(|(i, _)| i);
            self.stack_mut()
                .current_mut()
                .scroll_to(perc, ctx.config.scrolloff);
            if current != self.stack().current().selected_with_idx().map(|(i, _)| i) {
                self.fetch_data_internal(ctx);
            }
            ctx.render()?;
            return Ok(true);
        }

        Ok(false)
    }

    fn handle_mouse_action(&mut self, event: MouseEvent, ctx: &Ctx) -> Result<()> {
        if self.handle_scrollbar_interaction(event, ctx)? {
            return Ok(());
        }

        let areas = self.browser_areas();
        let prev_area = areas[BrowserArea::Previous];
        let current_area = areas[BrowserArea::Current];
        let preview_area = areas[BrowserArea::Preview];

        let position = event.into();
        match event.kind {
            MouseEventKind::LeftClick | MouseEventKind::DoubleClick
                if prev_area.contains(position) =>
            {
                let clicked_row: usize = event.y.saturating_sub(prev_area.y).into();
                if let Some(prev_stack) = self.stack_mut().previous_mut() {
                    if let Some(idx_to_select) = prev_stack.state.get_at_rendered_row(clicked_row) {
                        prev_stack.select_idx(idx_to_select, ctx.config.scrolloff);
                    }
                    self.stack_mut().leave();
                    self.fetch_data_internal(ctx);
                }
            }
            MouseEventKind::DoubleClick if current_area.contains(position) => {
                let clicked_row: usize = event.y.saturating_sub(current_area.y).into();

                if let Some(idx_to_select) = self
                    .stack()
                    .current()
                    .state
                    .get_at_rendered_row(clicked_row)
                {
                    self.stack_mut()
                        .current_mut()
                        .select_idx(idx_to_select, ctx.config.scrolloff);
                    // Double-clicking a song plays it immediately (matching
                    // Enter); double-clicking a folder opens it.
                    self.open(true, ctx)?;
                    self.fetch_data_internal(ctx);
                }
            }
            MouseEventKind::MiddleClick if current_area.contains(position) => {
                let clicked_row: usize = event.y.saturating_sub(current_area.y).into();

                if let Some(idx_to_select) = self
                    .stack()
                    .current()
                    .state
                    .get_at_rendered_row(clicked_row)
                {
                    self.stack_mut()
                        .current_mut()
                        .select_idx(idx_to_select, ctx.config.scrolloff);
                    if let Some(item) = self.stack().current().selected() {
                        let (items, _) = self.enqueue(std::iter::once(item));
                        let items = self.resolve_enqueue(items, ctx)?;
                        if !items.is_empty() {
                            ctx.command(move |_, client| {
                                client.enqueue_multiple(items, None, None, false)?;
                                Ok(())
                            });
                        }
                    }

                    self.fetch_data_internal(ctx);
                }
            }
            MouseEventKind::LeftClick if current_area.contains(position) => {
                let clicked_row: usize = event.y.saturating_sub(current_area.y).into();

                if let Some(idx_to_select) = self
                    .stack()
                    .current()
                    .state
                    .get_at_rendered_row(clicked_row)
                {
                    self.stack_mut()
                        .current_mut()
                        .select_idx(idx_to_select, ctx.config.scrolloff);
                    self.fetch_data_internal(ctx);
                }
            }
            MouseEventKind::LeftClick | MouseEventKind::DoubleClick
                if preview_area.contains(position)
                    && self
                        .stack()
                        .current()
                        .selected()
                        .is_some_and(|item| !item.is_file()) =>
            {
                let clicked_row: usize = event.y.saturating_sub(preview_area.y).into();
                // Offset does not need to be accounted for since it is always
                // scrolled all the way to the top when going
                // deeper
                let idx_to_select = self.stack().next_dir_items().and_then(|preview| {
                    if clicked_row < preview.len() {
                        Some(clicked_row)
                    } else {
                        None
                    }
                });

                self.open(false, ctx)?;
                self.stack_mut()
                    .current_mut()
                    .select_idx(idx_to_select.unwrap_or_default(), 0);

                self.fetch_data_internal(ctx);
            }
            MouseEventKind::ScrollUp if current_area.contains(position) => {
                self.stack_mut()
                    .current_mut()
                    .scroll_up(ctx.config.scroll_amount, ctx.config.scrolloff);
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            MouseEventKind::ScrollDown if current_area.contains(position) => {
                self.stack_mut()
                    .current_mut()
                    .scroll_down(ctx.config.scroll_amount, ctx.config.scrolloff);
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            MouseEventKind::RightClick if current_area.contains(position) => {
                let clicked_row: usize = event.y.saturating_sub(current_area.y).into();

                if let Some(idx_to_select) = self
                    .stack()
                    .current()
                    .state
                    .get_at_rendered_row(clicked_row)
                {
                    self.stack_mut()
                        .current_mut()
                        .select_idx(idx_to_select, ctx.config.scrolloff);
                    self.fetch_data_internal(ctx);
                }

                self.open_context_menu(ctx)?;
            }
            MouseEventKind::Drag { .. } => {}
            _ => {}
        }

        Ok(())
    }

    fn handle_common_action(&mut self, event: &mut ActionEvent, ctx: &Ctx) -> Result<()> {
        let Some(action) = event.claim_common() else {
            return Ok(());
        };
        let config = &ctx.config;

        match action.to_owned() {
            CommonAction::Up => {
                self.stack_mut()
                    .current_mut()
                    .prev(config.scrolloff, config.wrap_navigation);
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::Down => {
                self.stack_mut()
                    .current_mut()
                    .next(config.scrolloff, config.wrap_navigation);
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::MoveUp => {
                self.move_selected(MoveDirection::Up, ctx);
            }
            CommonAction::MoveDown => {
                self.move_selected(MoveDirection::Down, ctx);
            }
            CommonAction::DownHalf => {
                self.stack_mut()
                    .current_mut()
                    .next_half_viewport(ctx.config.scrolloff);
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::UpHalf => {
                self.stack_mut()
                    .current_mut()
                    .prev_half_viewport(ctx.config.scrolloff);
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::PageUp => {
                self.stack_mut()
                    .current_mut()
                    .prev_viewport(ctx.config.scrolloff);
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::PageDown => {
                self.stack_mut()
                    .current_mut()
                    .next_viewport(ctx.config.scrolloff);
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::Bottom => {
                self.stack_mut().current_mut().last();
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::Top => {
                self.stack_mut().current_mut().first();
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::ScrollFocusedToTop => {
                self.stack_mut()
                    .current_mut()
                    .scroll_focused_to_top(ctx.config.scrolloff);
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::ScrollFocusedToMiddle => {
                self.stack_mut()
                    .current_mut()
                    .scroll_focused_to_middle(ctx.config.scrolloff);
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::ScrollFocusedToBottom => {
                self.stack_mut()
                    .current_mut()
                    .scroll_focused_to_bottom(ctx.config.scrolloff);
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::Right => {
                if self
                    .stack()
                    .current()
                    .selected()
                    .is_some_and(|item| !item.is_file())
                {
                    self.open(false, ctx)?;
                    self.fetch_data_internal(ctx);
                    ctx.render()?;
                }
            }
            CommonAction::Left => {
                self.stack_mut().leave();
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::EnterSearch => {
                ctx.input
                    .insert_mode(self.stack().current().filter_buffer_id);
                ctx.input
                    .clear_buffer(self.stack().current().filter_buffer_id);
                self.stack_mut().current_mut().set_filter_active(true);
                ctx.render()?;
            }
            CommonAction::NextResult => {
                self.stack_mut()
                    .current_mut()
                    .jump_next_matching(ctx.config.theme.browser_song_format.0.as_slice(), ctx);
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::PreviousResult => {
                self.stack_mut()
                    .current_mut()
                    .jump_previous_matching(ctx.config.theme.browser_song_format.0.as_slice(), ctx);
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::InvertSelection => {
                self.stack_mut().current_mut().invert_marked();

                ctx.render()?;
            }
            CommonAction::Select => {
                self.stack_mut().current_mut().toggle_mark_selected();
                self.stack_mut()
                    .current_mut()
                    .next(ctx.config.scrolloff, ctx.config.wrap_navigation);
                self.fetch_data_internal(ctx);
                ctx.render()?;
            }
            CommonAction::CopyToClipboard {
                kind: CopyContentsKind::Content(content),
            } => {
                let items = self.items(content.all);
                let format = match &content.content {
                    CopyContent::DisplayedValue => {
                        ctx.config.theme.browser_song_format.0.as_slice()
                    }
                    CopyContent::Metadata(props) => props,
                };

                let content = items
                    .map(|(_, item)| item.format(format, "", ctx))
                    .join("\n");

                Clipboard::from(content).write_with_status();
            }
            CommonAction::CopyToClipboard {
                kind: CopyContentsKind::Modal(opts),
            } => {
                let items = self.items(false).map(|(_, b)| b.clone()).collect_vec();
                let all_items = if opts.iter().any(|opt| opt.1.all) {
                    self.items(true).map(|(_, b)| b.clone()).collect_vec()
                } else {
                    Vec::new()
                };

                let modal = create_copy_to_clipboard_modal(
                    &opts,
                    ctx.config.theme.browser_song_format.0.clone(),
                    items,
                    all_items,
                    "",
                    "",
                    ctx,
                );

                modal!(ctx, modal);
            }
            CommonAction::Close if !self.stack().current().marked().is_empty() => {
                self.stack_mut().current_mut().marked_mut().clear();
                ctx.render()?;
            }
            CommonAction::Delete => {
                let items = self.delete_items(false);
                if !items.is_empty() {
                    let len = items.len();
                    modal!(
                        ctx,
                        ConfirmModal::builder()
                            .ctx(ctx)
                            .message(vec![
                                format!("Are you sure you want to delete {} items?", len),
                                "This action cannot be undone.".into()
                            ])
                            .action(Action::Single {
                                confirm_label: Some("Delete"),
                                cancel_label: None,
                                on_confirm: Box::new(move |ctx| {
                                    ctx.catalog_command(move |_, client| {
                                        client.delete_multiple(items)?;
                                        Ok(())
                                    });
                                    status_info!("Deleted {} items", len);
                                    Ok(())
                                }),
                            })
                            .size((45, 6))
                            .build()
                    );
                    self.stack_mut().current_mut().marked_mut().clear();
                }
            }
            CommonAction::Rename => {
                if let Some(item) = self.stack().current().selected() {
                    Self::rename(item, ctx);
                }
            }
            CommonAction::FocusInput => {}
            CommonAction::Close => {}
            CommonAction::Confirm if self.stack().current().marked().is_empty() => {
                self.open(true, ctx)?;
                self.fetch_data_internal(ctx)?;
                ctx.render()?;
            }
            CommonAction::ShowInfo => {
                if let Some(item) = self.stack().current().selected() {
                    self.show_info(item, ctx);
                }
            }
            CommonAction::Confirm => {}
            CommonAction::PaneDown => {}
            CommonAction::PaneUp => {}
            CommonAction::PaneRight => {}
            CommonAction::PaneLeft => {}
            CommonAction::AddOptions {
                kind: AddKind::Action(options),
            } => {
                let (enqueue, hovered_idx) = self.enqueue_items(options.all);
                let enqueue = if options.preserve_order {
                    self.resolve_enqueue(enqueue, ctx)?
                } else {
                    enqueue
                };
                if !enqueue.is_empty() {
                    let queue_len = ctx.queue.len();
                    let current_song_idx = ctx.current_song_index();

                    resolve_and_enqueue(
                        ctx,
                        enqueue,
                        options.position,
                        options.autoplay,
                        current_song_idx,
                        hovered_idx,
                    );
                }
            }
            CommonAction::AddOptions {
                kind: AddKind::Modal(items),
            } => {
                // Options that share `all` and `preserve_order` resolve to the
                // same items, so resolve once per combination instead of once
                // per option.
                let mut resolved: HashMap<(bool, bool), (Vec<Enqueue>, Option<usize>)> =
                    HashMap::new();
                let mut opts = Vec::with_capacity(items.len());
                for (label, options) in items {
                    let key = (options.all, options.preserve_order);
                    let enqueue = if let Some(enqueue) = resolved.get(&key) {
                        enqueue.clone()
                    } else {
                        let (enqueue, hovered_idx) = self.enqueue_items(options.all);
                        let enqueue = if options.preserve_order {
                            self.resolve_enqueue(enqueue, ctx)?
                        } else {
                            enqueue
                        };
                        let enqueue = (enqueue, hovered_idx);
                        resolved.insert(key, enqueue.clone());
                        enqueue
                    };
                    opts.push((label, options, enqueue));
                }

                modal!(ctx, create_add_modal(opts, ctx));
            }
            CommonAction::ContextMenu => {
                self.open_context_menu(ctx)?;
            }
            CommonAction::ToggleFavorite => {
                let list_songs = self.list_songs_in_items(false);
                ctx.catalog_then(
                    move |client| {
                        Ok(list_songs(client)?
                            .into_iter()
                            .map(|s| s.file)
                            .collect::<Vec<String>>())
                    },
                    move |ctx, uris| {
                        if uris.is_empty() {
                            status_warn!("No songs to favorite");
                            return Ok(());
                        }
                        // Optimistic heart: decide from cached
                        // `ctx.favorites`, record intent now, backend
                        // catches up (no UI blocking).
                        let favorite = uris.iter().any(|u| ctx.is_favorite(u) != Some(true));
                        ctx.set_favorites_optimistic(&uris, favorite);
                        ctx.catalog_command(move |_, client| {
                            client.set_favorite(&uris, favorite)?;
                            if favorite {
                                status_info!("Added to Favorites");
                            } else {
                                status_info!("Removed from Favorites");
                            }
                            Ok(())
                        });
                        Ok(())
                    },
                );
            }
            CommonAction::Save {
                kind: _,
                current: true,
            } => {
                event.abandon();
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
                let list_songs = self.list_songs_in_items(all);
                ctx.catalog_then(
                    move |client| {
                        Ok(list_songs(client)?
                            .into_iter()
                            .map(|s| s.file)
                            .collect::<Vec<String>>())
                    },
                    move |ctx, all_songs| {
                        if all_songs.is_empty() {
                            status_warn!("No songs selected to save");
                            return Ok(());
                        }
                        add_to_named_playlist(name.clone(), all_songs, duplicates_strategy, ctx);
                        Ok(())
                    },
                );
            }
            CommonAction::Save {
                kind:
                    SaveKind::Modal {
                        all,
                        duplicates_strategy,
                    },
                current: false,
            } => {
                let list_songs = self.list_songs_in_items(all);
                ctx.catalog_then(
                    move |client| {
                        Ok(list_songs(client)?
                            .into_iter()
                            .map(|s| s.file)
                            .collect::<Vec<String>>())
                    },
                    move |ctx, song_paths| {
                        if song_paths.is_empty() {
                            status_warn!("No songs selected to save");
                            return Ok(());
                        }
                        add_to_playlist_or_show_modal(song_paths, duplicates_strategy, ctx);
                        Ok(())
                    },
                );
            }
            CommonAction::DeleteFromPlaylist {
                kind:
                    DeleteKind::Playlist {
                        all, confirmation, ..
                    },
            }
            | CommonAction::DeleteFromPlaylist {
                kind: DeleteKind::Modal { all, confirmation },
            } => {
                let list_songs = self.list_songs_in_items(all);
                let playlist_id_opt = self.current_playlist_id();
                // Marks clear now (UI state) — the playlist edit itself runs
                // on the catalog lane below.
                self.stack_mut().current_mut().marked_mut().clear();
                ctx.catalog_then(
                    move |client| {
                        Ok(list_songs(client)?
                            .into_iter()
                            .map(|s| s.file)
                            .collect::<Vec<String>>())
                    },
                    move |ctx, song_paths| {
                        if song_paths.is_empty() {
                            status_warn!("No songs selected to delete");
                            return Ok(());
                        }
                        let Some(playlist_id) = playlist_id_opt.clone() else {
                            return Ok(());
                        };
                        let count = song_paths.len();
                        let do_delete = move |ctx: &Ctx| {
                            let uris = song_paths.clone();
                            let playlist_id = playlist_id.clone();
                            ctx.catalog_command(move |_, client| {
                                client.remove_from_playlist(&playlist_id, &uris)?;
                                Ok(())
                            });
                            status_info!("Deleted {count} items");
                        };
                        if confirmation {
                            modal!(
                                ctx,
                                ConfirmModal::builder()
                                    .ctx(ctx)
                                    .message(vec![
                                        format!("Are you sure you want to delete {count} items?"),
                                        "This action cannot be undone.".into()
                                    ])
                                    .action(Action::Single {
                                        confirm_label: Some("Delete"),
                                        cancel_label: None,
                                        on_confirm: Box::new(move |ctx| {
                                            do_delete(ctx);
                                            Ok(())
                                        }),
                                    })
                                    .size((45, 6))
                                    .build()
                            );
                        } else {
                            do_delete(ctx);
                        }
                        Ok(())
                    },
                );
            }
        }

        Ok(())
    }

    fn items<'a>(&'a self, all: bool) -> Box<dyn Iterator<Item = (usize, &'a T)> + 'a> {
        if all {
            Box::new(self.stack().current().items.iter().enumerate())
        } else if self.stack().current().marked().is_empty() {
            if let Some((idx, item)) = self.stack().current().selected_with_idx() {
                Box::new(std::iter::once((idx, item)))
            } else {
                Box::new(std::iter::empty::<(usize, &T)>())
            }
        } else {
            Box::new(
                self.stack()
                    .current()
                    .marked()
                    .iter()
                    .map(|idx| (*idx, &self.stack().current().items[*idx])),
            )
        }
    }

    fn delete_items(&self, all: bool) -> Vec<Delete> {
        self.delete(self.items(all))
    }

    /// If `all` is true, returns `Enqueue` for all items in the current stack
    /// dir. Otherwise returns `Enqueue` for the currently hovered item if no
    /// items are marked or a list of `Enqueue` for all marked items.
    fn enqueue_items(&self, all: bool) -> (Vec<Enqueue>, Option<usize>) {
        self.enqueue(self.items(all).map(|(_, item)| item))
    }

    fn open_context_menu(&mut self, ctx: &Ctx) -> Result<()> {
        let list_songs_in_items = self
            .items(false)
            .map(|(_, item)| self.list_songs_in_item(item.to_owned()))
            .collect_vec();
        let (current_items, _) = self.enqueue_items(false);
        let current_items = self.resolve_enqueue(current_items, ctx)?;
        let delete_items = self.delete_items(false);
        let can_create_empty = self.can_create_empty_playlist();

        let has_song = self.items(false).any(|(_, item)| item.is_file());
        let modal = MenuModal::new(ctx)
            .list_section(ctx, |mut section| {
                if !current_items.is_empty() {
                    let play_items = current_items.clone();
                    section.add_item("Play  (P)", move |ctx| {
                        ctx.command(move |_, client| {
                            client.enqueue_multiple(play_items, Some(0), None, true)?;
                            Ok(())
                        });
                        Ok(())
                    });
                    let next_items = current_items.clone();
                    section.add_item("Play next", move |ctx| {
                        ctx.command(move |_, client| {
                            client.enqueue_multiple(
                                next_items,
                                None,
                                Some(crate::model::QueuePosition::RelativeAdd(0)),
                                false,
                            )?;
                            Ok(())
                        });
                        Ok(())
                    });
                    let cloned_items = current_items.clone();
                    section.add_item("Add to queue  (a)", move |ctx| {
                        ctx.command(move |_, client| {
                            client.enqueue_multiple(cloned_items, None, None, false)?;
                            Ok(())
                        });
                        Ok(())
                    });
                }

                if section.items.is_empty() {
                    None
                } else {
                    Some(section)
                }
            })
            .list_section(ctx, |mut section| {
                if has_song && !list_songs_in_items.is_empty() {
                    let fav_songs = list_songs_in_items.clone();
                    section.add_item("Toggle favorite  (r)", move |ctx| {
                        ctx.catalog_then(
                            move |client| {
                                let items: Vec<_> = fav_songs
                                    .into_iter()
                                    .map(|cb| -> Result<_> { cb(client) })
                                    .collect::<Result<Vec<Vec<_>>>>()?
                                    .into_iter()
                                    .flatten()
                                    .collect();
                                Ok(items.into_iter().map(|s| s.file).collect::<Vec<String>>())
                            },
                            move |ctx, uris| {
                                if uris.is_empty() {
                                    status_warn!("No songs to favorite");
                                    return Ok(());
                                }
                                let favorite =
                                    uris.iter().any(|u| ctx.is_favorite(u) != Some(true));
                                ctx.set_favorites_optimistic(&uris, favorite);
                                ctx.catalog_command(move |_, client| {
                                    client.set_favorite(&uris, favorite)?;
                                    if favorite {
                                        status_info!("Added to Favorites");
                                    } else {
                                        status_info!("Removed from Favorites");
                                    }
                                    Ok(())
                                });
                                Ok(())
                            },
                        );
                        Ok(())
                    });
                }

                let songs_in_items_clone = list_songs_in_items.clone();
                let initial_playlist_name = self.initial_playlist_name(false);
                if !songs_in_items_clone.is_empty() {
                    section.add_item("Add to playlist", move |ctx| {
                        ctx.catalog_then(
                            move |client| {
                                let items: Vec<_> = list_songs_in_items
                                    .into_iter()
                                    .map(|cb| -> Result<_> { cb(client) })
                                    .collect::<Result<Vec<Vec<_>>>>()?
                                    .into_iter()
                                    .flatten()
                                    .collect();
                                Ok(items.into_iter().map(|s| s.file).collect::<Vec<String>>())
                            },
                            move |ctx, uris| {
                                add_to_playlist_or_show_modal(
                                    uris,
                                    crate::config::keys::actions::DuplicateStrategy::default(),
                                    ctx,
                                );
                                Ok(())
                            },
                        );
                        Ok(())
                    });

                    if !can_create_empty {
                        section.add_item("Save as new playlist", move |ctx| {
                            modal!(
                                ctx,
                                InputModal::new(ctx)
                                    .title("Create new playlist")
                                    .confirm_label("Save")
                                    .input_label("Playlist name:")
                                    .initial_value(initial_playlist_name.unwrap_or_default())
                                    .on_confirm(move |ctx, value| {
                                        let value = value.to_owned();
                                        ctx.catalog_command(move |_, client| {
                                            let items: Vec<_> = songs_in_items_clone
                                                .into_iter()
                                                .map(|cb| -> Result<_> { cb(client) })
                                                .collect::<Result<Vec<Vec<_>>>>()?
                                                .into_iter()
                                                .flatten()
                                                .collect();
                                            let playlist = client.create_playlist(&value)?;
                                            client.add_to_playlist(
                                                &playlist.id,
                                                &items.into_iter().map(|s| s.file).collect_vec(),
                                            )?;

                                            Ok(())
                                        });
                                        Ok(())
                                    })
                            );
                            Ok(())
                        });
                    }
                }

                if can_create_empty {
                    section.add_item("New playlist", move |ctx| {
                        modal!(
                            ctx,
                            InputModal::new(ctx)
                                .title("Create new playlist")
                                .confirm_label("Create")
                                .input_label("Playlist name:")
                                .on_confirm(move |ctx, value| {
                                    let name = value.trim().to_owned();
                                    if name.is_empty() {
                                        status_warn!("Playlist name cannot be empty");
                                        return Ok(());
                                    }
                                    ctx.catalog_command(move |_, client| {
                                        client.create_playlist(&name)?;
                                        status_info!("Created playlist {name}");
                                        Ok(())
                                    });
                                    Ok(())
                                })
                        );
                        Ok(())
                    });
                }

                if section.items.is_empty() {
                    None
                } else {
                    Some(section)
                }
            })
            .list_section(ctx, |mut section| {
                let current_item = self.stack().current().selected().cloned();
                if let Some(item) = current_item {
                    let is_renameable = self
                        .stack()
                        .current()
                        .selected()
                        .is_some_and(|item| self.can_rename(item));
                    if is_renameable {
                        section.add_item("Rename", move |ctx| {
                            Self::rename(&item, ctx)?;
                            Ok(())
                        });
                    }
                }

                if section.items.is_empty() {
                    None
                } else {
                    Some(section)
                }
            })
            .list_section(ctx, |mut section| {
                if !delete_items.is_empty() {
                    let len = delete_items.len();
                    section.add_item("Delete  (D)", move |ctx| {
                        let items = delete_items.clone();
                        modal!(
                            ctx,
                            ConfirmModal::builder()
                                .ctx(ctx)
                                .message(vec![
                                    format!("Are you sure you want to delete {len} items?"),
                                    "This action cannot be undone.".into(),
                                ])
                                .action(Action::Single {
                                    confirm_label: Some("Delete"),
                                    cancel_label: None,
                                    on_confirm: Box::new(move |ctx| {
                                        ctx.catalog_command(move |_, client| {
                                            client.delete_multiple(items)?;
                                            Ok(())
                                        });
                                        status_info!("Deleted {len} items");
                                        Ok(())
                                    }),
                                })
                                .size((45, 6))
                                .build()
                        );
                        Ok(())
                    });
                }

                if section.items.is_empty() {
                    None
                } else {
                    Some(section)
                }
            })
            .list_section(ctx, |section| {
                let section = section.item("Cancel  (Esc)", |_ctx| Ok(()));
                Some(section)
            })
            .build();

        modal!(ctx, modal);
        Ok(())
    }
}

#[cfg(test)]
mod scrollbar_tests {
    use ratatui::layout::Rect;

    use crate::shared::mouse_event::{MouseEvent, MouseEventKind, calculate_scrollbar_position};

    #[test]
    fn test_calculate_scrollbar_index_with_new_function() {
        let scrollbar_area = Rect::new(29, 1, 1, 8);

        // Click at the top of the scrollbar (should go to first item)
        let event = MouseEvent {
            kind: MouseEventKind::LeftClick,
            x: 29,
            y: 1,
        };
        assert_eq!(
            calculate_scrollbar_position(event, scrollbar_area),
            Some(0.0)
        );

        // Click at the bottom of the scrollbar (should go to last item)
        let event = MouseEvent {
            kind: MouseEventKind::LeftClick,
            x: 29,
            y: 8,
        };
        assert_eq!(
            calculate_scrollbar_position(event, scrollbar_area),
            Some(1.0)
        );

        // Click in the middle
        let event = MouseEvent {
            kind: MouseEventKind::LeftClick,
            x: 29,
            y: 4,
        };
        assert_eq!(
            calculate_scrollbar_position(event, scrollbar_area),
            Some(3.0 / 7.0)
        );
    }

    #[test]
    fn test_mouse_event_in_scrollbar_area() {
        let scrollbar_area = Rect::new(29, 1, 1, 8);

        let inside_event = MouseEvent {
            kind: MouseEventKind::LeftClick,
            x: 29,
            y: 3,
        };
        assert!(scrollbar_area.contains(inside_event.into()));

        let outside_event = MouseEvent {
            kind: MouseEventKind::LeftClick,
            x: 28,
            y: 3,
        };
        assert!(!scrollbar_area.contains(outside_event.into()));
    }

    #[test]
    fn test_scrollbar_drag_events() {
        let scrollbar_area = Rect::new(29, 1, 1, 8);
        let drag_start = ratatui::layout::Position { x: 29, y: 1 };
        let drag_event = MouseEvent {
            kind: MouseEventKind::Drag {
                drag_start_position: drag_start,
            },
            x: 29,
            y: 5,
        };
        assert!(scrollbar_area.contains(drag_event.into()));
        assert!(matches!(drag_event.kind, MouseEventKind::Drag { .. }));
    }

    #[test]
    fn test_scrollbar_bottom_click_exact() {
        let scrollbar_area = Rect::new(29, 1, 1, 10);

        // Click at the bottom of the scrollbar
        let event = MouseEvent {
            kind: MouseEventKind::LeftClick,
            x: 29,
            y: 10,
        };
        assert_eq!(
            calculate_scrollbar_position(event, scrollbar_area),
            Some(1.0)
        );

        // Click beyond the bottom of the scrollbar
        let event = MouseEvent {
            kind: MouseEventKind::LeftClick,
            x: 29,
            y: 15,
        };
        assert_eq!(calculate_scrollbar_position(event, scrollbar_area), None);
    }

    #[test]
    fn test_scrollbar_position_ratio_calculation() {
        let scrollbar_area = Rect::new(29, 1, 1, 10);

        let test_cases: Vec<(_, f64)> = vec![
            (1, 0.0),       // Top
            (3, 2.0 / 9.0), // ~20% position
            (5, 4.0 / 9.0), // ~40% position
            (6, 5.0 / 9.0), // ~50% position
            (8, 7.0 / 9.0), // ~70% position
            (10, 1.0),      // Bottom
        ];

        for (click_y, expected_target) in test_cases {
            let event = MouseEvent {
                kind: MouseEventKind::LeftClick,
                x: 29,
                y: click_y,
            };
            let result = calculate_scrollbar_position(event, scrollbar_area);
            assert!(result.is_some());
            assert!(
                (result.expect("scrollbar calculation should return a value") - expected_target)
                    .abs()
                    < 0.0001
            );
        }
    }
}
