//! Efeitos sonoros procedurais em 48 kHz (`mod_efeitos_sonoros`) fiéis a `lib/soundEffects.ts`.

use std::collections::HashMap;
use std::f32::consts::TAU;
use std::time::{Duration, Instant};

use crate::media::audio_mixer::AudioMixer;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundCue {
    Join,
    Leave,
    ShareStart,
    ShareStop,
    Mention,
    MicOn,
    MicOff,
    Deafen,
    Undeafen,
    Connect,
    HangUp,
    FriendOrGift,
    DirectMessage,
    Purchase,
    RingtonePulse,
}

pub struct SoundEffectsState {
    cooldowns: HashMap<SoundCue, Instant>,
    last_ringtone: Instant,
}

impl SoundEffectsState {
    pub fn new() -> Self {
        Self {
            cooldowns: HashMap::new(),
            last_ringtone: Instant::now() - Duration::from_secs(10),
        }
    }

    pub fn play(&mut self, cue: SoundCue, enabled: bool, mixer: &AudioMixer) {
        if !enabled {
            return;
        }
        let min_gap = if cue == SoundCue::RingtonePulse {
            Duration::from_millis(2000)
        } else {
            Duration::from_millis(120)
        };
        let now = Instant::now();
        if let Some(prev) = self.cooldowns.get(&cue) {
            if now.saturating_duration_since(*prev) < min_gap {
                return;
            }
        }
        self.cooldowns.insert(cue, now);
        let pcm = synthesize_cue(cue);
        if !pcm.is_empty() {
            mixer.push_ui_pcm_48k(&pcm);
        }
    }

    pub fn tick_ringtone(&mut self, ringing: bool, mixer: &AudioMixer) {
        if !ringing {
            return;
        }
        if self.last_ringtone.elapsed() >= Duration::from_millis(2200) {
            self.last_ringtone = Instant::now();
            let pcm = synthesize_cue(SoundCue::RingtonePulse);
            mixer.push_ui_pcm_48k(&pcm);
        }
    }
}

#[derive(Clone, Copy)]
enum Wave {
    Sine,
    Triangle,
}

fn push_tone(buf: &mut Vec<f32>, freq: f32, start_s: f32, dur_s: f32, gain: f32, wave: Wave) {
    const SR: f32 = 48_000.0;
    let start_i = (start_s * SR) as usize;
    let len_i = ((dur_s * SR) as usize).max(1);
    if buf.len() < start_i + len_i {
        buf.resize(start_i + len_i, 0.0);
    }
    let atk = (0.008 * SR) as usize;
    for k in 0..len_i {
        let t = k as f32 / SR;
        let phase = (t * freq * TAU) % TAU;
        let sample = match wave {
            Wave::Sine => phase.sin(),
            Wave::Triangle => 1.0 - 4.0 * ((phase / TAU) - 0.5).abs(),
        };
        let env_atk = if k < atk { k as f32 / atk.max(1) as f32 } else { 1.0 };
        let decay_t = k as f32 / len_i as f32;
        let env_dec = (1.0 - decay_t).powf(1.8);
        buf[start_i + k] += sample * gain * env_atk * env_dec;
    }
}

