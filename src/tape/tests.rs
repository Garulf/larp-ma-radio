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

/// Lets the player hear the episode that is on up to this place.
fn hear(tape: &Tape, position: f32) {
    tape.heard(tape.order().unwrap().turn, position, Instant::now() + LATER);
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
    hear(&tape, 34.0);
    assert_eq!(tape.position(), 34.0);
    hear(&tape, 700.0);
    assert_eq!(tape.position(), 600.0, "never past the end");
}

#[test]
fn going_on_starts_where_it_was_last_heard() {
    let tape = tape();
    tape.play(FRESH, Instant::now());
    hear(&tape, 31.0);
    tape.play(BEGUN, Instant::now());
    tape.play(FRESH, Instant::now());
    assert_eq!((tape.position(), tape.order().unwrap().from), (31.0, Some(31.0)));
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
    hear(&tape, 1.0);
    assert_eq!(tape.order().unwrap(), before, "listening changes nothing");
    tape.go_to(45.0, now + LATER);
    let after = tape.order().unwrap();
    assert!(after.turn != before.turn && after.uri == before.uri);
    assert_eq!((tape.position(), after.from), (45.0, Some(45.0)));
    tape.go_to(7000.0, now + LATER);
    assert_eq!(tape.position(), 597.0);
    tape.go_to(-3.0, now + LATER);
    assert_eq!(tape.position(), 0.0);
}

#[test]
fn skips_add_up_from_where_the_sound_is() {
    let tape = tape();
    tape.play(BEGUN, Instant::now());
    hear(&tape, 92.0);
    tape.skip(10.0);
    tape.skip(10.0);
    assert_eq!((tape.position(), tape.order().unwrap().from), (112.0, Some(112.0)));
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
fn the_next_episode_follows_at_the_end() {
    let tape = tape();
    tape.play(BEGUN, Instant::now());
    assert!(tape.then(FRESH) && !tape.then(77));
    hear(&tape, 598.9);
    assert_eq!(tape.on(), Some(BEGUN));
    hear(&tape, 599.0);
    assert_eq!((tape.on(), tape.position()), (Some(FRESH), 0.0));
    hear(&tape, 600.0);
    assert_eq!(tape.on(), Some(FRESH), "nothing comes after it");
}

#[test]
fn choosing_an_episode_forgets_what_was_to_follow() {
    let tape = tape();
    tape.play(BEGUN, Instant::now());
    tape.then(FRESH);
    tape.play(BEGUN, Instant::now());
    hear(&tape, 600.0);
    assert_eq!(tape.on(), Some(BEGUN));
}

#[test]
fn what_is_heard_of_an_earlier_turn_does_not_count() {
    let tape = tape();
    tape.play(FRESH, Instant::now());
    let late = tape.order().unwrap().turn;
    tape.play(BEGUN, Instant::now());
    tape.heard(late, 400.0, Instant::now());
    assert_eq!(tape.position(), 90.0);
    tape.eject();
    assert_eq!((tape.on(), tape.position()), (None, 0.0));
}

#[test]
fn coming_back_to_an_episode_goes_on_where_it_was_left() {
    let tape = tape();
    tape.play(BEGUN, Instant::now());
    let before = tape.order().unwrap();
    tape.rejoin();
    assert_eq!(tape.order().unwrap(), before, "nothing was heard yet");
    hear(&tape, 200.0);
    tape.rejoin();
    assert_eq!(tape.order().unwrap(), Order { from: Some(200.0), ..before });
}
