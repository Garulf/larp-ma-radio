// SPDX-License-Identifier: GPL-3.0-or-later
//! Station pictures in the form the game stores its own: 512 by 512 pixels, BC1 blocks, laid out in
//! 64 KB tiles. The game asks for a picture by name, so each station borrows a picture of the
//! game's that says nothing: ViceHook answers the read of its bytes with ours.

use image::imageops::FilterType;
use image::{DynamicImage, ImageReader, Limits, Rgba, RgbaImage, imageops};
use std::io::Cursor;

pub const SIDE: usize = 512;
pub const STORED_BYTES: usize = SIDE * SIDE / 2;
/// The file that holds the game's interface pictures.
pub const STORE: &std::ffi::CStr = c"data\\ttdb\\ui\\ttdb_ui.ttpf";

/// What a station without a picture of its own shows.
pub const DEFAULT: &[u8] = include_bytes!("../assets/station.png");

/// A picture of the game's that a station's takes the place of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub picture: u64,
    pub file_offset: u64,
    pub stored_size: u32,
}

/// An empty picture frame, a plain backdrop and two blacked out screens, build 1.0.2.1.
pub const SLOTS: [Slot; 4] = [
    Slot { picture: 0xa865_3af3_ea24_0aba, file_offset: 0x20c9_d700, stored_size: 2025 },
    Slot { picture: 0xb719_4ffe_70af_19e1, file_offset: 0x2397_fc00, stored_size: 20548 },
    Slot { picture: 0x56f2_9566_e59a_6927, file_offset: 0x114f_e600, stored_size: 5262 },
    Slot { picture: 0x66ca_4654_aa2a_f025, file_offset: 0x1485_a400, stored_size: 5983 },
];

/// Pictures of the game's that podcasts take the place of: from posts nobody misses.
pub const SHOW_SLOTS: [Slot; 5] = [
    Slot { picture: 0xe560_1610_1691_009c, file_offset: 0x2cf4_5900, stored_size: 3187 },
    Slot { picture: 0x0174_8f2b_0461_0174, file_offset: 0x005c_7200, stored_size: 3737 },
    Slot { picture: 0x0635_941d_485b_f6a5, file_offset: 0x013c_2800, stored_size: 4904 },
    Slot { picture: 0x5ea3_1f62_ef00_13a7, file_offset: 0x12d1_e000, stored_size: 15846 },
    Slot { picture: 0xfa92_57c5_2424_f3b9, file_offset: 0x3164_d000, stored_size: 24231 },
];

const LARGEST_SIDE: u32 = 8192;
const BLOCK_BYTES: usize = 8;
const TILE_BYTES: usize = 0x1_0000;
const TILE_WIDTH: usize = 128;
const TILE_HEIGHT: usize = 64;

/// Turns a PNG or JPEG file into the bytes the game would have read. The middle of a picture that
/// is not square is used, and see-through parts become white.
pub fn prepare(file: &[u8]) -> Result<Vec<u8>, String> {
    let picture = read(file).map_err(|error| error.to_string())?;
    let side = SIDE as u32;
    let mut pixels = RgbaImage::from_pixel(side, side, Rgba([255; 4]));
    let fitted = picture.resize_to_fill(side, side, FilterType::Lanczos3).to_rgba8();
    imageops::overlay(&mut pixels, &fitted, 0, 0);

    let mut stored = vec![0; STORED_BYTES];
    for block_y in 0..SIDE / 4 {
        for block_x in 0..SIDE / 4 {
            let block = std::array::from_fn(|at| {
                let (x, y) = (block_x * 4 + at % 4, block_y * 4 + at / 4);
                let [r, g, b, _] = pixels.get_pixel(x as u32, y as u32).0;
                [r, g, b].map(i32::from)
            });
            let at = block_offset(block_x, block_y);
            stored[at..at + BLOCK_BYTES].copy_from_slice(&encode_block(&block));
        }
    }
    Ok(stored)
}

fn read(file: &[u8]) -> image::ImageResult<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(file)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(LARGEST_SIDE);
    limits.max_image_height = Some(LARGEST_SIDE);
    reader.limits(limits);
    reader.decode()
}

/// Where a block lies: its coordinates' bits are woven together inside each tile.
fn block_offset(x: usize, y: usize) -> usize {
    const X_BITS: [u32; 7] = [0, 2, 3, 6, 8, 10, 12];
    const Y_BITS: [u32; 6] = [1, 4, 5, 7, 9, 11];
    let weave = |value: usize, bits: &[u32]| -> usize {
        bits.iter().enumerate().map(|(from, to)| (value >> from & 1) << to).sum()
    };
    let tile = y / TILE_HEIGHT * (SIDE / 4 / TILE_WIDTH) + x / TILE_WIDTH;
    let within = weave(x % TILE_WIDTH, &X_BITS) + weave(y % TILE_HEIGHT, &Y_BITS);
    tile * TILE_BYTES + within * BLOCK_BYTES
}

type Colour = [i32; 3];

/// A BC1 block: the two colours furthest apart, and for each pixel the nearest of them and the two
/// shades in between.
fn encode_block(pixels: &[Colour; 16]) -> [u8; BLOCK_BYTES] {
    let pairs = pixels.iter().flat_map(|a| pixels.iter().map(move |b| (a, b)));
    let (a, b) = pairs.max_by_key(|(a, b)| distance(a, b)).unwrap_or((&pixels[0], &pixels[0]));
    let (a, b) = (to_565(a), to_565(b));
    let (first, second) = (a.max(b), a.min(b));
    let (light, dark) = (from_565(first), from_565(second));
    let shade =
        |of_light, of_dark| std::array::from_fn(|c| (light[c] * of_light + dark[c] * of_dark) / 3);
    let palette = [light, dark, shade(2, 1), shade(1, 2)];
    let choices = if first == second { 1 } else { palette.len() };
    let indices = pixels.iter().enumerate().fold(0u32, |indices, (at, pixel)| {
        let nearest = (0..choices).min_by_key(|choice| distance(pixel, &palette[*choice]));
        indices | (nearest.unwrap_or(0) as u32) << (at * 2)
    });
    let mut block = [0; BLOCK_BYTES];
    block[..2].copy_from_slice(&first.to_le_bytes());
    block[2..4].copy_from_slice(&second.to_le_bytes());
    block[4..].copy_from_slice(&indices.to_le_bytes());
    block
}

fn distance(a: &Colour, b: &Colour) -> i32 {
    a.iter().zip(b).map(|(a, b)| (a - b).pow(2)).sum()
}

fn to_565([r, g, b]: &Colour) -> u16 {
    let scale = |value: i32, most: i32| ((value * most + 127) / 255) as u16;
    scale(*r, 31) << 11 | scale(*g, 63) << 5 | scale(*b, 31)
}

fn from_565(colour: u16) -> Colour {
    let part = |shift: u16, most: u16| i32::from(colour >> shift & most) * 255 / i32::from(most);
    [part(11, 31), part(5, 63), part(0, 31)]
}

/// The names a station's picture may have, beside the station list. Characters that Windows does
/// not allow in a file name become `_`.
pub fn file_names(station: &str) -> [String; 3] {
    let allowed = |c: char| !c.is_control() && !r#"\/:*?"<>|"#.contains(c);
    let name: String = station.chars().map(|c| if allowed(c) { c } else { '_' }).collect();
    ["png", "jpg", "jpeg"].map(|kind| format!("{name}.{kind}"))
}

#[cfg(test)]
mod tests;
