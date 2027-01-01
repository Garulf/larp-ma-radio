// SPDX-License-Identifier: GPL-3.0-or-later
//! cargo test --release --test audio_cost -- --ignored --nocapture

use larp_ma_radio::buffer::AudioBuffer;
use larp_ma_radio::mix::{Loudness, Mixer};
use larp_ma_radio::taps::Taps;
use std::hint::black_box;
use std::time::{Duration, Instant};

fn measure(name: &str, count: u32, mut run: impl FnMut()) {
    let start = Instant::now();
    for _ in 0..count {
        run();
    }
    println!("{name}: {:.2} ns", start.elapsed().as_nanos() as f64 / f64::from(count));
}

#[test]
#[ignore = "timings depend on the machine"]
fn audio_cost() {
    let taps = Taps::new();
    for decoder in 1..=3 {
        taps.assign(decoder * 4096, 1);
    }
    measure("find miss", 5_000_000, || {
        black_box(taps.find(black_box(0x4000)));
    });
    measure("release miss", 5_000_000, || taps.release(black_box(0x4000)));
    measure("find station", 5_000_000, || {
        black_box(taps.find(black_box(0x3000)));
    });

    let input: Vec<_> = (0..256 * 128)
        .map(|i| [(i % 73) as f32 / 128.0 - 0.3, (i % 97) as f32 / 128.0 - 0.4])
        .collect();
    for rate in [44100, 48000] {
        let mut mixer = Mixer::new(48000);
        let mut audio = AudioBuffer::default();
        let mut out = [0; 512];
        let start = Instant::now();
        let mut elapsed = Duration::ZERO;
        for _ in 0..240 {
            audio.clear();
            audio.push(start, start, rate, &input);
            let timer = Instant::now();
            for block in 0..128 {
                let now = start + Duration::from_secs_f64(f64::from(block * 256) / 48000.0);
                mixer.fill(now, &mut audio, black_box(1.0), Loudness::MUSIC, &mut out);
                black_box(&out);
            }
            elapsed += timer.elapsed();
        }
        println!("fill {rate}: {:.2} ns", elapsed.as_nanos() as f64 / (240.0 * 128.0));
    }
}
