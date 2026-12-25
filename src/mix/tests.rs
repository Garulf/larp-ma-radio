// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use std::f32::consts::TAU;

const CABIN: Target = Target { left: 1.0, right: 1.0, in_cabin: true };
const OUTSIDE: Target = Target { left: 1.0, right: 1.0, in_cabin: false };

fn tone(rate: u32, hertz: f32, level: f32, seconds: f32) -> AudioBuffer {
    let mut buffer = AudioBuffer::default();
    let frames: Vec<Frame> = (0..(rate as f32 * seconds) as usize)
        .map(|n| [level * (n as f32 * hertz * TAU / rate as f32).sin(); 2])
        .collect();
    buffer.push(rate, &frames);
    buffer
}

fn render(mixer: &mut Mixer, audio: &mut AudioBuffer, target: Target, seconds: f32) -> Vec<Frame> {
    let mut out = vec![[0.0; 2]; (48000.0 * seconds) as usize];
    for block in out.chunks_mut(480) {
        mixer.render(Some(audio), target, block);
    }
    out
}

fn rms(frames: &[Frame]) -> f32 {
    (frames.iter().map(|frame| frame[0] * frame[0]).sum::<f32>() / frames.len() as f32).sqrt()
}

fn steady(hertz: f32, level: f32, target: Target) -> f32 {
    let mut audio = tone(44100, hertz, level, 6.0);
    let out = render(&mut Mixer::new(48000), &mut audio, target, 5.0);
    rms(&out[4 * 48000..])
}

#[test]
fn the_pitch_survives_the_change_of_rate() {
    let mut audio = tone(44100, 1000.0, 0.2, 3.0);
    let out = render(&mut Mixer::new(48000), &mut audio, CABIN, 2.0);
    let rising = out[48000..].windows(2).filter(|p| p[0][0] < 0.0 && p[1][0] >= 0.0).count();
    assert!((998..=1002).contains(&rising), "{rising} Hz");
}

#[test]
fn resampling_leaves_a_clean_tone() {
    let mut audio = tone(44100, 1000.0, 0.2, 3.0);
    let mut resampler = Resampler::default();
    let out: Vec<f32> =
        (0..48000).map(|_| resampler.next(&mut audio, 1.0 / 48000.0)[0]).skip(100).collect();
    // A pure tone obeys x[n+1] + x[n-1] = 2 cos(w) x[n]; what is left over is distortion.
    let turn = 2.0 * (1000.0 * TAU / 48000.0).cos();
    let worst = out.windows(3).map(|w| (w[0] + w[2] - turn * w[1]).abs()).fold(0.0, f32::max);
    assert!(worst < 0.002, "{worst}");
}

#[test]
fn the_cabin_is_as_loud_as_the_original_stations() {
    let level = steady(500.0, 0.2, CABIN);
    assert!((0.03..0.06).contains(&level), "{level}");
}

#[test]
fn outside_loses_its_treble_like_the_original_stations() {
    let lost = |hertz| 20.0 * (steady(hertz, 0.2, CABIN) / steady(hertz, 0.2, OUTSIDE)).log10();
    assert!(lost(300.0).abs() < 2.0, "{} dB at 300 Hz", lost(300.0));
    assert!((5.0..12.0).contains(&lost(2800.0)), "{} dB at 2800 Hz", lost(2800.0));
    assert!((12.0..20.0).contains(&lost(5600.0)), "{} dB at 5600 Hz", lost(5600.0));
}

#[test]
fn quiet_and_loud_stations_come_closer_together() {
    let (quiet, loud) = (steady(500.0, 0.1, CABIN), steady(500.0, 0.4, CABIN));
    assert!(loud / quiet < 2.0, "{quiet} and {loud}");
}

#[test]
fn it_never_clips() {
    let mut audio = tone(44100, 300.0, 1.5, 3.0);
    let full = Target { left: 2.0, right: 2.0, in_cabin: true };
    let out = render(&mut Mixer::new(48000), &mut audio, full, 2.0);
    let peak = out.iter().flatten().fold(0.0f32, |peak, sample| peak.max(sample.abs()));
    assert!(peak <= 0.98 && peak > 0.5, "{peak}");
}

#[test]
fn changes_fade_instead_of_clicking() {
    let mut audio = tone(44100, 100.0, 0.3, 4.0);
    let mut mixer = Mixer::new(48000);
    let on = render(&mut mixer, &mut audio, CABIN, 1.0);
    let off = render(&mut mixer, &mut audio, Target::default(), 2.0);
    assert!(rms(&on[..480]) < 0.2 * rms(&on[24000..]), "fades in");
    assert!(rms(&off[..480]) > 0.5 * rms(&on[24000..]), "fades out");
    assert_eq!(rms(&off[72000..]), 0.0, "ends in true silence");
}

#[test]
fn no_station_is_silent() {
    let mut out = [[1.0; 2]; 480];
    Mixer::new(48000).render(None, CABIN, &mut out);
    assert_eq!(out, [[0.0; 2]; 480]);
}

#[test]
fn a_silent_station_keeps_running() {
    let mut audio = tone(44100, 100.0, 0.3, 2.0);
    render(&mut Mixer::new(48000), &mut audio, Target::default(), 1.9);
    let left = std::iter::from_fn(|| audio.next_frame()).count();
    assert!((4000..5000).contains(&left), "{left} frames left");
}
