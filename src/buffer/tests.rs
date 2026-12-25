// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

const RATE: u32 = 1000;

fn frames(count: usize) -> Vec<Frame> {
    (0..count).map(|n| [n as f32, -(n as f32)]).collect()
}

fn ms(count: u64) -> Duration {
    Duration::from_millis(count)
}

/// A second of sound that is due 100 ms after the given time.
fn buffer(now: Instant) -> AudioBuffer {
    let mut buffer = AudioBuffer::default();
    buffer.push(now, now + ms(100), RATE, &frames(500));
    buffer.push(now, now + ms(600), RATE, &frames(500));
    buffer
}

#[test]
fn sound_waits_for_its_time() {
    let now = Instant::now();
    let mut buffer = buffer(now);
    assert_eq!((buffer.follow(now + ms(99)), buffer.next_frame()), (1.0, None));
    assert_eq!((buffer.follow(now + ms(100)), buffer.next_frame()), (1.0, Some([0.0, 0.0])));
    assert_eq!(buffer.next_frame(), Some([1.0, -1.0]));
}

#[test]
fn a_late_start_joins_where_the_others_are() {
    let now = Instant::now();
    let mut buffer = buffer(now);
    buffer.follow(now + ms(150));
    assert_eq!(buffer.next_frame(), Some([50.0, -50.0]));
}

#[test]
fn a_small_lag_is_made_up_for_without_a_jump() {
    let now = Instant::now();
    let mut buffer = buffer(now);
    buffer.follow(now + ms(100));
    assert!((buffer.follow(now + ms(150)) - 1.001).abs() < 1e-6, "it is 50 ms late");
    assert_eq!(buffer.next_frame(), Some([0.0, 0.0]));
    (0..100).for_each(|_| drop(buffer.next_frame()));
    assert!(buffer.follow(now + ms(151)) < 1.0, "it is 50 ms early");
    assert_eq!(buffer.follow(now + ms(390)), 1.002, "never more than this");
}

#[test]
fn far_off_its_time_it_jumps() {
    let now = Instant::now();
    let mut buffer = buffer(now);
    buffer.follow(now + ms(100));
    assert_eq!(buffer.follow(now + ms(400)), 1.0);
    assert_eq!(buffer.next_frame(), Some([300.0, -300.0]));
    buffer.follow(now + ms(50));
    assert_eq!(buffer.next_frame(), None, "far too early");
}

#[test]
fn after_a_dropout_it_goes_on_in_time() {
    let now = Instant::now();
    let mut buffer = buffer(now);
    buffer.follow(now + ms(100));
    assert_eq!(std::iter::from_fn(|| buffer.next_frame()).count(), 1000);
    buffer.follow(now + ms(1200));
    buffer.push(now + ms(1300), now + ms(1100), RATE, &frames(500));
    buffer.follow(now + ms(1300));
    assert_eq!(buffer.next_frame(), Some([200.0, -200.0]));
}

#[test]
fn sound_that_nobody_takes_does_not_pile_up() {
    let now = Instant::now();
    let mut buffer = AudioBuffer::default();
    for second in 0..10 {
        let due = now + Duration::from_secs(second);
        buffer.push(due, due, RATE, &frames(1000));
    }
    assert!(buffer.frames.len() <= 2000, "{}", buffer.frames.len());
}

#[test]
fn a_new_sample_rate_starts_over() {
    let now = Instant::now();
    let mut buffer = buffer(now);
    buffer.push(now, now, 2 * RATE, &frames(10));
    buffer.follow(now);
    assert_eq!((buffer.rate(), buffer.next_frame()), (2 * RATE, Some([0.0, 0.0])));
    buffer.clear();
    assert_eq!((buffer.due(), buffer.next_frame()), (None, None));
}
