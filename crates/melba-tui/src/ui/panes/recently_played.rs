// Derived from rmpc rmpc/src/ui/panes/recently_played.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: MPD sticker play counts -> Apple Music listening history
// (`Backend::recently_played`, most recent first). The `StickerPaneSort`
// config surface is dropped (file-side sorts convert to the pane's own
// config with a compat warning). `Client` -> `dyn Backend`, `MpdQueryResult`
// -> `QueryResult`; refresh happens on `SongChanged` like upstream.
use anyhow::Result;
use enum_map::EnumMap;
use ratatui::{Frame, prelude::Rect, widgets::ListState};

use super::Pane;
use crate::{
    backend::{Backend, QueryResult},
    config::{
        tabs::PaneType,
        theme::properties::{Property, SongProperty},
    },
    ctx::Ctx,
    model::Song,
    shared::{keys::ActionEvent, macros::modal, mouse_event::MouseEvent},
    ui::{
        UiEvent,
        browser::BrowserPane,
        dir_or_song::DirOrSong,
        dirstack::DirStack,
        input::InputResultEvent,
        modals::info_list_modal::{InfoListModal, SongCtx},
        widgets::browser::{Browser, BrowserArea},
    },
};

const INIT: &str = "recently_played_init";
const DEFAULT_LIMIT: usize = 200;

#[derive(Debug)]
pub struct RecentlyPlayedPane {
    stack: DirStack<DirOrSong, ListState>,
    browser: Browser<DirOrSong>,
    target_pane: PaneType,
    limit: usize,
    initialized: bool,
    needs_refresh: bool,
}

impl RecentlyPlayedPane {
    pub fn new(
        target_pane: PaneType,
        format: Vec<Property<SongProperty>>,
        limit: Option<u32>,
        _ctx: &Ctx,
    ) -> Self {
        let browser = if format.is_empty() {
            Browser::new()
        } else {
            Browser::new().with_song_format(format)
        };
        Self {
            stack: DirStack::default(),
            browser,
            target_pane,
            limit: limit.map_or(DEFAULT_LIMIT, |l| l as usize),
            initialized: false,
            needs_refresh: false,
        }
    }

    fn fetch(&self, ctx: &Ctx) {
        let limit = self.limit;
        ctx.query()
            .id(INIT)
            .replace_id(INIT)
            .target(self.target_pane.clone())
            .lane(crate::backend::Lane::Catalog)
            .query(move |client| {
                Ok(QueryResult::RecentlyPlayedList(
                    client.recently_played(limit)?,
                ))
            });
    }
}

impl Pane for RecentlyPlayedPane {
    fn render(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx) -> Result<()> {
        self.browser
            .render(area, frame.buffer_mut(), &mut self.stack, ctx);
        Ok(())
    }

    fn before_show(&mut self, ctx: &Ctx) -> Result<()> {
        if !self.initialized || self.needs_refresh {
            self.fetch(ctx);
            self.initialized = true;
            self.needs_refresh = false;
        }
        Ok(())
    }

    fn on_event(&mut self, event: &mut UiEvent, is_visible: bool, ctx: &Ctx) -> Result<()> {
        match event {
            // History changes as songs play; the backend event loop emits
            // SongChanged/Player.
            UiEvent::SongChanged | UiEvent::Player => {
                if is_visible {
                    self.fetch(ctx);
                } else {
                    self.needs_refresh = true;
                }
            }
            UiEvent::Reconnected => {
                self.initialized = false;
                self.needs_refresh = false;
                self.before_show(ctx)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_action(&mut self, event: &mut ActionEvent, ctx: &mut Ctx) -> Result<()> {
        self.handle_common_action(event, ctx)?;
        self.handle_global_action(event, ctx)?;
        Ok(())
    }

    fn handle_insert_mode(&mut self, kind: InputResultEvent, ctx: &mut Ctx) -> Result<()> {
        BrowserPane::handle_insert_mode(self, kind, ctx)?;
        Ok(())
    }

    fn handle_mouse_event(&mut self, event: MouseEvent, ctx: &Ctx) -> Result<()> {
        self.handle_mouse_action(event, ctx)
    }

    fn on_query_finished(
        &mut self,
        id: &'static str,
        data: QueryResult,
        _is_visible: bool,
        ctx: &Ctx,
    ) -> Result<()> {
        if id != INIT {
            return Ok(());
        }
        let QueryResult::RecentlyPlayedList(songs) = data else {
            return Ok(());
        };

        let songs: Vec<DirOrSong> = songs.into_iter().map(DirOrSong::Song).collect();
        self.stack = DirStack::new(songs);
        if let Some(sel) = self.stack.current().selected() {
            self.fetch_data(sel, ctx)?;
        }
        ctx.render()?;
        Ok(())
    }
}

impl BrowserPane<DirOrSong> for RecentlyPlayedPane {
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
        move |_| {
            Ok(match item {
                DirOrSong::Song(song) => vec![song],
                DirOrSong::Dir { .. } => vec![],
            })
        }
    }

    fn fetch_data(&self, _selected: &DirOrSong, _ctx: &Ctx) -> Result<()> {
        Ok(())
    }

    fn show_info(&self, item: &DirOrSong, ctx: &Ctx) -> Result<()> {
        let DirOrSong::Song(song) = item else {
            return Ok(());
        };
        modal!(
            ctx,
            InfoListModal::builder()
                .items(SongCtx(song, ctx))
                .title("Song info")
                .column_widths(&[30, 70])
                .build()
        );
        Ok(())
    }
}
