// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

const FRESH: u32 = 1;
const BEGUN: u32 = 2;
const LATER: Duration = Duration::from_secs(5);

fn episode(track_list: u32, resume: f32) -> Episode {
    let title = format!("Episode {track_list}");
    let uri = format!("library://episode/{track_list}");
    Episode { track_list, title, uri, length: 600.0, resume }
}

fn tape() -> Tape {
    let episodes = vec![episode(FRESH, 0.0), episode(BEGUN, 90.0)];
    Tape::new(vec![Show { key: 9, name: "Show".into(), cover: None, episodes }])
}

/// Lets the stream play the current order from `from` for this long.
fn play_on(tape: &Tape, from: f32, seconds: usize) {
    let buffer = SharedBuffer::default();
    tape.started(tape.order().unwrap().turn, from, SharedBuffer::clone(&buffer));
    let mut buffer = buffer.lock().unwrap();
    // The buffer holds back a little before it starts.
    buffer.push(100, &vec![[0.1; 2]; (seconds + 2) * 100]);
    (0..seconds * 100).for_each(|_| assert!(buffer.next_frame().is_some()));
}

#[test]
fn only_known_episodes_play() {
    let tape = tape();
    assert!(!tape.play(77, Instant::now()));
    assert_eq!((tape.on(), tape.order(), tape.length()), (None, None, 0.0));
    assert!(tape.play(FRESH, Instant::now()));
    assert_eq!((tape.on(), tape.length()), (Some(FRESH), 600.0));
}

#[test]
fn the_server_decides_where_an_episode_starts() {
    let tape = tape();
    tape.play(BEGUN, Instant::now());
    assert_eq!(tape.order().unwrap().from, None);
    assert_eq!(tape.position(), 90.0);
}

#[test]
fn the_position_follows_the_sound() {
    let tape = tape();
    tape.play(FRESH, Instant::now());
    play_on(&tape, 30.0, 4);
    assert!((tape.position() - 34.0).abs() < 0.01, "{}", tape.position());
}

#[test]
fn going_on_starts_where_it_was_last_heard() {
    let tape = tape();
    tape.play(FRESH, Instant::now());
    play_on(&tape, 30.0, 1);
    tape.heard(Instant::now());
    play_on(&tape, 33.0, 4);
    tape.stopped(tape.order().unwrap().turn);
    assert_eq!(tape.position(), 31.0);
    tape.play(BEGUN, Instant::now());
    tape.play(FRESH, Instant::now());
    assert_eq!(tape.order().unwrap().from, Some(31.0));
}

#[test]
fn an_episode_that_is_over_starts_again() {
    let tape = tape();
    let now = Instant::now();
    tape.play(FRESH, now);
    tape.go_to(599.0, now + LATER);
    tape.play(FRESH, now + LATER);
    assert_eq!(tape.position(), 0.0);
}

#[test]
fn a_jump_is_a_new_turn_within_the_episode() {
    let tape = tape();
    let now = Instant::now();
    tape.play(FRESH, now);
    let before = tape.order().unwrap();
    play_on(&tape, 0.0, 1);
    tape.go_to(45.0, now + LATER);
    assert!(!tape.is_current(before.turn));
    assert_eq!((tape.position(), tape.order().unwrap().from), (45.0, Some(45.0)));
    tape.go_to(7000.0, now + LATER);
    assert_eq!(tape.position(), 597.0);
    tape.go_to(-3.0, now + LATER);
    assert_eq!(tape.position(), 0.0);
}

#[test]
fn skips_add_up_from_where_the_sound_is() {
    let tape = tape();
    tape.play(BEGUN, Instant::now());
    play_on(&tape, 90.0, 2);
    let before = tape.order().unwrap();
    tape.skip(10.0);
    tape.skip(10.0);
    assert!(!tape.is_current(before.turn));
    let position = tape.position();
    assert!((position - 112.0).abs() < 0.01, "{position}");
    assert_eq!(tape.order().unwrap().from, Some(position));
    tape.skip(-500.0);
    assert_eq!(tape.position(), 0.0);
    tape.skip(9000.0);
    assert_eq!(tape.position(), 597.0);
}

#[test]
fn the_games_own_notes_give_way_to_better_ones() {
    let tape = tape();
    let now = Instant::now();
    tape.play(BEGUN, now);
    tape.go_to(20.0, now);
    assert_eq!(tape.position(), 90.0);
    tape.play(FRESH, now);
    tape.go_to(20.0, now);
    assert_eq!(tape.position(), 20.0);
    tape.play(FRESH, now + LATER);
    tape.go_to(15.0, now + LATER);
    assert_eq!(tape.position(), 20.0);
}

#[test]
fn a_late_stream_does_not_count_for_the_next_turn() {
    let tape = tape();
    tape.play(FRESH, Instant::now());
    let late = tape.order().unwrap().turn;
    tape.play(BEGUN, Instant::now());
    tape.started(late, 0.0, SharedBuffer::default());
    assert_eq!(tape.position(), 90.0);
    tape.eject();
    assert_eq!((tape.on(), tape.position()), (None, 0.0));
}

#[test]
fn the_next_episode_follows_at_the_end() {
    let tape = tape();
    let now = Instant::now();
    tape.play(BEGUN, now);
    assert!(tape.then(FRESH) && !tape.then(77));
    play_on(&tape, 590.0, 3);
    tape.heard(now + LATER);
    assert_eq!(tape.on(), Some(BEGUN));
    play_on(&tape, 597.0, 3);
    tape.heard(now + LATER);
    assert_eq!((tape.on(), tape.position()), (Some(FRESH), 0.0));
    play_on(&tape, 598.0, 2);
    tape.heard(now + LATER);
    assert_eq!(tape.on(), Some(FRESH), "nothing comes after it");
}

#[test]
fn choosing_an_episode_forgets_what_was_to_follow() {
    let tape = tape();
    tape.play(BEGUN, Instant::now());
    tape.then(FRESH);
    tape.play(BEGUN, Instant::now());
    play_on(&tape, 598.0, 2);
    tape.heard(Instant::now());
    assert_eq!(tape.on(), Some(BEGUN));
}
