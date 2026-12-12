// Melba-side (no upstream counterpart): Home pane mirroring the GUI home
// sections of `crates/melba/src/ui/home.rs` on the BrowserPane/DirStack
// 3-column browser. Sections -> items (songs, made-for-you playlists, top
// artists); playlists -> songs; artists -> the catalog artist page
// ("Top songs"/"Albums" groups -> songs).
use std::collections::HashMap;

use anyhow::Result;
use enum_map::EnumMap;
use ratatui::{prelude::Rect, widgets::ListState};

use crate::{
    backend::{Backend, QueryResult},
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

const FETCH_SONGS: &str = "home_fetch_songs";
const FETCH_LIST: &str = "home_fetch_list";

/// The GUI home sections, in `home.rs` order and with its English names.
const SECTIONS: &[(&str, &str)] = &[
    ("liked", "Liked Songs"),
    ("mfy", "Made for you"),
    ("recent", "Recently played"),
    ("topsongs", "Your top songs"),
    ("topartists", "Your top artists"),
    ("reco", "Recommended for you"),
];

/// Number of entries fetched for "Recently played".
const RECENTLY_PLAYED_LIMIT: usize = 50;

#[derive(Debug)]
pub struct HomePane {
    stack: DirStack<DirOrSong, ListState>,
    browser: Browser<DirOrSong>,
    initialized: bool,
}

impl HomePane {
    pub fn new(_ctx: &Ctx) -> Self {
        Self {
            stack: DirStack::default(),
            browser: Browser::new(),
            initialized: false,
        }
    }

    fn section_dir(key: &str, name: &str) -> DirOrSong {
        DirOrSong::name_display_name_with_metadata(
            key.to_owned(),
            name.to_owned(),
            HashMap::from([("home_section".to_owned(), key.to_owned())]),
        )
    }

    fn root_stack() -> DirStack<DirOrSong, ListState> {
        DirStack::new(
            SECTIONS
                .iter()
                .map(|(key, name)| Self::section_dir(key, name))
                .collect(),
        )
    }

    fn playlist_dir(playlist: &crate::model::PlaylistSummary) -> DirOrSong {
        DirOrSong::name_display_name_with_metadata(
            playlist.id.clone(),
            playlist.name.clone(),
            HashMap::from([("playlist_id".to_owned(), playlist.id.clone())]),
        )
    }

    fn artist_dir(artist: &ArtistSummary) -> DirOrSong {
        DirOrSong::name_display_name_with_metadata(
            artist.id.clone(),
            artist.name.clone(),
            HashMap::from([("catalog_artist_id".to_owned(), artist.id.clone())]),
        )
    }

    /// The three groups of the Apple Music catalog artist page
    /// ("Top songs", "Albums", "Similar artists").
    fn artist_group_dirs(artist: &ArtistSummary) -> Vec<DirOrSong> {
        let id = artist.catalog_id.as_ref().unwrap_or(&artist.id);
        vec![
            DirOrSong::name_display_name_with_metadata(
                format!("{id}:top_songs"),
                "Top songs".to_owned(),
                HashMap::from([("artist_top_id".to_owned(), id.clone())]),
            ),
            DirOrSong::name_display_name_with_metadata(
                format!("{id}:albums"),
                "Albums".to_owned(),
                HashMap::from([("artist_albums_id".to_owned(), id.clone())]),
            ),
            DirOrSong::name_display_name_with_metadata(
                format!("{id}:similar"),
                "Similar artists".to_owned(),
                HashMap::from([("artist_similar_id".to_owned(), id.clone())]),
            ),
        ]
    }

    fn album_dir(album: &AlbumSummary) -> DirOrSong {
        let base = match album.year {
            Some(year) => format!("{} ({year})", album.name),
            None => album.name.clone(),
        };
        let display = match album.release_kind.as_deref() {
            Some(kind) => format!("{base} [{kind}]"),
            None => base,
        };
        DirOrSong::name_display_name_with_metadata(
            album.id.clone(),
            display,
            HashMap::from([("album_id".to_owned(), album.id.clone())]),
        )
    }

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

impl Pane for HomePane {
    fn render(&mut self, frame: &mut ratatui::Frame, area: Rect, ctx: &Ctx) -> Result<()> {
        self.browser
            .render(area, frame.buffer_mut(), &mut self.stack, ctx);
        Ok(())
    }

    fn before_show(&mut self, ctx: &Ctx) -> Result<()> {
        if !self.initialized {
            self.stack = Self::root_stack();
            self.initialized = true;
            if let Some(sel) = self.stack.current().selected() {
                self.fetch_data(sel, ctx)?;
            }
        }
        Ok(())
    }

    fn on_event(&mut self, event: &mut UiEvent, _is_visible: bool, ctx: &Ctx) -> Result<()> {
        if matches!(event, UiEvent::Database | UiEvent::Reconnected) {
            self.stack = Self::root_stack();
            if let Some(sel) = self.stack.current().selected() {
                self.fetch_data(sel, ctx)?;
            }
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
            (FETCH_LIST, QueryResult::PlaylistList { data, path }) => {
                let Some(dir_path) = path else { return Ok(()) };
                self.stack.insert(
                    dir_path,
                    data.iter().map(Self::playlist_dir).collect::<Vec<_>>(),
                );
                self.fetch_data_internal(ctx)?;
                ctx.render()?;
            }
            (FETCH_LIST, QueryResult::ArtistList { data, path }) => {
                let Some(dir_path) = path else { return Ok(()) };
                for artist in &data {
                    // Pre-insert the catalog artist page groups so opening
                    // the artist shows them without an extra round-trip.
                    self.stack.insert(
                        dir_path.join(artist.id.clone()),
                        Self::artist_group_dirs(artist),
                    );
                }
                self.stack.insert(
                    dir_path,
                    data.iter().map(Self::artist_dir).collect::<Vec<_>>(),
                );
                self.fetch_data_internal(ctx)?;
                ctx.render()?;
            }
            (FETCH_LIST, QueryResult::AlbumList { data, path }) => {
                let Some(dir_path) = path else { return Ok(()) };
                self.stack.insert(
                    dir_path,
                    data.iter().map(Self::album_dir).collect::<Vec<_>>(),
                );
                self.fetch_data_internal(ctx)?;
                ctx.render()?;
            }
            (FETCH_SONGS, QueryResult::SongsList { data, path }) => {
                let Some(dir_path) = path else { return Ok(()) };
                self.stack
                    .insert(dir_path, data.into_iter().map(DirOrSong::Song).collect());
                self.fetch_data_internal(ctx)?;
                ctx.render()?;
            }
            _ => {}
        }
        Ok(())
    }
}

impl BrowserPane<DirOrSong> for HomePane {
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
        let Some(metadata) = (match selected {
            DirOrSong::Dir { metadata, .. } => Some(metadata),
            DirOrSong::Song(_) => None,
        }) else {
            return Ok(());
        };
        let target = PaneType::Home;

        if let Some(section) = metadata.get("home_section").cloned() {
            match section.as_str() {
                "liked" | "topsongs" | "reco" => {
                    ctx.query()
                        .id(FETCH_SONGS)
                        .replace_id(FETCH_SONGS)
                        .target(target)
                        .lane(crate::backend::Lane::Catalog)
                        .query(move |client| {
                            let data = match section.as_str() {
                                "liked" => client.liked_songs()?,
                                "topsongs" => client.top_songs()?,
                                _ => client.recommendations()?,
                            };
                            Ok(QueryResult::SongsList {
                                data,
                                path: Some(dir_path),
                            })
                        });
                }
                "mfy" => {
                    ctx.query()
                        .id(FETCH_LIST)
                        .replace_id(FETCH_LIST)
                        .target(target)
                        .lane(crate::backend::Lane::Catalog)
                        .query(move |client| {
                            Ok(QueryResult::PlaylistList {
                                data: client.made_for_you()?,
                                path: Some(dir_path),
                            })
                        });
                }
                "recent" => {
                    ctx.query()
                        .id(FETCH_SONGS)
                        .replace_id(FETCH_SONGS)
                        .target(target)
                        .lane(crate::backend::Lane::Catalog)
                        .query(move |client| {
                            Ok(QueryResult::SongsList {
                                data: client.recently_played(RECENTLY_PLAYED_LIMIT)?,
                                path: Some(dir_path),
                            })
                        });
                }
                "topartists" => {
                    ctx.query()
                        .id(FETCH_LIST)
                        .replace_id(FETCH_LIST)
                        .target(target)
                        .lane(crate::backend::Lane::Catalog)
                        .query(move |client| {
                            Ok(QueryResult::ArtistList {
                                data: client.top_artists()?,
                                path: Some(dir_path),
                            })
                        });
                }
                _ => {}
            }
        } else if let Some(playlist_id) = metadata.get("playlist_id").cloned() {
            ctx.query()
                .id(FETCH_SONGS)
                .replace_id(FETCH_SONGS)
                .target(target)
                .lane(crate::backend::Lane::Catalog)
                .query(move |client| {
                    Ok(QueryResult::SongsList {
                        data: client.playlist_songs(&playlist_id)?,
                        path: Some(dir_path),
                    })
                });
        } else if let Some(artist_id) = metadata.get("artist_top_id").cloned() {
            ctx.query()
                .id(FETCH_SONGS)
                .replace_id(FETCH_SONGS)
                .target(target)
                .lane(crate::backend::Lane::Catalog)
                .query(move |client| {
                    Ok(QueryResult::SongsList {
                        data: client.artist_top_songs(&artist_id)?,
                        path: Some(dir_path),
                    })
                });
        } else if let Some(artist_id) = metadata.get("artist_albums_id").cloned() {
            ctx.query()
                .id(FETCH_LIST)
                .replace_id(FETCH_LIST)
                .target(target)
                .lane(crate::backend::Lane::Catalog)
                .query(move |client| {
                    Ok(QueryResult::AlbumList {
                        data: client.artist_albums(&artist_id)?,
                        path: Some(dir_path),
                    })
                });
        } else if let Some(artist_id) = metadata.get("artist_similar_id").cloned() {
            ctx.query()
                .id(FETCH_LIST)
                .replace_id(FETCH_LIST)
                .target(target)
                .lane(crate::backend::Lane::Catalog)
                .query(move |client| {
                    Ok(QueryResult::ArtistList {
                        data: client.similar_artists(&artist_id)?,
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
        Ok(())
    }

    fn list_songs_in_item(
        &self,
        item: DirOrSong,
    ) -> impl FnOnce(&mut dyn Backend) -> Result<Vec<Song>> + Send + Sync + Clone + 'static {
        let cached: Vec<Song> = self.cached_songs(&item).into_iter().cloned().collect();
        move |client| match &item {
            DirOrSong::Song(song) => Ok(vec![song.clone()]),
            DirOrSong::Dir { .. } if !cached.is_empty() => Ok(cached),
            DirOrSong::Dir { metadata, .. } => {
                if let Some(section) = metadata.get("home_section") {
                    match section.as_str() {
                        "liked" => client.liked_songs(),
                        "topsongs" => client.top_songs(),
                        "reco" => client.recommendations(),
                        "recent" => client.recently_played(RECENTLY_PLAYED_LIMIT),
                        "mfy" => Ok(client
                            .made_for_you()?
                            .into_iter()
                            .flat_map(|p| client.playlist_songs(&p.id).unwrap_or_default())
                            .collect()),
                        "topartists" => Ok(Vec::new()),
                        _ => Ok(Vec::new()),
                    }
                } else if let Some(id) = metadata.get("playlist_id") {
                    client.playlist_songs(id)
                } else if let Some(id) = metadata.get("artist_top_id") {
                    client.artist_top_songs(id)
                } else if let Some(id) = metadata.get("artist_albums_id") {
                    Ok(client
                        .artist_albums(id)?
                        .into_iter()
                        .flat_map(|a| client.album_songs(&a.id).unwrap_or_default())
                        .collect())
                } else if let Some(id) = metadata.get("catalog_artist_id") {
                    let mut songs = client.artist_top_songs(id)?;
                    for album in client.artist_albums(id)? {
                        songs.extend(client.album_songs(&album.id)?);
                    }
                    Ok(songs)
                } else if let Some(id) = metadata.get("album_id") {
                    client.album_songs(id)
                } else {
                    Ok(Vec::new())
                }
            }
        }
    }

    fn resolve_enqueue(&self, items: Vec<Enqueue>, _ctx: &Ctx) -> Result<Vec<Enqueue>> {
        Ok(items)
    }
}
