use crate::media::audio::AudioThreadPriorityGuard;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const MIXER_CAPACITY_SAMPLES: usize = 9_600; // max 1s @ 48kHz por peer para manter memoria minuscula

struct PeerAudioQueue {
    samples: VecDeque<i16>,
    volume: f32,
    muted: bool,
    last_activity_ms: u64,
    speaking: bool,
}

impl PeerAudioQueue {
    fn new_for_key(source_key: &str) -> Self {
        Self {
            samples: VecDeque::with_capacity(1920),
            volume: 1.0,
            // Audio de transmissoes ("screen:peer", "camera:peer") inicia mutado por padrao como no GoLive Web.
            muted: source_key.contains(':'),
            last_activity_ms: 0,
            speaking: false,
        }
    }
}

/// Mixador de audio de saida com ganho individual por participante (0% a 200%) e Master Deafen.
pub struct AudioMixer {
    queues: Arc<Mutex<HashMap<String, PeerAudioQueue>>>,
    pub deafened: Arc<AtomicBool>,
    stop_tx: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    out_sample_rate: Arc<Mutex<u32>>,
    #[cfg(feature = "mod_gravacao")]
    record_active: Arc<AtomicBool>,
    #[cfg(feature = "mod_gravacao")]
    record_sink: Arc<Mutex<Option<std::sync::mpsc::SyncSender<Vec<i16>>>>>,
    #[cfg(feature = "mod_gravacao")]
    record_source_filter: Arc<Mutex<Option<String>>>,
}

impl AudioMixer {
    pub fn new() -> Self {
        Self {
            queues: Arc::new(Mutex::new(HashMap::new())),
            deafened: Arc::new(AtomicBool::new(false)),
            stop_tx: Mutex::new(None),
            out_sample_rate: Arc::new(Mutex::new(48_000)),
            #[cfg(feature = "mod_gravacao")]
            record_active: Arc::new(AtomicBool::new(false)),
            #[cfg(feature = "mod_gravacao")]
            record_sink: Arc::new(Mutex::new(None)),
            #[cfg(feature = "mod_gravacao")]
            record_source_filter: Arc::new(Mutex::new(None)),
        }
    }

    #[cfg(feature = "mod_gravacao")]
    pub fn set_recording_tap(
        &self,
        sink: Option<std::sync::mpsc::SyncSender<Vec<i16>>>,
        target_peer: Option<String>,
    ) {
        self.record_active.store(false, Ordering::Release);
        if let Ok(mut f) = self.record_source_filter.lock() {
            *f = target_peer;
        }
        let has_sink = sink.is_some();
        if let Ok(mut s) = self.record_sink.lock() {
            *s = sink;
        }
        if has_sink {
            self.record_active.store(true, Ordering::Release);
        }
    }

    pub fn list_output_devices() -> Vec<String> {
        let host = cpal::default_host();
        host.output_devices()
            .map(|devs| devs.filter_map(|d| d.name().ok()).collect())
            .unwrap_or_default()
    }

    pub fn start(&self, device_name: Option<&str>) -> Result<(), String> {
        self.stop();

        let wanted_name = device_name.map(|s| s.to_string());
        let queues = self.queues.clone();
        let deafened = self.deafened.clone();
        let out_sample_rate = self.out_sample_rate.clone();
        #[cfg(feature = "mod_gravacao")]
        let rec_active = self.record_active.clone();
        #[cfg(feature = "mod_gravacao")]
        let rec_sink = self.record_sink.clone();
        #[cfg(feature = "mod_gravacao")]
        let rec_filter = self.record_source_filter.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();

        std::thread::Builder::new()
            .name("golive-audio-out".to_string())
            .spawn(move || {
                let host = cpal::default_host();
                let device = if let Some(ref wanted) = wanted_name {
                    host.output_devices()
                        .ok()
                        .and_then(|mut devs| devs.find(|d| d.name().ok().as_deref() == Some(wanted)))
                        .or_else(|| host.default_output_device())
                } else {
                    host.default_output_device()
                };

                let Some(device) = device else {
                    let _ = ready_tx.send(Err("Nenhum dispositivo de saida de audio encontrado.".to_string()));
                    return;
                };

                let supported = match device.default_output_config() {
                    Ok(cfg) => cfg,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("Falha ao configurar saida de audio: {}", e)));
                        return;
                    }
                };

