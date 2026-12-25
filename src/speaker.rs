// SPDX-License-Identifier: GPL-3.0-or-later
//! The connection that makes the game a speaker of Music Assistant, by the Sendspin protocol.

use crate::buffer::Frame;
use crate::http::Address;
use crate::reception::{Place, Reception};
use crate::song::Song;
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use curve25519_dalek::MontgomeryPoint;
use parking_lot::Mutex;
use sendspin::audio::decode::{Decoder, StreamDecoder};
use sendspin::audio::{AudioBuffer, AudioWork, OutputError, PlayerEvent, PlayerOutput};
use sendspin::protocol::messages::{
    AudioFormatSpec, Message, MetadataState, PlayerState, PlayerV1Support, TrackProgress,
};
use sendspin::sync::ClockSync;
use sendspin::{PersistenceProvider, ProtocolClientBuilder};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

const PORT: u16 = 8927;
const PATH: &str = "/sendspin";
const RATE: u32 = 48000;
/// What the server may send ahead: some seconds of music, or half a minute of speech.
const BUFFER_BYTES: u32 = 1 << 20;
const LEAD_MS: u32 = 300;
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(15);

pub struct Speaker {
    pub server: Address,
    /// What Music Assistant calls it.
    pub name: String,
    /// Where its key is kept, by which Music Assistant knows it again.
    pub key_file: PathBuf,
}

impl Speaker {
    /// Stays connected for as long as the game runs.
    pub fn run(self, reception: Reception, log: Sender<String>) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
        let runtime = match runtime {
            Ok(runtime) => runtime,
            Err(error) => return drop(log.send(format!("no speaker: {error}"))),
        };
        let mut retry = FIRST_RETRY;
        let mut last_problem = None;
        loop {
            let result = runtime.block_on(self.listen(&reception));
            if reception.speaker().is_some() {
                retry = FIRST_RETRY;
                last_problem = None;
            }
            reception.disconnected();
            let problem = result.err().unwrap_or_else(|| "the connection was closed".to_owned());
            if last_problem.as_ref() != Some(&problem) {
                let _ = log.send(format!("speaker: {problem}; trying again"));
                last_problem = Some(problem);
            }
            std::thread::sleep(retry);
            retry = (retry * 2).min(LAST_RETRY);
        }
    }

    async fn listen(&self, reception: &Reception) -> Result<(), String> {
        let address = self.server.beside("ws", PORT, PATH);
        let client = self.client().connect(address).await.map_err(|error| error.to_string())?;
        let mut connection = client.split();
        let clock = connection.clock_sync;
        let mut session = connection.player.attach(Output(reception.clone(), Arc::clone(&clock)));
        reception.connected(id_of(&self.key_file).map_err(|error| error.to_string())?);
        let mut decoder = None;
        loop {
            tokio::select! {
                event = session.recv() => match event {
                    Some(PlayerEvent::Start(config)) => {
                        decoder = Some(StreamDecoder::new(&config).map_err(|e| e.to_string())?);
                        reception.stream_started();
                    }
                    Some(PlayerEvent::Audio(work)) => {
                        if let Some(decoder) = &decoder {
                            play(work, decoder)?;
                        }
                    }
                    Some(PlayerEvent::End) => reception.stream_ended(),
                    // The library clears the output itself.
                    Some(PlayerEvent::Clear) => {}
                    Some(PlayerEvent::OutputLost(error)) => return Err(error.to_string()),
                    None => return Ok(()),
                },
                message = connection.messages.recv() => match message {
                    Some(Message::ServerState(state)) => {
                        if let Some(metadata) = state.metadata {
                            note(metadata, &clock.lock(), reception);
                        }
                    }
                    Some(_) => {}
                    None => return Ok(()),
                },
            }
        }
    }

    fn client(&self) -> ProtocolClientBuilder {
        let format = |codec: &str| AudioFormatSpec {
            codec: codec.to_owned(),
            channels: 2,
            sample_rate: RATE,
            bit_depth: 16,
        };
        ProtocolClientBuilder::builder()
            .persistence(Arc::new(KeyFile(self.key_file.clone())))
            .unpaired_access(true)
            .name(self.name.clone())
            .product_name(Some(env!("CARGO_PKG_NAME").to_owned()))
            .software_version(Some(env!("CARGO_PKG_VERSION").to_owned()))
            .player_v1_support(PlayerV1Support {
                supported_formats: vec![format("flac"), format("pcm")],
                buffer_capacity: BUFFER_BYTES,
                supported_commands: vec!["volume".to_owned(), "mute".to_owned()],
            })
            .initial_player_state(PlayerState {
                volume: Some(100),
                muted: Some(false),
                static_delay_ms: Some(0),
                required_lead_time_ms: Some(LEAD_MS),
                min_buffer_ms: Some(LEAD_MS),
                supported_commands: None,
            })
            .metadata()
            .build()
    }
}

