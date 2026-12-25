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
fn the_station_that_is_on_is_not_near_itself() {
    assert_eq!(near(23), [2, 0]);
    assert_eq!(near(22), [1, 2]);
}

#[test]
fn a_radio_that_is_off_or_a_podcast_is_near_nothing() {
    assert!(near(255).is_empty());
    assert_eq!(nearby(0, 0, 0), [None; 4]);
    assert_eq!(nearby(0, 1, 1), [None; 4]);
}

#[test]
fn browsing_starts_with_a_step_or_the_wheel_and_ends_soon_after() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let mut browsing = Browsing::default();
    assert!(!browsing.step(at(0), 21, false), "a station that was on already");
    assert!(browsing.step(at(100), 20, false), "a step");
    assert!(browsing.step(at(4000), 20, false));
    assert!(!browsing.step(at(4200), 20, false));
    assert!(browsing.step(at(5000), 20, true), "the wheel is open");
    assert!(browsing.step(at(8900), 20, false));
    assert!(!browsing.step(at(9100), 20, false));
}
