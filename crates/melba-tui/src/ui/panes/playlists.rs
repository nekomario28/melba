// Derived from rmpc rmpc/src/ui/panes/playlists.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: MPD stored playlists -> Apple Music library playlists
// (`library_playlists`/`playlist_songs`/`remove_from_playlist`/`delete_playlist`).
// Rename and reorder removed entirely (Apple rejects them); delete uses
// `Delete::{Playlist, PlaylistItems}` instead of MPD position ranges.
// `Client` -> `dyn Backend`, `MpdQueryResult` -> `QueryResult`. Upstream
// `playlists/tests.rs` exercised rename/reorder and MPD-shaped reinit state;
// the still-applicable pieces are covered by `tests::apple_music` browse
// tests instead.
use std::collections::HashMap;

use anyhow::Result;
use enum_map::EnumMap;
use ratatui::{Frame, prelude::Rect, widgets::ListState};

use super::Pane;
use crate::{
    backend::{Backend, QueryResult},
    config::tabs::PaneType,
    ctx::Ctx,
    model::{Delete, Enqueue, Song},
    shared::{keys::ActionEvent, macros::modal, mouse_event::MouseEvent},
    ui::{
        UiEvent,
        browser::BrowserPane,
        dir_or_song::DirOrSong,
        dirstack::{DirStack, DirStackItem},
        input::InputResultEvent,
        modals::info_list_modal::InfoListModal,
        widgets::browser::{Browser, BrowserArea},
    },
};

#[derive(Debug)]
pub struct PlaylistsPane {
    stack: DirStack<DirOrSong, ListState>,
    browser: Browser<DirOrSong>,
    initialized: bool,
}

const INIT: &str = "init";
const REINIT: &str = "reinit";
const FETCH_DATA: &str = "fetch_data";
const PLAYLIST_INFO: &str = "preview";

fn playlist_dir(playlist: &crate::model::PlaylistSummary) -> DirOrSong {
    let mut metadata = HashMap::from([
        ("playlist_id".to_owned(), playlist.id.clone()),
        (
            "can_edit".to_owned(),
            if playlist.can_edit { "1" } else { "0" }.to_owned(),
        ),
    ]);
    if let Some(curator) = &playlist.curator {
        metadata.insert("curator".to_owned(), curator.clone());
    }
    DirOrSong::Dir {
        name: playlist.id.clone(),
        display_name: Some(playlist.name.clone()),
        full_path: String::new(),
        last_modified: chrono::DateTime::from_timestamp(0, 0).unwrap_or_default(),
        playlist: true,
        metadata,
    }
}

impl PlaylistsPane {
    pub fn new(_ctx: &Ctx) -> Self {
        Self {
            stack: DirStack::default(),
            browser: Browser::new(),
            initialized: false,
        }
    }

    fn current_playlist_is_editable(&self) -> bool {
        let [playlist_id] = self.stack.path().as_slice() else {
            return true;
        };
        let Some(parent) = self.stack.previous() else {
            return true;
        };
        parent
            .items
            .iter()
            .find(|item| item.as_path() == playlist_id.as_str())
            .and_then(|item| match item {
                DirOrSong::Dir { metadata, .. } => metadata.get("can_edit"),
                DirOrSong::Song(_) => None,
            })
            .is_none_or(|flag| flag == "1")
    }

    fn fetch_playlists(&self, id: &'static str, ctx: &Ctx) {
        ctx.query()
            .id(id)
            .replace_id(id)
            .target(PaneType::Playlists)
            .lane(crate::backend::Lane::Catalog)
            .query(|client| {
                Ok(QueryResult::PlaylistList {
                    data: client.library_playlists()?,
                    path: None,
                })
            });
    }

    fn fetch_playlist_songs(&self, playlist_id: String, ctx: &Ctx) {
        let path = Some(crate::ui::dirstack::Path::from(playlist_id.as_str()));
        ctx.query()
            .id(FETCH_DATA)
            .replace_id("playlists_data")
            .target(PaneType::Playlists)
            .lane(crate::backend::Lane::Catalog)
            .query(move |client| {
                Ok(QueryResult::SongsList {
                    data: client.playlist_songs(&playlist_id)?,
                    path,
                })
            });
    }
}

