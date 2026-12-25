// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

const SILENCE: Target = Target { left: 0.0, right: 0.0, sound: Sound::Muffled };
const CABIN: Target = Target { left: 1.0, right: 1.0, sound: Sound::Clear };

fn station(station: usize) -> Option<Audible> {
    Some(Audible { station, left: 1.0, right: 1.0, sound: Sound::Clear })
}

struct Drive {
    director: Director,
    start: Instant,
    ready: Option<usize>,
}

impl Drive {
    fn new() -> Self {
        Self { director: Director::default(), start: Instant::now(), ready: None }
    }

    fn at(&mut self, ms: u64, heard: Option<Audible>) -> (Option<usize>, Target) {
        let now = self.start + Duration::from_millis(ms);
        let is_ready = heard.is_some_and(|heard| self.ready == Some(heard.station));
        self.director.step(now, heard, is_ready)
    }
}

#[test]
fn a_station_connects_once_the_player_stays_on_it() {
    let mut drive = Drive::new();
    assert_eq!(drive.at(0, station(0)), (None, SILENCE));
    assert_eq!(drive.at(299, station(0)), (None, SILENCE));
    assert_eq!(drive.at(300, station(0)), (Some(0), CABIN));
}

#[test]
fn stations_passed_on_the_way_never_connect() {
    let mut drive = Drive::new();
    for step in 0..10 {
        assert_eq!(drive.at(step * 200, station(step as usize)).0, None);
    }
}

#[test]
fn a_changed_station_is_silent_at_once_and_replaced_after_settling() {
    let mut drive = Drive::new();
    drive.at(0, station(0));
    drive.at(300, station(0));
    assert_eq!(drive.at(400, station(1)), (Some(0), SILENCE));
    assert_eq!(drive.at(700, station(1)), (Some(1), CABIN));
}

#[test]
fn a_short_silence_keeps_the_connection() {
    let mut drive = Drive::new();
    drive.at(0, station(0));
    drive.at(300, station(0));
    assert_eq!(drive.at(1000, None), (Some(0), SILENCE));
    assert_eq!(drive.at(5999, None), (Some(0), SILENCE));
    assert_eq!(drive.at(6000, station(0)), (Some(0), CABIN));
    assert_eq!(drive.at(10_000, None), (Some(0), SILENCE));
    assert_eq!(drive.at(15_000, None), (None, SILENCE));
}

#[test]
fn a_station_that_is_ready_plays_at_once() {
    let mut drive = Drive::new();
    drive.ready = Some(1);
    assert_eq!(drive.at(0, station(0)), (None, SILENCE));
    assert_eq!(drive.at(100, station(1)), (Some(1), CABIN));
}