                let channels = supported.channels() as usize;
                let out_rate = supported.sample_rate().0;
                if let Ok(mut r) = out_sample_rate.lock() {
                    *r = out_rate;
                }

                // Fator de conversao 48kHz -> out_rate
                let ratio = 48_000.0f64 / (out_rate as f64);
                let mut frac: f64 = 0.0;
                let mut last_mixed_sample: f32 = 0.0;
                let mut priority_guard: Option<AudioThreadPriorityGuard> = None;
                #[cfg(feature = "mod_gravacao")]
                let mut tap_buf: Vec<i16> = Vec::new();
                #[cfg(feature = "mod_gravacao")]
                let rec_active_i16 = rec_active.clone();
                #[cfg(feature = "mod_gravacao")]
                let rec_sink_i16 = rec_sink.clone();
                #[cfg(feature = "mod_gravacao")]
                let rec_filter_i16 = rec_filter.clone();
                #[cfg(feature = "mod_gravacao")]
                let mut tap_buf_i16: Vec<i16> = Vec::new();

                let stream_res = match supported.sample_format() {
                    cpal::SampleFormat::F32 => device.build_output_stream(
                        &supported.into(),
                        move |output: &mut [f32], _| {
                            priority_guard.get_or_insert_with(|| {
                                AudioThreadPriorityGuard::enter_pro_audio(false)
                            });
                            fill_output_f32(
                                output,
                                channels,
                                ratio,
                                &mut frac,
                                &mut last_mixed_sample,
                                &queues,
                                &deafened,
                                #[cfg(feature = "mod_gravacao")]
                                &rec_active,
                                #[cfg(feature = "mod_gravacao")]
                                &rec_sink,
                                #[cfg(feature = "mod_gravacao")]
                                &rec_filter,
                                #[cfg(feature = "mod_gravacao")]
                                &mut tap_buf,
                            );
                        },
                        |_| {},
                        None,
                    ),
                    cpal::SampleFormat::I16 => device.build_output_stream(
                        &supported.into(),
                        move |output: &mut [i16], _| {
                            priority_guard.get_or_insert_with(|| {
                                AudioThreadPriorityGuard::enter_pro_audio(false)
                            });
                            let mut tmp = [0.0f32; 2048];
                            let mut idx = 0;
                            while idx < output.len() {
                                let chunk = (output.len() - idx).min(tmp.len());
                                fill_output_f32(
                                    &mut tmp[..chunk],
                                    channels,
                                    ratio,
                                    &mut frac,
                                    &mut last_mixed_sample,
                                    &queues,
                                    &deafened,
                                    #[cfg(feature = "mod_gravacao")]
                                    &rec_active_i16,
                                    #[cfg(feature = "mod_gravacao")]
                                    &rec_sink_i16,
                                    #[cfg(feature = "mod_gravacao")]
                                    &rec_filter_i16,
                                    #[cfg(feature = "mod_gravacao")]
                                    &mut tap_buf_i16,
                                );
                                for i in 0..chunk {
                                    output[idx + i] = (tmp[i].clamp(-1.0, 1.0) * 32767.0) as i16;
                                }
                                idx += chunk;
                            }
                        },
                        |_| {},
                        None,
                    ),
                    other => {
                        let _ = ready_tx.send(Err(format!(
                            "Formato de audio de saida nao suportado: {:?}",
                            other
                        )));
                        return;
                    }
                };