fn synthesize_cue(cue: SoundCue) -> Vec<i16> {
    let mut fbuf = Vec::new();
    match cue {
        SoundCue::Join => {
            push_tone(&mut fbuf, 587.33, 0.0, 0.08, 0.14, Wave::Sine);
            push_tone(&mut fbuf, 880.0, 0.06, 0.12, 0.14, Wave::Sine);
        }
        SoundCue::Leave => {
            push_tone(&mut fbuf, 659.25, 0.0, 0.08, 0.12, Wave::Sine);
            push_tone(&mut fbuf, 415.30, 0.06, 0.13, 0.12, Wave::Sine);
        }
        SoundCue::ShareStart => {
            push_tone(&mut fbuf, 523.25, 0.0, 0.07, 0.13, Wave::Sine);
            push_tone(&mut fbuf, 659.25, 0.055, 0.07, 0.13, Wave::Sine);
            push_tone(&mut fbuf, 783.99, 0.11, 0.12, 0.13, Wave::Sine);
        }
        SoundCue::ShareStop => {
            push_tone(&mut fbuf, 392.0, 0.0, 0.11, 0.11, Wave::Triangle);
        }
        SoundCue::Mention => {
            push_tone(&mut fbuf, 987.77, 0.0, 0.06, 0.14, Wave::Sine);
            push_tone(&mut fbuf, 987.77, 0.08, 0.09, 0.14, Wave::Sine);
        }
        SoundCue::MicOn => {
            push_tone(&mut fbuf, 659.25, 0.0, 0.06, 0.12, Wave::Sine);
            push_tone(&mut fbuf, 880.0, 0.05, 0.09, 0.12, Wave::Sine);
        }
        SoundCue::MicOff => {
            push_tone(&mut fbuf, 880.0, 0.0, 0.06, 0.12, Wave::Sine);
            push_tone(&mut fbuf, 659.25, 0.05, 0.09, 0.12, Wave::Sine);
        }
        SoundCue::Deafen => {
            push_tone(&mut fbuf, 523.25, 0.0, 0.07, 0.13, Wave::Triangle);
            push_tone(&mut fbuf, 349.23, 0.06, 0.11, 0.13, Wave::Triangle);
        }
        SoundCue::Undeafen => {
            push_tone(&mut fbuf, 349.23, 0.0, 0.07, 0.13, Wave::Triangle);
            push_tone(&mut fbuf, 523.25, 0.06, 0.11, 0.13, Wave::Triangle);
        }
        SoundCue::Connect => {
            push_tone(&mut fbuf, 293.66, 0.0, 0.07, 0.12, Wave::Triangle);
            push_tone(&mut fbuf, 440.0, 0.06, 0.07, 0.12, Wave::Triangle);
            push_tone(&mut fbuf, 587.33, 0.12, 0.13, 0.13, Wave::Triangle);
        }
        SoundCue::HangUp => {
            push_tone(&mut fbuf, 587.33, 0.0, 0.07, 0.12, Wave::Triangle);
            push_tone(&mut fbuf, 440.0, 0.06, 0.07, 0.12, Wave::Triangle);
            push_tone(&mut fbuf, 293.66, 0.12, 0.14, 0.12, Wave::Triangle);
        }
        SoundCue::FriendOrGift => {
            push_tone(&mut fbuf, 523.25, 0.0, 0.08, 0.14, Wave::Sine);
            push_tone(&mut fbuf, 783.99, 0.07, 0.16, 0.15, Wave::Sine);
        }
        SoundCue::DirectMessage => {
            push_tone(&mut fbuf, 700.0, 0.0, 0.06, 0.13, Wave::Sine);
            push_tone(&mut fbuf, 880.0, 0.055, 0.10, 0.13, Wave::Sine);
        }
        SoundCue::Purchase => {
            push_tone(&mut fbuf, 523.25, 0.0, 0.07, 0.13, Wave::Sine);
            push_tone(&mut fbuf, 659.25, 0.06, 0.07, 0.13, Wave::Sine);
            push_tone(&mut fbuf, 783.99, 0.12, 0.07, 0.13, Wave::Sine);
            push_tone(&mut fbuf, 1046.50, 0.18, 0.18, 0.14, Wave::Sine);
        }
        SoundCue::RingtonePulse => {
            push_tone(&mut fbuf, 440.0, 0.0, 0.22, 0.12, Wave::Sine);
            push_tone(&mut fbuf, 880.0, 0.0, 0.22, 0.06, Wave::Sine);
            push_tone(&mut fbuf, 440.0, 0.30, 0.24, 0.12, Wave::Sine);
            push_tone(&mut fbuf, 880.0, 0.30, 0.24, 0.06, Wave::Sine);
        }
    }
    fbuf.into_iter()
        .map(|s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
        .collect()
}
