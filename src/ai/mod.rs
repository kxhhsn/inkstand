//! Language, recognition and speech services, local or online.
//!
//! Recordings stay in memory and are only sent to the service the user chose.

pub mod keys;
pub mod ollama;
pub mod online;
pub mod speech;
pub mod stream;
pub mod talk;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use parking_lot::Mutex;

use crate::config::{Config, Role};
use crate::http::Http;
use crate::util::{Res, service};
use keys::Keys;
use stream::Habits;

/// 16 kHz mono recording as a complete WAV file.
pub type Recording = Arc<Vec<u8>>;

const MAX_RECORDING: usize = 16 * 1024 * 1024;
/// For the status 402. Only paying helps, so this must not sound like a mistake
/// in the settings.
const NO_BALANCE: &str = "在线 AI 的账户余额不足，请在服务商处充值后再试。";

pub struct Ai {
    pub http: Arc<Http>,
    pub keys: Keys,
    /// What was found out about the services and their models.
    habits: Mutex<HashMap<String, Habits>>,
    /// Ask services how much was used. Only while somebody debugs.
    pub counts: AtomicBool,
    /// Loudness of the voices that were heard so far.
    levels: Mutex<HashMap<String, speech::Level>>,
}

/// Where a language model is and what it is called.
#[derive(Clone)]
pub struct Model {
    pub online: bool,
    pub base: String,
    pub name: String,
    /// Must not show up in an answer.
    key: String,
}

impl Model {
    fn id(&self) -> String {
        format!("{} {}", self.base, self.name)
    }
}

/// Wrap 16-bit samples of the remote into a WAV file.
pub fn wav(pcm: &[u8]) -> Vec<u8> {
    let rate = 16_000u32;
    let size = pcm.len() as u32;
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(pcm);
    out
}

/// How loud a recording is, as it came from the remote.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loudness {
    pub seconds: f32,
    /// Highest sample, and the average of the parts in which somebody speaks,
    /// both as a share of the largest possible value.
    pub peak: f32,
    pub speech: f32,
}

impl Loudness {
    pub fn of(pcm: &[u8]) -> Self {
        let samples: Vec<f32> =
            pcm.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0).collect();
        let peak = samples.iter().fold(0.0, |max: f32, s| max.max(s.abs()));
        // Pieces of 20 ms; the louder third is speech in nearly every recording.
        let mut pieces: Vec<f32> =
            samples.chunks(320).map(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt()).collect();
        pieces.sort_by(|a, b| b.total_cmp(a));
        pieces.truncate(pieces.len().div_ceil(3));
        let speech = pieces.iter().sum::<f32>() / pieces.len().max(1) as f32;
        Self { seconds: samples.len() as f32 / 16_000.0, peak, speech }
    }

    /// Nobody spoke, or the microphone is off.
    pub fn is_silent(self) -> bool {
        self.peak < 0.006
    }

    /// Decibels below the loudest possible sound.
    pub fn decibels(value: f32) -> f32 {
        20.0 * value.max(1e-5).log10()
    }
}

/// Bring a quiet recording to an ordinary loudness. Models that listen
/// themselves take a distant voice for silence. The click of the key is much
/// louder than the voice; it is rounded off and does not hold the rest back.
pub fn raise(mut pcm: Vec<u8>, loudness: Loudness) -> Vec<u8> {
    const SPEECH: f32 = 0.1;
    /// Up to here nothing is changed but the loudness.
    const KNEE: f32 = 0.7;
    let gain = (SPEECH / loudness.speech.max(1e-5)).min(12.0);
    if loudness.is_silent() || gain < 1.2 {
        return pcm;
    }
    for sample in pcm.as_chunks_mut::<2>().0 {
        let value = i16::from_le_bytes(*sample) as f32 / 32768.0 * gain;
        let over = (value.abs() - KNEE).max(0.0) / (1.0 - KNEE);
        let level = value.abs().min(KNEE) + over.tanh() * (1.0 - KNEE);
        *sample = ((level.copysign(value) * 32767.0) as i16).to_le_bytes();
    }
    pcm
}

fn check_recording(recording: &Recording) -> Res<()> {
    if recording.len() <= 44 || recording.len() > MAX_RECORDING {
        return service("录音为空或太长。");
    }
    if Loudness::of(&recording[44..]).is_silent() {
        return service("没有听到声音。请按住按键，在提示出现后说话，说完再松开。");
    }
    Ok(())
}

