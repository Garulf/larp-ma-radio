// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::f32::consts::TAU;
use std::time::Instant;

fn tone(rate: u32, hertz: f32, level: f32, seconds: f32) -> AudioBuffer {
    let frames: Vec<Frame> = (0..(rate as f32 * seconds) as usize)
        .map(|n| [level * (n as f32 * hertz * TAU / rate as f32).sin(); 2])
        .collect();
    due_now(rate, &frames)
}

fn due_now(rate: u32, frames: &[Frame]) -> AudioBuffer {
    let mut buffer = AudioBuffer::default();
    let now = Instant::now();
    buffer.push(now, now, rate, frames);
    buffer
}

fn render(mixer: &mut Mixer, audio: &mut AudioBuffer, level: f32, seconds: f32) -> Vec<Frame> {
    let mut out = vec![[0.0; 2]; (48000.0 * seconds) as usize];
    for block in out.chunks_mut(480) {
        // The clock of this test runs exactly as fast as the sound.
        mixer.render(audio.due().unwrap_or_else(Instant::now), audio, level, block);
    }
    out
}

fn rms(frames: &[Frame]) -> f32 {
    (frames.iter().map(|frame| frame[0] * frame[0]).sum::<f32>() / frames.len() as f32).sqrt()
}

fn steady(recorded: f32) -> f32 {
    let mut audio = tone(44100, 500.0, recorded, 6.0);
    let out = render(&mut Mixer::new(48000), &mut audio, 1.0, 5.0);
    rms(&out[4 * 48000..])
}

#[test]
fn the_pitch_survives_the_change_of_rate() {
    let mut audio = tone(44100, 1000.0, 0.2, 3.0);
    let out = render(&mut Mixer::new(48000), &mut audio, 1.0, 2.0);
    let rising = out[48000..].windows(2).filter(|p| p[0][0] < 0.0 && p[1][0] >= 0.0).count();
    assert!((998..=1002).contains(&rising), "{rising} Hz");
}

#[test]
fn resampling_leaves_a_clean_tone() {
    let mut audio = tone(44100, 1000.0, 0.2, 3.0);
    audio.follow(audio.due().unwrap());
    let mut resampler = Resampler::default();
    let out: Vec<f32> =
        (0..48000).map(|_| resampler.next(&mut audio, 1.0 / 48000.0)[0]).skip(100).collect();
    // A pure tone obeys x[n+1] + x[n-1] = 2 cos(w) x[n]; what is left over is distortion.
    let turn = 2.0 * (1000.0 * TAU / 48000.0).cos();
    let worst = out.windows(3).map(|w| (w[0] + w[2] - turn * w[1]).abs()).fold(0.0, f32::max);
    assert!(worst < 0.002, "{worst}");
}

#[test]
fn quiet_and_loud_stations_come_closer_together() {
    let (quiet, usual, loud) = (steady(0.14), steady(0.28), steady(0.56));
    assert!((usual / LOUDNESS - 1.0).abs() < 0.1, "{usual}");
    assert!(loud / quiet < 2.0, "{quiet} and {loud}");
}

#[test]
fn it_never_clips() {
    let mut audio = tone(44100, 300.0, 1.5, 3.0);
    let out = render(&mut Mixer::new(48000), &mut audio, 4.0, 2.0);
    let peak = out.iter().flatten().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    assert!(peak <= 0.98 && peak > 0.5, "{peak}");
}

#[test]
fn changes_fade_instead_of_clicking() {
    let mut audio = tone(48000, 100.0, 0.3, 3.0);
    let mut mixer = Mixer::new(48000);
    let on = render(&mut mixer, &mut audio, 1.0, 1.0);
    let off = render(&mut mixer, &mut audio, 0.0, 1.0);
    let step = |out: &[Frame]| {
        out.windows(2).map(|pair| (pair[1][0] - pair[0][0]).abs()).fold(0.0, f32::max)
    };
    assert!(step(&[&on[..], &off].concat()) < 0.01);
    assert!(rms(&on[24000..]) > 0.1);
    assert_eq!(rms(&off[24000..]), 0.0, "ends in true silence");
}

#[test]
fn no_sound_is_silence() {
    let mut out = [1; 512];
    Mixer::new(48000).fill(Instant::now(), &mut AudioBuffer::default(), 1.0, &mut out);
    assert_eq!(out, [0; 512]);
}

#[test]
fn the_game_gets_left_and_right_in_turns() {
    let mut audio = due_now(48000, &vec![[0.25, -0.125]; 48000]);
    let mut mixer = Mixer::new(48000);
    let mut out = [0; 512];
    for _ in 0..90 {
        mixer.fill(audio.due().unwrap(), &mut audio, 1.0, &mut out);
    }
    let [left, right, ..] = out;
    assert!(left > 6000 && (left + 2 * right).abs() < 10, "{left} and {right}");
}
