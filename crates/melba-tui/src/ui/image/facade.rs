// Derived from rmpc rmpc/src/ui/image/facade.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: ueberzug backend excluded; `MpdClientExt` album-art fetch lives in shared/album_art.rs
use std::{io::Write, sync::Arc};

use anyhow::Result;
use crossbeam::channel::Sender;
use ratatui::{layout::Rect, prelude::IntoCrossterm};

use super::{Backend, block::Block, iterm2::Iterm2, kitty::Kitty, sixel::Sixel};
use crate::{
    config::{
        Size,
        album_art::{HorizontalAlign, ImageMethod, VerticalAlign},
    },
    ctx::Ctx,
    shared::{events::WorkRequest, macros::status_error, terminal::TERMINAL},
};

#[derive(Debug, Clone)]
struct EncodeKey {
    source: Arc<Vec<u8>>,
    area: Rect,
    max_size: Size,
    halign: HorizontalAlign,
    valign: VerticalAlign,
}

impl EncodeKey {
    fn matches(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.source, &other.source)
            && self.area == other.area
            && self.max_size == other.max_size
            && self.halign == other.halign
            && self.valign == other.valign
    }
}

#[derive(Debug)]
pub struct AlbumArtFacade {
    image_backend: ImageBackend,
    current_album_art: Option<Arc<Vec<u8>>>,
    default_album_art: Arc<Vec<u8>>,
    last_size: Rect,
    work_tx: Sender<WorkRequest>,
    is_showing: bool,
    request_queue: Vec<Arc<Vec<u8>>>,
    in_flight: Option<EncodeKey>,
    last_encoded: Option<(EncodeKey, EncodeData)>,
}

#[derive(Debug, Default)]
enum ImageBackend {
    Kitty(Kitty),
    Iterm2(Iterm2),
    Sixel(Sixel),
    Block(Block),
    #[default]
    None,
}

#[derive(Debug, Default, Clone)]
pub enum EncodeData {
    Kitty(<Kitty as Backend>::EncodedData),
    Iterm2(<Iterm2 as Backend>::EncodedData),
    Sixel(<Sixel as Backend>::EncodedData),
    Block(<Block as Backend>::EncodedData),
    #[default]
    Empty,
}

impl AlbumArtFacade {
    pub fn new(ctx: &Ctx) -> Self {
        let config = ctx.config.as_ref();
        let image_backend = match config.album_art.method {
            ImageMethod::Kitty => ImageBackend::Kitty(Kitty),
            ImageMethod::Iterm2 => ImageBackend::Iterm2(Iterm2),
            ImageMethod::Sixel => ImageBackend::Sixel(Sixel),
            ImageMethod::Block => ImageBackend::Block(Block),
            ImageMethod::None => ImageBackend::None,
        };

        Self {
            image_backend,
            current_album_art: None,
            last_size: Rect::default(),
            default_album_art: Arc::new(config.theme.default_album_art.to_vec()),
            work_tx: ctx.work_sender.clone(),
            is_showing: false,
            request_queue: Vec::new(),
            in_flight: None,
            last_encoded: None,
        }
    }

    pub fn show_default(&mut self, ctx: &Ctx) -> Result<()> {
        self.current_album_art = Some(Arc::clone(&self.default_album_art));
        self.show_current(ctx)
    }

    pub fn show_current(&mut self, ctx: &Ctx) -> Result<()> {
        let Some(current_album_art) = self.current_album_art.as_ref().map(Arc::clone) else {
            log::warn!("Tried to display current album art but none was present");
            return Ok(());
        };

        self.show(current_album_art, ctx)?;

        Ok(())
    }

