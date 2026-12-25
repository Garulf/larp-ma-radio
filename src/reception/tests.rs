// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::time::Duration;

#[test]
fn the_position_goes_on_from_what_the_server_said() {
    let reception = Reception::default();
    let now = Instant::now();
    let later = now + Duration::from_secs(4);
    reception.stream_started();
    assert_eq!(reception.position(now), None);
    reception.set_place(Place { at: now, seconds: 600.0, speed: 1.0 });
    assert_eq!(reception.position(later), Some(604.0));
    reception.set_place(Place { at: later, seconds: 1.0, speed: 1.0 });
    assert_eq!(reception.position(now), Some(0.0), "never before the start");
    reception.set_place(Place { at: now, seconds: 600.0, speed: 0.0 });
    assert_eq!(reception.position(later), Some(600.0));
}

#[test]
fn a_new_stream_has_no_position_from_the_one_before() {
    let reception = Reception::default();
    let now = Instant::now();
    reception.stream_started();
    reception.set_place(Place { at: now, seconds: 600.0, speed: 1.0 });
    reception.stream_ended();
    assert_eq!((reception.position(now), reception.is_streaming()), (None, false));
    reception.stream_started();
    assert_eq!((reception.position(now), reception.streams()), (None, 2));
}

#[test]
fn an_ended_stream_leaves_no_sound_behind() {
    let reception = Reception::default();
    reception.stream_started();
    reception.push(Instant::now(), 48000, &[[0.5; 2]; 4800]);
    assert!(reception.audio().due().is_some());
    reception.stream_ended();
    assert!(reception.audio().due().is_none());
}

#[test]
fn half_the_volume_sounds_half_as_loud() {
    let reception = Reception::default();
    assert_eq!(reception.level(), 1.0);
    reception.set_volume(50);
    assert!((reception.level() - 0.354).abs() < 0.001, "{}", reception.level());
    reception.set_muted(true);
    assert_eq!(reception.level(), 0.0);
}

#[test]
fn a_lost_connection_takes_the_song_with_it() {
    let reception = Reception::default();
    reception.connected("id".to_owned());
    reception.set_song(Song::new("Title", "Artist"));
    assert_eq!(reception.speaker().as_deref(), Some("id"));
    let link = reception.link();
    reception.disconnected();
    assert_eq!((reception.speaker(), reception.song()), (None, None));
    reception.connected("id".to_owned());
    assert_ne!(reception.link(), link);
}