/// Take a reasoning model's final answer out of its output.
fn after_thinking(content: &str) -> &str {
    content.rsplit("</think>").next().unwrap_or(content).trim()
}

/// Some models that only listen write the language before the words:
/// `language Chinese<asr_text>现在几点`.
fn after_language(heard: &str) -> &str {
    heard.rsplit("<asr_text>").next().unwrap_or(heard).trim()
}

/// Whether there is a word in it, and not only punctuation.
pub fn has_words(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

impl Ai {
    pub fn new(http: Arc<Http>, keys: Keys) -> Self {
        Self { http, keys, habits: Mutex::default(), counts: AtomicBool::new(false), levels: Mutex::default() }
    }

    /// The model that decides and talks.
    pub fn model(&self, config: &Config) -> Res<Model> {
        self.model_with(config, "")
    }

    /// The same with a key that is not saved yet, unless it is empty.
    pub fn model_with(&self, config: &Config, key: &str) -> Res<Model> {
        let name = config.chosen(Role::Chat)?.to_string();
        if !config.online_chat() {
            return Ok(Model { online: false, base: config.ollama_url.clone(), key: String::new(), name });
        }
        let base = config.online_base_url.clone();
        let key = if key.is_empty() { self.keys.require(Role::Chat, &base)? } else { key.into() };
        Ok(Model { online: true, base, key, name })
    }

    /// Transcribe a complete recording with the configured service.
    pub async fn transcribe(&self, config: &Config, recording: &Recording, seconds: u64) -> Res<String> {
        config.chosen(Role::Asr)?;
        check_recording(recording)?;
        let patience = Duration::from_secs(seconds);
        let heard = match config.source(Role::Asr) {
            "chat" | "online" | "chat_model" => self.online_transcribe(config, recording, patience).await?,
            _ => self.local_transcribe(config, recording, patience).await?,
        };
        match after_language(&heard) {
            "" => service("没有听清楚，请再说一次。"),
            words => Ok(words.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone of 440 Hz with this share of the full loudness.
    fn tone(level: f32) -> Vec<u8> {
        let sample = |i: i32| ((i as f32 * 0.1728).sin() * level * 32767.0) as i16;
        (0..16_000).flat_map(|i| sample(i).to_le_bytes()).collect()
    }

    #[test]
    fn quiet_recordings_are_raised() {
        let quiet = Loudness::of(&tone(0.02));
        assert!((quiet.seconds, quiet.is_silent()) == (1.0, false) && (0.019..0.021).contains(&quiet.peak));
        let raised = Loudness::of(&raise(tone(0.02), quiet));
        assert!((0.09..0.11).contains(&raised.speech), "{raised:?}");
        // A loud one stays, a very quiet one is not blown up without limit, and
        // nothing is made of silence.
        for (level, factor) in [(0.5, 1.0), (0.008, 12.0), (0.001, 1.0)] {
            let before = Loudness::of(&tone(level));
            let after = Loudness::of(&raise(tone(level), before));
            assert!((after.peak / before.peak / factor - 1.0).abs() < 0.05, "{level}: {before:?} {after:?}");
        }
        assert!(Loudness::of(&tone(0.001)).is_silent() && Loudness::of(&[]).is_silent());
        // The click of a key does not keep a quiet voice quiet.
        let mut clicked = tone(0.02);
        clicked[..320].copy_from_slice(&tone(0.9)[..320]);
        let after = Loudness::of(&raise(clicked.clone(), Loudness::of(&clicked)));
        assert!(after.speech > 0.055 && after.peak > 0.9, "{after:?}");
        assert!((Loudness::decibels(0.1) + 20.0).abs() < 0.01);
    }

    #[test]
    fn the_language_is_not_a_part_of_the_words() {
        for (heard, words) in [
            ("language Chinese<asr_text>把音量调到三十。", "把音量调到三十。"),
            ("language None<asr_text>", ""),
            (" 现在几点？\n", "现在几点？"),
        ] {
            assert_eq!(after_language(heard), words);
        }
    }

    #[test]
    fn wav_header_describes_the_samples() {
        let file = wav(&[1, 2, 3, 4]);
        assert_eq!((file.len(), &file[..4], &file[8..16]), (48, &b"RIFF"[..], &b"WAVEfmt "[..]));
        assert_eq!(u32::from_le_bytes(file[40..44].try_into().unwrap()), 4);
        assert_eq!(u32::from_le_bytes(file[24..28].try_into().unwrap()), 16000);
    }
}