impl Pane for PlaylistsPane {
    fn render(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx) -> Result<()> {
        self.browser
            .render(area, frame.buffer_mut(), &mut self.stack, ctx);

        Ok(())
    }

    fn before_show(&mut self, ctx: &Ctx) -> Result<()> {
        if !self.initialized {
            self.fetch_playlists(INIT, ctx);
            self.initialized = true;
        }
        Ok(())
    }

    fn on_event(&mut self, event: &mut UiEvent, _is_visible: bool, ctx: &Ctx) -> Result<()> {
        match event {
            UiEvent::Database => self.fetch_playlists(INIT, ctx),
            UiEvent::StoredPlaylist => self.fetch_playlists(REINIT, ctx),
            UiEvent::Reconnected => {
                self.initialized = false;
                self.before_show(ctx)?;
            }
            _ => {}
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
            (PLAYLIST_INFO, QueryResult::SongsList { data, .. }) => {
                modal!(
                    ctx,
                    InfoListModal::builder()
                        .column_widths(&[30, 70])
                        .title("Playlist info")
                        .items(data)
                        .size((40, 20))
                        .build()
                );
                ctx.render()?;
            }
            (FETCH_DATA, QueryResult::SongsList { data, path }) => {
                let Some(path) = path else {
                    log::error!(path:?, current_path:? = self.stack().path(); "Cannot insert data because path is not provided");
                    return Ok(());
                };

                let at_current = path == *self.stack.path();
                self.stack_mut()
                    .insert(path, data.into_iter().map(DirOrSong::Song).collect());
                if at_current {
                    self.fetch_data_internal(ctx)?;
                }
                ctx.render()?;
            }
            (INIT, QueryResult::PlaylistList { data, .. })
            | (REINIT, QueryResult::PlaylistList { data, .. }) => {
                let items: Vec<DirOrSong> = data.iter().map(playlist_dir).collect();
                if id == REINIT
                    && let [playlist_id] = self.stack.path().as_slice()
                {
                    // Preserve position inside the open playlist across
                    // re-inits and immediately re-fetch its songs so adds/deletes
                    // reflect live instead of rendering an empty directory.
                    let playlist_id = playlist_id.clone();
                    let idx = items.iter().position(|item| item.as_path() == playlist_id);
                    self.stack = DirStack::new(items);
                    if let Some(idx) = idx {
                        self.stack
                            .current_mut()
                            .select_idx(idx, ctx.config.scrolloff);
                        self.stack_mut().enter();
                        self.fetch_playlist_songs(playlist_id, ctx);
                    }
                } else if id == REINIT {
                    // Root list refresh: keep the same playlist selected by
                    // id, falling back to the same index (clamped) when the
                    // playlist is gone.
                    let selected_id = self
                        .stack
                        .current()
                        .selected()
                        .map(|item| item.as_path().to_owned());
                    let selected_idx = self.stack.current().selected_idx();
                    self.stack = DirStack::new(items);
                    let item_count = self.stack.current().len();
                    if item_count > 0
                        && let Some(idx) = selected_id
                            .as_deref()
                            .and_then(|id| {
                                self.stack
                                    .current()
                                    .items
                                    .iter()
                                    .position(|item| item.as_path() == id)
                            })
                            .or_else(|| selected_idx.map(|idx| idx.min(item_count - 1)))
                    {
                        self.stack
                            .current_mut()
                            .select_idx(idx, ctx.config.scrolloff);
                    }
                } else {
                    self.stack = DirStack::new(items);
                }
                if let Some(sel) = self.stack.current().selected() {
                    self.fetch_data(sel, ctx)?;
                }
                ctx.render()?;
            }
            _ => {}
        }
        Ok(())
    }
}

impl BrowserPane<DirOrSong> for PlaylistsPane {
    fn stack(&self) -> &DirStack<DirOrSong, ListState> {
        &self.stack
    }

    fn stack_mut(&mut self) -> &mut DirStack<DirOrSong, ListState> {
        &mut self.stack
    }

