// SPDX-License-Identifier: GPL-3.0-or-later
//! cargo test --release --test repaint_cost -- --ignored --nocapture

use larp_ma_radio::wheel_window::{Look, Repaint};
use std::hint::black_box;
use std::time::Instant;

const START: u64 = 0x1_3000_0000;
const MODULE: u64 = 0x10_3280_0000;

fn look(n: u64) -> Look {
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&(0x4d41_5231_4d41_5231 + n).to_le_bytes());
    bytes[8..].copy_from_slice(&(0x4d41_5250_4943_0001 + n).to_le_bytes());
    bytes
}

fn scene() -> Vec<u8> {
    let mut memory = vec![0; 16 * 1024 * 1024];
    let mut random = 7u64;
    for word in memory.as_chunks_mut::<8>().0 {
        random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
        *word = match random >> 61 {
            0..=3 => 0,
            4..=6 => MODULE + ((random >> 16) & 0x3ff_fff8),
            _ => random,
        }
        .to_le_bytes();
    }
    for i in 0..300 {
        let at = i * 55_000;
        let module = MODULE + (i as u64 % 4) * 0x100_0000;
        let tile = &mut memory[at..at + 128];
        tile[..8].copy_from_slice(&(module + 0x38_5300).to_le_bytes());
        tile[16..24].copy_from_slice(&(START + at as u64 + 32).to_le_bytes());
        tile[24..32].copy_from_slice(&(START + at as u64 + 96).to_le_bytes());
        tile[32..40].copy_from_slice(&(module + 0x3b_4560).to_le_bytes());
        tile[40..56].copy_from_slice(&look(i as u64));
        tile[64..72].copy_from_slice(&(module + 0x32_fc18).to_le_bytes());
        tile[80..96].copy_from_slice(&look(i as u64));
        tile[96..104].copy_from_slice(&(module + 0xb8_bd40).to_le_bytes());
    }
    memory
}

#[test]
#[ignore = "timings depend on the machine"]
fn repaint_cost() {
    let memory = scene();
    for count in [1, 20] {
        let changes: Vec<_> = (0..count).map(|n| (look(n), look(n + 30))).collect();
        let start = Instant::now();
        for _ in 0..10 {
            let mut repaint = Repaint::default();
            repaint.look_through(START, black_box(&memory), black_box(&changes));
            assert_eq!(repaint.writes.len(), 2 * count as usize);
            let pictures = repaint.pictures(|_| Some((MODULE + 0xb8_bd40).to_le_bytes()));
            assert_eq!(pictures.len(), count as usize);
            black_box(repaint);
        }
        println!("changes={count} us={:.1}", start.elapsed().as_secs_f64() * 1e5);
    }
}
