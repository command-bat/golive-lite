//! Modificacao "Gravacao e Clipes" (`mod_gravacao`):
//! Gravacao local real em MP4 (H.264 + AAC via `Mp4SinkWriter`), buffer circular opcional de
//! clipes (frames JPEG compactos + PCM 48 kHz = 0 bytes quando desligado), fallback WAV e aviso
//! obrigatorio de privacidade (`recording-notice` a cada 15s, expira em 40s).

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::media::audio::MicCapture;
use crate::media::audio_mixer::AudioMixer;
use crate::media::image_decode::decode_image_to_rgba;
use crate::media::mp4_writer::{encode_rgba_to_jpeg, fit_even_dimensions, Mp4SinkWriter};

pub const CLIP_SAMPLE_RATE: usize = 48_000;
pub const CLIP_FRAME_SAMPLES: usize = 960; // 20 ms @ 48 kHz
pub const CLIP_MAX_SECONDS: usize = 30;
pub const CLIP_MAX_SAMPLES: usize = CLIP_SAMPLE_RATE * CLIP_MAX_SECONDS;
const CLIP_MAX_VIDEO_FRAMES: usize = 450; // ~15 fps x 30s
const MAX_PENDING_INPUT_SAMPLES: usize = CLIP_SAMPLE_RATE;

#[derive(Debug, Clone)]
pub struct ActiveRecorderBadge {
    pub peer_id: String,
    pub name: String,
    pub channel: String,
    pub updated_at: Instant,
}

#[derive(Debug, Clone)]
pub struct SavedRecording {
    pub path: PathBuf,
    pub label: String,
    pub duration_secs: f32,
    pub bytes: u64,
}

pub struct VideoFrameInput {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

enum RecorderCmd {
    StartRec {
        path: PathBuf,
        label: String,
        expect_video: bool,
    },
    StopRec,
    SetClipsEnabled(bool),
    SaveClip {
        path_mp4: PathBuf,
        path_wav: PathBuf,
        seconds: usize,
    },
    SaveClipRange {
        path_mp4: PathBuf,
        path_wav: PathBuf,
        start_secs: f32,
        end_secs: f32,
    },
    RequestPreview,
    Shutdown,
}

enum RecorderEvent {
    Saved { item: SavedRecording, msg: String },
    PreviewReady {
        first_jpeg: Option<Vec<u8>>,
        last_jpeg: Option<Vec<u8>>,
        duration_secs: f32,
    },
    Error(String),
}

struct BufferedVideoFrame {
    ts_ms: i64,
    width: u32,
    height: u32,
    jpeg: Vec<u8>,
}

struct ActiveWavWriter {
    path: PathBuf,
    label: String,
    writer: BufWriter<File>,
    samples_written: u64,
    started_at: Instant,
}

struct ActiveMp4State {
    path: PathBuf,
    label: String,
    sink: Option<Mp4SinkWriter>,
    pending_audio: VecDeque<i16>,
    audio_samples_written: u64,
    video_frames_written: u64,
    started_at: Instant,
    last_video_ts_100ns: i64,
    file_size_poll_at: Instant,
}

struct RecorderCore {
    active_wav: Option<ActiveWavWriter>,
    active_mp4: Option<ActiveMp4State>,
    expect_video: bool,
    clip_ring: VecDeque<i16>,
    video_clip_ring: VecDeque<BufferedVideoFrame>,
    clip_clock: Instant,
    clips_enabled: bool,
    remote_q: VecDeque<i16>,
    mic_q: VecDeque<i16>,
    last_step: Instant,
    recording_active: Arc<AtomicBool>,
    rec_samples: Arc<AtomicU64>,
    rec_bytes: Arc<AtomicU64>,
    clip_buffered_samples: Arc<AtomicU64>,
    peak_level_milli: Arc<AtomicU32>,
    watermark_clips: Arc<AtomicBool>,
}

impl RecorderCore {
    fn new(
        recording_active: Arc<AtomicBool>,
        rec_samples: Arc<AtomicU64>,
        rec_bytes: Arc<AtomicU64>,
        clip_buffered_samples: Arc<AtomicU64>,
        peak_level_milli: Arc<AtomicU32>,
        watermark_clips: Arc<AtomicBool>,
    ) -> Self {
        Self {
            active_wav: None,
            active_mp4: None,
            expect_video: false,
            clip_ring: VecDeque::new(),
            video_clip_ring: VecDeque::new(),
            clip_clock: Instant::now(),
            clips_enabled: false,
            remote_q: VecDeque::new(),
            mic_q: VecDeque::new(),
            last_step: Instant::now(),
            recording_active,
            rec_samples,
            rec_bytes,
            clip_buffered_samples,
            peak_level_milli,
            watermark_clips,
        }
    }

    fn is_active(&self) -> bool {
        self.active_wav.is_some() || self.active_mp4.is_some()
    }

    fn push_remote_chunk(&mut self, samples: &[i16]) {
        if !self.is_active() && !self.clips_enabled {
            return;
        }
        if self.remote_q.len() + samples.len() > MAX_PENDING_INPUT_SAMPLES {
            let drop_n = (self.remote_q.len() + samples.len()) - MAX_PENDING_INPUT_SAMPLES;
            self.remote_q.drain(..drop_n.min(self.remote_q.len()));
        }
        self.remote_q.extend(samples);
    }

    fn push_mic_chunk(&mut self, samples: &[i16]) {
        if !self.is_active() && !self.clips_enabled {
            return;
        }
        if self.mic_q.len() + samples.len() > MAX_PENDING_INPUT_SAMPLES {
            let drop_n = (self.mic_q.len() + samples.len()) - MAX_PENDING_INPUT_SAMPLES;
            self.mic_q.drain(..drop_n.min(self.mic_q.len()));
        }
        self.mic_q.extend(samples);
    }

