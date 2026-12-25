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
    let expected = Audible { station: 1, left: 1.0, right: 1.0, sound: Sound::Clear };
    assert_eq!(driving().audible(), Some(expected));
}

#[test]
fn the_car_keeps_playing_after_the_player_gets_out() {
    let heard = outside(2.0).audible().unwrap();
    assert_eq!((heard.station, heard.sound), (1, Sound::Muffled));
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

fn portable(metres: f32) -> Portable {
    Portable { station: 2, volume: 1.0, position: [0.0, metres, 0.0] }
}

/// On foot with no car about, looking north.
fn walking() -> Scene {
    Scene { camera: [0.0, -2.0, 1.0], camera_right: [1.0, 0.0, 0.0], ..Scene::default() }
}

const IN_THE_EARS: Audible = Audible { station: 0, left: 1.0, right: 1.0, sound: Sound::Clear };

#[test]
fn headphones_play_wherever_the_player_goes() {
    for scene in [walking(), Scene { seated: true, ..walking() }] {
        let scene = Scene { headphones: Some(0), ..scene };
        assert_eq!(scene.audible(), Some(IN_THE_EARS));
    }
}

#[test]
fn headphones_cover_the_radios_around() {
    let scene = Scene { headphones: Some(0), portable: Some(portable(1.0)), ..outside(2.0) };
    assert_eq!(scene.audible(), Some(IN_THE_EARS));
}

#[test]
fn the_radio_of_the_car_the_player_drives_comes_first() {
    let scene = Scene { headphones: Some(0), portable: Some(portable(1.0)), ..driving() };
    assert_eq!(scene.audible().unwrap().station, 1);
}

#[test]
fn a_portable_radio_plays_from_where_it_stands() {
    let ahead = Scene { portable: Some(portable(2.0)), ..walking() }.audible().unwrap();
    assert_eq!((ahead.station, ahead.sound), (2, Sound::Open));
    assert!(ahead.left > 0.3 && (ahead.left - ahead.right).abs() < 0.001, "{ahead:?}");
    let beside = Portable { position: [-3.0, -2.0, 0.0], ..portable(0.0) };
    let beside = Scene { portable: Some(beside), ..walking() }.audible().unwrap();
    assert!(beside.left > 0.3 && beside.right < 0.001, "{beside:?}");
}

#[test]
fn a_portable_radio_obeys_its_own_volume_and_distance() {
    let heard = |volume, metres| {
        let portable = Portable { volume, ..portable(metres) };
        Scene { portable: Some(portable), ..walking() }.audible().map(|heard| heard.left)
    };
    assert!(heard(0.5, 2.0) < heard(0.75, 2.0) && heard(0.75, 2.0) < heard(1.0, 2.0));
    assert!(heard(1.0, 12.0) < heard(1.0, 2.0));
    assert_eq!(heard(1.0, 60.0), None);
    assert_eq!(heard(0.0, 2.0), None);
    assert_eq!(heard(f32::NAN, 2.0), None);
}

#[test]
fn a_portable_radio_fades_like_the_original_stations() {
    let heard = |metres| {
        let portable = Portable { position: [0.0, metres, 0.0], ..portable(0.0) };
        Scene { portable: Some(portable), ..walking() }.audible().unwrap().left
    };
    let lost = |metres| 20.0 * (heard(1.0) / heard(metres)).log10();
    assert!(lost(8.0) < 0.5, "{} dB at 8 m", lost(8.0));
    assert!((3.0..5.0).contains(&lost(16.0)), "{} dB at 16 m", lost(16.0));
    assert!((8.0..11.0).contains(&lost(30.0)), "{} dB at 30 m", lost(30.0));
    assert!(lost(59.0) > 25.0, "{} dB just before it ends", lost(59.0));
}

#[test]
fn the_louder_of_a_parked_car_and_a_portable_radio_is_heard() {
    let station = |car_metres, radio_metres: f32| {
        let position = [0.0, -car_metres - radio_metres, 0.0];
        let portable = Portable { position, ..portable(0.0) };
        Scene { portable: Some(portable), ..outside(car_metres) }.audible().unwrap().station
    };
    assert_eq!(station(2.0, 15.0), 1);
    assert_eq!(station(20.0, 1.0), 2);
}
