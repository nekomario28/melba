// Derived from rmpc rmpc/src/ui/image/sixel.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: `shared::tmux` -> `crate::tmux`; 6-row band Sixel packing, fast
// ASCII RLE emission, and zero-copy `Arc<[u8]>` display.
use std::{io::Write, sync::Arc, time::Instant};

use anyhow::{Result, bail};
use color_quant::NeuQuant;
use ratatui::layout::Rect;

use super::{Backend, clear_area};
use crate::{
    config::{
        Size,
        album_art::{HorizontalAlign, VerticalAlign},
    },
    ctx::Ctx,
    shared::image::resize_image,
    tmux::{self, tmux_write_bytes},
};

#[derive(Debug)]
pub struct Sixel;

#[derive(Clone, derive_more::Debug)]
pub struct Data {
    #[debug(skip)]
    content: Arc<[u8]>,
    area: Rect,
}

impl Backend for Sixel {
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
        let tmux = tmux::is_inside_tmux();
        let limit = *tmux::INPUT_BUFFER_LIMIT;
        if tmux && data.content.len() > limit {
            bail!(
                "Image is {} bytes which is larger than your tmux's 'input-buffer-size'. Increase it and restart melba-tui to display this image.",
                data.content.len()
            )
        }

        log::debug!(bytes = data.content.len(); "transmitting data");

        // Adjust for tmux pane position if inside tmux
        let (x, y) = if tmux {
            match tmux::pane_position() {
                Ok(pane_position) => (
                    data.area.x + 1 + pane_position.0,
                    data.area.y + 1 + pane_position.1,
                ),
                Err(err) => {
                    log::error!(
                        "Failed to get tmux pane position, falling back to unadjusted position, err: {err}"
                    );
                    (data.area.x + 1, data.area.y + 1)
                }
            }
        } else {
            (data.area.x + 1, data.area.y + 1)
        };

        let prefix = format!("\x1b7\x1b[{y};{x}H");
        let suffix = b"\x1b8";

        if tmux {
            let mut framed = Vec::with_capacity(prefix.len() + data.content.len() + suffix.len());
            framed.extend_from_slice(prefix.as_bytes());
            framed.extend_from_slice(&data.content);
            framed.extend_from_slice(suffix);
            tmux_write_bytes!(w, &framed);
        } else {
            w.write_all(prefix.as_bytes())?;
            w.write_all(&data.content)?;
            w.write_all(suffix)?;
        }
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
        let start = Instant::now();

        let (image, resized_area) = match resize_image(image_data, area, max_size, halign, valign) {
            Ok(v) => v,
            Err(err) => {
                bail!("Failed to resize image, err: {err}");
            }
        };

        let width = image.width() as usize;
        let height = image.height() as usize;
        let rgba = image.to_rgba8();
        let raw = rgba.as_raw();
        let quantized = NeuQuant::new(3, 256, raw);
        let palette = quantized.color_map_rgb();

        let mut indices = Vec::with_capacity(width * height);
        for pixel in raw.as_chunks::<4>().0 {
            indices.push(quantized.index_of(pixel) as u8);
        }

        let buf = encode_sixel_bands(width, height, &palette, &indices);

        log::debug!(
            bytes = buf.len(),
            image_bytes = rgba.len(),
            elapsed:? = start.elapsed();
            "encoded data"
        );
        Ok(Data {
            content: Arc::from(buf),
            area: resized_area.area,
        })
    }
}

/// Encode quantized palette indices as 6-row Sixel bands with optimal RLE and
/// trailing transparent-run elision.
fn encode_sixel_bands(width: usize, height: usize, palette_rgb: &[u8], indices: &[u8]) -> Vec<u8> {
    // Heuristic pre-allocation: palette (~4KB) + ~1.5 bytes per pixel in band-packed RLE.
    let mut buf = Vec::with_capacity(4096 + (width * height).min(262_144));

    buf.extend_from_slice(b"\x1bP0;1;7q\"1;1;");
    push_usize(&mut buf, width);
    buf.push(b';');
    push_usize(&mut buf, height);

    for (i, rgb) in palette_rgb.as_chunks::<3>().0.iter().enumerate() {
        let r = u16::from(rgb[0]) * 100 / 255;
        let g = u16::from(rgb[1]) * 100 / 255;
        let b = u16::from(rgb[2]) * 100 / 255;
        buf.push(b'#');
        push_usize(&mut buf, i);
        buf.extend_from_slice(b";2;");
        push_usize(&mut buf, usize::from(r));
        buf.push(b';');
        push_usize(&mut buf, usize::from(g));
        buf.push(b';');
        push_usize(&mut buf, usize::from(b));
    }

    // Single-pass per-band bitmask accumulation: avoids rescanning all `width * 6`
    // pixels once for every active color (up to 256x faster on colorful art).
    let mut color_to_slot = [u16::MAX; 256];
    let mut active_colors = [0u8; 256];
    let mut band_masks = Vec::<u8>::new();

    let mut band_y = 0;
    while band_y < height {
        let band_h = (height - band_y).min(6);
        let mut active_len = 0usize;

        for dy in 0..band_h {
            let bit = 1u8 << dy;
            let row = &indices[(band_y + dy) * width..(band_y + dy + 1) * width];
            for (x, &c) in row.iter().enumerate() {
                let c_idx = usize::from(c);
                let slot = if color_to_slot[c_idx] == u16::MAX {
                    let s = active_len as u16;
                    color_to_slot[c_idx] = s;
                    active_colors[active_len] = c;
                    active_len += 1;
                    let needed = active_len * width;
                    if band_masks.len() < needed {
                        band_masks.resize(needed, 0);
                    } else {
                        band_masks[usize::from(s) * width..needed].fill(0);
                    }
                    s
                } else {
                    color_to_slot[c_idx]
                };
                band_masks[usize::from(slot) * width + x] |= bit;
            }
        }

        for (slot, &color) in active_colors[..active_len].iter().enumerate() {
            color_to_slot[usize::from(color)] = u16::MAX;
            if slot > 0 {
                buf.push(b'$');
            }
            buf.push(b'#');
            push_usize(&mut buf, usize::from(color));

            let masks = &band_masks[slot * width..(slot + 1) * width];
            let mut run_ch: u8 = 0;
            let mut run_len: usize = 0;

            for &bits in masks {
                let ch = 63 + bits;
                if run_len == 0 {
                    run_ch = ch;
                    run_len = 1;
                } else if ch == run_ch {
                    run_len += 1;
                } else {
                    push_sixel_run(&mut buf, run_ch, run_len);
                    run_ch = ch;
                    run_len = 1;
                }
            }

            // Skip trailing zero-bit (`?`) runs: P2=1 leaves unset pixels transparent.
            if run_len > 0 && run_ch != 63 {
                push_sixel_run(&mut buf, run_ch, run_len);
            }
        }

        band_y += 6;
        if band_y < height {
            buf.push(b'-');
        }
    }

    buf.extend_from_slice(b"\x1b\\");
    buf
}

