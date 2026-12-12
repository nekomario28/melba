// Derived from rmpc rmpc/src/ui/panes/tag_browser.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: Apple Music library browse instead of MPD tag listing. Upstream's
// `list_tag`/`list_tag_grouped`/tag-filter machinery has no Melba equivalent;
// Artists shows `library_artists` -> `library_artist_albums` -> `album_songs`
// and Albums shows `library_albums` -> `album_songs`. The custom `Browser`
// pane type is gone per the capability matrix. `Client` -> `dyn Backend`,
// `MpdQueryResult` -> `QueryResult`, `Enqueue::File/Find` -> `Enqueue::Song/
// Album/Artist`. Upstream's tag-grouping tests do not apply and are replaced
// by `tests::apple_music` browse tests.
use std::collections::HashMap;

use anyhow::Result;
use enum_map::EnumMap;
use ratatui::{prelude::Rect, widgets::ListState};

use crate::{
    backend::{Backend, QueryResult},
    config::artists::AlbumDisplayMode,
    config::tabs::PaneType,
    ctx::Ctx,
    model::{AlbumSummary, ArtistSummary, Enqueue, Song},
    shared::{keys::ActionEvent, mouse_event::MouseEvent},
    ui::{
        UiEvent,
        browser::BrowserPane,
        dir_or_song::DirOrSong,
        dirstack::{DirStack, DirStackItem, WalkDirStackItem},
        input::InputResultEvent,
        panes::Pane,
        widgets::browser::{Browser, BrowserArea},
    },
};

const INIT: &str = "init";
const FETCH_ALBUMS: &str = "fetch_albums";
const FETCH_SONGS: &str = "fetch_songs";

/// Which library browse surface this pane shows (Artists or Albums).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryKind {
    Artists,
    Albums,
}

#[derive(Debug)]
pub struct TagBrowserPane {
    kind: LibraryKind,
    target_pane: PaneType,
    stack: DirStack<DirOrSong, ListState>,
    browser: Browser<DirOrSong>,
    initialized: bool,
}

impl TagBrowserPane {
    pub fn new(kind: LibraryKind, target_pane: PaneType, _ctx: &Ctx) -> Self {
        Self {
            kind,
            target_pane,
            stack: DirStack::default(),
            browser: Browser::new(),
            initialized: false,
        }
    }

    fn artist_dir(artist: &ArtistSummary) -> DirOrSong {
        let mut metadata = HashMap::from([
            ("artist_id".to_owned(), artist.id.clone()),
            ("artist_name".to_owned(), artist.name.clone()),
        ]);
        if let Some(cid) = &artist.catalog_id {
            metadata.insert("catalog_id".to_owned(), cid.clone());
        }
        DirOrSong::name_display_name_with_metadata(artist.id.clone(), artist.name.clone(), metadata)
    }

    fn album_dir(album: &AlbumSummary, display_mode: AlbumDisplayMode) -> DirOrSong {
        let display = match (display_mode, album.year) {
            (AlbumDisplayMode::SplitByDate, Some(year)) => format!("{} ({year})", album.name),
            _ => album.name.clone(),
        };
        DirOrSong::name_display_name_with_metadata(
            album.id.clone(),
            display,
            HashMap::from([("album_id".to_owned(), album.id.clone())]),
        )
    }

    /// Root level for the Albums pane: "Artist -- Album (year)".
    fn root_album_dir(album: &AlbumSummary) -> DirOrSong {
        let display = match album.year {
            Some(year) => format!("{} -- {} ({year})", album.artist, album.name),
            None => format!("{} -- {}", album.artist, album.name),
        };
        DirOrSong::name_display_name_with_metadata(
            album.id.clone(),
            display,
            HashMap::from([("album_id".to_owned(), album.id.clone())]),
        )
    }

    fn queue_root_fetch(&mut self, ctx: &Ctx) {
        let target = self.target_pane.clone();
        match self.kind {
            LibraryKind::Artists => {
                ctx.query()
                    .id(INIT)
                    .replace_id(INIT)
                    .target(target)
                    .lane(crate::backend::Lane::Catalog)
                    .query(|client| {
                        Ok(QueryResult::ArtistList {
                            data: client.library_artists()?,
                            path: None,
                        })
                    });
            }
            LibraryKind::Albums => {
                ctx.query()
                    .id(INIT)
                    .replace_id(INIT)
                    .target(target)
                    .lane(crate::backend::Lane::Catalog)
                    .query(|client| {
                        Ok(QueryResult::AlbumList {
                            data: client.library_albums()?,
                            path: None,
                        })
                    });
            }
        }
    }