    fn push_video_frame(&mut self, frame: VideoFrameInput) -> Option<String> {
        let ts_ms = self.clip_clock.elapsed().as_millis() as i64;
        if let Some(ref mut mp4) = self.active_mp4 {
            if mp4.sink.is_none() {
                let (w, h) = fit_even_dimensions(frame.width, frame.height, 1280, 720);
                match Mp4SinkWriter::new(&mp4.path, w, h, 30, CLIP_SAMPLE_RATE as u32) {
                    Ok(sink) => {
                        mp4.sink = Some(sink);
                    }
                    Err(e) => {
                        return Some(format!("Falha ao inicializar gravador MP4: {e}"));
                    }
                }
            }
            if let Some(ref mut sink) = mp4.sink {
                let elapsed_100ns = (mp4.started_at.elapsed().as_nanos() / 100) as i64;
                let ts = elapsed_100ns.max(mp4.last_video_ts_100ns + 33_333);
                let dur = (ts - mp4.last_video_ts_100ns).clamp(166_666, 1_000_000);
                mp4.last_video_ts_100ns = ts;
                if let Err(e) = sink.write_video_rgba(&frame.rgba, frame.width, frame.height, ts, dur)
                {
                    return Some(e);
                }
                mp4.video_frames_written = mp4.video_frames_written.saturating_add(1);
                Self::flush_pending_mp4_audio(mp4);
                if mp4.file_size_poll_at.elapsed() >= Duration::from_millis(400) {
                    mp4.file_size_poll_at = Instant::now();
                    if let Ok(meta) = fs::metadata(&mp4.path) {
                        self.rec_bytes.store(meta.len(), Ordering::Relaxed);
                    }
                }
            }
        }

        if self.clips_enabled {
            let (bw, bh) = fit_even_dimensions(frame.width, frame.height, 854, 480);
            let mut wm_buf: Vec<u8>;
            let src_rgba = if self.watermark_clips.load(Ordering::Relaxed) {
                wm_buf = if bw == frame.width && bh == frame.height {
                    frame.rgba.clone()
                } else {
                    resize_rgba_nearest(&frame.rgba, frame.width, frame.height, bw, bh)
                };
                stamp_watermark_rgba(&mut wm_buf, bw, bh);
                wm_buf.as_slice()
            } else if bw == frame.width && bh == frame.height {
                frame.rgba.as_slice()
            } else {
                wm_buf = resize_rgba_nearest(&frame.rgba, frame.width, frame.height, bw, bh);
                wm_buf.as_slice()
            };
            if let Ok(jpeg) = encode_rgba_to_jpeg(src_rgba, bw, bh) {
                while self.video_clip_ring.len() >= CLIP_MAX_VIDEO_FRAMES {
                    self.video_clip_ring.pop_front();
                }
                while let Some(front) = self.video_clip_ring.front() {
                    if ts_ms - front.ts_ms > (CLIP_MAX_SECONDS as i64) * 1000 {
                        self.video_clip_ring.pop_front();
                    } else {
                        break;
                    }
                }
                self.video_clip_ring.push_back(BufferedVideoFrame {
                    ts_ms,
                    width: bw,
                    height: bh,
                    jpeg,
                });
            }
        }
        None
    }

    fn flush_pending_mp4_audio(mp4: &mut ActiveMp4State) {
        let Some(ref mut sink) = mp4.sink else {
            return;
        };
        while mp4.pending_audio.len() >= CLIP_FRAME_SAMPLES {
            let chunk: Vec<i16> = mp4.pending_audio.drain(..CLIP_FRAME_SAMPLES).collect();
            let ts = ((mp4.audio_samples_written as i64) * 10_000_000) / (CLIP_SAMPLE_RATE as i64);
            let _ = sink.write_audio_pcm(&chunk, ts);
            mp4.audio_samples_written = mp4
                .audio_samples_written
                .saturating_add(chunk.len() as u64);
        }
    }

    fn set_clips_enabled(&mut self, enabled: bool) {
        self.clips_enabled = enabled;
        if !enabled {
            if !self.clip_ring.is_empty() || self.clip_ring.capacity() > 0 {
                self.clip_ring.clear();
                self.clip_ring.shrink_to_fit();
            }
            if !self.video_clip_ring.is_empty() || self.video_clip_ring.capacity() > 0 {
                self.video_clip_ring.clear();
                self.video_clip_ring.shrink_to_fit();
            }
            self.clip_buffered_samples.store(0, Ordering::Relaxed);
            if !self.is_active() {
                self.remote_q.clear();
                self.remote_q.shrink_to_fit();
                self.mic_q.clear();
                self.mic_q.shrink_to_fit();
                self.peak_level_milli.store(0, Ordering::Relaxed);
            }
        }
    }

    fn start_recording(&mut self, path: PathBuf, label: String, expect_video: bool) -> Result<(), String> {
        if self.is_active() {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Falha ao criar pasta de gravações: {e}"))?;
        }
        self.expect_video = expect_video;
        self.rec_samples.store(0, Ordering::Relaxed);
        self.rec_bytes.store(0, Ordering::Relaxed);
        self.last_step = Instant::now();

        if expect_video {
            self.active_mp4 = Some(ActiveMp4State {
                path,
                label,
                sink: None,
                pending_audio: VecDeque::new(),
                audio_samples_written: 0,
                video_frames_written: 0,
                started_at: Instant::now(),
                last_video_ts_100ns: -33_333,
                file_size_poll_at: Instant::now(),
            });
            self.recording_active.store(true, Ordering::Release);
            Ok(())
        } else {
            self.start_wav(path, label)
        }
    }

    fn start_wav(&mut self, path: PathBuf, label: String) -> Result<(), String> {
        if self.active_wav.is_some() {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Falha ao criar pasta de gravações: {e}"))?;
        }
        let file = File::create(&path)
            .map_err(|e| format!("Não foi possível criar o arquivo WAV: {e}"))?;
        let mut writer = BufWriter::new(file);
        write_wav_header(&mut writer, CLIP_SAMPLE_RATE as u32, 0)
            .map_err(|e| format!("Falha ao escrever cabeçalho WAV: {e}"))?;
        self.rec_samples.store(0, Ordering::Relaxed);
        self.rec_bytes.store(44, Ordering::Relaxed);
        self.last_step = Instant::now();
        self.active_wav = Some(ActiveWavWriter {
            path,
            label,
            writer,
            samples_written: 0,
            started_at: Instant::now(),
        });
        self.recording_active.store(true, Ordering::Release);
        Ok(())
    }

    fn stop_recording(&mut self) -> Result<Option<SavedRecording>, String> {
        self.recording_active.store(false, Ordering::Release);
        if let Some(mut mp4) = self.active_mp4.take() {
            Self::flush_pending_mp4_audio(&mut mp4);
            let wall_secs = mp4.started_at.elapsed().as_secs_f32();
            if let Some(sink) = mp4.sink.take() {
                sink.finalize()?;
                let bytes = fs::metadata(&mp4.path).map(|m| m.len()).unwrap_or(0);
                self.rec_samples.store(0, Ordering::Relaxed);
                self.rec_bytes.store(0, Ordering::Relaxed);
                return Ok(Some(SavedRecording {
                    path: mp4.path,
                    label: mp4.label,
                    duration_secs: wall_secs,
                    bytes,
                }));
            }
            // Se nenhum quadro de video chegou durante a gravacao de tile, avisa claramente.
            return Err("Nenhum quadro de vídeo recebido nesta mídia para gerar MP4.".to_string());
        }
        Ok(self.stop_wav())
    }

    fn stop_wav(&mut self) -> Option<SavedRecording> {
        self.recording_active.store(false, Ordering::Release);
        let mut rec = self.active_wav.take()?;
        let data_bytes = rec.samples_written.saturating_mul(2) as u32;
        let _ = rec.writer.flush();
        if let Ok(mut f) = rec.writer.into_inner() {
            let _ = f.seek(SeekFrom::Start(0));
            let _ = write_wav_header(&mut f, CLIP_SAMPLE_RATE as u32, data_bytes);
            let _ = f.flush();
        }
        let secs = rec.samples_written as f32 / CLIP_SAMPLE_RATE as f32;
        let wall_secs = rec.started_at.elapsed().as_secs_f32();
        let bytes = fs::metadata(&rec.path).map(|m| m.len()).unwrap_or(0);
        self.rec_samples.store(0, Ordering::Relaxed);
        self.rec_bytes.store(0, Ordering::Relaxed);
        Some(SavedRecording {
            path: rec.path,
            label: rec.label,
            duration_secs: if secs > 0.05 { secs } else { wall_secs },
            bytes,
        })
    }

