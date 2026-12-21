// Derived from rmpc rmpc/src/ui/panes/search/mod.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: MPD find/search -> Apple Music search. The multi-field filter form
// Adapted: catalog-scope artist rows drill into the catalog artist page (`Top songs`/`Albums` groups via `artist_top_songs`/`artist_albums`); library-scope artists keep the 4b library-albums behavior; `Save` paths carry `duplicates_strategy`.
// becomes one query input + Catalog/Library scope + Songs/Albums/Artists/
// Playlists kind selector (`Backend::search`); sticker rating/liked filters,
// custom query, external commands and server playlists removed. Non-song
// results drill into their songs (`album_songs`/`library_artist_albums`/
// `playlist_songs`); songs keep upstream's play/enqueue/save/favorite/
// context-menu actions adapted to 4a's library playlists. `Client` ->
// `dyn Backend`, `MpdQueryResult` -> `QueryResult`, `Enqueue::File` ->
// `Enqueue::Song`.
mod inputs;

use anyhow::Result;
use enum_map::EnumMap;
use itertools::Itertools;
use ratatui::{
    layout::{Constraint, Layout, Rect},
    text::Span,
    widgets::{Block, Borders, List, ListItem, ListState, Padding},
};

use super::Pane;
use crate::{
    backend::{QueryResult, resolve_and_enqueue},
    config::{
        keys::{
            CommonAction,
            actions::{AddKind, AutoplayKind, CopyContent, CopyContentsKind, Position, SaveKind},
        },
        tabs::PaneType,
        theme::properties::{Property, SongProperty},
    },
    ctx::Ctx,
    model::{AlbumSummary, ArtistSummary, Enqueue, PlaylistSummary, SearchKind, SearchScope, Song},
    shared::{
        clipboard::Clipboard,
        keys::ActionEvent,
        macros::{modal, status_info, status_warn},
        mouse_event::{MouseEvent, MouseEventKind, calculate_scrollbar_position},
    },
    ui::{
        UiEvent,
        dirstack::{Dir, DirStackItem},
        input::InputResultEvent,
        modals::menu::{
            add_to_named_playlist, add_to_playlist_or_show_modal, create_add_modal,
            create_copy_to_clipboard_modal, modal::MenuModal,
        },
        panes::search::inputs::{ActionResult, InputGroups},
        widgets::browser::BrowserArea,
    },
};

const SEARCH: &str = "search";
const DRILL: &str = "search_drill";

/// One row in the results list: either a song or a drillable
/// album/artist/playlist summary.
#[derive(Debug, Clone)]
pub enum SearchItem {
    Song(Song),
    Album(AlbumSummary),
    Artist(ArtistSummary),
    Playlist(PlaylistSummary),
    /// Non-interactive group label used inside the catalog artist page
    /// ("Top songs", "Albums").
    Section(String),
}

impl SearchItem {
    pub(crate) fn display_name(&self) -> String {
        match self {
            SearchItem::Song(song) => song
                .metadata
                .get("title")
                .map_or_else(|| song.file.clone(), |t| t.first().to_owned()),
            SearchItem::Album(album) => match album.year {
                Some(year) => format!("{} -- {} ({year})", album.artist, album.name),
                None => format!("{} -- {}", album.artist, album.name),
            },
            SearchItem::Artist(artist) => artist.name.clone(),
            SearchItem::Playlist(playlist) => playlist.name.clone(),
            SearchItem::Section(label) => label.clone(),
        }
    }

    fn kind_label(&self) -> &'static str {
        match self {
            SearchItem::Song(_) => "Song",
            SearchItem::Album(_) => "Album",
            SearchItem::Artist(_) => "Artist",
            SearchItem::Playlist(_) => "Playlist",
            SearchItem::Section(_) => "",
        }
    }
}

impl DirStackItem for SearchItem {
    fn as_path(&self) -> &str {
        match self {
            SearchItem::Song(song) => &song.file,
            SearchItem::Album(album) => &album.id,
            SearchItem::Artist(artist) => &artist.id,
            SearchItem::Playlist(playlist) => &playlist.id,
            SearchItem::Section(label) => label.as_str(),
        }
    }

    fn is_file(&self) -> bool {
        matches!(self, SearchItem::Song(_))
    }

    fn to_file_preview(&self, ctx: &Ctx) -> Vec<crate::backend::PreviewGroup> {
        match self {
            SearchItem::Song(song) => song.to_file_preview(ctx),
            SearchItem::Album(album) => {
                let mut group = crate::backend::PreviewGroup::new(
                    Some("Album"),
                    Some(ctx.config.theme.preview_metadata_group_style),
                );
                group.push(ListItem::new(format!("Name:   {}", album.name)));
                group.push(ListItem::new(format!("Artist: {}", album.artist)));
                if let Some(year) = album.year {
                    group.push(ListItem::new(format!("Year:   {year}")));
                }
                group.push(ListItem::new(format!("Tracks: {}", album.track_count)));
                vec![group]
            }
            SearchItem::Artist(artist) => {
                let mut group = crate::backend::PreviewGroup::new(
                    Some("Artist"),
                    Some(ctx.config.theme.preview_metadata_group_style),
                );
                group.push(ListItem::new(format!("Name: {}", artist.name)));
                vec![group]
            }
            SearchItem::Playlist(playlist) => {
                let mut group = crate::backend::PreviewGroup::new(
                    Some("Playlist"),
                    Some(ctx.config.theme.preview_metadata_group_style),
                );
                group.push(ListItem::new(format!("Name: {}", playlist.name)));
                vec![group]
            }
            SearchItem::Section(_) => Vec::new(),
        }
    }

    fn matches(&self, song_format: &[Property<SongProperty>], ctx: &Ctx, filter: &str) -> bool {
        match self {
            SearchItem::Song(song) => song.matches(song_format, ctx, filter),
            _ => self
                .display_name()
                .to_lowercase()
                .contains(&filter.to_lowercase()),
        }
    }