    /// Songs already cached under `item` in the stack, if it has children.
    fn cached_songs<'a>(&'a self, item: &'a DirOrSong) -> Vec<&'a Song> {
        let path = self.stack().path().to_owned();
        item.walk(&self.stack, path)
            .filter_map(|item| match item {
                DirOrSong::Song(song) => Some(song),
                DirOrSong::Dir { .. } => None,
            })
            .collect()
    }
}

impl Pane for TagBrowserPane {
    fn render(&mut self, frame: &mut ratatui::Frame, area: Rect, ctx: &Ctx) -> Result<()> {
        self.browser
            .render(area, frame.buffer_mut(), &mut self.stack, ctx);
        Ok(())
    }

    fn before_show(&mut self, ctx: &Ctx) -> Result<()> {
        if !self.initialized {
            self.queue_root_fetch(ctx);
            self.initialized = true;
        }
        Ok(())
    }

    fn on_event(&mut self, event: &mut UiEvent, _is_visible: bool, ctx: &Ctx) -> Result<()> {
        if matches!(event, UiEvent::Database | UiEvent::Reconnected) {
            self.stack = DirStack::default();
            self.queue_root_fetch(ctx);
        }
        Ok(())
    }

    fn handle_mouse_event(&mut self, event: MouseEvent, ctx: &Ctx) -> Result<()> {
        self.handle_mouse_action(event, ctx)
    }

    fn handle_insert_mode(&mut self, kind: InputResultEvent, ctx: &mut Ctx) -> Result<()> {
        BrowserPane::handle_insert_mode(self, kind, ctx)?;
        Ok(())
    }

    fn handle_action(&mut self, event: &mut ActionEvent, ctx: &mut Ctx) -> Result<()> {
        self.handle_common_action(event, ctx)?;
        self.handle_global_action(event, ctx)?;
        Ok(())
    }

    fn on_query_finished(
        &mut self,
        id: &'static str,
        data: QueryResult,
        _is_visible: bool,
        ctx: &Ctx,
    ) -> Result<()> {
        match (id, data) {
            (INIT, QueryResult::ArtistList { data, .. }) => {
                self.stack = DirStack::new(data.iter().map(Self::artist_dir).collect::<Vec<_>>());
                if let Some(sel) = self.stack.current().selected() {
                    self.fetch_data(sel, ctx)?;
                }
                ctx.render()?;
            }
            (INIT, QueryResult::AlbumList { data, .. }) => {
                self.stack =
                    DirStack::new(data.iter().map(Self::root_album_dir).collect::<Vec<_>>());
                if let Some(sel) = self.stack.current().selected() {
                    self.fetch_data(sel, ctx)?;
                }
                ctx.render()?;
            }
            (FETCH_ALBUMS, QueryResult::AlbumList { data, path }) => {
                let Some(dir_path) = path else { return Ok(()) };
                let mut data = data;
                // `artists.album_sort_by`/`album_display_mode` shape the
                // artist -> albums level like upstream.
                match ctx.config.artists.album_sort_by {
                    crate::config::artists::AlbumSortMode::Name => {
                        data.sort_by(|a, b| a.name.cmp(&b.name));
                    }
                    crate::config::artists::AlbumSortMode::Date => {
                        data.sort_by_key(|a| a.year);
                    }
                }
                let display_mode = ctx.config.artists.album_display_mode;
                self.stack.insert_or_append(
                    dir_path,
                    data.iter()
                        .map(|album| Self::album_dir(album, display_mode))
                        .collect::<Vec<_>>(),
                );
                self.fetch_data_internal(ctx)?;
                ctx.render()?;
            }
            (FETCH_SONGS, QueryResult::SongsList { data, path }) => {
                let Some(dir_path) = path else { return Ok(()) };
                self.stack
                    .insert_or_append(dir_path, data.into_iter().map(DirOrSong::Song).collect());
                self.fetch_data_internal(ctx)?;
                ctx.render()?;
            }
            _ => {}
        }
        Ok(())
    }
}