    fn save_clip(&self, path_mp4: &Path, path_wav: &Path, seconds: usize) -> Result<SavedRecording, String> {
        let dur = (self.clip_ring.len() as f32 / CLIP_SAMPLE_RATE as f32).max(
            self.video_clip_ring
                .back()
                .zip(self.video_clip_ring.front())
                .map(|(b, f)| (b.ts_ms - f.ts_ms).max(0) as f32 / 1000.0)
                .unwrap_or(0.0),
        );
        let req = (seconds.clamp(1, CLIP_MAX_SECONDS)) as f32;
        let start = (dur - req).max(0.0);
        self.save_clip_range(path_mp4, path_wav, start, dur.max(start + 0.5))
    }

    fn save_clip_range(
        &self,
        path_mp4: &Path,
        path_wav: &Path,
        start_secs: f32,
        end_secs: f32,
    ) -> Result<SavedRecording, String> {
        let s0 = start_secs.max(0.0);
        let s1 = end_secs.max(s0 + 0.5);
        if !self.video_clip_ring.is_empty() {
            let first_ts = self.video_clip_ring.front().map(|f| f.ts_ms).unwrap_or(0);
            let latest_ts = self.video_clip_ring.back().map(|f| f.ts_ms).unwrap_or(first_ts);
            let min_ts = first_ts + (s0 * 1000.0).round() as i64;
            let max_ts = (first_ts + (s1 * 1000.0).round() as i64).min(latest_ts);
            let frames: Vec<&BufferedVideoFrame> = self
                .video_clip_ring
                .iter()
                .filter(|f| f.ts_ms >= min_ts && f.ts_ms <= max_ts)
                .collect();
            if let (Some(first), Some(last)) = (frames.first(), frames.last()) {
                if let Some(parent) = path_mp4.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let mut writer = Mp4SinkWriter::new(
                    path_mp4,
                    first.width,
                    first.height,
                    15,
                    CLIP_SAMPLE_RATE as u32,
                )?;
                let mut prev_ts_100ns = -666_666i64;
                for f in &frames {
                    if let Ok((dw, dh, rgba)) = decode_image_to_rgba(&f.jpeg, 1280, 720) {
                        let rel_100ns = ((f.ts_ms - first.ts_ms).max(0) * 10_000).max(prev_ts_100ns + 33_333);
                        let dur = (rel_100ns - prev_ts_100ns).clamp(166_666, 1_000_000);
                        prev_ts_100ns = rel_100ns;
                        let _ = writer.write_video_rgba(&rgba, dw, dh, rel_100ns, dur);
                    }
                }
                let span_secs = ((last.ts_ms - first.ts_ms).max(1000) as f32) / 1000.0;
                let aud_start = ((s0 * CLIP_SAMPLE_RATE as f32).round() as usize).min(self.clip_ring.len());
                let aud_end = ((s1 * CLIP_SAMPLE_RATE as f32).round() as usize).min(self.clip_ring.len());
                if aud_end > aud_start {
                    let audio_slice: Vec<i16> = self.clip_ring.iter().skip(aud_start).take(aud_end - aud_start).copied().collect();
                    let mut offset = 0usize;
                    while offset < audio_slice.len() {
                        let end = (offset + CLIP_FRAME_SAMPLES).min(audio_slice.len());
                        let ts = ((offset as i64) * 10_000_000) / (CLIP_SAMPLE_RATE as i64);
                        let _ = writer.write_audio_pcm(&audio_slice[offset..end], ts);
                        offset = end;
                    }
                }
                writer.finalize()?;
                let bytes = fs::metadata(path_mp4).map(|m| m.len()).unwrap_or(0);
                return Ok(SavedRecording {
                    path: path_mp4.to_path_buf(),
                    label: format!("Clipe MP4 ({:.1}s)", span_secs),
                    duration_secs: span_secs,
                    bytes,
                });
            }
        }
        self.save_clip_wav_range(path_wav, s0, s1)
    }

    fn save_clip_wav_range(&self, path: &Path, start_secs: f32, end_secs: f32) -> Result<SavedRecording, String> {
        if self.clip_ring.is_empty() {
            return Err("Buffer de clipes ainda vazio (ative o buffer ou aguarde áudio na chamada).".to_string());
        }
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let total = self.clip_ring.len();
        let skip_n = ((start_secs.max(0.0) * CLIP_SAMPLE_RATE as f32).round() as usize).min(total.saturating_sub(1));
        let end_n = ((end_secs.max(start_secs + 0.5) * CLIP_SAMPLE_RATE as f32).round() as usize).min(total);
        let take_n = end_n.saturating_sub(skip_n).max(1);

        let file = File::create(path).map_err(|e| format!("Falha ao salvar arquivo do clipe: {e}"))?;
        let mut w = BufWriter::new(file);
        let data_bytes = (take_n * 2) as u32;
        write_wav_header(&mut w, CLIP_SAMPLE_RATE as u32, data_bytes)
            .map_err(|e| format!("Falha ao escrever cabeçalho do clipe: {e}"))?;
        for &s in self.clip_ring.iter().skip(skip_n).take(take_n) {
            w.write_all(&s.to_le_bytes())
                .map_err(|e| format!("Falha ao gravar áudio do clipe: {e}"))?;
        }
        w.flush().map_err(|e| format!("Falha ao finalizar clipe: {e}"))?;
        let secs = take_n as f32 / CLIP_SAMPLE_RATE as f32;
        let bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        Ok(SavedRecording {
            path: path.to_path_buf(),
            label: format!("Clipe de áudio ({:.1}s)", secs),
            duration_secs: secs,
            bytes,
        })
    }

    fn process_available_frames(&mut self, pad_silence: bool) {
        if !self.is_active() && !self.clips_enabled {
            return;
        }
        let mut mixed = [0i16; CLIP_FRAME_SAMPLES];
        let mut processed = 0usize;
        while (self.remote_q.len() >= CLIP_FRAME_SAMPLES || self.mic_q.len() >= CLIP_FRAME_SAMPLES)
            && processed < 16
        {
            self.mix_next_frame(&mut mixed);
            self.commit_frame(&mixed);
            processed += 1;
            self.last_step = Instant::now();
        }
        if pad_silence && processed == 0 && self.last_step.elapsed() >= Duration::from_millis(20) {
            if !self.remote_q.is_empty() || !self.mic_q.is_empty() || self.is_active() {
                self.mix_next_frame(&mut mixed);
                self.commit_frame(&mixed);
                self.last_step = Instant::now();
            }
        }
    }

