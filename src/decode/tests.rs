// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

const TONE: &[u8] = include_bytes!("../../tests/data/tone-440.mp3");

fn decode(bytes: &[u8], split: usize) -> (u32, Vec<Frame>) {
    let mut stream = Mp3Stream::default();
    let (mut rate, mut frames) = (0, Vec::new());
    for part in bytes.chunks(split) {
        stream.feed(part, |at, decoded| {
            rate = at;
            frames.extend_from_slice(decoded);
        });
    }
    (rate, frames)
}

fn frequency(rate: u32, frames: &[Frame]) -> f32 {
    let rising = frames.windows(2).filter(|pair| pair[0][0] < 0.0 && pair[1][0] >= 0.0).count();
    rising as f32 * rate as f32 / frames.len() as f32
}

#[test]
fn the_tone_comes_out_at_its_pitch_and_length() {
    let (rate, frames) = decode(TONE, TONE.len());
    assert_eq!(rate, 44100);
    let seconds = frames.len() as f32 / 44100.0;
    assert!((3.8..4.2).contains(&seconds), "{seconds} s");
    let tone = &frames[4410..frames.len() - 4410];
    let pitch = frequency(rate, tone);
    assert!((438.0..442.0).contains(&pitch), "{pitch} Hz");
    let peak = tone.iter().map(|frame| frame[1].abs()).fold(0.0, f32::max);
    assert!((0.3..0.6).contains(&peak), "peak {peak}");
}

#[test]
fn how_the_network_splits_the_bytes_changes_nothing() {
    let whole = decode(TONE, TONE.len());
    for split in [1, 417, 1024, 16384] {
        assert!(decode(TONE, split) == whole, "split into {split}");
    }
}

#[test]
fn joining_in_the_middle_of_a_frame_works() {
    let (rate, frames) = decode(&TONE[10_123..], 1024);
    let pitch = frequency(rate, &frames[4410..]);
    assert!((438.0..442.0).contains(&pitch), "{pitch} Hz");
}

#[test]
fn junk_makes_no_sound_and_does_not_pile_up() {
    let mut stream = Mp3Stream::default();
    for _ in 0..100 {
        stream.feed(&[0x55; 16384], |_, _| panic!("played junk"));
        assert!(stream.pending.len() <= 16384 + LOOKAHEAD);
    }
}
