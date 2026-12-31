//! Decode PNG screenshots and sample distinct RGB values to catch blank renders.

use anyhow::{Context, Result};
use std::collections::HashSet;
use std::io::Cursor;

pub fn sample_distinct_colors(bytes: &[u8], max_colors: usize) -> Result<(u32, u32, usize)> {
    let decoder = png::Decoder::new(Cursor::new(bytes));
    let mut reader = decoder.read_info().context("read PNG header")?;
    let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader.next_frame(&mut buf).context("decode PNG frame")?;
    let w = info.width;
    let h = info.height;
    let raw = &buf[..info.buffer_size()];
    let bpp = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        png::ColorType::Indexed => return Ok((w, h, 0)),
    };
    let stride = (w as usize) * bpp;
    let row_step = (h as usize / 64).max(1);
    let col_step = (w as usize / 64).max(1);
    let mut colors: HashSet<(u8, u8, u8)> = HashSet::new();
    for y in (0..h as usize).step_by(row_step) {
        let row_start = y * stride;
        for x in (0..w as usize).step_by(col_step) {
            let idx = row_start + x * bpp;
            if idx + bpp > raw.len() {
                continue;
            }
            let rgb = match info.color_type {
                png::ColorType::Rgb | png::ColorType::Rgba => {
                    (raw[idx], raw[idx + 1], raw[idx + 2])
                }
                _ => (raw[idx], raw[idx], raw[idx]),
            };
            colors.insert(rgb);
            if colors.len() >= max_colors {
                return Ok((w, h, colors.len()));
            }
        }
    }
    Ok((w, h, colors.len()))
}