    fn mix_next_frame(&mut self, out: &mut [i16; CLIP_FRAME_SAMPLES]) {
        let mut peak: i32 = 0;
        for slot in out.iter_mut() {
            let r = self.remote_q.pop_front();
            let m = self.mic_q.pop_front();
            let val = match (r, m) {
                (Some(rv), Some(mv)) => {
                    let sum = (rv as f32 / 32768.0) + (mv as f32 / 32768.0);
                    (sum.tanh() * 32767.0).round() as i16
                }
                (Some(rv), None) => rv,
                (None, Some(mv)) => mv,
                (None, None) => 0,
            };
            let abs_v = (val as i32).abs();
            if abs_v > peak {
                peak = abs_v;
            }
            *slot = val;
        }
        let milli = ((peak * 1000) / 32768).clamp(0, 1000) as u32;
        self.peak_level_milli.store(milli, Ordering::Relaxed);
    }

    fn commit_frame(&mut self, samples: &[i16; CLIP_FRAME_SAMPLES]) {
        if let Some(ref mut mp4) = self.active_mp4 {
            if mp4.pending_audio.len() + samples.len() > CLIP_SAMPLE_RATE * 2 {
                let drop_n = (mp4.pending_audio.len() + samples.len()) - CLIP_SAMPLE_RATE * 2;
                mp4.pending_audio.drain(..drop_n);
            }
            mp4.pending_audio.extend(samples);
            Self::flush_pending_mp4_audio(mp4);
            self.rec_samples
                .store(mp4.audio_samples_written, Ordering::Relaxed);
        }
        if let Some(ref mut rec) = self.active_wav {
            for &s in samples {
                if rec.writer.write_all(&s.to_le_bytes()).is_ok() {
                    rec.samples_written = rec.samples_written.saturating_add(1);
                }
            }
            self.rec_samples.store(rec.samples_written, Ordering::Relaxed);
            self.rec_bytes
                .store(44 + rec.samples_written.saturating_mul(2), Ordering::Relaxed);
        }
        if self.clips_enabled {
            for &s in samples {
                if self.clip_ring.len() >= CLIP_MAX_SAMPLES {
                    self.clip_ring.pop_front();
                }
                self.clip_ring.push_back(s);
            }
            self.clip_buffered_samples
                .store(self.clip_ring.len() as u64, Ordering::Relaxed);
        }
    }
}

fn resize_rgba_nearest(rgba: &[u8], src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Vec<u8> {
    let sw = src_w.max(1) as usize;
    let sh = src_h.max(1) as usize;
    let dw = dst_w.max(2) as usize;
    let dh = dst_h.max(2) as usize;
    let mut out = vec![0u8; dw * dh * 4];
    for y in 0..dh {
        let sy = (y * sh) / dh;
        let srow = sy * sw * 4;
        let drow = y * dw * 4;
        for x in 0..dw {
            let sx = (x * sw) / dw;
            let si = srow + sx * 4;
            let di = drow + x * 4;
            if si + 3 < rgba.len() {
                out[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
            }
        }
    }
    out
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        '-' => [0b00000, 0b00000, 0b00000, 0b01110, 0b00000, 0b00000, 0b00000],
        _ => [0; 7],
    }
}

fn stamp_watermark_rgba(rgba: &mut [u8], w: u32, h: u32) {
    let text = "GO LIVE - LITE";
    let scale = 2usize;
    let char_adv = 6 * scale;
    let box_w = text.len() * char_adv + 12;
    let box_h = 7 * scale + 10;
    if (w as usize) <= box_w + 12 || (h as usize) <= box_h + 12 {
        return;
    }
    let x0 = (w as usize) - box_w - 10;
    let y0 = (h as usize) - box_h - 10;
    for py in y0..(y0 + box_h) {
        for px in x0..(x0 + box_w) {
            let i = (py * w as usize + px) * 4;
            if i + 3 < rgba.len() {
                rgba[i] = ((rgba[i] as u16 * 120) / 255) as u8;
                rgba[i + 1] = ((rgba[i + 1] as u16 * 120) / 255) as u8;
                rgba[i + 2] = ((rgba[i + 2] as u16 * 120) / 255) as u8;
            }
        }
    }
    for (ci, ch) in text.chars().enumerate() {
        let g = glyph_5x7(ch);
        let gx0 = x0 + 6 + ci * char_adv;
        let gy0 = y0 + 5;
        for (ry, &bits) in g.iter().enumerate() {
            for rx in 0..5 {
                if (bits & (1 << (4 - rx))) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = gx0 + rx * scale + sx;
                            let py = gy0 + ry * scale + sy;
                            let i = (py * w as usize + px) * 4;
                            if i + 3 < rgba.len() {
                                rgba[i] = 235;
                                rgba[i + 1] = 240;
                                rgba[i + 2] = 245;
                            }
                        }
                    }
                }
            }
        }
    }
}

pub struct RecordingModState {
    pub open: bool,
    pub selected_target_peer: Option<String>,
    pub selected_target_label: String,
    pub selected_channel: String,
    pub include_my_mic: bool,
    pub active_tile_id: Option<String>,
    pub clip_tile_id: Option<String>,
    pub active_recorders: Vec<ActiveRecorderBadge>,
    pub saved: Vec<SavedRecording>,
    pub status_msg: Option<String>,
    pub error_msg: Option<String>,
    recording_active: Arc<AtomicBool>,
    video_tap_active: Arc<AtomicBool>,
    rec_samples: Arc<AtomicU64>,
    rec_bytes: Arc<AtomicU64>,
    pub clip_buffered_samples: Arc<AtomicU64>,
    peak_level_milli: Arc<AtomicU32>,
    watermark_clips: Arc<AtomicBool>,
    pub trim_start_s: f32,
    pub trim_end_s: f32,
    pub preview_first_tex: Option<egui::TextureHandle>,
    pub preview_last_tex: Option<egui::TextureHandle>,
    pub preview_pending: Option<(Option<Vec<u8>>, Option<Vec<u8>>, f32)>,
    pub preview_duration: f32,
    active_target_peer: Option<String>,
    active_channel: String,
    started_at: Option<Instant>,
    last_notice_sent: Instant,
    last_video_push_at: std::sync::Mutex<Instant>,
    worker_cmd_tx: Option<mpsc::Sender<RecorderCmd>>,
    worker_evt_rx: Option<mpsc::Receiver<RecorderEvent>>,
    worker_join: Option<JoinHandle<()>>,
    remote_tap_tx: Option<mpsc::SyncSender<Vec<i16>>>,
    mic_tap_tx: Option<mpsc::SyncSender<Vec<i16>>>,
    video_tap_tx: Option<mpsc::SyncSender<VideoFrameInput>>,
    attached_remote: bool,
    attached_mic: bool,
    attached_target: Option<String>,
    worker_clips_enabled: bool,
}

