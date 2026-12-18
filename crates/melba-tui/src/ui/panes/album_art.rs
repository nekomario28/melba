// Derived from rmpc rmpc/src/ui/panes/album_art.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: `MpdQueryResult` -> `QueryResult`; album art comes from
// `Backend::album_art` (Apple artwork via `mk.artwork_bytes` in slice 4) with
// the local default image as fallback. `UiEvent::Displayed` has no tmux
// emitter in melba-tui so that arm is dropped.
use anyhow::Result;
use ratatui::{Frame, layout::Rect};

use super::Pane;
use crate::{
    backend::QueryResult,
    ctx::Ctx,
    shared::{
        album_art::{self, ALBUM_ART},
        keys::ActionEvent,
    },
    ui::{UiEvent, image::facade::AlbumArtFacade},
};

#[derive(Debug)]
pub struct AlbumArtPane {
    album_art: AlbumArtFacade,
    is_modal_open: bool,
    fetch_needed: bool,
    /// URI of the artwork currently displayed or requested so repeated
    /// status/song events for the same track do not re-fetch and re-encode.
    last_uri: Option<String>,
}

impl AlbumArtPane {
    pub fn new(ctx: &Ctx) -> Self {
        Self {
            album_art: AlbumArtFacade::new(ctx),
            is_modal_open: false,
            fetch_needed: false,
            last_uri: None,
        }
    }
}

impl Pane for AlbumArtPane {
    fn render(&mut self, _frame: &mut Frame, area: Rect, _ctx: &Ctx) -> Result<()> {
        self.album_art.set_size(area);
        Ok(())
    }

    fn calculate_areas(&mut self, area: Rect, _ctx: &Ctx) -> Result<()> {
        self.album_art.set_size(area);
        Ok(())
    }

    fn handle_action(&mut self, _event: &mut ActionEvent, _ctx: &mut Ctx) -> Result<()> {
        Ok(())
    }

    fn on_hide(&mut self, ctx: &Ctx) -> Result<()> {
        self.album_art.hide(ctx)
    }

    fn resize(&mut self, area: Rect, ctx: &Ctx) -> Result<()> {
        if self.is_modal_open {
            return Ok(());
        }
        self.album_art.set_size(area);
        self.album_art.show_current(ctx)
    }

    fn before_show(&mut self, ctx: &Ctx) -> Result<()> {
        let current_uri = ctx.current_song().map(|s| s.file.clone());
        if current_uri.is_some() && current_uri == self.last_uri {
            self.album_art.show_current(ctx)?;
            return Ok(());
        }
        self.last_uri = current_uri;
        if album_art::fetch_album_art(ctx).is_none() {
            self.album_art.show_default(ctx)?;
        }
        Ok(())
    }

    fn on_query_finished(
        &mut self,
        id: &'static str,
        data: QueryResult,
        is_visible: bool,
        ctx: &Ctx,
    ) -> Result<()> {
        if !is_visible || self.is_modal_open {
            if id == ALBUM_ART {
                // This fetch was dropped before being displayed; clear `last_uri`
                // so the next `before_show` / `ModalClosed` re-fetches instead of
                // keeping stale artwork on screen.
                self.last_uri = None;
                if self.is_modal_open {
                    self.fetch_needed = true;
                }
            }
            return Ok(());
        }
        match (id, data) {
            (ALBUM_ART, QueryResult::AlbumArt(Some(data))) => {
                self.album_art.show(data, ctx)?;
            }
            (ALBUM_ART, QueryResult::AlbumArt(None)) => {
                self.album_art.show_default(ctx)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn on_event(&mut self, event: &mut UiEvent, is_visible: bool, ctx: &Ctx) -> Result<()> {
        match event {
            UiEvent::SongChanged | UiEvent::Reconnected if is_visible => {
                if self.is_modal_open {
                    self.fetch_needed = true;
                    return Ok(());
                }
                self.before_show(ctx)?;
            }
            UiEvent::ModalOpened if is_visible => {
                if !self.is_modal_open {
                    self.album_art.hide(ctx)?;
                }
                self.is_modal_open = true;
            }
            UiEvent::ModalClosed if is_visible => {
                self.is_modal_open = false;

                if self.fetch_needed {
                    self.fetch_needed = false;
                    self.before_show(ctx)?;
                    return Ok(());
                }
                self.album_art.show_current(ctx)?;
            }
            UiEvent::ConfigChanged => {
                // Not needed to react, config change already executes hide()
                // and before_show() pair
            }
            UiEvent::Exit => {
                self.album_art.cleanup()?;
            }
            UiEvent::ImageEncoded { data } => {
                self.album_art.display(std::mem::take(data), ctx)?;
            }
            UiEvent::ImageEncodeFailed { err } => {
                self.album_art.image_processing_failed(err, ctx)?;
            }
            _ => {}
        }

        Ok(())
    }
}
