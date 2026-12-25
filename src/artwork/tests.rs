// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use std::io::Cursor;

fn png(picture: impl Into<DynamicImage>) -> Vec<u8> {
    let mut file = Cursor::new(Vec::new());
    picture.into().write_to(&mut file, ImageFormat::Png).unwrap();
    file.into_inner()
}

/// Where the block at `x`, `y` lies, by the pattern ViceHook's `ttpf.cpp` reads stores with.
fn place(x: usize, y: usize) -> usize {
    const PATTERN: &[u8] = b"xyxxyyxyxyxyx";
    let (mut x_bits, mut y_bits) = (x % 128, y % 64);
    let within = PATTERN.iter().enumerate().fold(0, |place, (bit, axis)| {
        let from = if *axis == b'x' { &mut x_bits } else { &mut y_bits };
        let set = *from & 1;
        *from >>= 1;
        place | set << bit
    });
    (y / 64) * 65536 + within * 8
}

fn pixel(stored: &[u8], x: usize, y: usize) -> [i32; 3] {
    let block = &stored[place(x / 4, y / 4)..][..8];
    let word = |at: usize| u16::from_le_bytes([block[at], block[at + 1]]);
    let (first, second) = (word(0), word(2));
    let colour = |c: u16| {
        let [r, g, b] = [c >> 11, c >> 5 & 63, c & 31].map(i32::from);
        [r * 255 / 31, g * 255 / 63, b * 255 / 31]
    };
    let (a, b) = (colour(first), colour(second));
    let index =
        u32::from_le_bytes(block[4..8].try_into().unwrap()) >> ((y % 4 * 4 + x % 4) * 2) & 3;
    let mix =
        |of_a: i32, of_b: i32| std::array::from_fn(|c| (a[c] * of_a + b[c] * of_b) / (of_a + of_b));
    match index {
        0 => a,
        1 => b,
        2 if first > second => mix(2, 1),
        3 if first > second => mix(1, 2),
        2 => mix(1, 1),
        _ => [0; 3],
    }
}

fn near(got: [i32; 3], wanted: [i32; 3], allowed: i32) -> bool {
    got.iter().zip(wanted).all(|(got, wanted)| (got - wanted).abs() <= allowed)
}

#[test]
fn a_plain_picture_keeps_its_colour_everywhere() {
    let stored = prepare(&png(RgbImage::from_pixel(512, 512, Rgb([200, 40, 90])))).unwrap();
    assert_eq!(stored.len(), STORED_BYTES);
    for (x, y) in [(0, 0), (511, 0), (0, 511), (511, 511), (256, 255), (100, 300)] {
        let got = pixel(&stored, x, y);
        assert!(near(got, [200, 40, 90], 8), "{x} {y}: {got:?}");
    }
}

#[test]
fn every_part_of_the_picture_lands_where_the_game_reads_it() {
    let shade = |x: u32, y: u32| [(x / 2) as u8, (y / 2) as u8, 128];
    let stored = prepare(&png(RgbImage::from_fn(512, 512, |x, y| Rgb(shade(x, y))))).unwrap();
    for y in 0..512 {
        for x in 0..512 {
            let (got, wanted) = (pixel(&stored, x, y), shade(x as u32, y as u32).map(i32::from));
            assert!(near(got, wanted, 10), "{x} {y}: {got:?} for {wanted:?}");
        }
    }
}

#[test]
fn a_sharp_edge_stays_sharp() {
    let half = |x| if x < 254 { Rgb([255, 255, 255]) } else { Rgb([0, 0, 0]) };
    let stored = prepare(&png(RgbImage::from_fn(512, 512, |x, _| half(x)))).unwrap();
    assert_eq!(pixel(&stored, 253, 10), [255; 3]);
    assert_eq!(pixel(&stored, 254, 10), [0; 3]);
}

#[test]
fn a_wide_picture_is_cropped_to_its_middle() {
    let bands = |x| if (200..600).contains(&x) { Rgb([0, 200, 0]) } else { Rgb([200, 0, 0]) };
    let stored = prepare(&png(RgbImage::from_fn(800, 400, |x, _| bands(x)))).unwrap();
    for x in [4, 256, 507] {
        assert!(near(pixel(&stored, x, 256), [0, 200, 0], 10), "{x}");
    }
}

#[test]
fn see_through_parts_become_white() {
    let clear = RgbaImage::from_pixel(64, 64, Rgba([0, 0, 0, 0]));
    let stored = prepare(&png(clear)).unwrap();
    assert_eq!(pixel(&stored, 256, 256), [255; 3]);
}

#[test]
fn a_jpeg_works_too() {
    let mut file = Cursor::new(Vec::new());
    let picture = RgbImage::from_pixel(300, 300, Rgb([20, 60, 180]));
    DynamicImage::from(picture).write_to(&mut file, ImageFormat::Jpeg).unwrap();
    let stored = prepare(&file.into_inner()).unwrap();
    assert!(near(pixel(&stored, 256, 256), [20, 60, 180], 12));
}

#[test]
fn the_built_in_picture_can_be_shown() {
    assert_eq!(prepare(DEFAULT).unwrap().len(), STORED_BYTES);
}

#[test]
fn a_file_that_is_no_picture_is_an_error() {
    assert!(prepare(b"not a picture").is_err());
    assert!(prepare(b"").is_err());
}

#[test]
fn a_huge_picture_is_refused_before_it_fills_the_memory() {
    let mut file = png(RgbImage::new(1, 1));
    file[16..24].copy_from_slice(&[0, 1, 0x86, 0xa0, 0, 1, 0x86, 0xa0]);
    assert!(prepare(&file).is_err());
}

#[test]
fn a_picture_file_has_the_stations_name() {
    assert_eq!(file_names("Radio"), ["Radio.png", "Radio.jpg", "Radio.jpeg"]);
    assert_eq!(file_names("AC/DC: live?")[0], "AC_DC_ live_.png");
    assert_eq!(file_names("..\\up")[0], ".._up.png");
}

#[test]
fn no_two_stations_share_a_slot() {
    for (at, slot) in SLOTS.iter().enumerate() {
        assert!(SLOTS[..at].iter().all(|other| other.picture != slot.picture));
    }
}