impl RecordingModState {
    pub fn new() -> Self {
        Self {
            open: false,
            selected_target_peer: None,
            selected_target_label: "Áudio geral da chamada".to_string(),
            selected_channel: "audio".to_string(),
            include_my_mic: true,
            active_tile_id: None,
            clip_tile_id: None,
            active_recorders: Vec::new(),
            saved: Vec::new(),
            status_msg: None,
            error_msg: None,
            recording_active: Arc::new(AtomicBool::new(false)),
            video_tap_active: Arc::new(AtomicBool::new(false)),
            rec_samples: Arc::new(AtomicU64::new(0)),
            rec_bytes: Arc::new(AtomicU64::new(0)),
            clip_buffered_samples: Arc::new(AtomicU64::new(0)),
            peak_level_milli: Arc::new(AtomicU32::new(0)),
            watermark_clips: Arc::new(AtomicBool::new(true)),
            trim_start_s: 0.0,
            trim_end_s: 30.0,
            preview_first_tex: None,
            preview_last_tex: None,
            preview_pending: None,
            preview_duration: 0.0,
            active_target_peer: None,
            active_channel: "audio".to_string(),
            started_at: None,
            last_notice_sent: Instant::now(),
            last_video_push_at: std::sync::Mutex::new(
                Instant::now() - Duration::from_secs(1),
            ),
            worker_cmd_tx: None,
            worker_evt_rx: None,
            worker_join: None,
            remote_tap_tx: None,
            mic_tap_tx: None,
            video_tap_tx: None,
            attached_remote: false,
            attached_mic: false,
            attached_target: None,
            worker_clips_enabled: false,
        }
    }

    pub fn is_recording(&self) -> bool {
        self.started_at.is_some() || self.recording_active.load(Ordering::Relaxed)
    }

    pub fn is_recording_tile(&self, tile_id: &str) -> bool {
        self.is_recording() && self.active_tile_id.as_deref() == Some(tile_id)
    }

    pub fn wants_video_for(&self, tile_id: &str) -> bool {
        if !self.video_tap_active.load(Ordering::Relaxed) {
            return false;
        }
        if self.is_recording() {
            if let Some(ref tid) = self.active_tile_id {
                return tid == tile_id;
            }
        }
        self.clip_tile_id.as_deref() == Some(tile_id)
    }

    pub fn push_video_frame_rgba(&self, tile_id: &str, width: u32, height: u32, rgba: &[u8]) {
        if !self.wants_video_for(tile_id) {
            return;
        }
        let Some(ref vtx) = self.video_tap_tx else {
            return;
        };
        let min_interval = if self.is_recording_tile(tile_id) {
            Duration::from_millis(30) // ~30 fps
        } else {
            Duration::from_millis(65) // ~15 fps para clipes
        };
        if let Ok(mut last) = self.last_video_push_at.try_lock() {
            if last.elapsed() < min_interval {
                return;
            }
            *last = Instant::now();
        } else {
            return;
        }
        let (max_w, max_h) = if self.is_recording_tile(tile_id) {
            (1280, 720)
        } else {
            (854, 480)
        };
        let (tw, th) = fit_even_dimensions(width, height, max_w, max_h);
        let buf = if tw == width && th == height {
            let expected = (width as usize) * (height as usize) * 4;
            rgba[..expected.min(rgba.len())].to_vec()
        } else {
            resize_rgba_nearest(rgba, width, height, tw, th)
        };
        let _ = vtx.try_send(VideoFrameInput {
            width: tw,
            height: th,
            rgba: buf,
        });
    }

    pub fn push_video_frame_color32(
        &self,
        tile_id: &str,
        width: u32,
        height: u32,
        pixels: &[egui::Color32],
    ) {
        if !self.wants_video_for(tile_id) || width == 0 || height == 0 {
            return;
        }
        let Some(ref vtx) = self.video_tap_tx else {
            return;
        };
        let min_interval = if self.is_recording_tile(tile_id) {
            Duration::from_millis(30)
        } else {
            Duration::from_millis(65)
        };
        if let Ok(mut last) = self.last_video_push_at.try_lock() {
            if last.elapsed() < min_interval {
                return;
            }
            *last = Instant::now();
        } else {
            return;
        }
        let (max_w, max_h) = if self.is_recording_tile(tile_id) {
            (1280, 720)
        } else {
            (854, 480)
        };
        let (dw, dh) = fit_even_dimensions(width, height, max_w, max_h);
        let sw = width as usize;
        let sh = height as usize;
        let dw_u = dw as usize;
        let dh_u = dh as usize;
        let mut rgba = Vec::with_capacity(dw_u * dh_u * 4);
        for y in 0..dh_u {
            let sy = (y * sh) / dh_u;
            let row = sy * sw;
            for x in 0..dw_u {
                let sx = (x * sw) / dw_u;
                let px = pixels.get(row + sx).copied().unwrap_or(egui::Color32::BLACK);
                rgba.push(px.r());
                rgba.push(px.g());
                rgba.push(px.b());
                rgba.push(255);
            }
        }
        let _ = vtx.try_send(VideoFrameInput {
            width: dw,
            height: dh,
            rgba,
        });
    }

    pub fn active_duration_secs(&self) -> u64 {
        if let Some(t) = self.started_at {
            t.elapsed().as_secs()
        } else {
            let samples = self.rec_samples.load(Ordering::Relaxed);
            samples / CLIP_SAMPLE_RATE as u64
        }
    }

    pub fn active_written_bytes(&self) -> u64 {
        self.rec_bytes.load(Ordering::Relaxed)
    }

    pub fn clip_buffer_secs(&self) -> f32 {
        self.clip_buffered_samples.load(Ordering::Relaxed) as f32 / CLIP_SAMPLE_RATE as f32
    }

    pub fn peak_level_ratio(&self) -> f32 {
        (self.peak_level_milli.load(Ordering::Relaxed) as f32 / 1000.0).clamp(0.0, 1.0)
    }

    pub fn active_target_peer(&self) -> Option<(String, String)> {
        if !self.is_recording() {
            return None;
        }
        self.active_target_peer
            .clone()
            .map(|p| (p, self.active_channel.clone()))
    }

    pub fn handle_notice(&mut self, from: String, name: Option<String>, channel: String, on: bool) {
        self.active_recorders
            .retain(|r| !(r.peer_id == from && r.channel == channel));
        if on {
            self.active_recorders.push(ActiveRecorderBadge {
                peer_id: from,
                name: name.unwrap_or_else(|| "Alguém".to_string()),
                channel,
                updated_at: Instant::now(),
            });
        }
    }