    pub fn show(&mut self, data: impl Into<Arc<Vec<u8>>>, ctx: &Ctx) -> Result<()> {
        self.is_showing = true;

        let max_size = ctx.config.album_art.max_size_px;
        let halign = ctx.config.album_art.horizontal_align;
        let valign = ctx.config.album_art.vertical_align;
        let size = self.last_size;

        let data = data.into();
        self.current_album_art = Some(Arc::clone(&data));

        let key = EncodeKey {
            source: Arc::clone(&data),
            area: size,
            max_size,
            halign,
            valign,
        };
        if self.request_queue.is_empty()
            && let Some((cached_key, cached_data)) = &self.last_encoded
            && cached_key.matches(&key)
        {
            let encoded = cached_data.clone();
            self.write_encoded(encoded, ctx);
            return Ok(());
        }

        self.request_queue.push(Arc::clone(&data));
        if self.request_queue.len() > 1 {
            log::debug!("Image encode request already in flight, queueing the new one.");
            return Ok(());
        }
        self.in_flight = Some(key);

        match &mut self.image_backend {
            ImageBackend::Kitty(_kitty) => {
                self.work_tx
                    .send(WorkRequest::ResizeImage(Box::new(move || {
                        Ok(EncodeData::Kitty(Kitty::create_data(
                            &data, size, max_size, halign, valign,
                        )?))
                    })))?;
            }
            ImageBackend::Iterm2(_iterm2) => {
                self.work_tx
                    .send(WorkRequest::ResizeImage(Box::new(move || {
                        Ok(EncodeData::Iterm2(Iterm2::create_data(
                            &data, size, max_size, halign, valign,
                        )?))
                    })))?;
            }
            ImageBackend::Sixel(_sixel) => {
                log::debug!("Sending sixel image encode request");
                self.work_tx
                    .send(WorkRequest::ResizeImage(Box::new(move || {
                        Ok(EncodeData::Sixel(Sixel::create_data(
                            &data, size, max_size, halign, valign,
                        )?))
                    })))?;
            }
            ImageBackend::Block(_block) => {
                self.work_tx
                    .send(WorkRequest::ResizeImage(Box::new(move || {
                        Ok(EncodeData::Block(Block::create_data(
                            &data, size, max_size, halign, valign,
                        )?))
                    })))?;
            }
            ImageBackend::None => {}
        }

        Ok(())
    }

    pub fn image_processing_failed(&mut self, err: &anyhow::Error, ctx: &Ctx) -> Result<()> {
        status_error!("Failed to process album art image: {err:?}");
        self.in_flight = None;

        if let Some(req_data) = self.request_queue.pop()
            && !self.request_queue.is_empty()
        {
            log::debug!("More image requests in queue, encoding the latest one instead");
            self.request_queue.clear();
            self.show(req_data, ctx)?;
        }
        Ok(())
    }

    pub fn display(&mut self, data: EncodeData, ctx: &Ctx) -> Result<()> {
        let finished_key = self.in_flight.take();
        if !self.is_showing {
            log::trace!("Not showing image because its not supposed to be displayed anymore");
            self.request_queue.clear();
            return Ok(());
        }

        if let Some(req_data) = self.request_queue.pop()
            && !self.request_queue.is_empty()
        {
            log::debug!("More image requests in queue, encoding the latest one instead");
            self.request_queue.clear();
            self.show(req_data, ctx)?;
            return Ok(());
        }

        log::debug!(data:?, area:? = self.last_size; "Received encoded data");
        if let Some(key) = finished_key
            && !matches!(data, EncodeData::Empty)
        {
            self.last_encoded = Some((key, data.clone()));
        }
        self.write_encoded(data, ctx);

        Ok(())
    }

    fn write_encoded(&mut self, data: EncodeData, ctx: &Ctx) {
        let w = TERMINAL.writer();
        let mut w = w.lock();
        let w = w.by_ref();
        let c = ctx
            .config
            .theme
            .background_color
            .map(|c| c.into_crossterm());

        let result = match (&mut self.image_backend, data) {
            (ImageBackend::Kitty(kitty), EncodeData::Kitty(data)) => kitty
                .hide(w, self.last_size, c)
                .and_then(|()| kitty.display(w, data, ctx)),
            (ImageBackend::Iterm2(iterm2), EncodeData::Iterm2(data)) => iterm2
                .hide(w, self.last_size, c)
                .and_then(|()| iterm2.display(w, data, ctx)),
            (ImageBackend::Sixel(sixel), EncodeData::Sixel(data)) => sixel
                .hide(w, self.last_size, c)
                .and_then(|()| sixel.display(w, data, ctx)),
            (ImageBackend::Block(block), EncodeData::Block(data)) => block
                .hide(w, self.last_size, c)
                .and_then(|()| block.display(w, data, ctx)),
            (ImageBackend::None, EncodeData::Empty) => {
                log::warn!("Tried to display image but no backend is selected");
                Ok(())
            }
            _ => {
                status_error!(
                    "Received encoded data for a different backend than the one in use. Please report this."
                );
                Ok(())
            }
        };

        if let Err(err) = result {
            status_error!("Failed to display image {err:#}");
        }
    }