    fn browser_areas(&self) -> EnumMap<BrowserArea, Rect> {
        self.browser.areas
    }

    fn list_songs_in_item(
        &self,
        item: DirOrSong,
    ) -> impl FnOnce(&mut dyn Backend) -> Result<Vec<Song>> + Send + Sync + Clone + 'static {
        move |client| {
            Ok(match item {
                DirOrSong::Dir { metadata, .. } => {
                    if let Some(id) = metadata.get("playlist_id") {
                        client.playlist_songs(id)?
                    } else {
                        Vec::new()
                    }
                }
                DirOrSong::Song(song) => vec![song.clone()],
            })
        }
    }

    fn fetch_data(&self, selected: &DirOrSong, ctx: &Ctx) -> Result<()> {
        if self.stack.path().as_slice().is_empty() {
            let DirOrSong::Dir { metadata, .. } = selected else {
                log::error!(selected:? = selected; "Expected playlist to be selected");
                return Ok(());
            };
            let Some(playlist_id) = metadata.get("playlist_id").cloned() else {
                return Ok(());
            };
            let path = Some(self.stack.path().join(selected.as_path()));
            ctx.query()
                .id(FETCH_DATA)
                .replace_id("playlists_data")
                .target(PaneType::Playlists)
                .lane(crate::backend::Lane::Catalog)
                .query(move |client| {
                    Ok(QueryResult::SongsList {
                        data: client.playlist_songs(&playlist_id)?,
                        path,
                    })
                });
        }

        Ok(())
    }

    fn show_info(&self, item: &DirOrSong, ctx: &Ctx) -> Result<()> {
        if let DirOrSong::Dir { metadata, .. } = item
            && let Some(playlist_id) = metadata.get("playlist_id").cloned()
        {
            ctx.query()
                .target(PaneType::Playlists)
                .replace_id(PLAYLIST_INFO)
                .id(PLAYLIST_INFO)
                .lane(crate::backend::Lane::Catalog)
                .query(move |client| {
                    Ok(QueryResult::SongsList {
                        data: client.playlist_songs(&playlist_id)?,
                        path: None,
                    })
                });
        }
        Ok(())
    }

    fn delete<'a>(&self, items: impl Iterator<Item = (usize, &'a DirOrSong)>) -> Vec<Delete> {
        match self.stack().path().as_slice() {
            [playlist_id] => {
                if !self.current_playlist_is_editable() {
                    crate::status_warn!("This Apple Music playlist is read-only");
                    return Vec::new();
                }
                let playlist_id = playlist_id.clone();
                items
                    .filter_map(|(_, item)| match item {
                        DirOrSong::Dir { .. } => None,
                        DirOrSong::Song(song) => Some(Delete::PlaylistItems {
                            playlist_id: playlist_id.clone(),
                            uris: vec![song.file.clone()],
                        }),
                    })
                    .collect()
            }
            [] => items
                .filter_map(|(_, item)| match item {
                    DirOrSong::Dir { metadata, .. } => metadata
                        .get("playlist_id")
                        .map(|id| Delete::Playlist { id: id.clone() }),
                    DirOrSong::Song(_) => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Library playlists cannot be renamed in Apple Music.
    fn can_rename(&self, _item: &DirOrSong) -> bool {
        false
    }

    fn can_create_empty_playlist(&self) -> bool {
        self.stack().path().as_slice().is_empty()
    }

    /// Inside an editable playlist, `DeleteFromPlaylist` removes the selected songs.
    fn current_playlist_id(&self) -> Option<String> {
        match self.stack().path().as_slice() {
            [playlist_id] if self.current_playlist_is_editable() => Some(playlist_id.clone()),
            [..] if !self.stack().path().as_slice().is_empty() => {
                crate::status_warn!("This Apple Music playlist is read-only");
                None
            }
            _ => None,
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
                    if let Some(id) = metadata.get("playlist_id") {
                        result.push(Enqueue::Playlist { id: id.clone() });
                    }
                }
            }
        }

        (result, hovered_idx)
    }
}