    fn ensure_worker(&mut self) {
        if self.worker_cmd_tx.is_some() {
            return;
        }
        let (cmd_tx, cmd_rx) = mpsc::channel::<RecorderCmd>();
        let (evt_tx, evt_rx) = mpsc::channel::<RecorderEvent>();
        let (remote_tx, remote_rx) = mpsc::sync_channel::<Vec<i16>>(64);
        let (mic_tx, mic_rx) = mpsc::sync_channel::<Vec<i16>>(64);
        let (video_tx, video_rx) = mpsc::sync_channel::<VideoFrameInput>(8);

        let recording_active = self.recording_active.clone();
        let rec_samples = self.rec_samples.clone();
        let rec_bytes = self.rec_bytes.clone();
        let clip_buffered_samples = self.clip_buffered_samples.clone();
        let peak_level_milli = self.peak_level_milli.clone();
        let watermark_clips = self.watermark_clips.clone();

        let join = std::thread::Builder::new()
            .name("golive-recorder".into())
            .spawn(move || {
                let mut core = RecorderCore::new(
                    recording_active,
                    rec_samples,
                    rec_bytes,
                    clip_buffered_samples,
                    peak_level_milli,
                    watermark_clips,
                );
                loop {
                    while let Ok(chunk) = remote_rx.try_recv() {
                        core.push_remote_chunk(&chunk);
                    }
                    while let Ok(chunk) = mic_rx.try_recv() {
                        core.push_mic_chunk(&chunk);
                    }
                    while let Ok(vf) = video_rx.try_recv() {
                        if let Some(err) = core.push_video_frame(vf) {
                            let _ = evt_tx.send(RecorderEvent::Error(err));
                        }
                    }

                    let mut should_exit = false;
                    while let Ok(cmd) = cmd_rx.try_recv() {
                        match cmd {
                            RecorderCmd::StartRec {
                                path,
                                label,
                                expect_video,
                            } => {
                                if let Err(e) = core.start_recording(path, label, expect_video) {
                                    let _ = evt_tx.send(RecorderEvent::Error(e));
                                }
                            }
                            RecorderCmd::StopRec => match core.stop_recording() {
                                Ok(Some(item)) => {
                                    let _ = evt_tx.send(RecorderEvent::Saved {
                                        item,
                                        msg: "Gravação salva em Videos/Go Live Lite!".to_string(),
                                    });
                                }
                                Ok(None) => {}
                                Err(e) => {
                                    let _ = evt_tx.send(RecorderEvent::Error(e));
                                }
                            },
                            RecorderCmd::SetClipsEnabled(on) => {
                                core.set_clips_enabled(on);
                            }
                            RecorderCmd::SaveClip {
                                path_mp4,
                                path_wav,
                                seconds,
                            } => match core.save_clip(&path_mp4, &path_wav, seconds) {
                                Ok(item) => {
                                    let msg = format!(
                                        "Clipe salvo ({:.1}s) em Videos/Go Live Lite!",
                                        item.duration_secs
                                    );
                                    let _ = evt_tx.send(RecorderEvent::Saved { item, msg });
                                }
                                Err(e) => {
                                    let _ = evt_tx.send(RecorderEvent::Error(e));
                                }
                            },
                            RecorderCmd::SaveClipRange {
                                path_mp4,
                                path_wav,
                                start_secs,
                                end_secs,
                            } => match core.save_clip_range(&path_mp4, &path_wav, start_secs, end_secs) {
                                Ok(item) => {
                                    let msg = format!(
                                        "Clipe cortado ({:.1}s) salvo em Videos/Go Live Lite!",
                                        item.duration_secs
                                    );
                                    let _ = evt_tx.send(RecorderEvent::Saved { item, msg });
                                }
                                Err(e) => {
                                    let _ = evt_tx.send(RecorderEvent::Error(e));
                                }
                            },
                            RecorderCmd::RequestPreview => {
                                let first_jpeg = core.video_clip_ring.front().map(|f| f.jpeg.clone());
                                let last_jpeg = core.video_clip_ring.back().map(|f| f.jpeg.clone());
                                let duration_secs = core.clip_ring.len() as f32 / CLIP_SAMPLE_RATE as f32;
                                let _ = evt_tx.send(RecorderEvent::PreviewReady {
                                    first_jpeg,
                                    last_jpeg,
                                    duration_secs,
                                });
                            }
                            RecorderCmd::Shutdown => {
                                if let Ok(Some(item)) = core.stop_recording() {
                                    let _ = evt_tx.send(RecorderEvent::Saved {
                                        item,
                                        msg: "Gravação salva em Videos/Go Live Lite!".to_string(),
                                    });
                                }
                                core.set_clips_enabled(false);
                                should_exit = true;
                            }
                        }
                    }

                    if should_exit {
                        break;
                    }

                    core.process_available_frames(true);
                    std::thread::sleep(Duration::from_millis(12));
                }
            })
            .ok();

        self.worker_cmd_tx = Some(cmd_tx);
        self.worker_evt_rx = Some(evt_rx);
        self.worker_join = join;
        self.remote_tap_tx = Some(remote_tx);
        self.mic_tap_tx = Some(mic_tx);
        self.video_tap_tx = Some(video_tx);
        self.worker_clips_enabled = false;
    }

    fn drain_worker_events(&mut self) {
        let Some(ref rx) = self.worker_evt_rx else {
            return;
        };
        while let Ok(ev) = rx.try_recv() {
            match ev {
                RecorderEvent::Saved { item, msg } => {
                    self.saved.insert(0, item);
                    self.error_msg = None;
                    self.status_msg = Some(msg);
                }
                RecorderEvent::PreviewReady { first_jpeg, last_jpeg, duration_secs } => {
                    self.preview_pending = Some((first_jpeg, last_jpeg, duration_secs));
                }
                RecorderEvent::Error(e) => {
                    self.error_msg = Some(e);
                }
            }
        }
    }

    pub fn start(
        &mut self,
        label: String,
        target_peer_id: Option<String>,
        channel: String,
        protected: bool,
        allowed: bool,
    ) -> Option<Value> {
        self.start_internal(None, label, target_peer_id, channel, protected, allowed)
    }

    pub fn start_tile_recording(
        &mut self,
        tile_id: String,
        label: String,
        target_peer_id: Option<String>,
        channel: String,
        protected: bool,
        allowed: bool,
    ) -> Option<Value> {
        self.start_internal(
            Some(tile_id),
            label,
            target_peer_id,
            channel,
            protected,
            allowed,
        )
    }

    fn start_internal(
        &mut self,
        tile_id: Option<String>,
        label: String,
        target_peer_id: Option<String>,
        channel: String,
        protected: bool,
        allowed: bool,
    ) -> Option<Value> {
        if protected {
            self.error_msg = Some("Gravação bloqueada: sala com proteção anti-captura.".to_string());
            return None;
        }
        if !allowed {
            self.error_msg = Some("Permissão de gravação desativada nesta sala.".to_string());
            return None;
        }
        if self.is_recording() {
            return None;
        }
        let dir = recordings_dir();
        if let Err(e) = fs::create_dir_all(&dir) {
            self.error_msg = Some(format!("Falha ao criar pasta de gravações: {e}"));
            return None;
        }
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let expect_video = tile_id.is_some();
        let path = if expect_video {
            dir.join(format!("GoLive-Video-{ts}.mp4"))
        } else {
            dir.join(format!("GoLive-Rec-{ts}.wav"))
        };

        self.ensure_worker();
        if let Some(ref tx) = self.worker_cmd_tx {
            let _ = tx.send(RecorderCmd::StartRec {
                path,
                label,
                expect_video,
            });
        }

        let notice = target_peer_id.as_ref().map(|to| {
            json!({
                "type": "recording-notice",
                "to": to,
                "channel": channel,
                "on": true,
            })
        });

        self.active_tile_id = tile_id;
        self.active_target_peer = target_peer_id;
        self.active_channel = channel;
        self.started_at = Some(Instant::now());
        self.last_notice_sent = Instant::now();
        self.recording_active.store(true, Ordering::Release);
        self.video_tap_active
            .store(expect_video || self.worker_clips_enabled, Ordering::Release);
        self.error_msg = None;
        self.status_msg = Some(if expect_video {
            "Gravando vídeo MP4 (H.264 + AAC)...".to_string()
        } else {
            "Gravação de áudio iniciada (48 kHz)...".to_string()
        });
        notice
    }

