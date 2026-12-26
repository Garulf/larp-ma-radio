// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn driving() -> Scene {
    Scene {
        seated: true,
        tuned: Some(1),
        car: Some(CarRadio { station: Some(1), powered: true, position: [0.0; 3] }),
        ..Scene::default()
    }
}

/// Standing `metres` away from the car.
fn outside(metres: f32) -> Scene {
    Scene { seated: false, tuned: None, player: [0.0, -metres, 0.0], ..driving() }
}

#[test]
fn the_driver_hears_the_station() {
    assert_eq!(driving().audible(), Some(1));
}

#[test]
fn the_car_keeps_playing_until_the_player_is_out_of_earshot() {
    assert_eq!(outside(2.0).audible(), Some(1));
    assert_eq!(outside(CAR_EARSHOT - 1.0).audible(), Some(1));
    assert_eq!(outside(CAR_EARSHOT).audible(), None);
}

#[test]
fn the_cars_own_radio_decides() {
    for base in [driving(), outside(2.0)] {
        for car in [
            None,
            Some(CarRadio { powered: false, ..base.car.unwrap() }),
            Some(CarRadio { station: None, ..base.car.unwrap() }),
        ] {
            assert_eq!(Scene { car, ..base }.audible(), None);
        }
    }
}

#[test]
fn a_driver_who_is_changing_station_hears_nothing_of_the_old_one() {
    assert_eq!(Scene { retuning: true, ..driving() }.audible(), None);
    assert_eq!(Scene { tuned: Some(0), ..driving() }.audible(), None);
    assert_eq!(Scene { tuned: None, ..driving() }.audible(), None);
}

#[test]
fn broken_positions_are_silent() {
    let mut scene = outside(5.0);
    scene.player[0] = f32::NAN;
    assert_eq!(scene.audible(), None);
}

/// A portable radio `metres` from someone on foot with no car about.
fn portable(volume: f32, metres: f32) -> Scene {
    let portable = Portable { station: 2, volume, position: [0.0, metres, 0.0] };
    Scene { portable: Some(portable), ..Scene::default() }
}

#[test]
fn headphones_play_wherever_the_player_goes() {
    for scene in [Scene::default(), Scene { seated: true, ..Scene::default() }] {
        assert_eq!(Scene { headphones: Some(0), ..scene }.audible(), Some(0));
    }
}

#[test]
fn the_players_own_radios_cover_those_around() {
    let around = Scene { portable: portable(1.0, 1.0).portable, ..outside(2.0) };
    assert_eq!(Scene { headphones: Some(0), ..around }.audible(), Some(0));
    let in_the_car = Scene { headphones: Some(0), portable: around.portable, ..driving() };
    assert_eq!(in_the_car.audible(), Some(1));
}

#[test]
fn a_portable_radio_obeys_its_own_volume_and_distance() {
    assert_eq!(portable(0.5, 2.0).audible(), Some(2));
    assert_eq!(portable(1.0, 59.0).audible(), Some(2));
    assert_eq!(portable(1.0, 60.0).audible(), None);
    assert_eq!(portable(0.0, 2.0).audible(), None);
    assert_eq!(portable(f32::NAN, 2.0).audible(), None);
}

#[test]
fn the_louder_of_a_parked_car_and_a_portable_radio_is_heard() {
    let station = |car_metres, radio_metres: f32| {
        let position = [0.0, -car_metres - radio_metres, 0.0];
        let radio = Portable { station: 2, volume: 1.0, position };
        Scene { portable: Some(radio), ..outside(car_metres) }.audible().unwrap()
    };
    assert_eq!(station(2.0, 15.0), 1);
    assert_eq!(station(20.0, 1.0), 2);
}