#[inline]
fn push_sixel_run(buf: &mut Vec<u8>, ch: u8, repeat: usize) {
    match repeat {
        0 => {}
        1 => buf.push(ch),
        2 => {
            buf.push(ch);
            buf.push(ch);
        }
        3 => {
            buf.push(ch);
            buf.push(ch);
            buf.push(ch);
        }
        _ => {
            buf.push(b'!');
            push_usize(buf, repeat);
            buf.push(ch);
        }
    }
}

#[inline]
fn push_usize(buf: &mut Vec<u8>, mut n: usize) {
    let mut digits = [0u8; 20];
    let mut i = digits.len();
    loop {
        i -= 1;
        digits[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    buf.extend_from_slice(&digits[i..]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decode a Sixel payload emitted by [`encode_sixel_bands`] back into a
    /// `width * height` palette-index grid and verify every pixel matches.
    #[test]
    fn band_encoder_roundtrips_every_pixel() {
        let width = 13usize;
        let height = 10usize;
        let palette = [0u8, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255];
        let mut indices = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                indices.push(((x * 3 + y * 5) % 4) as u8);
            }
        }

        let encoded = encode_sixel_bands(width, height, &palette, &indices);
        assert!(encoded.starts_with(b"\x1bP0;1;7q\"1;1;13;10"));
        assert!(encoded.ends_with(b"\x1b\\"));

        // Strip DCS header and ST trailer, then replay color/RLE commands.
        let body_start = encoded
            .windows(2)
            .position(|w| w == b"10")
            .expect("raster height")
            + 2;
        let body = &encoded[body_start..encoded.len() - 2];

        let mut decoded = vec![u8::MAX; width * height];
        let mut i = 0;
        let mut x = 0usize;
        let mut band_y = 0usize;
        let mut color = 0u8;

        while i < body.len() {
            match body[i] {
                b'#' => {
                    i += 1;
                    let mut n = 0usize;
                    while i < body.len() && body[i].is_ascii_digit() {
                        n = n * 10 + usize::from(body[i] - b'0');
                        i += 1;
                    }
                    if i < body.len() && body[i] == b';' {
                        // Color definition `#i;2;r;g;b`
                        while i < body.len() && (body[i] == b';' || body[i].is_ascii_digit()) {
                            i += 1;
                        }
                    } else {
                        color = n as u8;
                    }
                }
                b'$' => {
                    x = 0;
                    i += 1;
                }
                b'-' => {
                    x = 0;
                    band_y += 6;
                    i += 1;
                }
                b'!' => {
                    i += 1;
                    let mut rep = 0usize;
                    while i < body.len() && body[i].is_ascii_digit() {
                        rep = rep * 10 + usize::from(body[i] - b'0');
                        i += 1;
                    }
                    let ch = body[i];
                    i += 1;
                    let bits = ch - 63;
                    for _ in 0..rep {
                        for dy in 0..6 {
                            if (bits & (1 << dy)) != 0 && band_y + dy < height {
                                decoded[(band_y + dy) * width + x] = color;
                            }
                        }
                        x += 1;
                    }
                }
                ch @ 63..=126 => {
                    let bits = ch - 63;
                    for dy in 0..6 {
                        if (bits & (1 << dy)) != 0 && band_y + dy < height {
                            decoded[(band_y + dy) * width + x] = color;
                        }
                    }
                    x += 1;
                    i += 1;
                }
                other => panic!("unexpected byte in sixel stream: {other}"),
            }
        }

        assert_eq!(decoded, indices);
    }
}