    fn to_list_item<'a>(
        &self,
        song_format: &[Property<SongProperty>],
        ctx: &Ctx,
        is_marked: bool,
        is_current: bool,
        matches_filter: bool,
        additional_content: Option<String>,
    ) -> ListItem<'a> {
        if let SearchItem::Song(song) = self {
            song.to_list_item(
                song_format,
                ctx,
                is_marked,
                is_current,
                matches_filter,
                additional_content,
            )
        } else {
            // Non-song rows render like upstream's directory rows:
            // marker + name, with the kind as trailing content.
            let config = &ctx.config;
            let marker_style = crate::ui::dirstack::marker_style(ctx, is_current, matches_filter);
            let marker_span = if is_marked {
                Span::styled(config.theme.symbols.marker.clone(), marker_style)
            } else {
                Span::from(" ".repeat(config.theme.symbols.marker.chars().count()))
            };
            let mut value = ratatui::text::Line::from(vec![
                marker_span,
                Span::styled(format!("[{}] ", self.kind_label()), config.as_text_style()),
                Span::from(self.display_name()),
            ]);
            if let Some(content) = additional_content {
                value.push_span(Span::raw(content));
            }
            if is_current {
                ListItem::from(value).style(config.theme.current_item_style)
            } else if matches_filter {
                ListItem::from(value).style(config.theme.highlighted_item_style)
            } else {
                ListItem::from(value)
            }
        }
    }

    fn format(&self, format: &[Property<SongProperty>], sep: &str, ctx: &Ctx) -> String {
        match self {
            SearchItem::Song(song) => <Song as DirStackItem>::format(song, format, sep, ctx),
            _ => self.display_name(),
        }
    }
}

#[derive(Debug)]
pub struct SearchPane {
    inputs: InputGroups,
    phase: Phase,
    songs_dir: Dir<SearchItem, ListState>,
    /// History stack for drilling into Artist -> Album -> Songs so `h`/`Esc`
    /// steps cleanly back to the previous level instead of losing results.
    drill_stack: Vec<Vec<SearchItem>>,
    /// Display labels matching `drill_stack` for the drill breadcrumb header.
    drill_crumbs: Vec<String>,
    column_areas: EnumMap<BrowserArea, Rect>,
    /// Scope of the last executed search; decides whether an artist drill
    /// shows the catalog artist page (Catalog) or library albums (Library).
    last_scope: SearchScope,
    /// Monotonic generation for `SEARCH` and `DRILL` queries so out-of-order
    /// replies from the parallel catalog worker pool never overwrite newer
    /// search results or popped drill levels.
    results_generation: u64,
}

impl SearchPane {
    pub fn new(ctx: &Ctx) -> Self {
        let config = &ctx.config;

        let inputs = InputGroups::builder()
            .ctx(ctx)
            .search_button(config.search.search_button)
            .text_style(config.as_text_style())
            .separator_style(config.theme.borders_style)
            .current_item_style(
                config
                    .as_text_style()
                    .patch(config.theme.current_item_style),
            )
            .highlight_item_style(
                config
                    .as_text_style()
                    .patch(config.theme.highlighted_item_style),
            )
            .build();

        Self {
            phase: Phase::Search,
            songs_dir: Dir::default(),
            drill_stack: Vec::new(),
            drill_crumbs: Vec::new(),
            inputs,
            column_areas: EnumMap::default(),
            last_scope: SearchScope::Catalog,
            results_generation: 0,
        }
    }

    fn next_results_generation(&mut self) -> u64 {
        self.results_generation = self.results_generation.wrapping_add(1);
        self.results_generation
    }

    fn select_first_actionable(&mut self, scrolloff: usize) {
        if let Some(idx) = self
            .songs_dir
            .items
            .iter()
            .position(|item| !matches!(item, SearchItem::Section(_)))
        {
            self.songs_dir.select_idx(idx, scrolloff);
        }
    }

    fn move_results(&mut self, down: bool, ctx: &Ctx) {
        let len = self.songs_dir.items.len();
        if len == 0 {
            return;
        }
        for _ in 0..len {
            if down {
                self.songs_dir
                    .next(ctx.config.scrolloff, ctx.config.wrap_navigation);
            } else {
                self.songs_dir
                    .prev(ctx.config.scrolloff, ctx.config.wrap_navigation);
            }
            if !matches!(self.songs_dir.selected(), Some(SearchItem::Section(_))) {
                break;
            }
        }
    }