    pub fn hide(&mut self, ctx: &Ctx) -> Result<()> {
        self.is_showing = false;
        let w = TERMINAL.writer();
        let mut w = w.lock();
        let w = w.by_ref();
        let c = ctx
            .config
            .theme
            .background_color
            .map(|c| c.into_crossterm());

        self.request_queue.clear();
        self.in_flight = None;
        match &mut self.image_backend {
            ImageBackend::Kitty(s) => s.hide(w, self.last_size, c)?,
            ImageBackend::Iterm2(s) => s.hide(w, self.last_size, c)?,
            ImageBackend::Sixel(s) => s.hide(w, self.last_size, c)?,
            ImageBackend::Block(s) => s.hide(w, self.last_size, c)?,
            ImageBackend::None => {}
        }
        Ok(())
    }

    pub fn cleanup(&mut self) -> Result<()> {
        let state = std::mem::take(&mut self.image_backend);
        self.is_showing = false;
        match state {
            ImageBackend::Kitty(kitty) => Box::new(kitty).cleanup(self.last_size),
            ImageBackend::Iterm2(iterm2) => Box::new(iterm2).cleanup(self.last_size),
            ImageBackend::Sixel(s) => Box::new(s).cleanup(self.last_size),
            ImageBackend::Block(s) => Box::new(s).cleanup(self.last_size),
            ImageBackend::None => Ok(()),
        }
    }

    pub fn set_size(&mut self, area: Rect) {
        self.last_size = area;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use crossbeam::channel::{Receiver, Sender};

    use super::*;
    use crate::{
        AppEvent,
        config::album_art::{HorizontalAlign, VerticalAlign},
        shared::events::{ClientRequest, WorkRequest},
        tests::fixtures::{app_event_channel, client_request_channel, ctx, work_request_channel},
    };

    fn tiny_png() -> Vec<u8> {
        let mut img = image::RgbaImage::new(4, 4);
        for p in img.pixels_mut() {
            *p = image::Rgba([1, 2, 3, 255]);
        }
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut buf, image::ImageFormat::Png)
            .unwrap();
        buf.into_inner()
    }

    /// A song change while an encode is in flight must not display the stale
    /// image: the facade drops queued results and re-encodes the newest one.
    #[rstest::rstest]
    fn newer_request_wins_over_in_flight(
        app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
        work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
        client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
    ) {
        let _work_rx = work_request_channel.1.clone();
        let ctx = ctx(
            app_event_channel,
            work_request_channel,
            client_request_channel,
        );
        let mut facade = AlbumArtFacade::new(&ctx);
        facade.set_size(Rect::new(0, 0, 10, 10));

        let stale = tiny_png();
        let fresh = {
            let mut img = image::RgbaImage::new(4, 4);
            for p in img.pixels_mut() {
                *p = image::Rgba([9, 9, 9, 255]);
            }
            let mut buf = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgba8(img)
                .write_to(&mut buf, image::ImageFormat::Png)
                .unwrap();
            buf.into_inner()
        };

        facade.show(stale.clone(), &ctx).unwrap();
        facade.show(fresh.clone(), &ctx).unwrap();

        // Pretend the worker answered the first (stale) request.
        let stale_encoded = Block::create_data(
            &stale,
            Rect::new(0, 0, 10, 10),
            crate::config::Size::default(),
            HorizontalAlign::Center,
            VerticalAlign::Center,
        )
        .unwrap();
        facade
            .display(EncodeData::Block(stale_encoded), &ctx)
            .unwrap();

        assert_eq!(
            facade.current_album_art.as_deref(),
            Some(&fresh),
            "the newer image should win while the stale result is dropped"
        );
    }
}