    pub fn stop(&mut self) -> Option<Value> {
        if !self.is_recording() {
            return None;
        }
        self.started_at = None;
        self.active_tile_id = None;
        self.recording_active.store(false, Ordering::Release);
        self.video_tap_active
            .store(self.worker_clips_enabled, Ordering::Release);
        if let Some(ref tx) = self.worker_cmd_tx {
            let _ = tx.send(RecorderCmd::StopRec);
        }
        let target = self.active_target_peer.take();
        let ch = std::mem::replace(&mut self.active_channel, "audio".to_string());
        target.map(|to| {
            json!({
                "type": "recording-notice",
                "to": to,
                "channel": ch,
                "on": false,
            })
        })
    }

    pub fn save_instant_clip(&mut self, allowed: bool, protected: bool) {
        self.save_instant_clip_secs(CLIP_MAX_SECONDS, allowed, protected);
    }

    pub fn save_tile_clip(
        &mut self,
        tile_id: &str,
        seconds: usize,
        allowed: bool,
        protected: bool,
    ) {
        self.clip_tile_id = Some(tile_id.to_string());
        self.save_instant_clip_secs(seconds, allowed, protected);
    }

    pub fn save_instant_clip_secs(&mut self, seconds: usize, allowed: bool, protected: bool) {
        if protected || !allowed {
            self.error_msg = Some("Clipes desativados pelas permissões/proteção da sala.".to_string());
            return;
        }
        if self.clip_buffered_samples.load(Ordering::Relaxed) == 0 {
            self.error_msg = Some(
                "Buffer de clipes ainda vazio (aguarde alguns segundos de áudio/vídeo na sala)."
                    .to_string(),
            );
            return;
        }
        let dir = recordings_dir();
        let _ = fs::create_dir_all(&dir);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let path_mp4 = dir.join(format!("GoLive-Clip-{ts}.mp4"));
        let path_wav = dir.join(format!("GoLive-Clip-{ts}.wav"));
        if let Some(ref tx) = self.worker_cmd_tx {
            let _ = tx.send(RecorderCmd::SaveClip {
                path_mp4,
                path_wav,
                seconds,
            });
            self.error_msg = None;
            self.status_msg = Some("Gerando arquivo do clipe...".to_string());
        }
    }

    pub fn set_watermark_clips(&self, on: bool) {
        self.watermark_clips.store(on, Ordering::Relaxed);
    }

    pub fn request_clip_preview(&self) {
        if let Some(ref tx) = self.worker_cmd_tx {
            let _ = tx.send(RecorderCmd::RequestPreview);
        }
    }

    pub fn save_instant_clip_range(&mut self, start_secs: f32, end_secs: f32, allowed: bool, protected: bool) {
        if protected || !allowed {
            self.error_msg = Some("Clipes desativados pelas permissões/proteção da sala.".to_string());
            return;
        }
        if self.clip_buffered_samples.load(Ordering::Relaxed) == 0 {
            self.error_msg = Some("Buffer de clipes ainda vazio.".to_string());
            return;
        }
        let dir = recordings_dir();
        let _ = fs::create_dir_all(&dir);
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let path_mp4 = dir.join(format!("GoLive-ClipTrim-{ts}.mp4"));
        let path_wav = dir.join(format!("GoLive-ClipTrim-{ts}.wav"));
        if let Some(ref tx) = self.worker_cmd_tx {
            let _ = tx.send(RecorderCmd::SaveClipRange {
                path_mp4,
                path_wav,
                start_secs,
                end_secs,
            });
            self.error_msg = None;
            self.status_msg = Some("Gerando trecho cortado do clipe...".to_string());
        }
    }

    pub fn sync_taps(
        &mut self,
        mixer: &AudioMixer,
        mic: &MicCapture,
        in_room: bool,
        clips_enabled: bool,
        protected: bool,
        allowed_clips: bool,
    ) {
        let clips_active = in_room && !protected && clips_enabled && allowed_clips;
        let rec_active = in_room && !protected && self.is_recording();
        let want_worker = rec_active || clips_active;

        if !want_worker {
            self.video_tap_active.store(false, Ordering::Release);
            if self.attached_remote {
                mixer.set_recording_tap(None, None);
                self.attached_remote = false;
                self.attached_target = None;
            }
            if self.attached_mic {
                mic.set_recording_tap(None);
                self.attached_mic = false;
            }
            if self.worker_cmd_tx.is_some() {
                if let Some(tx) = self.worker_cmd_tx.take() {
                    let _ = tx.send(RecorderCmd::Shutdown);
                }
                if let Some(j) = self.worker_join.take() {
                    let _ = j.join();
                }
                self.drain_worker_events();
                self.worker_evt_rx = None;
                self.remote_tap_tx = None;
                self.mic_tap_tx = None;
                self.video_tap_tx = None;
                self.worker_clips_enabled = false;
                self.clip_buffered_samples.store(0, Ordering::Relaxed);
                self.peak_level_milli.store(0, Ordering::Relaxed);
            }
            return;
        }

        self.ensure_worker();
        if self.worker_clips_enabled != clips_active {
            if let Some(ref tx) = self.worker_cmd_tx {
                let _ = tx.send(RecorderCmd::SetClipsEnabled(clips_active));
            }
            self.worker_clips_enabled = clips_active;
        }

        let want_video = (rec_active && self.active_tile_id.is_some()) || clips_active;
        self.video_tap_active.store(want_video, Ordering::Release);

        let desired_target = if rec_active {
            self.active_target_peer.clone()
        } else {
            None
        };
        if !self.attached_remote || self.attached_target != desired_target {
            if let Some(ref rtx) = self.remote_tap_tx {
                mixer.set_recording_tap(Some(rtx.clone()), desired_target.clone());
                self.attached_remote = true;
                self.attached_target = desired_target;
            }
        }

        let want_mic = self.include_my_mic && want_worker;
        if want_mic && !self.attached_mic {
            if let Some(ref mtx) = self.mic_tap_tx {
                mic.set_recording_tap(Some(mtx.clone()));
                self.attached_mic = true;
            }
        } else if !want_mic && self.attached_mic {
            mic.set_recording_tap(None);
            self.attached_mic = false;
        }
    }

