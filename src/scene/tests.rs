// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn driving() -> Scene {
    Scene {
        seated: true,
        tuned: Some(1),
        car: Some(CarRadio { station: Some(1), powered: true, position: [0.0; 3] }),
        camera_right: [1.0, 0.0, 0.0],
        ..Scene::default()
    }
}

/// Standing `metres` away from the car, looking north past it.
fn outside(metres: f32) -> Scene {
    Scene {
        seated: false,
        tuned: None,
        player: [0.0, -metres, 0.0],
        camera: [0.0, -metres - 2.0, 1.0],
        ..driving()
    }
}

#[test]
fn the_cabin_gets_the_full_station() {
    let expected = Audible { station: 1, left: 1.0, right: 1.0, in_cabin: true };
    assert_eq!(driving().audible(), Some(expected));
}

#[test]
fn the_car_keeps_playing_after_the_player_gets_out() {
    let heard = outside(2.0).audible().unwrap();
    assert_eq!((heard.station, heard.in_cabin), (1, false));
    assert!(heard.left > 0.5 && (heard.left - heard.right).abs() < 0.001, "{heard:?}");
}

#[test]
fn it_fades_with_distance_until_out_of_earshot() {
    let gains: Vec<f32> =
        [1.0, 10.0, 20.0, 34.0].iter().map(|m| outside(*m).audible().unwrap().left).collect();
    assert!(gains.windows(2).all(|pair| pair[0] > pair[1]), "{gains:?}");
    assert_eq!(outside(35.0).audible(), None);
}

#[test]
fn it_comes_from_the_side_the_car_is_on() {
    let mut scene = outside(5.0);
    scene.camera = [-3.0, 0.0, 0.0];
    let heard = scene.audible().unwrap();
    assert!(heard.right > 0.5 && heard.left < 0.001, "{heard:?}");
}

#[test]
fn a_camera_inside_the_car_hears_both_sides() {
    let mut scene = outside(5.0);
    scene.camera = [0.0; 3];
    let heard = scene.audible().unwrap();
    assert_eq!(heard.left, heard.right);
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