impl BrowserPane<DirOrSong> for TagBrowserPane {
    fn stack(&self) -> &DirStack<DirOrSong, ListState> {
        &self.stack
    }

    fn stack_mut(&mut self) -> &mut DirStack<DirOrSong, ListState> {
        &mut self.stack
    }

    fn browser_areas(&self) -> EnumMap<BrowserArea, Rect> {
        self.browser.areas
    }

    fn fetch_data(&self, selected: &DirOrSong, ctx: &Ctx) -> Result<()> {
        let dir_path = self.stack().path().join(selected.as_path());
        let target = self.target_pane.clone();
        if let DirOrSong::Dir { metadata, .. } = selected {
            if let Some(artist_id) = metadata.get("artist_id").cloned() {
                let name = selected.format(&[], "", ctx);
                let catalog_id = metadata.get("catalog_id").cloned();
                ctx.query()
                    .id(FETCH_ALBUMS)
                    .replace_id(FETCH_ALBUMS)
                    .target(target)
                    .lane(crate::backend::Lane::Catalog)
                    .query(move |client| {
                        let artist = ArtistSummary {
                            id: artist_id,
                            name,
                            catalog_id,
                        };
                        Ok(QueryResult::AlbumList {
                            data: client.library_artist_albums(&artist)?,
                            path: Some(dir_path),
                        })
                    });
            } else if let Some(album_id) = metadata.get("album_id").cloned() {
                ctx.query()
                    .id(FETCH_SONGS)
                    .replace_id(FETCH_SONGS)
                    .target(target)
                    .lane(crate::backend::Lane::Catalog)
                    .query(move |client| {
                        Ok(QueryResult::SongsList {
                            data: client.album_songs(&album_id)?,
                            path: Some(dir_path),
                        })
                    });
            }
        }
        Ok(())
    }

    fn list_songs_in_item(
        &self,
        item: DirOrSong,
    ) -> impl FnOnce(&mut dyn Backend) -> Result<Vec<Song>> + Send + Sync + Clone + 'static {
        // Songs already loaded under this item in the stack; when a dir is
        // not expanded yet, resolve it on the backend thread.
        let cached: Vec<Song> = self.cached_songs(&item).into_iter().cloned().collect();
        move |client| match &item {
            DirOrSong::Song(song) => Ok(vec![song.clone()]),
            DirOrSong::Dir { metadata, .. } if !cached.is_empty() => Ok(cached),
            DirOrSong::Dir { metadata, .. } => {
                if let Some(album_id) = metadata.get("album_id") {
                    client.album_songs(album_id)
                } else if let Some(artist_id) = metadata.get("artist_id") {
                    let artist_name = metadata.get("artist_name").cloned().unwrap_or_default();
                    let catalog_id = metadata.get("catalog_id").cloned();
                    let artist = ArtistSummary {
                        id: artist_id.clone(),
                        name: artist_name,
                        catalog_id,
                    };
                    let mut songs = Vec::new();
                    for album in client.library_artist_albums(&artist)? {
                        songs.extend(client.album_songs(&album.id)?);
                    }
                    Ok(songs)
                } else {
                    Ok(Vec::new())
                }
            }
        }
    }

    fn enqueue<'a>(
        &self,
        items: impl Iterator<Item = &'a DirOrSong>,
    ) -> (Vec<Enqueue>, Option<usize>) {
        let hovered = self
            .stack()
            .current()
            .selected()
            .filter(|h| h.is_file())
            .map(|h| h.as_path().to_owned());
        let mut hovered_idx = None;
        let mut result = Vec::new();

        for item in items {
            match item {
                DirOrSong::Song(song) => {
                    let uri = song.file.clone();
                    if hovered.as_deref() == Some(uri.as_str()) {
                        hovered_idx = Some(result.len());
                    }
                    result.push(Enqueue::Song { uri });
                }
                DirOrSong::Dir { metadata, .. } => {
                    if let Some(album_id) = metadata.get("album_id") {
                        result.push(Enqueue::Album {
                            id: album_id.clone(),
                        });
                    } else if let Some(artist_id) = metadata.get("artist_id") {
                        result.push(Enqueue::Artist {
                            id: artist_id.clone(),
                        });
                    }
                }
            }
        }

        (result, hovered_idx)
    }
}