fn play(work: AudioWork, decoder: &StreamDecoder) -> Result<(), String> {
    let samples = decoder.decode(work.data()).map_err(|error| error.to_string())?;
    let (timestamp, format) = (work.timestamp(), decoder.format().clone());
    // Work that the server has taken back in the meantime is refused, which is as it should be.
    let _ = work.commit(AudioBuffer { timestamp, samples, format });
    Ok(())
}

/// What the server says about the song or episode.
fn note(metadata: MetadataState, clock: &ClockSync, reception: &Reception) {
    let text = |text: &Option<String>| text.clone().unwrap_or_default();
    reception.set_song(Song::new(&text(&metadata.title), &text(&metadata.artist)));
    let at = clock.server_to_local_instant(metadata.timestamp);
    if let (Some(at), Some(TrackProgress { track_progress, playback_speed, .. })) =
        (at, metadata.progress)
    {
        let (seconds, speed) = (track_progress as f32 / 1000.0, playback_speed as f32 / 1000.0);
        reception.set_place(Place { at, seconds, speed });
    }
}

/// Puts the sound where the mixer takes it from.
struct Output(Reception, Arc<Mutex<ClockSync>>);

impl PlayerOutput for Output {
    fn commit(&self, buffer: AudioBuffer) -> Result<(), OutputError> {
        let due = self.1.lock().server_to_local_instant(buffer.timestamp);
        let frames = frames(&buffer.samples, usize::from(buffer.format.channels));
        self.0.push(due.unwrap_or_else(Instant::now), buffer.format.sample_rate, &frames);
        Ok(())
    }

    fn clear(&self) -> Result<(), OutputError> {
        self.0.audio().clear();
        Ok(())
    }

    fn set_volume(&self, volume: u8) -> Result<(), OutputError> {
        self.0.set_volume(volume);
        Ok(())
    }

    fn set_mute(&self, muted: bool) -> Result<(), OutputError> {
        self.0.set_muted(muted);
        Ok(())
    }

    fn set_static_delay(&self, _: u16) -> Result<(), OutputError> {
        Ok(())
    }
}

/// The library's samples use all 32 bits.
fn frames(samples: &[i32], channels: usize) -> Vec<Frame> {
    let level = |sample: i32| sample as f32 / -(i32::MIN as f32);
    let frames = samples.chunks_exact(channels.max(1));
    frames.map(|frame| [level(frame[0]), level(frame[frame.len() - 1])]).collect()
}

/// Keeps the library's one secret, the speaker's key, in a file.
struct KeyFile(PathBuf);

impl PersistenceProvider for KeyFile {
    fn load(&self, _: &str) -> io::Result<Option<Vec<u8>>> {
        match std::fs::read(&self.0) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            read => read.map(Some),
        }
    }

    fn save(&self, _: &str, value: &[u8]) -> io::Result<()> {
        std::fs::write(&self.0, value)
    }
}

/// The name under which Music Assistant lists the speaker: the public half of its key.
fn id_of(key_file: &Path) -> io::Result<String> {
    let key: [u8; 32] = std::fs::read(key_file)?
        .try_into()
        .map_err(|_| io::Error::new(ErrorKind::InvalidData, "the key file is damaged"))?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(MontgomeryPoint::mul_base_clamped(key).to_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_scale_samples_reach_full_level() {
        assert_eq!(frames(&[i32::MIN, 0, 1 << 30, i32::MIN], 2), [[-1.0, 0.0], [0.5, -1.0]]);
        assert_eq!(frames(&[1 << 30, i32::MIN], 1), [[0.5; 2], [-1.0; 2]]);
    }

    #[test]
    fn the_id_is_the_public_half_of_the_key() {
        // The key of Alice in RFC 7748.
        let private = "77076d0a7318a57d3c16c17251b26645\
                       df4c2f87ebc0992ab177fba51db92c2a";
        let byte = |at| u8::from_str_radix(&private[at..at + 2], 16).unwrap();
        let key: Vec<u8> = (0..private.len()).step_by(2).map(byte).collect();
        let file = std::env::temp_dir().join(format!("larp-ma-radio-key-{}", std::process::id()));
        KeyFile(file.clone()).save("", &key).unwrap();
        let id = id_of(&file);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(id.unwrap(), "hSDwCYkwp1R0i33ctD73Wg2_Og0mOBr066SpjqqbTmo");
        assert!(KeyFile(file).load("").unwrap().is_none());
    }
}
