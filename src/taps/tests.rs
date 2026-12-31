// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

#[test]
fn a_decoder_plays_its_station_until_it_gets_something_else() {
    let taps = Taps::new();
    assert_eq!(taps.find(0x1000), None);
    taps.assign(0x1000, 3);
    assert_eq!(taps.find(0x1000), Some(Tapped::Station(3)));
    taps.assign(0x1000, 4);
    assert_eq!(taps.find(0x1000), Some(Tapped::Station(4)));
    taps.release(0x2000);
    taps.release(0x1000);
    assert_eq!(taps.find(0x1000), None);
}

#[test]
fn the_newest_decoder_of_a_station_takes_over() {
    let taps = Taps::new();
    taps.assign(0x1000, 3);
    taps.assign(0x2000, 5);
    taps.assign(0x3000, 3);
    assert_eq!(taps.find(0x1000), Some(Tapped::Leftover));
    assert_eq!(taps.find(0x2000), Some(Tapped::Station(5)));
    assert_eq!(taps.find(0x3000), Some(Tapped::Station(3)));
}

#[test]
fn the_oldest_is_forgotten_when_there_are_too_many() {
    let taps = Taps::new();
    let decoder = |n: usize| 0x1000 * (n as u64 + 1);
    (0..MOST).for_each(|n| taps.assign(decoder(n), n));
    taps.assign(decoder(0), 0);
    taps.assign(decoder(MOST), MOST);
    assert_eq!(taps.find(decoder(0)), Some(Tapped::Station(0)));
    assert_eq!(taps.find(decoder(1)), None);
    assert_eq!(taps.find(decoder(MOST)), Some(Tapped::Station(MOST)));
}

#[test]
fn gaps_do_not_hide_later_decoders() {
    let taps = Taps::new();
    for n in 1..=MOST {
        taps.assign(n as u64, n);
    }
    for n in 2..MOST {
        taps.release(n as u64);
    }
    assert_eq!(taps.find(MOST as u64), Some(Tapped::Station(MOST)));
    taps.release(MOST as u64);
    taps.assign(2, 1);
    assert_eq!(taps.find(1), Some(Tapped::Leftover));
    assert_eq!(taps.find(2), Some(Tapped::Station(1)));
    taps.release(2);
    taps.release(1);
    taps.assign(3, 3);
    assert_eq!(taps.find(3), Some(Tapped::Station(3)));
}