                let stream = match stream_res {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = ready_tx.send(Err(format!("Falha ao abrir dispositivo de saida: {}", e)));
                        return;
                    }
                };

                if let Err(e) = stream.play() {
                    let _ = ready_tx.send(Err(format!("Falha ao iniciar playback: {}", e)));
                    return;
                }

                let _ = ready_tx.send(Ok(()));
                // Mantem cpal::Stream vivo nesta thread ate stop() ou queda de AudioMixer.
                let _ = stop_rx.recv();
                drop(stream);
            })
            .map_err(|e| format!("Falha ao iniciar thread de audio: {}", e))?;

        match ready_rx.recv() {
            Ok(Ok(())) => {
                if let Ok(mut tx_slot) = self.stop_tx.lock() {
                    *tx_slot = Some(stop_tx);
                }
                Ok(())
            }
            Ok(Err(e)) => Err(e),
            Err(_) => Err("Thread de audio encerrou inesperadamente.".to_string()),
        }
    }

    pub fn stop(&self) {
        if let Ok(mut tx_slot) = self.stop_tx.lock() {
            if let Some(tx) = tx_slot.take() {
                let _ = tx.send(());
            }
        }
    }

    pub fn push_samples(&self, source_key: &str, samples: &[i16], now_ms: u64) {
        if let Ok(mut map) = self.queues.lock() {
            let entry = map
                .entry(source_key.to_string())
                .or_insert_with(|| PeerAudioQueue::new_for_key(source_key));
            entry.last_activity_ms = now_ms;
            entry.speaking = !samples.is_empty();
            if self.deafened.load(Ordering::Relaxed) || entry.muted {
                entry.samples.clear();
                return;
            }
            if entry.samples.len() + samples.len() > MIXER_CAPACITY_SAMPLES {
                let drop_n = (entry.samples.len() + samples.len()) - MIXER_CAPACITY_SAMPLES;
                entry.samples.drain(..drop_n.min(entry.samples.len()));
            }
            entry.samples.extend(samples);
        }
    }

    pub fn ensure_source_defaults(&self, source_key: &str, volume: f32, muted: bool) {
        if let Ok(mut map) = self.queues.lock() {
            map.entry(source_key.to_string()).or_insert_with(|| {
                let mut q = PeerAudioQueue::new_for_key(source_key);
                q.volume = volume.clamp(0.0, 2.0);
                q.muted = muted;
                q
            });
        }
    }

    pub fn set_source_volume(&self, source_key: &str, volume: f32) {
        if let Ok(mut map) = self.queues.lock() {
            let entry = map
                .entry(source_key.to_string())
                .or_insert_with(|| PeerAudioQueue::new_for_key(source_key));
            entry.volume = volume.clamp(0.0, 2.0);
        }
    }

    pub fn set_source_muted(&self, source_key: &str, muted: bool) {
        if let Ok(mut map) = self.queues.lock() {
            let entry = map
                .entry(source_key.to_string())
                .or_insert_with(|| PeerAudioQueue::new_for_key(source_key));
            entry.muted = muted;
            if muted {
                entry.samples.clear();
            }
        }
    }

    /// Reproduz chimes/tons sintetizados de interface (48 kHz mono) sem alocar threads extras.
    pub fn push_ui_pcm_48k(&self, samples: &[i16]) {
        if samples.is_empty() || self.deafened.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(mut map) = self.queues.lock() {
            let entry = map
                .entry("__ui_sfx__".to_string())
                .or_insert_with(|| PeerAudioQueue::new_for_key("__ui_sfx__"));
            entry.muted = false;
            entry.volume = 1.0;
            let cap = 48_000; // ate 1s de feedback sonoro
            if entry.samples.len() + samples.len() > cap {
                let drop_n = (entry.samples.len() + samples.len()) - cap;
                entry.samples.drain(..drop_n.min(entry.samples.len()));
            }
            entry.samples.extend(samples);
        }
    }

    pub fn clear_ui_pcm(&self) {
        if let Ok(mut map) = self.queues.lock() {
            if let Some(entry) = map.get_mut("__ui_sfx__") {
                entry.samples.clear();
            }
        }
    }

    pub fn is_peer_speaking(&self, source_key: &str, now_ms: u64) -> bool {
        if let Ok(map) = self.queues.lock() {
            if let Some(q) = map.get(source_key) {
                return q.speaking && now_ms.saturating_sub(q.last_activity_ms) < 400;
            }
        }
        false
    }

    pub fn remove_source(&self, source_key: &str) {
        if let Ok(mut map) = self.queues.lock() {
            map.remove(source_key);
        }
    }

    pub fn clear(&self) {
        if let Ok(mut map) = self.queues.lock() {
            map.clear();
        }
    }
}

