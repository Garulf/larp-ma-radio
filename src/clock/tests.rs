// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use serde_json::json;
use std::collections::BTreeSet;

const STATION: &str = "library://playlist/1";
const NOW: f64 = 1_798_000_000.0;

/// Tracks of these lengths in seconds, with their places as ids.
fn tracks(lengths: &[f64]) -> Vec<Track> {
    let track = |(place, seconds): (usize, &f64)| Track {
        ids: vec![place.to_string()],
        seconds: *seconds,
        entry: json!(place),
    };
    lengths.iter().enumerate().map(track).collect()
}

fn program(tracks: &[Track], now: f64) -> Program {
    Program::new(STATION, tracks, now).unwrap()
}

/// What is on and where in it.
fn on_air(program: &Program, now: f64) -> (Value, u32) {
    let (index, seconds) = program.at(now).unwrap();
    (program.entries()[index].clone(), seconds)
}

#[test]
fn a_station_is_at_the_same_place_whenever_it_is_tuned_in() {
    let tracks = tracks(&[200.0, 180.0, 240.0, 300.0, 210.0, 190.0]);
    let early = program(&tracks, NOW);
    for later in [0.0, 100.0, 1000.0, 5000.0] {
        let late = program(&tracks, NOW + later);
        assert_eq!(on_air(&late, NOW + later), on_air(&early, NOW + later), "after {later} s");
    }
}

#[test]
fn time_goes_on_within_a_song_and_the_next_one_begins_in_the_crossfade() {
    let tracks = tracks(&[1000.0; 5]);
    let program = program(&tracks, NOW);
    let start = program.0[1].start;
    assert_eq!(program.at(start + 500.5), Some((1, 500)));
    assert_eq!(program.at(start + 993.5), Some((2, 1)));
}

#[test]
fn the_end_of_a_song_is_not_worth_joining() {
    let tracks = tracks(&[1000.0; 5]);
    let program = program(&tracks, NOW);
    let start = program.0[1].start;
    assert_eq!(program.at(start + 970.5), Some((1, 970)));
    assert_eq!(program.at(start + 975.0), Some((2, 0)));
}

#[test]
fn a_program_begins_with_the_song_to_join() {
    let tracks = tracks(&[1000.0; 5]);
    let start = program(&tracks, NOW).0[1].start;
    for (seconds, place) in [(970.0, 970), (975.0, 0), (990.0, 0)] {
        let now = start + seconds;
        assert_eq!(program(&tracks, now).at(now), Some((0, place)), "{seconds} s into a song");
    }
}

#[test]
fn every_song_comes_once_before_any_comes_again() {
    let tracks = tracks(&[300.0; 20]);
    let cycle = 20.0 * (300.0 - CROSSFADE);
    let start = (NOW / cycle).ceil() * cycle + 1.0;
    let entries = program(&tracks, start).entries();
    let songs = |some: &[Value]| some.iter().map(Value::to_string).collect::<BTreeSet<_>>();
    assert_eq!(songs(&entries[..20]).len(), 20);
    assert_eq!(songs(&entries[20..40]).len(), 20);
    assert_ne!(entries[..20], entries[20..40], "in another order");
}

#[test]
fn no_song_follows_itself() {
    let tracks = tracks(&[200.0; 3]);
    for day in 0..50 {
        let entries = program(&tracks, NOW + f64::from(day) * 86_400.0).entries();
        assert!(entries.windows(2).all(|pair| pair[0] != pair[1]));
    }
}

#[test]
fn stations_with_the_same_songs_play_them_in_another_order() {
    let tracks = tracks(&[200.0; 20]);
    let other = Program::new("library://playlist/2", &tracks, NOW).unwrap();
    assert_ne!(program(&tracks, NOW).entries(), other.entries());
}

#[test]
fn a_program_is_some_hours_long_and_then_over() {
    let long = program(&tracks(&[300.0; 7]), NOW);
    assert!(long.at(NOW + 3.5 * 3600.0).is_some());
    assert_eq!(long.at(NOW + 5.0 * 3600.0), None);
    let short = program(&tracks(&[20.0; 7]), NOW);
    assert_eq!(short.entries().len(), MOST_TRACKS);
}

#[test]
fn what_has_no_known_length_is_joined_at_its_start() {
    let program = program(&tracks(&[0.0]), NOW);
    assert_eq!(program.at(NOW).unwrap().1, 0);
    assert!(Program::new(STATION, &[], NOW).is_none());
}

#[test]
fn a_program_knows_its_songs_by_any_of_their_names() {
    let program = program(&tracks(&[200.0; 3]), NOW);
    assert!(program.has(&["x".to_owned(), "2".to_owned()]));
    assert!(!program.has(&["3".to_owned()]));
    assert!(!program.has(&[]));
}
