// SPDX-License-Identifier: GPL-3.0-or-later
//! Plays the deck through the default Windows sound device.

use crate::mix::Mixer;
use crate::player::SharedDeck;
use crate::reception::Reception;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, StreamConfig};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

/// Windows converts this to whatever the device runs at.
const FORMAT: StreamConfig =
    StreamConfig { channels: 2, sample_rate: 48000, buffer_size: BufferSize::Default };
const RETRY: Duration = Duration::from_secs(3);

/// Keeps a sound device open for as long as the game runs.
pub fn run(deck: SharedDeck, reception: Reception, log: Sender<String>) {
    let mut last_problem = None;
    loop {
        let problem = play(&deck, &reception, &log).to_string();
        if last_problem.as_ref() != Some(&problem) {
            let _ = log.send(format!("sound output: {problem}; trying again"));
            last_problem = Some(problem);
        }
        std::thread::sleep(RETRY);
    }
}

fn play(deck: &SharedDeck, reception: &Reception, log: &Sender<String>) -> cpal::Error {
    let (report, problems) = channel();
    let stream = match open(SharedDeck::clone(deck), reception.clone(), report) {
        Ok(stream) => stream,
        Err(error) => return error,
    };
    let _ = log.send("sound output is open".to_owned());
    let problem = problems.recv().unwrap_or_else(|_| ErrorKind::StreamInvalidated.into());
    drop(stream);
    problem
}

fn open(
    deck: SharedDeck,
    reception: Reception,
    report: Sender<cpal::Error>,
) -> Result<cpal::Stream, cpal::Error> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| cpal::Error::from(ErrorKind::DeviceNotAvailable))?;
    let mut mixer = Mixer::new(FORMAT.sample_rate);
    let stream = device.build_output_stream(
        FORMAT,
        move |samples: &mut [f32], _| {
            let target = deck.lock().unwrap().target;
            let out = samples.as_chunks_mut::<2>().0;
            mixer.render(Instant::now(), &mut reception.audio(), target, out);
        },
        move |error| {
            if !carries_on(error.kind()) {
                let _ = report.send(error);
            }
        },
        None,
    )?;
    stream.play()?;
    Ok(stream)
}

/// Whether the stream still plays after this kind of report.
fn carries_on(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied | ErrorKind::Xrun)
}
