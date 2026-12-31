// SPDX-License-Identifier: GPL-3.0-or-later
//! cargo test --release --test picture_cost -- --ignored --nocapture

use larp_ma_radio::artwork;
use std::path::Path;
use std::time::{Duration, Instant};

fn sequential() -> Vec<Vec<u8>> {
    (0..21)
        .map(|_| {
            let file = std::fs::read("assets/station.png").unwrap();
            artwork::prepare(&file).unwrap()
        })
        .collect()
}

fn workers() -> Vec<Vec<u8>> {
    let start = Instant::now();
    let mut since = start;
    let mut active = Duration::ZERO;
    let mut longest = Duration::ZERO;
    let pictures = (0..21).map(|_| artwork::Picture { name: "station".into(), cover: None });
    let prepared = artwork::lineup(Path::new("assets"), pictures.collect(), || {
        let elapsed = since.elapsed();
        active += elapsed;
        longest = longest.max(elapsed);
        std::thread::sleep(Duration::from_millis(16));
        since = Instant::now();
    });
    let pixels = prepared.into_iter().map(|p| p.pixels.unwrap()).collect();
    let elapsed = since.elapsed();
    active += elapsed;
    longest = longest.max(elapsed);
    println!("workers {:?}, active {active:?}, longest {longest:?}", start.elapsed());
    pixels
}

fn baseline() -> Vec<Vec<u8>> {
    let start = Instant::now();
    let pictures = sequential();
    println!("sequential {:?}", start.elapsed());
    pictures
}

#[test]
#[ignore = "timings depend on the machine"]
fn eighteen_stations_and_three_shows() {
    for round in 0..6 {
        let (a, b) = if round % 2 == 0 { (baseline(), workers()) } else { (workers(), baseline()) };
        assert_eq!(a.len(), 21);
        assert!(a == b);
    }
}
