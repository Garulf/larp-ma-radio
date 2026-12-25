// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

/// 22 original stations, then three of ours at 22, 23 and 24.
fn near(selected: usize) -> Vec<usize> {
    nearby(selected, 25, 3).into_iter().flatten().collect()
}

#[test]
fn stations_within_two_steps_are_near_from_either_side() {
    assert!(near(19).is_empty());
    assert_eq!(near(20), [0]);
    assert_eq!(near(21), [0, 1]);
    assert_eq!(near(0), [2, 1]);
    assert_eq!(near(1), [2]);
    assert!(near(2).is_empty());
}

#[test]
fn the_selected_station_comes_first() {
    assert_eq!(near(23), [1, 2, 0]);
    assert_eq!(near(22), [0, 1, 2]);
}

#[test]
fn a_radio_that_is_off_or_a_podcast_is_near_nothing() {
    assert!(near(255).is_empty());
    assert_eq!(nearby(0, 0, 0), [None; 5]);
    assert_eq!(nearby(0, 1, 1), [Some(0), None, None, None, None]);
}

#[test]
fn browsing_starts_with_a_step_and_lasts_while_another_is_likely() {
    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    let mut browsing = Browsing::default();
    assert!(!browsing.step(at(0), 21), "a station that was on already");
    assert!(browsing.step(at(1), 20), "a step");
    assert!(browsing.step(at(15), 20), "listening for a while before going on");
    assert!(!browsing.step(at(17), 20));
}
