// SPDX-License-Identifier: GPL-3.0-or-later
//! `listen <address>` plays a station for half a minute: 10 s in the cabin, 10 s from beside the
//! car, 5 s out of earshot and 5 s back in the cabin.

#[cfg(windows)]
fn main() {
    use larp_ma_radio::config::parse;
    use larp_ma_radio::player::{Player, SceneBoard, SharedDeck};
    use larp_ma_radio::scene::{CarRadio, Scene};
    use std::time::{Duration, Instant};

    let address = std::env::args().nth(1).expect("usage: listen <address>");
    let list = parse(&format!("station = {address}"));
    assert!(list.problems.is_empty(), "{:?}", list.problems);

    let (log, messages) = std::sync::mpsc::channel();
    let (scenes, deck) = (SceneBoard::default(), SharedDeck::default());
    let stations = list.stations.into_iter().map(Into::into).collect();
    let mut player = Player::new(stations, scenes.clone(), SharedDeck::clone(&deck), log.clone());
    std::thread::spawn(move || larp_ma_radio::output::run(deck, log));

    let car = CarRadio { station: Some(0), powered: true, position: [0.0; 3] };
    let cabin = Scene { seated: true, tuned: Some(0), car: Some(car), ..Scene::default() };
    let outside = |metres| Scene {
        seated: false,
        tuned: None,
        player: [metres, 0.0, 0.0],
        camera_right: [1.0, 0.0, 0.0],
        ..cabin
    };
    let start = Instant::now();
    let mut last_place = "";
    while start.elapsed() < Duration::from_secs(30) {
        let (place, scene) = match start.elapsed().as_secs() {
            0..10 => ("in the cabin", cabin),
            10..20 => ("beside the car", outside(3.0)),
            20..25 => ("out of earshot", outside(50.0)),
            _ => ("back in the cabin", cabin),
        };
        if place != last_place {
            println!("{:5.2} {place}", start.elapsed().as_secs_f32());
            last_place = place;
        }
        scenes.post(Instant::now(), scene);
        player.step(Instant::now(), Some(1.0));
        for message in messages.try_iter() {
            println!("{:5.2} {message}", start.elapsed().as_secs_f32());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("listen plays through the Windows sound system; run it under Proton");
}
