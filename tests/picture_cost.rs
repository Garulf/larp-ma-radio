// SPDX-License-Identifier: GPL-3.0-or-later
//! cargo test --release --test picture_cost -- --ignored --nocapture

use larp_ma_radio::artwork;
use std::time::Instant;

fn sequential() -> Vec<Vec<u8>> {
    (0..21)
        .map(|_| {
            let file = std::fs::read("assets/station.png").unwrap();
            artwork::prepare(&file).unwrap()
        })
        .collect()
}

#[test]
#[ignore = "timings depend on the machine"]
fn eighteen_stations_and_three_shows() {
    for _ in 0..5 {
        let start = Instant::now();
        let pictures = sequential();
        println!("sequential {:?}", start.elapsed());
        assert_eq!(pictures.len(), 21);
    }
}
