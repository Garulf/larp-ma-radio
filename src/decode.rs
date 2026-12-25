// SPDX-License-Identifier: GPL-3.0-or-later
//! MP3 bytes in, stereo frames out.

use nanomp3_core::{Channels, Decoder, MAX_SAMPLES_PER_FRAME};

pub type Frame = [f32; 2];

/// Two of the largest MP3 frames and the header after them, which the decoder needs to see to
/// trust a frame.
const LOOKAHEAD: usize = 2 * 1441 + 4;

pub struct Mp3Stream {
    decoder: Decoder,
    pending: Vec<u8>,
}

impl Default for Mp3Stream {
    fn default() -> Self {
        Self { decoder: Decoder::new(), pending: Vec::new() }
    }
}

impl Mp3Stream {
    /// Decodes what is complete; `play` gets the sample rate and the frames.
    pub fn feed(&mut self, bytes: &[u8], mut play: impl FnMut(u32, &[Frame])) {
        self.pending.extend_from_slice(bytes);
        let mut samples = [0f32; MAX_SAMPLES_PER_FRAME];
        let mut used = 0;
        while self.pending.len() - used >= LOOKAHEAD {
            let (consumed, result) = self.decoder.decode(&self.pending[used..], &mut samples);
            used += consumed;
            let Ok(info) = result else { continue };
            let decoded = match info.channels {
                Channels::Stereo => samples.as_chunks::<2>().0[..info.samples_produced].to_vec(),
                Channels::Mono => {
                    samples[..info.samples_produced].iter().map(|s| [*s; 2]).collect()
                }
            };
            play(info.sample_rate, &decoded);
        }
        self.pending.drain(..used);
    }
}

#[cfg(test)]
mod tests;
