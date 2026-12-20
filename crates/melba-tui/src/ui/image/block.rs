// Derived from rmpc rmpc/src/ui/image/block.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: `ansi_colours` dep replaced with a local rgb->ansi256 lookup (same xterm palette formula);
// Adapted: ANSI block buffer is pre-encoded on the image worker thread (`Arc<[u8]>`) so UI display is zero-compute.
#[cfg(not(test))]
use std::sync::LazyLock;
use std::{io::Write, sync::Arc};

use anyhow::Result;
use crossterm::{
    cursor::{MoveTo, RestorePosition, SavePosition},
    queue,
    style::{Color, Print, ResetColor, SetBackgroundColor, SetForegroundColor},
};
use ratatui::layout::Rect;

use super::Backend;
use crate::{
    config::{
        Size,
        album_art::{HorizontalAlign, VerticalAlign},
    },
    ctx::Ctx,
    shared::image::resize_image,
    ui::image::clear_area,
};

#[derive(Debug)]
pub struct Block;

#[derive(Clone, derive_more::Debug)]
pub struct Data {
    #[debug(skip)]
    content: Arc<[u8]>,
}

impl Backend for Block {
    type EncodedData = Data;

    fn hide(
        &mut self,
        w: &mut impl Write,
        size: Rect,
        bg_color: Option<crossterm::style::Color>,
    ) -> anyhow::Result<()> {
        clear_area(w, bg_color, size)
    }

    fn display(&mut self, w: &mut impl Write, data: Self::EncodedData, _ctx: &Ctx) -> Result<()> {
        w.write_all(&data.content)?;
        w.flush()?;
        Ok(())
    }

    fn create_data(
        image_data: &[u8],
        area: Rect,
        max_size: Size,
        halign: HorizontalAlign,
        valign: VerticalAlign,
    ) -> Result<Self::EncodedData> {
        let (img, resized_area) = resize_image(image_data, area, max_size, halign, valign)?;
        let img_buffer = img.to_rgba8();
        let area = &resized_area.area;

        let (img_width, img_height) = img_buffer.dimensions();
        let cell_width = resized_area.cell_width_px;
        let cell_height = resized_area.cell_height_px / 2.0;
        let truecolor = truecolor_available();

        let mut buf = Vec::with_capacity(usize::from(area.width) * usize::from(area.height) * 24);
        queue!(buf, SavePosition)?;

        for term_y in 0..area.height {
            queue!(buf, MoveTo(area.x, area.y + term_y))?;
            let mut prev_foreground: Option<Color> = None;
            let mut prev_background: Option<Color> = None;

            for term_x in 0..area.width {
                let pixel_x = term_x as f64 * cell_width;

                let top_pixel_row = term_y as f64 * 2.0 * cell_height;
                let bottom_pixel_row = top_pixel_row + cell_height;

                let top_pixel = average_region_pixel(
                    &img_buffer,
                    pixel_x as u32,
                    top_pixel_row as u32,
                    cell_width as u32,
                    cell_height as u32,
                    img_width,
                    img_height,
                );
                let bottom_pixel = average_region_pixel(
                    &img_buffer,
                    pixel_x as u32,
                    bottom_pixel_row as u32,
                    cell_width as u32,
                    cell_height as u32,
                    img_width,
                    img_height,
                );

                let top_color = color_from_pixel(top_pixel, truecolor);
                let bottom_color = color_from_pixel(bottom_pixel, truecolor);

                if prev_foreground != Some(bottom_color) {
                    queue!(buf, SetForegroundColor(bottom_color))?;
                    prev_foreground = Some(bottom_color);
                }
                if prev_background != Some(top_color) {
                    queue!(buf, SetBackgroundColor(top_color))?;
                    prev_background = Some(top_color);
                }
                queue!(buf, Print(LOWER_HALF_BLOCK))?;
            }

            queue!(buf, ResetColor)?;
        }

        queue!(buf, RestorePosition)?;
        Ok(Data {
            content: Arc::from(buf),
        })
    }
}

const LOWER_HALF_BLOCK: &str = "\u{2584}";

#[inline]
fn average_region_pixel(
    img: &image::RgbaImage,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    width: u32,
    height: u32,
) -> image::Rgba<u8> {
    let x_end = x.saturating_add(w).min(width);
    let y_end = y.saturating_add(h).min(height);

    if x_end <= x || y_end <= y {
        return image::Rgba([0, 0, 0, 255]);
    }

    let mut sr: u64 = 0;
    let mut sg: u64 = 0;
    let mut sb: u64 = 0;
    let mut sa: u64 = 0;
    let mut count: u64 = 0;

    for yy in y..y_end {
        for xx in x..x_end {
            let pixel = get_pixel_safe(img, xx, yy, width, height);
            sr += pixel[0] as u64;
            sg += pixel[1] as u64;
            sb += pixel[2] as u64;
            sa += pixel[3] as u64;
            count += 1;
        }
    }

    #[allow(clippy::manual_checked_ops, reason = "Div used multiple times")]
    if count == 0 {
        image::Rgba([0, 0, 0, 255])
    } else {
        image::Rgba([
            (sr / count) as u8,
            (sg / count) as u8,
            (sb / count) as u8,
            (sa / count) as u8,
        ])
    }
}

#[inline]
fn get_pixel_safe(
    img: &image::RgbaImage,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
) -> image::Rgba<u8> {
    if x < width && y < height {
        *img.get_pixel(x, y)
    } else {
        image::Rgba([0, 0, 0, 255])
    }
}

#[cfg(not(test))]
static TRUECOLOR_AVAILABLE: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("COLORTERM")
        .is_ok_and(|value| value.contains("truecolor") || value.contains("24bit"))
});

#[cfg(not(test))]
fn truecolor_available() -> bool {
    *TRUECOLOR_AVAILABLE
}

#[cfg(test)]
fn truecolor_available() -> bool {
    std::env::var("COLORTERM")
        .is_ok_and(|value| value.contains("truecolor") || value.contains("24bit"))
}

#[inline]
fn color_from_pixel(pixel: image::Rgba<u8>, truecolor: bool) -> Color {
    if truecolor {
        Color::Rgb {
            r: pixel[0],
            g: pixel[1],
            b: pixel[2],
        }
    } else {
        Color::AnsiValue(ansi256_from_rgb(pixel[0], pixel[1], pixel[2]))
    }
}

/// Standard xterm-256 palette lookup (color cube + grayscale ramp). Replaces
/// upstream's `ansi_colours` crate dependency.
fn ansi256_from_rgb(r: u8, g: u8, b: u8) -> u8 {
    if r == g && g == b {
        if r < 8 {
            return 16;
        }
        if r > 248 {
            return 231;
        }
        return (u32::from(r) - 8) as u8 / 10 + 232;
    }
    let to_cube = |v: u8| -> u8 {
        match v {
            0..=47 => 0,
            48..=114 => 1,
            115..=154 => 2,
            155..=194 => 3,
            195..=234 => 4,
            _ => 5,
        }
    };
    16 + 36 * to_cube(r) + 6 * to_cube(g) + to_cube(b)
}