    pub fn shutdown(&mut self, mixer: &AudioMixer, mic: &MicCapture) {
        self.started_at = None;
        self.active_tile_id = None;
        self.clip_tile_id = None;
        self.recording_active.store(false, Ordering::Release);
        self.video_tap_active.store(false, Ordering::Release);
        self.sync_taps(mixer, mic, false, false, false, false);
    }

    pub fn tick(&mut self, clips_enabled: bool, protected: bool, allowed: bool) -> Vec<Value> {
        let mut out = Vec::new();
        self.drain_worker_events();
        self.active_recorders
            .retain(|r| r.updated_at.elapsed() < Duration::from_secs(40));

        if !clips_enabled && self.worker_clips_enabled {
            if let Some(ref tx) = self.worker_cmd_tx {
                let _ = tx.send(RecorderCmd::SetClipsEnabled(false));
            }
            self.worker_clips_enabled = false;
            self.clip_buffered_samples.store(0, Ordering::Relaxed);
        }

        if self.is_recording() && (protected || !allowed) {
            if let Some(msg) = self.stop() {
                out.push(msg);
            }
            return out;
        }

        if self.is_recording() {
            if let Some(ref to) = self.active_target_peer {
                if self.last_notice_sent.elapsed() >= Duration::from_secs(15) {
                    self.last_notice_sent = Instant::now();
                    out.push(json!({
                        "type": "recording-notice",
                        "to": to,
                        "channel": self.active_channel,
                        "on": true,
                    }));
                }
            }
        }

        out
    }
}

pub fn recordings_dir() -> PathBuf {
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let p = PathBuf::from(profile).join("Videos").join("Go Live Lite");
        return p;
    }
    std::env::temp_dir().join("GoLiveLiteRecordings")
}

fn write_wav_header<W: Write>(w: &mut W, sample_rate: u32, data_bytes: u32) -> std::io::Result<()> {
    let chunk_size = 36u32.saturating_add(data_bytes);
    let byte_rate = sample_rate * 2;
    w.write_all(b"RIFF")?;
    w.write_all(&chunk_size.to_le_bytes())?;
    w.write_all(b"WAVE")?;
    w.write_all(b"fmt ")?;
    w.write_all(&16u32.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?;
    w.write_all(&1u16.to_le_bytes())?;
    w.write_all(&sample_rate.to_le_bytes())?;
    w.write_all(&byte_rate.to_le_bytes())?;
    w.write_all(&2u16.to_le_bytes())?;
    w.write_all(&16u16.to_le_bytes())?;
    w.write_all(b"data")?;
    w.write_all(&data_bytes.to_le_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};
    use std::sync::Arc;

    use super::{RecorderCore, RecordingModState, VideoFrameInput, CLIP_FRAME_SAMPLES};

    #[test]
    fn disabled_clip_buffer_uses_zero_capacity() {
        let mut core = RecorderCore::new(
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU32::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        core.set_clips_enabled(false);
        core.push_remote_chunk(&[100i16; 1024]);
        core.process_available_frames(false);
        assert_eq!(core.clip_ring.len(), 0);
        assert_eq!(core.clip_ring.capacity(), 0);
        assert_eq!(core.video_clip_ring.capacity(), 0);

        core.set_clips_enabled(true);
        core.push_remote_chunk(&[250i16; CLIP_FRAME_SAMPLES]);
        core.process_available_frames(false);
        assert_eq!(core.clip_ring.len(), CLIP_FRAME_SAMPLES);

        core.set_clips_enabled(false);
        assert_eq!(core.clip_ring.len(), 0);
        assert_eq!(core.clip_ring.capacity(), 0);
        assert_eq!(core.video_clip_ring.capacity(), 0);
    }

    #[test]
    fn respects_capture_protection_flag() {
        let mut st = RecordingModState::new();
        let notice = st.start("Teste".into(), None, "audio".into(), true, true);
        assert!(notice.is_none());
        assert!(!st.is_recording());
    }

    #[test]
    fn mixes_real_pcm_into_wav_and_clip_files() {
        let tmp = std::env::temp_dir().join(format!(
            "golive_rec_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(1)
        ));
        let _ = std::fs::create_dir_all(&tmp);
        let rec_path = tmp.join("test_rec.wav");
        let clip_path = tmp.join("test_clip.wav");

        let mut core = RecorderCore::new(
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU32::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        core.set_clips_enabled(true);
        core.start_recording(rec_path.clone(), "Teste real".into(), false)
            .expect("start_wav");

        core.push_remote_chunk(&[1200i16; CLIP_FRAME_SAMPLES]);
        core.push_mic_chunk(&[800i16; CLIP_FRAME_SAMPLES]);
        core.process_available_frames(false);

        let saved_rec = core.stop_recording().expect("stop ok").expect("saved");
        assert!(saved_rec.bytes > 44);
        let rec_bytes = std::fs::read(&rec_path).expect("read rec wav");
        assert_eq!(&rec_bytes[0..4], b"RIFF");
        assert_eq!(&rec_bytes[8..12], b"WAVE");
        let first_sample = i16::from_le_bytes([rec_bytes[44], rec_bytes[45]]);
        assert!(first_sample > 1000, "expected mixed sample > 1000, got {first_sample}");

        let saved_clip = core
            .save_clip(&tmp.join("unused_clip.mp4"), &clip_path, 5)
            .expect("save_clip wav");
        assert_eq!(saved_clip.bytes, rec_bytes.len() as u64);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn records_video_mp4_and_video_clip_mp4() {
        let tmp = std::env::temp_dir().join(format!(
            "golive_rec_mp4_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(1)
        ));
        let _ = std::fs::create_dir_all(&tmp);
        let rec_mp4 = tmp.join("rec.mp4");
        let clip_mp4 = tmp.join("clip.mp4");
        let clip_wav = tmp.join("clip.wav");

        let mut core = RecorderCore::new(
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU32::new(0)),
            Arc::new(AtomicBool::new(true)),
        );
        core.set_clips_enabled(true);
        core.start_recording(rec_mp4.clone(), "Tela MP4".into(), true)
            .expect("start_mp4");

        for _ in 0..5 {
            let err = core.push_video_frame(VideoFrameInput {
                width: 320,
                height: 180,
                rgba: vec![80u8; 320 * 180 * 4],
            });
            assert!(err.is_none(), "unexpected video push error: {:?}", err);
            core.push_remote_chunk(&[900i16; CLIP_FRAME_SAMPLES]);
            core.process_available_frames(false);
        }

        let saved = core.stop_recording().expect("stop ok").expect("saved mp4");
        assert!(saved.bytes > 512);
        let mp4_bytes = std::fs::read(&rec_mp4).expect("read rec mp4");
        assert_eq!(&mp4_bytes[4..8], b"ftyp");

        let saved_clip = core.save_clip(&clip_mp4, &clip_wav, 30).expect("save video clip");
        assert!(saved_clip.path.extension().and_then(|s| s.to_str()) == Some("mp4"));
        let clip_bytes = std::fs::read(&clip_mp4).expect("read clip mp4");
        assert_eq!(&clip_bytes[4..8], b"ftyp");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