#[cfg(feature = "mod_gravacao")]
fn matches_recording_filter(key: &str, filter_peer: Option<&str>) -> bool {
    let Some(pid) = filter_peer else {
        return true;
    };
    key == pid
        || key.strip_prefix("screen:") == Some(pid)
        || key.strip_prefix("camera:") == Some(pid)
}

#[allow(clippy::too_many_arguments)]
fn fill_output_f32(
    output: &mut [f32],
    channels: usize,
    ratio: f64,
    frac: &mut f64,
    last_sample: &mut f32,
    queues: &Arc<Mutex<HashMap<String, PeerAudioQueue>>>,
    deafened: &Arc<AtomicBool>,
    #[cfg(feature = "mod_gravacao")] rec_active: &Arc<AtomicBool>,
    #[cfg(feature = "mod_gravacao")] rec_sink: &Arc<Mutex<Option<std::sync::mpsc::SyncSender<Vec<i16>>>>>,
    #[cfg(feature = "mod_gravacao")] rec_filter: &Arc<Mutex<Option<String>>>,
    #[cfg(feature = "mod_gravacao")] tap_buf: &mut Vec<i16>,
) {
    #[cfg(feature = "mod_gravacao")]
    let tap_on = rec_active.load(Ordering::Relaxed);
    #[cfg(feature = "mod_gravacao")]
    if !tap_on && !tap_buf.is_empty() {
        tap_buf.clear();
        tap_buf.shrink_to_fit();
    }

    if deafened.load(Ordering::Relaxed) {
        output.fill(0.0);
        return;
    }

    let frames = output.len() / channels.max(1);
    let mut guard_opt = None;
    for _ in 0..4 {
        if let Ok(g) = queues.try_lock() {
            guard_opt = Some(g);
            break;
        }
        std::hint::spin_loop();
    }
    let Some(mut guard) = guard_opt else {
        for f in 0..frames {
            *last_sample *= 0.92;
            for c in 0..channels {
                output[f * channels + c] = *last_sample;
            }
        }
        return;
    };

    #[cfg(feature = "mod_gravacao")]
    let filter_guard = if tap_on { rec_filter.try_lock().ok() } else { None };
    #[cfg(feature = "mod_gravacao")]
    let filter_peer = filter_guard.as_deref().and_then(|o| o.as_deref());

    for f in 0..frames {
        *frac += ratio;
        let advance = *frac as usize;
        *frac -= advance as f64;

        if advance > 0 {
            let mut sum = 0.0f32;
            #[cfg(feature = "mod_gravacao")]
            let mut tap_sum = 0.0f32;
            for (_key, queue) in guard.iter_mut() {
                if queue.muted || queue.samples.is_empty() {
                    continue;
                }
                let mut popped = 0i16;
                for _ in 0..advance {
                    if let Some(s) = queue.samples.pop_front() {
                        popped = s;
                    } else {
                        break;
                    }
                }
                let scaled = (popped as f32 / 32768.0) * queue.volume;
                sum += scaled;
                #[cfg(feature = "mod_gravacao")]
                if tap_on && matches_recording_filter(_key, filter_peer) {
                    tap_sum += scaled;
                }
            }
            // Soft-clipping leve para evitar distorcao quando multiplos participantes falam juntos
            *last_sample = sum.tanh();
            #[cfg(feature = "mod_gravacao")]
            if tap_on {
                tap_buf.push((tap_sum.tanh() * 32767.0).round() as i16);
                if tap_buf.len() >= 960 {
                    if let Ok(slot) = rec_sink.try_lock() {
                        if let Some(ref tx) = *slot {
                            let chunk = std::mem::replace(tap_buf, Vec::with_capacity(960));
                            let _ = tx.try_send(chunk);
                        }
                    }
                }
            }
        }

        for c in 0..channels {
            output[f * channels + c] = *last_sample;
        }
    }
}