    fn items<'a>(&'a self, all: bool) -> Box<dyn Iterator<Item = (usize, &'a SearchItem)> + 'a> {
        if all {
            Box::new(self.songs_dir.items.iter().enumerate())
        } else if !self.songs_dir.marked().is_empty() {
            Box::new(
                self.songs_dir
                    .marked()
                    .iter()
                    .map(|idx| (*idx, &self.songs_dir.items[*idx])),
            )
        } else if let Some(item) = self.songs_dir.selected_with_idx() {
            Box::new(std::iter::once(item))
        } else {
            Box::new(std::iter::empty::<(usize, &SearchItem)>())
        }
    }

    /// Songs among the selected/marked items, for enqueue/save/favorite.
    fn song_uris(&self, all: bool) -> Vec<String> {
        self.items(all)
            .filter_map(|(_, item)| match item {
                SearchItem::Song(song) => Some(song.file.clone()),
                _ => None,
            })
            .collect()
    }

    fn enqueue(&self, all: bool) -> (Option<usize>, Vec<Enqueue>) {
        let hovered = self
            .songs_dir
            .selected()
            .filter(|item| item.is_file())
            .map(|item| item.as_path().to_owned());
        let mut hovered_idx = None;
        let mut result = Vec::new();

        for (_, item) in self.items(all) {
            match item {
                SearchItem::Song(song) => {
                    let uri = song.file.clone();
                    if hovered.as_deref() == Some(uri.as_str()) {
                        hovered_idx = Some(result.len());
                    }
                    result.push(Enqueue::Song { uri });
                }
                SearchItem::Album(album) => result.push(Enqueue::Album {
                    id: album.id.clone(),
                }),
                SearchItem::Artist(artist) => result.push(Enqueue::Artist {
                    id: artist.id.clone(),
                }),
                SearchItem::Playlist(playlist) => result.push(Enqueue::Playlist {
                    id: playlist.id.clone(),
                }),
                SearchItem::Section(_) => {}
            }
        }

        (hovered_idx, result)
    }

    fn render_song_column(
        &mut self,
        frame: &mut ratatui::prelude::Frame<'_>,
        area: ratatui::prelude::Rect,
        ctx: &Ctx,
    ) {
        let config = &ctx.config;
        let column_right_padding: u16 = config.theme.scrollbar.is_some().into();
        let title = self.songs_dir.filter_text(area.width, ctx);

        let block = {
            let mut b = Block::default();
            if let Some(title) = title {
                b = b.title(title);
            } else if !self.drill_crumbs.is_empty() {
                b = b
                    .borders(Borders::TOP)
                    .border_style(config.theme.borders_style)
                    .title(format!(" ← {} ", self.drill_crumbs.join(" / ")));
            }
            b.padding(Padding::new(0, column_right_padding, 0, 0))
        };
        let current = List::new(
            self.songs_dir
                .to_list_items(ctx.config.theme.browser_song_format.0.as_slice(), ctx),
        )
        .style(config.as_text_style())
        .highlight_style(config.theme.current_item_style);
        let directory = &mut self.songs_dir;

        directory
            .state
            .set_content_and_viewport_len(directory.items.len(), area.height.into());
        if !directory.items.is_empty() && directory.state.get_selected().is_none() {
            directory.state.select(Some(0), 0);
        }
        let inner_block = block.inner(area);

        self.column_areas[BrowserArea::Current] = inner_block;
        self.column_areas[BrowserArea::Scrollbar] = if matches!(self.phase, Phase::BrowseResults) {
            area
        } else {
            Rect::default()
        };
        frame.render_widget(block, area);
        frame.render_stateful_widget(current, inner_block, directory.state.as_render_state_ref());
        if let Some(scrollbar) = config.as_styled_scrollbar() {
            frame.render_stateful_widget(
                scrollbar,
                self.column_areas[BrowserArea::Scrollbar],
                directory.state.as_scrollbar_state_ref(),
            );
        }
    }

    fn maybe_search_on_change(&mut self, ctx: &Ctx) {
        if !ctx.config.search.search_button {
            self.search(ctx);
        }
    }

    fn search(&mut self, ctx: &Ctx) {
        let query = self.inputs.query(ctx);
        let scope = self.inputs.scope();
        let kind = self.inputs.kind();
        let generation = self.next_results_generation();

        if query.is_empty() {
            // Empty query: clear results without hitting the backend.
            let _ = std::mem::take(&mut self.songs_dir);
            self.drill_stack.clear();
            self.drill_crumbs.clear();
            return;
        }

        self.last_scope = scope;
        self.drill_stack.clear();
        self.drill_crumbs.clear();
        ctx.query()
            .id(SEARCH)
            .replace_id(SEARCH)
            .target(PaneType::Search)
            .lane(crate::backend::Lane::Catalog)
            .query(move |client| {
                Ok(QueryResult::Generated {
                    generation,
                    inner: Box::new(QueryResult::SearchList(Box::new(
                        client.search(&query, scope, kind)?,
                    ))),
                })
            });
    }

    /// Drill into the selected non-song result. Catalog-scope artists show
    /// the catalog artist page ("Top songs" + "Albums" groups); every other
    /// item fetches its songs and replaces the results list.
    fn drill_into(&mut self, item: &SearchItem, ctx: &Ctx) {
        if matches!(item, SearchItem::Song(_) | SearchItem::Section(_)) {
            return;
        }
        let generation = self.next_results_generation();
        if !self.songs_dir.items.is_empty() {
            self.drill_stack.push(self.songs_dir.items.clone());
            self.drill_crumbs.push(item.display_name());
        }
        if let SearchItem::Artist(artist) = item
            && self.last_scope == SearchScope::Catalog
        {
            let id = artist
                .catalog_id
                .clone()
                .unwrap_or_else(|| artist.id.clone());
            ctx.query()
                .id(DRILL)
                .replace_id(DRILL)
                .target(PaneType::Search)
                .lane(crate::backend::Lane::Catalog)
                .query(move |client| {
                    Ok(QueryResult::Generated {
                        generation,
                        inner: Box::new(QueryResult::ArtistPage {
                            top_songs: client.artist_top_songs(&id)?,
                            albums: client.artist_albums(&id)?,
                            similar_artists: client.similar_artists(&id).unwrap_or_default(),
                            path: None,
                        }),
                    })
                });
            return;
        }

        let (id, kind, catalog_id) = match item {
            SearchItem::Album(album) => (
                album.id.clone(),
                SearchKind::Albums,
                album.catalog_id.clone(),
            ),
            SearchItem::Artist(artist) => (
                artist.id.clone(),
                SearchKind::Artists,
                artist.catalog_id.clone(),
            ),
            SearchItem::Playlist(playlist) => (playlist.id.clone(), SearchKind::Playlists, None),
            SearchItem::Song(_) | SearchItem::Section(_) => return,
        };

        ctx.query()
            .id(DRILL)
            .replace_id(DRILL)
            .target(PaneType::Search)
            .lane(crate::backend::Lane::Catalog)
            .query(move |client| {
                let data = match kind {
                    SearchKind::Albums => client.album_songs(&id)?,
                    SearchKind::Artists => {
                        let artist = ArtistSummary {
                            id: id.clone(),
                            name: String::new(),
                            catalog_id,
                        };
                        let mut songs = Vec::new();
                        for album in client.library_artist_albums(&artist)? {
                            songs.extend(client.album_songs(&album.id)?);
                        }
                        songs
                    }
                    SearchKind::Playlists => client.playlist_songs(&id)?,
                    SearchKind::All | SearchKind::Songs => Vec::new(),
                };
                Ok(QueryResult::Generated {
                    generation,
                    inner: Box::new(QueryResult::SongsList { data, path: None }),
                })
            });
    }

    fn handle_search_phase_action(&mut self, event: &mut ActionEvent, ctx: &mut Ctx) -> Result<()> {
        if let Some(action) = event.claim_common() {
            match action.to_owned() {
                CommonAction::Up => {
                    self.inputs.prev_non_wrapping();
                    ctx.render()?;
                }
                CommonAction::Down => {
                    self.inputs.next_non_wrapping();
                    ctx.render()?;
                }
                CommonAction::Confirm => {
                    match self.inputs.activate_focused(ctx) {
                        ActionResult::Search => {
                            self.search(ctx);
                        }
                        ActionResult::Reset => {
                            self.inputs.reset_focused(ctx);
                            self.songs_dir = Dir::default();
                            self.drill_stack.clear();
                            self.drill_crumbs.clear();
                        }
                        ActionResult::None => {}
                    }
                    ctx.render()?;
                }
                CommonAction::Close => {
                    ctx.input.normal_mode();
                    self.phase = Phase::Search;
                    self.maybe_search_on_change(ctx);

                    ctx.render()?;
                }
                CommonAction::Right => {
                    if self.songs_dir.items.is_empty() {
                        self.inputs.enter_insert_mode(ctx);
                    } else {
                        self.phase = Phase::BrowseResults;
                        if matches!(
                            self.songs_dir.selected(),
                            None | Some(SearchItem::Section(_))
                        ) {
                            self.select_first_actionable(ctx.config.scrolloff);
                        }
                    }
                    ctx.render()?;
                }
                CommonAction::FocusInput => {
                    self.inputs.focus_query_insert(ctx);
                    ctx.render()?;
                }
                _ => {
                    event.abandon();
                }
            }
        }

        Ok(())
    }

    fn handle_result_phase_action(&mut self, event: &mut ActionEvent, ctx: &mut Ctx) -> Result<()> {
        let Phase::BrowseResults = &mut self.phase else {
            return Ok(());
        };
        if let Some(action) = event.claim_global() {
            let _ = action;
            event.abandon();
        } else if let Some(action) = event.claim_common() {
            match action.to_owned() {
                CommonAction::Down => {
                    self.move_results(true, ctx);
                    ctx.render()?;
                }
                CommonAction::Up => {
                    self.move_results(false, ctx);
                    ctx.render()?;
                }
                CommonAction::MoveDown => {}
                CommonAction::MoveUp => {}
                CommonAction::DownHalf => {
                    self.songs_dir.next_half_viewport(ctx.config.scrolloff);
                    ctx.render()?;
                }
                CommonAction::UpHalf => {
                    self.songs_dir.prev_half_viewport(ctx.config.scrolloff);
                    ctx.render()?;
                }
                CommonAction::PageDown => {
                    self.songs_dir.next_viewport(ctx.config.scrolloff);
                    ctx.render()?;
                }
                CommonAction::PageUp => {
                    self.songs_dir.prev_viewport(ctx.config.scrolloff);
                    ctx.render()?;
                }
                CommonAction::Right => {
                    // Drill into albums/artists/playlists; enqueue songs.
                    if let Some(item) = self.songs_dir.selected().cloned() {
                        if item.is_file() {
                            let uri = item.as_path().to_owned();
                            ctx.command(move |_, client| {
                                client.add_to_queue(&uri, None)?;
                                Ok(())
                            });
                        } else {
                            self.drill_into(&item, ctx);
                        }
                    }
                    ctx.render()?;
                }
                CommonAction::Left => {
                    if let Some(prev) = self.drill_stack.pop() {
                        self.drill_crumbs.pop();
                        self.songs_dir = Dir::new(prev);
                        self.select_first_actionable(ctx.config.scrolloff);
                    } else {
                        self.phase = Phase::Search;
                    }
                    ctx.render()?;
                }
                CommonAction::Top => {
                    self.songs_dir.first();
                    ctx.render()?;
                }
                CommonAction::Bottom => {
                    self.songs_dir.last();
                    ctx.render()?;
                }
                CommonAction::ScrollFocusedToTop => {
                    self.songs_dir.scroll_focused_to_top(ctx.config.scrolloff);
                    ctx.render()?;
                }
                CommonAction::ScrollFocusedToMiddle => {
                    self.songs_dir
                        .scroll_focused_to_middle(ctx.config.scrolloff);
                    ctx.render()?;
                }
                CommonAction::ScrollFocusedToBottom => {
                    self.songs_dir
                        .scroll_focused_to_bottom(ctx.config.scrolloff);
                    ctx.render()?;
                }
                CommonAction::EnterSearch => {
                    self.songs_dir.set_filter_active(true);
                    ctx.input.insert_mode(self.songs_dir.filter_buffer_id);
                    ctx.input.clear_buffer(self.songs_dir.filter_buffer_id);
                    ctx.render()?;
                }
                CommonAction::NextResult => {
                    self.songs_dir
                        .jump_next_matching(ctx.config.theme.browser_song_format.0.as_slice(), ctx);
                    ctx.render()?;
                }
                CommonAction::PreviousResult => {
                    self.songs_dir.jump_previous_matching(
                        ctx.config.theme.browser_song_format.0.as_slice(),
                        ctx,
                    );
                    ctx.render()?;
                }
                CommonAction::Select => {
                    self.songs_dir.toggle_mark_selected();
                    self.songs_dir
                        .next(ctx.config.scrolloff, ctx.config.wrap_navigation);
                    ctx.render()?;
                }
                CommonAction::InvertSelection => {
                    self.songs_dir.invert_marked();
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
                        .map(|(_, item)| {
                            <SearchItem as DirStackItem>::format(item, format, "", ctx)
                        })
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
                CommonAction::Close if !self.songs_dir.marked().is_empty() => {
                    self.songs_dir.marked_mut().clear();
                    ctx.render()?;
                }
                CommonAction::Rename => {}
                CommonAction::Delete => {}
                CommonAction::Close => {
                    if let Some(prev) = self.drill_stack.pop() {
                        self.next_results_generation();
                        self.drill_crumbs.pop();
                        self.songs_dir = Dir::new(prev);
                        self.select_first_actionable(ctx.config.scrolloff);
                    } else {
                        self.phase = Phase::Search;
                    }
                    ctx.render()?;
                }
                CommonAction::Confirm if self.songs_dir.marked().is_empty() => {
                    if let Some(item) = self.songs_dir.selected().cloned() {
                        if item.is_file() {
                            let (hovered_song_idx, items) = self.enqueue(true);
                            let current_song_idx = ctx.current_song_index();
                            if !items.is_empty() {
                                resolve_and_enqueue(
                                    ctx,
                                    items,
                                    Position::Replace,
                                    AutoplayKind::Hovered,
                                    current_song_idx,
                                    hovered_song_idx,
                                );
                            }
                        } else {
                            self.drill_into(&item, ctx);
                        }
                    }
                    ctx.render()?;
                }
                CommonAction::Confirm => {}
                CommonAction::FocusInput => {
                    self.phase = Phase::Search;
                    self.inputs.focus_query_insert(ctx);
                    ctx.render()?;
                }
                CommonAction::AddOptions {
                    kind: AddKind::Action(opts),
                } => {
                    let (hovered_song_idx, enqueue) = self.enqueue(opts.all);
                    if !enqueue.is_empty() {
                        let current_song_idx = ctx.current_song_index();
                        resolve_and_enqueue(
                            ctx,
                            enqueue,
                            opts.position,
                            opts.autoplay,
                            current_song_idx,
                            hovered_song_idx,
                        );
                    }
                }
                CommonAction::AddOptions {
                    kind: AddKind::Modal(opts),
                } => {
                    let opts = opts
                        .iter()
                        .map(|(label, opts)| {
                            let (hovered_song_idx, enqueue) = self.enqueue(opts.all);
                            (label.to_owned(), *opts, (enqueue, hovered_song_idx))
                        })
                        .collect_vec();

                    modal!(ctx, create_add_modal(opts, ctx));
                }
                CommonAction::PaneDown => {}
                CommonAction::PaneUp => {}
                CommonAction::PaneRight => {}
                CommonAction::PaneLeft => {}
                CommonAction::ShowInfo => {}
                CommonAction::ContextMenu => {
                    self.open_result_phase_context_menu(ctx);
                }
                CommonAction::ToggleFavorite => {
                    let uris = self.song_uris(false);
                    if uris.is_empty() {
                        status_warn!("No songs to favorite");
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
                        SaveKind::Playlist {
                            name,
                            all,
                            duplicates_strategy,
                        },
                    current: false,
                } => {
                    let song_uris = self.song_uris(all);
                    if song_uris.is_empty() {
                        status_warn!("No songs selected to save");
                        return Ok(());
                    }

                    add_to_named_playlist(name.clone(), song_uris, duplicates_strategy, ctx);
                }
                CommonAction::Save {
                    kind:
                        SaveKind::Modal {
                            all,
                            duplicates_strategy,
                        },
                    current: false,
                } => {
                    let song_uris = self.song_uris(all);
                    if song_uris.is_empty() {
                        status_warn!("No songs selected to save");
                        return Ok(());
                    }

                    add_to_playlist_or_show_modal(song_uris, duplicates_strategy, ctx);
                }
                CommonAction::DeleteFromPlaylist { .. } => {
                    // Search results are not inside a playlist.
                }
            }
        }

        Ok(())
    }

    fn open_result_phase_context_menu(&self, ctx: &Ctx) {
        let modal = MenuModal::new(ctx)
            .list_section(ctx, move |mut section| {
                if !self.songs_dir.items.is_empty() {
                    let (_, selected_enqueue) = self.enqueue(false);
                    if !selected_enqueue.is_empty() {
                        let play_enqueue = selected_enqueue.clone();
                        section.add_item("Play  (P)", move |ctx| {
                            crate::backend::enqueue_on_catalog_then_player(
                                ctx,
                                play_enqueue.clone(),
                                Some(0),
                                None,
                                true,
                            );
                            Ok(())
                        });
                        let next_enqueue = selected_enqueue.clone();
                        section.add_item("Play next", move |ctx| {
                            crate::backend::enqueue_on_catalog_then_player(
                                ctx,
                                next_enqueue.clone(),
                                None,
                                Some(crate::model::QueuePosition::RelativeAdd(0)),
                                false,
                            );
                            Ok(())
                        });
                        let add_enqueue = selected_enqueue.clone();
                        section.add_item("Add to queue  (a)", move |ctx| {
                            crate::backend::enqueue_on_catalog_then_player(
                                ctx,
                                add_enqueue.clone(),
                                None,
                                None,
                                false,
                            );
                            Ok(())
                        });
                    }
                    let (_, enqueue) = self.enqueue(true);
                    if !enqueue.is_empty() {
                        let play_all = enqueue.clone();
                        section.add_item("Play all", move |ctx| {
                            crate::backend::enqueue_on_catalog_then_player(
                                ctx,
                                play_all.clone(),
                                Some(0),
                                None,
                                true,
                            );
                            Ok(())
                        });
                        let enqueue_clone = enqueue.clone();
                        section.add_item("Add all to queue  (A)", move |ctx| {
                            crate::backend::enqueue_on_catalog_then_player(
                                ctx,
                                enqueue_clone.clone(),
                                None,
                                None,
                                false,
                            );
                            Ok(())
                        });

                        let song_uris = self.song_uris(true);
                        section.add_item("Create playlist from all", move |ctx| {
                            modal!(
                                ctx,
                                crate::ui::modals::input_modal::InputModal::new(ctx)
                                    .title("Create new playlist")
                                    .confirm_label("Save")
                                    .input_label("Playlist name:")
                                    .on_confirm(move |ctx, value| {
                                        let name = value.to_owned();
                                        let uris = song_uris.clone();
                                        ctx.catalog_command(move |_, client| {
                                            let playlist = client.create_playlist(&name)?;
                                            client.add_to_playlist(&playlist.id, &uris)?;
                                            Ok(())
                                        });
                                        Ok(())
                                    })
                            );
                            Ok(())
                        });

                        let song_uris = self.song_uris(true);
                        section.add_item("Add all to playlist", move |ctx| {
                            add_to_playlist_or_show_modal(
                                song_uris,
                                crate::config::keys::actions::DuplicateStrategy::default(),
                                ctx,
                            );
                            Ok(())
                        });
                    }
                }
                Some(section)
            })
            .list_section(ctx, |mut section| {
                let song_uris = self.song_uris(false);
                if !song_uris.is_empty() {
                    let fav_uris = song_uris.clone();
                    section.add_item("Toggle favorite  (r)", move |ctx| {
                        let favorite = fav_uris.iter().any(|u| ctx.is_favorite(u) != Some(true));
                        ctx.toggle_favorites(fav_uris.clone(), favorite);
                        Ok(())
                    });
                    section.add_item("Add to playlist", move |ctx| {
                        add_to_playlist_or_show_modal(
                            song_uris,
                            crate::config::keys::actions::DuplicateStrategy::default(),
                            ctx,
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
                section.add_item("Cancel  (Esc)", |_| Ok(()));
                Some(section)
            })
            .build();
        modal!(ctx, modal);
    }

    fn scrollbar_area(&self) -> Option<Rect> {
        let area = self.column_areas[BrowserArea::Scrollbar];
        if area.width > 0 { Some(area) } else { None }
    }

    fn handle_scrollbar_interaction(&mut self, event: MouseEvent, ctx: &Ctx) -> Result<bool> {
        if !matches!(self.phase, Phase::BrowseResults) {
            return Ok(false);
        }
        let Some(_) = ctx.config.theme.scrollbar else {
            return Ok(false);
        };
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
            self.songs_dir.scroll_to(perc, ctx.config.scrolloff);
            ctx.render()?;
            return Ok(true);
        }

        Ok(false)
    }
}

impl Pane for SearchPane {
    fn render(
        &mut self,
        frame: &mut ratatui::prelude::Frame,
        area: ratatui::prelude::Rect,
        ctx: &Ctx,
    ) -> anyhow::Result<()> {
        let widths = &ctx.config.theme.column_widths;
        let [previous_area, current_area_init, preview_area] = *Layout::horizontal([
            Constraint::Percentage(widths[0]),
            Constraint::Percentage(widths[1]),
            Constraint::Percentage(widths[2]),
        ])
        .split(area) else {
            return Ok(());
        };

        frame.render_widget(
            Block::default()
                .borders(Borders::RIGHT)
                .border_style(ctx.config.theme.borders_style),
            previous_area,
        );
        frame.render_widget(
            Block::default()
                .borders(Borders::RIGHT)
                .border_style(ctx.config.theme.borders_style),
            current_area_init,
        );
        let previous_area = Rect {
            x: previous_area.x,
            y: previous_area.y,
            width: previous_area.width.saturating_sub(1),
            height: previous_area.height,
        };
        let current_area = Rect {
            x: current_area_init.x,
            y: current_area_init.y,
            width: current_area_init.width.saturating_sub(1),
            height: current_area_init.height,
        };

        match self.phase {
            Phase::Search => {
                self.column_areas[BrowserArea::Current] = current_area;
                self.inputs.render(current_area, frame.buffer_mut(), ctx);

                // Render only the part of the preview that is actually supposed
                // to be shown
                let offset = self.songs_dir.state.offset();
                let items = self.songs_dir.to_list_items_range(
                    offset..offset + previous_area.height as usize,
                    ctx.config.theme.browser_song_format.0.as_slice(),
                    ctx,
                );
                let preview = List::new(items).style(ctx.config.as_text_style());
                frame.render_widget(preview, preview_area);
            }
            Phase::BrowseResults => {
                self.render_song_column(frame, current_area, ctx);
                self.inputs.render(previous_area, frame.buffer_mut(), ctx);
                if let Some(item) = self.songs_dir.selected() {
                    let preview = item.to_file_preview(ctx);
                    let mut result = Vec::new();
                    for group in preview {
                        if let Some(name) = group.name {
                            let mut item = ListItem::new(name);
                            if let Some(style) = group.header_style {
                                item = item.style(style);
                            }
                            result.push(item);
                        }
                        result.extend(group.items.clone());
                        result.push(ListItem::new(Span::raw("")));
                    }
                    let preview = List::new(result).style(ctx.config.as_text_style());
                    frame.render_widget(preview, preview_area);
                }
            }
        }

        self.column_areas[BrowserArea::Previous] = previous_area;
        self.column_areas[BrowserArea::Preview] = preview_area;

        Ok(())
    }

    fn on_event(&mut self, event: &mut UiEvent, _is_visible: bool, ctx: &Ctx) -> Result<()> {
        match event {
            UiEvent::Database => {
                self.next_results_generation();
                self.songs_dir = Dir::default();
                self.drill_stack.clear();
                self.drill_crumbs.clear();
                self.phase = Phase::Search;
                status_warn!(
                    "The library has been updated. The current tab has been reinitialized to prevent inconsistent behaviour."
                );
            }
            UiEvent::Reconnected => {
                self.next_results_generation();
                self.phase = Phase::Search;
                self.songs_dir = Dir::default();
                self.drill_stack.clear();
                self.drill_crumbs.clear();
            }
            UiEvent::ConfigChanged => {
                *self = Self::new(ctx);
            }
            _ => {}
        }
        Ok(())
    }

    fn on_query_finished(
        &mut self,
        id: &'static str,
        data: QueryResult,
        _is_visible: bool,
        ctx: &Ctx,
    ) -> Result<()> {
        let data = match data {
            QueryResult::Generated { generation, inner } => {
                if generation != self.results_generation {
                    log::debug!(
                        id,
                        generation,
                        current = self.results_generation;
                        "Dropping stale search/drill response"
                    );
                    return Ok(());
                }
                *inner
            }
            other => other,
        };
        match (id, data) {
            (SEARCH, QueryResult::SearchList(results)) => {
                let items: Vec<SearchItem> = match self.inputs.kind() {
                    SearchKind::All => {
                        let mut out = Vec::new();
                        if !results.songs.is_empty() {
                            out.push(SearchItem::Section("Songs".to_owned()));
                            out.extend(results.songs.iter().cloned().map(SearchItem::Song));
                        }
                        if !results.artists.is_empty() {
                            out.push(SearchItem::Section("Artists".to_owned()));
                            out.extend(results.artists.iter().cloned().map(SearchItem::Artist));
                        }
                        if !results.albums.is_empty() {
                            out.push(SearchItem::Section("Albums".to_owned()));
                            out.extend(results.albums.iter().cloned().map(SearchItem::Album));
                        }
                        if !results.playlists.is_empty() {
                            out.push(SearchItem::Section("Playlists".to_owned()));
                            out.extend(results.playlists.iter().cloned().map(SearchItem::Playlist));
                        }
                        out
                    }
                    SearchKind::Songs => results
                        .songs
                        .iter()
                        .map(|s| SearchItem::Song(s.clone()))
                        .collect(),
                    SearchKind::Albums => results
                        .albums
                        .iter()
                        .map(|a| SearchItem::Album(a.clone()))
                        .collect(),
                    SearchKind::Artists => results
                        .artists
                        .iter()
                        .map(|a| SearchItem::Artist(a.clone()))
                        .collect(),
                    SearchKind::Playlists => results
                        .playlists
                        .iter()
                        .map(|p| SearchItem::Playlist(p.clone()))
                        .collect(),
                };
                let match_count = items
                    .iter()
                    .filter(|i| !matches!(i, SearchItem::Section(_)))
                    .count();
                status_info!("Found {match_count} matching items");
                self.songs_dir = Dir::new(items);
                self.select_first_actionable(ctx.config.scrolloff);
                ctx.render()?;
            }
            (DRILL, QueryResult::SongsList { data, .. }) => {
                self.songs_dir = Dir::new(data.into_iter().map(SearchItem::Song).collect());
                self.select_first_actionable(ctx.config.scrolloff);
                ctx.render()?;
            }
            (
                DRILL,
                QueryResult::ArtistPage {
                    top_songs, albums, ..
                },
            ) => {
                let mut items = vec![SearchItem::Section("Top songs".to_owned())];
                items.extend(top_songs.into_iter().map(SearchItem::Song));
                items.push(SearchItem::Section("Albums".to_owned()));
                items.extend(albums.into_iter().map(SearchItem::Album));
                self.songs_dir = Dir::new(items);
                self.select_first_actionable(ctx.config.scrolloff);
                ctx.render()?;
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_mouse_event(&mut self, event: MouseEvent, ctx: &Ctx) -> Result<()> {
        if self.handle_scrollbar_interaction(event, ctx)? {
            return Ok(());
        }

        match event.kind {
            MouseEventKind::LeftClick
                if self.column_areas[BrowserArea::Previous].contains(event.into()) =>
            {
                if let Some(prev) = self.drill_stack.pop() {
                    self.drill_crumbs.pop();
                    self.songs_dir = Dir::new(prev);
                    self.select_first_actionable(ctx.config.scrolloff);
                } else {
                    self.phase = Phase::Search;
                    self.inputs.focus_input_at(event.into());
                }
                ctx.render()?;
            }
            MouseEventKind::LeftClick
                if self.column_areas[BrowserArea::Preview].contains(event.into()) =>
            {
                match self.phase {
                    Phase::Search => {
                        if !self.songs_dir.items.is_empty() {
                            self.phase = Phase::BrowseResults;

                            let clicked_row: usize = event
                                .y
                                .saturating_sub(self.column_areas[BrowserArea::Preview].y)
                                .into();
                            if let Some(idx_to_select) =
                                self.songs_dir.state.get_at_rendered_row(clicked_row)
                            {
                                self.songs_dir.state.set_content_and_viewport_len(
                                    self.songs_dir.items.len(),
                                    self.column_areas[BrowserArea::Preview].height as usize,
                                );
                                self.songs_dir
                                    .select_idx(idx_to_select, ctx.config.scrolloff);
                            }

                            ctx.render()?;
                        }
                    }
                    Phase::BrowseResults => {
                        // Clicking the read-only `[Info]` / `[Tags]` preview panel
                        // should never accidentally enqueue songs.
                    }
                }
            }
            MouseEventKind::LeftClick
                if self.column_areas[BrowserArea::Current].contains(event.into()) =>
            {
                match self.phase {
                    Phase::Search => {
                        if ctx.input.is_insert_mode() {
                            self.phase = Phase::Search;
                            ctx.input.normal_mode();
                            self.maybe_search_on_change(ctx);
                        }

                        self.inputs.focus_input_at(event.into());
                        match self.inputs.activate_focused(ctx) {
                            ActionResult::Search => {
                                self.search(ctx);
                            }
                            ActionResult::Reset => {
                                self.inputs.reset_focused(ctx);
                                self.songs_dir = Dir::default();
                            }
                            ActionResult::None => {}
                        }
                        ctx.render()?;
                    }
                    Phase::BrowseResults => {
                        let clicked_row = event
                            .y
                            .saturating_sub(self.column_areas[BrowserArea::Current].y)
                            .into();

                        if let Some(idx) = self.songs_dir.state.get_at_rendered_row(clicked_row) {
                            self.songs_dir.select_idx(idx, ctx.config.scrolloff);

                            ctx.render()?;
                        }
                    }
                }
            }
            MouseEventKind::DoubleClick
                if self.column_areas[BrowserArea::Current].contains(event.into()) =>
            {
                match self.phase {
                    Phase::Search => {
                        self.inputs.focus_input_at(event.into());
                        match self.inputs.activate_focused(ctx) {
                            ActionResult::Search => {
                                self.search(ctx);
                            }
                            ActionResult::Reset => {
                                self.inputs.reset_focused(ctx);
                                self.songs_dir = Dir::default();
                            }
                            ActionResult::None => {}
                        }
                        ctx.render()?;
                    }
                    Phase::BrowseResults => {
                        let clicked_row = event
                            .y
                            .saturating_sub(self.column_areas[BrowserArea::Current].y)
                            .into();
                        if let Some(idx) = self.songs_dir.state.get_at_rendered_row(clicked_row) {
                            self.songs_dir.select_idx(idx, ctx.config.scrolloff);
                        }
                        if let Some(item) = self.songs_dir.selected().cloned() {
                            match item {
                                SearchItem::Song(_) => {
                                    let (hovered, items) = self.enqueue(false);
                                    let current_song_idx = ctx.current_song_index();
                                    if !items.is_empty() {
                                        resolve_and_enqueue(
                                            ctx,
                                            items,
                                            Position::Replace,
                                            AutoplayKind::Hovered,
                                            current_song_idx,
                                            hovered,
                                        );
                                    }
                                }
                                SearchItem::Album(_)
                                | SearchItem::Artist(_)
                                | SearchItem::Playlist(_) => {
                                    self.drill_into(&item, ctx);
                                }
                                SearchItem::Section(_) => {}
                            }
                        }
                        ctx.render()?;
                    }
                }
            }
            MouseEventKind::MiddleClick
                if self.column_areas[BrowserArea::Current].contains(event.into()) =>
            {
                if let Phase::BrowseResults = self.phase {
                    let clicked_row = event
                        .y
                        .saturating_sub(self.column_areas[BrowserArea::Current].y)
                        .into();
                    if let Some(idx) = self.songs_dir.state.get_at_rendered_row(clicked_row) {
                        self.songs_dir.select_idx(idx, ctx.config.scrolloff);
                        if let Some(item) = self.songs_dir.selected()
                            && item.is_file()
                        {
                            let uri = item.as_path().to_owned();
                            ctx.command(move |_, client| {
                                client.add_to_queue(&uri, None)?;
                                status_info!("Added '{uri}' to queue");
                                Ok(())
                            });
                        }
                        ctx.render()?;
                    }
                }
            }
            MouseEventKind::ScrollDown
                if self.column_areas[BrowserArea::Current].contains(event.into())
                    || self.column_areas[BrowserArea::Preview].contains(event.into()) =>
            {
                match self.phase {
                    Phase::Search => {
                        if ctx.input.is_insert_mode() {
                            ctx.input.normal_mode();
                            self.phase = Phase::Search;
                            self.maybe_search_on_change(ctx);
                        }
                        self.inputs.next_non_wrapping();
                        ctx.render()?;
                    }
                    Phase::BrowseResults => {
                        self.songs_dir
                            .scroll_down(ctx.config.scroll_amount, ctx.config.scrolloff);
                        ctx.render()?;
                    }
                }
            }
            MouseEventKind::ScrollUp
                if self.column_areas[BrowserArea::Current].contains(event.into())
                    || self.column_areas[BrowserArea::Preview].contains(event.into()) =>
            {
                match self.phase {
                    Phase::Search => {
                        if ctx.input.is_insert_mode() {
                            ctx.input.normal_mode();
                            self.phase = Phase::Search;
                            self.maybe_search_on_change(ctx);
                        }
                        self.inputs.prev_non_wrapping();
                        ctx.render()?;
                    }
                    Phase::BrowseResults => {
                        self.songs_dir
                            .scroll_up(ctx.config.scroll_amount, ctx.config.scrolloff);
                        ctx.render()?;
                    }
                }
            }
            MouseEventKind::RightClick
                if self.column_areas[BrowserArea::Current].contains(event.into()) =>
            {
                if let Phase::BrowseResults = self.phase {
                    let clicked_row = event
                        .y
                        .saturating_sub(self.column_areas[BrowserArea::Current].y)
                        .into();
                    if let Some(idx) = self.songs_dir.state.get_at_rendered_row(clicked_row) {
                        self.songs_dir.select_idx(idx, ctx.config.scrolloff);
                    }
                    self.open_result_phase_context_menu(ctx);
                    ctx.render()?;
                }
            }
            _ => {}
        }

        Ok(())
    }

    fn handle_insert_mode(&mut self, kind: InputResultEvent, ctx: &mut Ctx) -> Result<()> {
        match self.phase {
            Phase::Search => match kind {
                InputResultEvent::Push => {}
                InputResultEvent::Pop => {}
                InputResultEvent::Confirm => {
                    self.maybe_search_on_change(ctx);
                }
                InputResultEvent::NoChange => {}
                InputResultEvent::Cancel => {
                    self.maybe_search_on_change(ctx);
                }
            },
            Phase::BrowseResults => {
                let song_format = ctx.config.theme.browser_song_format.0.as_slice();
                match kind {
                    InputResultEvent::Push => {
                        self.songs_dir.recalculate_matched_items(song_format, ctx);
                        self.songs_dir.jump_first_matching(song_format, ctx);
                    }
                    InputResultEvent::Pop => {
                        self.songs_dir.recalculate_matched_items(song_format, ctx);
                    }
                    InputResultEvent::Confirm => {}
                    InputResultEvent::NoChange => {}
                    InputResultEvent::Cancel => {
                        self.songs_dir.set_filter_active(false);
                        ctx.input.clear_buffer(self.songs_dir.filter_buffer_id);
                    }
                }
            }
        }
        ctx.render()?;
        Ok(())
    }

    fn handle_action(&mut self, event: &mut ActionEvent, ctx: &mut Ctx) -> Result<()> {
        match self.phase {
            Phase::Search => {
                self.handle_search_phase_action(event, ctx)?;
            }
            Phase::BrowseResults => {
                self.handle_result_phase_action(event, ctx)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Phase {
    Search,
    BrowseResults,
}

#[cfg(test)]
impl SearchPane {
    pub(crate) fn set_query_for_test(&mut self, query: &str, ctx: &Ctx) {
        self.inputs.set_textbox_value(inputs::QUERY_KEY, query, ctx);
    }

    pub(crate) fn set_filters_for_test(
        &mut self,
        scope: crate::model::SearchScope,
        kind: crate::model::SearchKind,
    ) {
        self.inputs.set_filters(scope, kind);
    }

    pub(crate) fn run_search_for_test(&mut self, ctx: &Ctx) {
        self.search(ctx);
    }

    pub(crate) fn results_for_test(&self) -> &[SearchItem] {
        &self.songs_dir.items
    }

    pub(crate) fn drill_at_for_test(&mut self, idx: usize, ctx: &Ctx) {
        let item = self.songs_dir.items[idx].clone();
        self.drill_into(&item, ctx);
    }

    pub(crate) fn results_generation_for_test(&self) -> u64 {
        self.results_generation
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod generation_tests {
    use super::*;
    use crate::model::{SearchResults, Song};

    #[test]
    fn stale_search_generation_is_ignored() {
        let ctx = crate::tests::fixtures::ctx(
            crossbeam::channel::unbounded(),
            crossbeam::channel::unbounded(),
            crossbeam::channel::unbounded(),
        );
        let mut pane = SearchPane::new(&ctx);

        pane.set_query_for_test("first", &ctx);
        pane.run_search_for_test(&ctx);
        let gen1 = pane.results_generation_for_test();

        pane.set_query_for_test("second", &ctx);
        pane.run_search_for_test(&ctx);
        let gen2 = pane.results_generation_for_test();
        assert!(gen2 > gen1);

        let newer = SearchResults {
            songs: vec![Song {
                id: 1,
                file: "stream:newer".to_owned(),
                ..Default::default()
            }],
            ..Default::default()
        };
        pane.on_query_finished(
            SEARCH,
            QueryResult::Generated {
                generation: gen2,
                inner: Box::new(QueryResult::SearchList(Box::new(newer))),
            },
            true,
            &ctx,
        )
        .unwrap();
        assert_eq!(pane.results_for_test().len(), 2);

        let stale = SearchResults {
            songs: vec![
                Song {
                    id: 1,
                    file: "stream:stale-1".to_owned(),
                    ..Default::default()
                },
                Song {
                    id: 2,
                    file: "stream:stale-2".to_owned(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        pane.on_query_finished(
            SEARCH,
            QueryResult::Generated {
                generation: gen1,
                inner: Box::new(QueryResult::SearchList(Box::new(stale))),
            },
            true,
            &ctx,
        )
        .unwrap();
        assert_eq!(
            pane.results_for_test().len(),
            2,
            "stale search reply from earlier generation must not overwrite newer results"
        );
    }
}
