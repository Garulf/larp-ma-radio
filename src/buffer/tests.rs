// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

const RATE: u32 = 1000;

fn frames(count: usize) -> Vec<Frame> {
    (0..count).map(|n| [n as f32, -(n as f32)]).collect()
}

fn drain(buffer: &mut AudioBuffer) -> usize {
    std::iter::from_fn(|| buffer.next_frame()).count()
}

#[test]
fn waits_for_a_reserve_before_playing() {
    let mut buffer = AudioBuffer::default();
    buffer.push(RATE, &frames(1199));
    assert_eq!(buffer.next_frame(), None);
    buffer.push(RATE, &frames(1));
    assert_eq!(buffer.next_frame(), Some([0.0, 0.0]));
    assert_eq!(buffer.next_frame(), Some([1.0, -1.0]));
}

#[test]
fn each_dropout_asks_for_a_larger_reserve_up_to_a_limit() {
    let mut buffer = AudioBuffer::default();
    for reserve in [1200, 2400, 4000, 4000] {
        buffer.push(RATE, &frames(reserve - 1));
        assert_eq!(buffer.next_frame(), None, "{reserve}");
        buffer.push(RATE, &frames(1));
        assert_eq!(drain(&mut buffer), reserve);
    }
}

#[test]
fn a_flood_drops_the_oldest_audio() {
    let mut buffer = AudioBuffer::default();
    buffer.push(RATE, &frames(8001));
    assert_eq!(buffer.next_frame(), Some([1.0, -1.0]));
}

#[test]
fn a_new_sample_rate_starts_over() {
    let mut buffer = AudioBuffer::default();
    buffer.push(RATE, &frames(5000));
    buffer.push(2 * RATE, &frames(10));
    assert_eq!(buffer.rate(), 2 * RATE);
    assert_eq!(buffer.next_frame(), None);
}

#[test]
fn counts_the_sound_that_went_by() {
    let mut buffer = AudioBuffer::default();
    buffer.push(RATE, &frames(3000));
    assert_eq!(buffer.passed_seconds(), 0.0);
    (0..500).for_each(|_| drop(buffer.next_frame()));
    assert_eq!(buffer.passed_seconds(), 0.5);
    buffer.push(RATE, &frames(7500));
    assert_eq!(buffer.passed_seconds(), 2.5);
    buffer.push(RATE * 2, &frames(100));
    assert_eq!(buffer.passed_seconds(), 10.5);
}
