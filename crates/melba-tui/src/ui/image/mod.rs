// Derived from rmpc rmpc/src/ui/image/mod.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: ueberzug backend excluded (not portable to melba-tui targets)
use std::io::Write;

use anyhow::Result;
use crossterm::{
    cursor::{RestorePosition, SavePosition},
    queue,
    style::{Colors, ResetColor, SetColors},
};
use ratatui::layout::Rect;

use crate::{
    config::{
        Size,
        album_art::{HorizontalAlign, VerticalAlign},
    },
    ctx::Ctx,
    shared::macros::csi_move,
};

pub mod block;
pub mod facade;
pub mod iterm2;
pub mod kitty;
pub mod sixel;

#[allow(unused)]
pub trait Backend {
    type EncodedData;
    fn hide(
        &mut self,
        w: &mut impl Write,
        size: Rect,
        bg_color: Option<crossterm::style::Color>,
    ) -> Result<()>;
    fn cleanup(self: Box<Self>, rect: Rect) -> Result<()> {
        Ok(())
    }
    fn display(&mut self, w: &mut impl Write, data: Self::EncodedData, ctx: &Ctx) -> Result<()>;
    fn create_data(
        image_data: &[u8],
        area: Rect,
        max_size: Size,
        halign: HorizontalAlign,
        valign: VerticalAlign,
    ) -> Result<Self::EncodedData>;
}

pub fn clear_area(
    w: &mut impl Write,
    bg_color: Option<crossterm::style::Color>,
    area: Rect,
) -> Result<()> {
    // Always reset SGR first when no explicit background color is configured:
    // `SetColors(Colors { background: None, .. })` is a no-op in crossterm,
    // which otherwise leaves Ratatui's last highlight/white background active
    // and paints solid white bands above/below Sixel artwork.
    match bg_color {
        Some(bg) => queue!(
            w,
            SetColors(Colors {
                background: Some(bg),
                foreground: None,
            })
        )?,
        None => queue!(w, ResetColor)?,
    }
    queue!(w, SavePosition)?;
    let capacity: usize = 2usize * area.width as usize * area.height as usize;
    let mut buf = Vec::with_capacity(capacity);
    for y in area.top()..area.bottom() {
        csi_move!(buf, area.x, y)?;
        for _ in 0..area.width {
            write!(buf, " ")?;
        }
    }

    w.write_all(&buf)?;
    w.flush()?;
    queue!(w, RestorePosition)?;
    queue!(w, ResetColor)?;

    Ok(())
}
