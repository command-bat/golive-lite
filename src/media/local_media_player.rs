//! Reproducao e transmissao de arquivos locais de video e musica (`mod_midia_sala`, slots `file1..file3`).
//! Usa exclusivamente Windows Media Foundation (`IMFSourceReader`) com zero dependencias extras,
//! decodificando video -> `MFVideoFormat_RGB32` (H.264 WebRTC + previa) e audio -> PCM 48 kHz estereo (Opus WebRTC + mixer local).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use windows::core::{HSTRING, PROPVARIANT};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaBuffer, IMFSample, IMFSourceReader, MFAudioFormat_PCM,
    MFCreateAttributes, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Audio,
    MFMediaType_Video, MFShutdown, MFStartup, MFVideoFormat_RGB32,
    MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE,
    MF_MT_SUBTYPE, MF_PD_DURATION, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ALL_STREAMS,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE, MFSTARTUP_NOSOCKET,
    MF_VERSION,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use crate::app::CapturedScreenTick;
use crate::media::audio_mixer::AudioMixer;
use crate::media::codecs::{H264VideoEncoder, OpusStereoAudioEncoder};
use crate::net::protocol::SharedFile;
use crate::net::webrtc::{AudioFanoutBus, VideoFanoutBus, WebRtcCommand};

fn fit_even_dimensions(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let sw = src_w.max(2);
    let sh = src_h.max(2);
    let scale = (max_w as f32 / sw as f32)
        .min(max_h as f32 / sh as f32)
        .min(1.0);
    let w = (((sw as f32 * scale).round() as u32) & !1).max(2);
    let h = (((sh as f32 * scale).round() as u32) & !1).max(2);
    (w, h)
}

pub const FILE_SLOTS: [&str; 3] = ["file1", "file2", "file3"];

pub fn is_audio_only_extension(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("mp3" | "wav" | "ogg" | "flac" | "m4a" | "aac" | "wma" | "opus")
    )
}

#[derive(Debug, Clone)]
pub struct LocalFileTrack {
    pub path: PathBuf,
    pub name: String,
    pub audio_only: bool,
}

#[derive(Debug, Clone)]
pub enum LocalFileCommand {
    TogglePlay,
    SetPlaying(bool),
    Seek(f64),
    Next,
    Previous,
    PlayAt(usize),
    SetControlMode(String),
}

#[derive(Debug, Clone)]
pub struct LocalFileSlotSnapshot {
    pub channel: String,
    pub name: String,
    pub mode: String,         // "video" | "music"
    pub control_mode: String, // "owner" | "anyone"
    pub playing: bool,
    pub position_seconds: f64,
    pub duration: f64,
    pub index: usize,
    pub count: usize,
    pub updated_at: u64,
}

impl LocalFileSlotSnapshot {
    pub fn to_shared_file(&self) -> SharedFile {
        SharedFile {
            channel: self.channel.clone(),
            name: self.name.clone(),
            mode: self.mode.clone(),
            control_mode: self.control_mode.clone(),
            playing: self.playing,
            position_seconds: self.position_seconds,
            duration: self.duration,
            index: self.index,
            count: self.count,
            updated_at: self.updated_at,
        }
    }
}

struct ActiveLocalFileSlot {
    channel: String,
    snapshot: Arc<Mutex<LocalFileSlotSnapshot>>,
    cmd_tx: std::sync::mpsc::Sender<LocalFileCommand>,
    stop_flag: Arc<AtomicBool>,
    join_handle: Option<std::thread::JoinHandle<()>>,
}

pub struct LocalMediaManager {
    slots: Vec<ActiveLocalFileSlot>,
    dirty: Arc<AtomicBool>,
}

impl LocalMediaManager {
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            dirty: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }

    pub fn snapshots(&self) -> Vec<LocalFileSlotSnapshot> {
        self.slots
            .iter()
            .filter_map(|s| s.snapshot.lock().ok().map(|g| g.clone()))
            .collect()
    }

    pub fn shared_files(&self) -> Vec<SharedFile> {
        self.snapshots()
            .into_iter()
            .map(|s| s.to_shared_file())
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn find_slot(&self, channel: &str) -> Option<LocalFileSlotSnapshot> {
        self.slots
            .iter()
            .find(|s| s.channel == channel)
            .and_then(|s| s.snapshot.lock().ok().map(|g| g.clone()))
    }

    pub fn send_command(&self, channel: &str, cmd: LocalFileCommand) -> bool {
        if let Some(s) = self.slots.iter().find(|s| s.channel == channel) {
            return s.cmd_tx.send(cmd).is_ok();
        }
        false
    }

    pub fn start_files(
        &mut self,
        paths: Vec<PathBuf>,
        mode: &str, // "video" | "music"
        control_mode: &str,
        peers: Vec<String>,
        webrtc_tx: &mpsc::UnboundedSender<WebRtcCommand>,
        video_bus: VideoFanoutBus,
        audio_bus: AudioFanoutBus,
        mixer: Arc<AudioMixer>,
        preview_mb: Arc<Mutex<std::collections::HashMap<String, CapturedScreenTick>>>,
        keyframe_flag: Option<Arc<AtomicBool>>,
        ctx: egui::Context,
    ) -> Result<String, String> {
        let tracks: Vec<LocalFileTrack> = paths
            .into_iter()
            .filter(|p| p.is_file())
            .map(|path| {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Midia local")
                    .to_string();
                let audio_only = is_audio_only_extension(&path);
                LocalFileTrack {
                    path,
                    name,
                    audio_only,
                }
            })
            .collect();
        if tracks.is_empty() {
            return Err("Nenhum arquivo valido selecionado.".to_string());
        }

        // Em modo "music", substitui qualquer slot "music" existente (igual ao site).
        let mode_norm = if mode == "music" { "music" } else { "video" }.to_string();
        if mode_norm == "music" {
            let existing_music: Vec<String> = self
                .slots
                .iter()
                .filter(|s| {
                    s.snapshot
                        .lock()
                        .ok()
                        .is_some_and(|g| g.mode == "music")
                })
                .map(|s| s.channel.clone())
                .collect();
            for ch in existing_music {
                self.stop_slot(&ch, webrtc_tx, &mixer, &preview_mb);
            }
        }

        let Some(slot) = FILE_SLOTS
            .iter()
            .find(|&&ch| !self.slots.iter().any(|s| s.channel == ch))
            .map(|&s| s.to_string())
        else {
            return Err("Limite de 3 arquivos locais simultaneos atingido.".to_string());
        };

        let first_name = tracks[0].name.clone();
        let count = tracks.len();
        let snap = Arc::new(Mutex::new(LocalFileSlotSnapshot {
            channel: slot.clone(),
            name: first_name,
            mode: mode_norm.clone(),
            control_mode: if control_mode == "anyone" {
                "anyone".to_string()
            } else {
                "owner".to_string()
            },
            playing: true,
            position_seconds: 0.0,
            duration: 0.0,
            index: 0,
            count,
            updated_at: crate::net::signaling::now_epoch_ms(),
        }));

        let _ = webrtc_tx.send(WebRtcCommand::StartChannel {
            channel: slot.clone(),
            peers,
            with_audio: true,
        });
        if mode_norm != "music" {
            let _ = webrtc_tx.send(WebRtcCommand::UpdateLocalStreamMeta {
                channel: slot.clone(),
                width: 1280,
                height: 720,
                target_fps: 24,
                target_bitrate_kbps: 2000,
                encoder_name: "MediaFoundation / OpenH264".to_string(),
                hardware: false,
            });
        }

        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<LocalFileCommand>();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_c = stop_flag.clone();
        let snap_c = snap.clone();
        let dirty_c = self.dirty.clone();
        let slot_c = slot.clone();
        let kf_flag = keyframe_flag.unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
        let mixer_c = mixer.clone();
        let preview_c = preview_mb.clone();
        let ctx_c = ctx.clone();

        let join_handle = std::thread::Builder::new()
            .name(format!("golive-file-{}", slot))
            .spawn(move || {
                run_local_file_worker(
                    slot_c,
                    tracks,
                    mode_norm,
                    snap_c,
                    dirty_c,
                    cmd_rx,
                    stop_c,
                    video_bus,
                    audio_bus,
                    mixer_c,
                    preview_c,
                    kf_flag,
                    ctx_c,
                );
            })
            .ok();

        self.slots.push(ActiveLocalFileSlot {
            channel: slot.clone(),
            snapshot: snap,
            cmd_tx,
            stop_flag,
            join_handle,
        });
        self.dirty.store(true, Ordering::Release);
        Ok(slot)
    }

    pub fn stop_slot(
        &mut self,
        channel: &str,
        webrtc_tx: &mpsc::UnboundedSender<WebRtcCommand>,
        mixer: &AudioMixer,
        preview_mb: &Arc<Mutex<std::collections::HashMap<String, CapturedScreenTick>>>,
    ) {
        let Some(pos) = self.slots.iter().position(|s| s.channel == channel) else {
            return;
        };
        let slot = self.slots.remove(pos);
        slot.stop_flag.store(true, Ordering::Release);
        let _ = webrtc_tx.send(WebRtcCommand::StopChannel {
            channel: slot.channel.clone(),
        });
        mixer.remove_source(&format!("local:{}", slot.channel));
        if let Ok(mut guard) = preview_mb.lock() {
            guard.remove(&slot.channel);
        }
        if let Some(h) = slot.join_handle {
            std::thread::Builder::new()
                .name(format!("golive-reap-{}", slot.channel))
                .spawn(move || {
                    let _ = h.join();
                })
                .ok();
        }
        self.dirty.store(true, Ordering::Release);
    }

    pub fn stop_all(
        &mut self,
        webrtc_tx: &mpsc::UnboundedSender<WebRtcCommand>,
        mixer: &AudioMixer,
        preview_mb: &Arc<Mutex<std::collections::HashMap<String, CapturedScreenTick>>>,
    ) {
        let channels: Vec<String> = self.slots.iter().map(|s| s.channel.clone()).collect();
        for ch in channels {
            self.stop_slot(&ch, webrtc_tx, mixer, preview_mb);
        }
    }
}

struct ComMfGuard {
    co_uninit: bool,
    mf_shutdown: bool,
}

impl ComMfGuard {
    fn enter() -> Result<Self, String> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let co_uninit = hr.0 == 0 || hr.0 == 1;
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }
            .map_err(|e| format!("MFStartup falhou: {e}"))?;
        Ok(Self {
            co_uninit,
            mf_shutdown: true,
        })
    }
}

impl Drop for ComMfGuard {
    fn drop(&mut self) {
        if self.mf_shutdown {
            unsafe {
                let _ = MFShutdown();
            }
        }
        if self.co_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct OpenedMedia {
    reader: IMFSourceReader,
    has_video: bool,
    has_audio: bool,
    vid_w: usize,
    vid_h: usize,
    vid_stride: i32,
    duration_s: f64,
}

fn open_source_reader(path: &Path, want_video: bool) -> Result<OpenedMedia, String> {
    unsafe {
        let mut attrs_opt: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs_opt, 2)
            .map_err(|e| format!("MFCreateAttributes falhou: {e}"))?;
        let attrs = attrs_opt.ok_or_else(|| "IMFAttributes nulo".to_string())?;
        let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
        if want_video {
            let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
        }

        let url = HSTRING::from(path.as_os_str());
        let reader = MFCreateSourceReaderFromURL(&url, &attrs)
            .map_err(|e| format!("Nao foi possivel abrir o arquivo: {e}"))?;

        let mut duration_s = 0.0;
        if let Ok(prop) = reader.GetPresentationAttribute(
            MF_SOURCE_READER_MEDIASOURCE.0 as u32,
            &MF_PD_DURATION,
        ) {
            let dur_100ns = i64::try_from(&prop)
                .ok()
                .or_else(|| u64::try_from(&prop).ok().map(|v| v as i64))
                .unwrap_or(0);
            if dur_100ns > 0 {
                duration_s = dur_100ns as f64 / 10_000_000.0;
            }
        }

        // Configurar fluxo de audio PCM 48 kHz estereo 16-bit
        let mut has_audio = false;
        if let Ok(atype) = MFCreateMediaType() {
            let _ = atype.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio);
            let _ = atype.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM);
            let _ = atype.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000);
            let _ = atype.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2);
            let _ = atype.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16);
            let _ = atype.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4);
            if reader
                .SetCurrentMediaType(
                    MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
                    None,
                    &atype,
                )
                .is_ok()
            {
                has_audio = true;
            }
        }

        // Configurar fluxo de video RGB32 (BGRA)
        let mut has_video = false;
        let mut vid_w = 640usize;
        let mut vid_h = 360usize;
        let mut vid_stride = 640i32 * 4;
        if want_video {
            if let Ok(vtype) = MFCreateMediaType() {
                let _ = vtype.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
                let _ = vtype.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
                if reader
                    .SetCurrentMediaType(
                        MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                        None,
                        &vtype,
                    )
                    .is_ok()
                {
                    if let Ok(cur) =
                        reader.GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
                    {
                        if let Ok(sz) = cur.GetUINT64(&MF_MT_FRAME_SIZE) {
                            vid_w = ((sz >> 32) as usize).max(2);
                            vid_h = ((sz & 0xFFFF_FFFF) as usize).max(2);
                        }
                        if let Ok(st) = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
                            let s = st as i32;
                            if s != 0 {
                                vid_stride = s;
                            } else {
                                vid_stride = (vid_w * 4) as i32;
                            }
                        } else {
                            vid_stride = (vid_w * 4) as i32;
                        }
                        has_video = true;
                    }
                }
            }
        }

        if !has_audio && !has_video {
            return Err("Arquivo nao possui faixa de audio nem video compativel.".to_string());
        }

        Ok(OpenedMedia {
            reader,
            has_video,
            has_audio,
            vid_w,
            vid_h,
            vid_stride,
            duration_s,
        })
    }
}

fn seek_reader_seconds(reader: &IMFSourceReader, seconds: f64) {
    let pos_100ns = (seconds.max(0.0) * 10_000_000.0).round() as i64;
    let prop = PROPVARIANT::from(pos_100ns);
    unsafe {
        let _ = reader.Flush(MF_SOURCE_READER_ALL_STREAMS.0 as u32);
        let _ = reader.SetCurrentPosition(&windows::core::GUID::zeroed(), &prop);
    }
}

fn render_audio_cover_frame(title: &str, w: usize, h: usize, tick: u32) -> (Vec<u8>, Vec<u8>) {
    let mut bgra = vec![0u8; w * h * 4];
    let mut rgba = vec![0u8; w * h * 4];
    let bar_h = 8usize;
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let pulse = 54.0 + (tick as f32 * 0.25).sin() * 6.0;
    for y in 0..h {
        let gy = ((y * 28) / h) as u8;
        for x in 0..w {
            let idx = (y * w + x) * 4;
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let (r, g, b) = if (dist - pulse).abs() < 3.0 || (dist < 18.0 && (dx.abs() < 4.0 || dy.abs() < 4.0)) {
                (16, 185, 129)
            } else if y > h - bar_h - 14 && y < h - 14 && (x % 16) < 8 && x > 48 && x < w - 48 {
                let wave = (((x as f32 * 0.1 + tick as f32 * 0.3).sin().abs()) * 140.0) as u8;
                (16, 120 + wave / 2, 100 + wave / 3)
            } else {
                (18, 22 + gy / 2, 32 + gy)
            };
            bgra[idx] = b;
            bgra[idx + 1] = g;
            bgra[idx + 2] = r;
            bgra[idx + 3] = 255;
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = 255;
        }
    }
    let _ = title;
    (bgra, rgba)
}

#[allow(clippy::too_many_arguments)]
fn run_local_file_worker(
    channel: String,
    tracks: Vec<LocalFileTrack>,
    mode: String,
    snapshot: Arc<Mutex<LocalFileSlotSnapshot>>,
    dirty: Arc<AtomicBool>,
    cmd_rx: std::sync::mpsc::Receiver<LocalFileCommand>,
    stop_flag: Arc<AtomicBool>,
    video_bus: VideoFanoutBus,
    audio_bus: AudioFanoutBus,
    mixer: Arc<AudioMixer>,
    preview_mb: Arc<Mutex<std::collections::HashMap<String, CapturedScreenTick>>>,
    keyframe_flag: Arc<AtomicBool>,
    ctx: egui::Context,
) {
    let Ok(_mf_guard) = ComMfGuard::enter() else {
        return;
    };

    let mut cur_idx = 0usize;
    let mut playing = true;
    let mut opus_enc = OpusStereoAudioEncoder::new().ok();
    let mut h264_enc = H264VideoEncoder::new(true);
    let mut audio_pcm_fifo: Vec<i16> = Vec::with_capacity(8192);
    let mut audio_seq: u64 = 0;
    let mut video_frame_idx: u64 = 0;
    let mut talkspurt = true;
    let mixer_id = format!("local:{channel}");
    let want_video = mode != "music";

    'track_loop: while !stop_flag.load(Ordering::Acquire) && cur_idx < tracks.len() {
        let track = &tracks[cur_idx];
        let media = match open_source_reader(&track.path, want_video && !track.audio_only) {
            Ok(m) => m,
            Err(_) => {
                cur_idx = (cur_idx + 1) % tracks.len();
                if tracks.len() == 1 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(120));
                continue;
            }
        };

        let (out_w, out_h) = if media.has_video {
            let (fw, fh) = fit_even_dimensions(media.vid_w as u32, media.vid_h as u32, 1280, 720);
            (fw as usize, fh as usize)
        } else {
            (640, 360)
        };

        if let Ok(mut g) = snapshot.lock() {
            g.name = track.name.clone();
            g.index = cur_idx;
            g.duration = media.duration_s;
            g.position_seconds = 0.0;
            g.playing = playing;
            g.updated_at = crate::net::signaling::now_epoch_ms();
        }
        dirty.store(true, Ordering::Release);
        ctx.request_repaint();

        let mut base_media_s = 0.0_f64;
        let mut wall_base = Instant::now();
        let mut cur_pos_s = 0.0_f64;
        let mut audio_eof = !media.has_audio;
        let mut video_eof = !media.has_video;
        let mut last_snap_push = Instant::now();
        let mut last_site_sync = Instant::now();
        let mut cover_tick: u32 = 0;
        let mut last_cover_at = Instant::now() - Duration::from_secs(1);
        let mut scaled_bgra = vec![0u8; out_w * out_h * 4];
        let mut preview_rgba = vec![0u8; out_w * out_h * 4];
        let capture_epoch = Instant::now();

        loop {
            if stop_flag.load(Ordering::Acquire) {
                break 'track_loop;
            }

            while let Ok(cmd) = cmd_rx.try_recv() {
                match cmd {
                    LocalFileCommand::TogglePlay => {
                        playing = !playing;
                        if playing {
                            base_media_s = cur_pos_s;
                            wall_base = Instant::now();
                            talkspurt = true;
                        } else {
                            audio_pcm_fifo.clear();
                            mixer.remove_source(&mixer_id);
                        }
                        if let Ok(mut g) = snapshot.lock() {
                            g.playing = playing;
                            g.position_seconds = cur_pos_s;
                            g.updated_at = crate::net::signaling::now_epoch_ms();
                        }
                        dirty.store(true, Ordering::Release);
                        ctx.request_repaint();
                    }
                    LocalFileCommand::SetPlaying(p) => {
                        if playing != p {
                            playing = p;
                            if playing {
                                base_media_s = cur_pos_s;
                                wall_base = Instant::now();
                                talkspurt = true;
                            } else {
                                audio_pcm_fifo.clear();
                                mixer.remove_source(&mixer_id);
                            }
                            if let Ok(mut g) = snapshot.lock() {
                                g.playing = playing;
                                g.position_seconds = cur_pos_s;
                                g.updated_at = crate::net::signaling::now_epoch_ms();
                            }
                            dirty.store(true, Ordering::Release);
                            ctx.request_repaint();
                        }
                    }
                    LocalFileCommand::Seek(secs) => {
                        let clamped = if media.duration_s > 0.0 {
                            secs.clamp(0.0, media.duration_s)
                        } else {
                            secs.max(0.0)
                        };
                        seek_reader_seconds(&media.reader, clamped);
                        audio_pcm_fifo.clear();
                        mixer.remove_source(&mixer_id);
                        cur_pos_s = clamped;
                        base_media_s = clamped;
                        wall_base = Instant::now();
                        audio_eof = !media.has_audio;
                        video_eof = !media.has_video;
                        talkspurt = true;
                        keyframe_flag.store(true, Ordering::Release);
                        if !playing && media.has_video {
                            let mut flags = 0u32;
                            let mut ts_100ns = 0i64;
                            let mut sample_opt: Option<IMFSample> = None;
                            let hr = unsafe {
                                media.reader.ReadSample(
                                    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                                    0,
                                    None,
                                    Some(&mut flags),
                                    Some(&mut ts_100ns),
                                    Some(&mut sample_opt),
                                )
                            };
                            if hr.is_ok() {
                                if let Some(sample) = sample_opt {
                                    if let Ok(buf) = unsafe { sample.ConvertToContiguousBuffer() } {
                                        copy_and_scale_video_bgra(
                                            &buf,
                                            media.vid_w,
                                            media.vid_h,
                                            media.vid_stride,
                                            out_w,
                                            out_h,
                                            &mut scaled_bgra,
                                            &mut preview_rgba,
                                        );
                                        if let Ok(mut guard) = preview_mb.lock() {
                                            guard.insert(
                                                channel.clone(),
                                                CapturedScreenTick {
                                                    slot: channel.clone(),
                                                    width: out_w,
                                                    height: out_h,
                                                    rgba: preview_rgba.clone(),
                                                },
                                            );
                                        }
                                        if let Some((au, is_kf)) = h264_enc.encode_bgra_with_keyframe(
                                            &scaled_bgra,
                                            out_w,
                                            out_h,
                                            1_800_000,
                                            24,
                                            true,
                                        ) {
                                            video_bus.send_encoded_video(
                                                &channel,
                                                au,
                                                is_kf,
                                                capture_epoch.elapsed(),
                                            );
                                        }
                                        video_frame_idx = video_frame_idx.wrapping_add(1);
                                    }
                                }
                            }
                        }
                        if let Ok(mut g) = snapshot.lock() {
                            g.position_seconds = cur_pos_s;
                            g.updated_at = crate::net::signaling::now_epoch_ms();
                        }
                        dirty.store(true, Ordering::Release);
                        ctx.request_repaint();
                    }
                    LocalFileCommand::Next => {
                        cur_idx = (cur_idx + 1) % tracks.len();
                        audio_pcm_fifo.clear();
                        continue 'track_loop;
                    }
                    LocalFileCommand::Previous => {
                        cur_idx = if cur_idx == 0 {
                            tracks.len() - 1
                        } else {
                            cur_idx - 1
                        };
                        audio_pcm_fifo.clear();
                        continue 'track_loop;
                    }
                    LocalFileCommand::PlayAt(idx) => {
                        if idx < tracks.len() {
                            cur_idx = idx;
                            audio_pcm_fifo.clear();
                            continue 'track_loop;
                        }
                    }
                    LocalFileCommand::SetControlMode(cm) => {
                        if let Ok(mut g) = snapshot.lock() {
                            g.control_mode = if cm == "anyone" {
                                "anyone".to_string()
                            } else {
                                "owner".to_string()
                            };
                            g.updated_at = crate::net::signaling::now_epoch_ms();
                        }
                        dirty.store(true, Ordering::Release);
                    }
                }
            }

            if !playing {
                std::thread::sleep(Duration::from_millis(60));
                continue;
            }

            // Cover visual estatico para audio-only no modo video (2 fps -> custo minimo)
            if want_video && !media.has_video && last_cover_at.elapsed() >= Duration::from_millis(500) {
                cover_tick = cover_tick.wrapping_add(1);
                let (bgra, rgba) = render_audio_cover_frame(&track.name, out_w, out_h, cover_tick);
                if let Ok(mut guard) = preview_mb.lock() {
                    guard.insert(
                        channel.clone(),
                        CapturedScreenTick {
                            slot: channel.clone(),
                            width: out_w,
                            height: out_h,
                            rgba,
                        },
                    );
                }
                let periodic_idr = video_frame_idx == 0 || video_frame_idx % 8 == 0;
                let demanded = keyframe_flag.swap(false, Ordering::AcqRel);
                if let Some((au, is_kf)) = h264_enc.encode_bgra_with_keyframe(
                    &bgra,
                    out_w,
                    out_h,
                    450_000,
                    2,
                    periodic_idr || demanded,
                ) {
                    video_bus.send_encoded_video(&channel, au, is_kf, capture_epoch.elapsed());
                }
                video_frame_idx = video_frame_idx.wrapping_add(1);
                last_cover_at = Instant::now();
                ctx.request_repaint();
            }

            let target_s = base_media_s + wall_base.elapsed().as_secs_f64();

            // Ler proximo sample de audio se necessario (mantem 80ms a frente)
            if !audio_eof && cur_pos_s <= target_s + 0.08 {
                let mut flags = 0u32;
                let mut ts_100ns = 0i64;
                let mut sample_opt: Option<IMFSample> = None;
                let hr = unsafe {
                    media.reader.ReadSample(
                        MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut ts_100ns),
                        Some(&mut sample_opt),
                    )
                };
                if hr.is_err() || (flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32)) != 0 {
                    audio_eof = true;
                } else if let Some(sample) = sample_opt {
                    let pts_s = (ts_100ns as f64 / 10_000_000.0).max(0.0);
                    cur_pos_s = pts_s;
                    if let Ok(buf) = unsafe { sample.ConvertToContiguousBuffer() } {
                        read_audio_buffer_into_fifo(&buf, &mut audio_pcm_fifo);
                        while audio_pcm_fifo.len() >= 1920 {
                            let frame_slice = &audio_pcm_fifo[..1920];
                            if let Some(ref mut enc) = opus_enc {
                                if let Some(pkt) = enc.encode_frame(frame_slice) {
                                    audio_bus.send_encoded_audio(
                                        &channel,
                                        pkt,
                                        audio_seq,
                                        talkspurt,
                                    );
                                    audio_seq = audio_seq.wrapping_add(1);
                                    talkspurt = false;
                                }
                            }
                            let mut mono = [0i16; 960];
                            for i in 0..960 {
                                let l = frame_slice[i * 2] as i32;
                                let r = frame_slice[i * 2 + 1] as i32;
                                mono[i] = ((l + r) / 2) as i16;
                            }
                            mixer.push_samples(
                                &mixer_id,
                                &mono,
                                crate::net::signaling::now_epoch_ms(),
                            );
                            audio_pcm_fifo.drain(0..1920);
                        }
                    }
                }
            }

            // Ler proximo sample de video
            if !video_eof {
                let mut flags = 0u32;
                let mut ts_100ns = 0i64;
                let mut sample_opt: Option<IMFSample> = None;
                let hr = unsafe {
                    media.reader.ReadSample(
                        MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut ts_100ns),
                        Some(&mut sample_opt),
                    )
                };
                if hr.is_err() || (flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32)) != 0 {
                    video_eof = true;
                } else if let Some(sample) = sample_opt {
                    let pts_s = (ts_100ns as f64 / 10_000_000.0).max(0.0);
                    if !media.has_audio {
                        cur_pos_s = pts_s;
                    }
                    if pts_s > target_s + 0.01 {
                        let wait = ((pts_s - target_s).min(0.2) * 1000.0) as u64;
                        std::thread::sleep(Duration::from_millis(wait));
                    }
                    if let Ok(buf) = unsafe { sample.ConvertToContiguousBuffer() } {
                        copy_and_scale_video_bgra(
                            &buf,
                            media.vid_w,
                            media.vid_h,
                            media.vid_stride,
                            out_w,
                            out_h,
                            &mut scaled_bgra,
                            &mut preview_rgba,
                        );
                        if let Ok(mut guard) = preview_mb.lock() {
                            guard.insert(
                                channel.clone(),
                                CapturedScreenTick {
                                    slot: channel.clone(),
                                    width: out_w,
                                    height: out_h,
                                    rgba: preview_rgba.clone(),
                                },
                            );
                        }
                        let periodic_idr = video_frame_idx == 0 || video_frame_idx % 48 == 0;
                        let demanded = keyframe_flag.swap(false, Ordering::AcqRel);
                        if let Some((au, is_kf)) = h264_enc.encode_bgra_with_keyframe(
                            &scaled_bgra,
                            out_w,
                            out_h,
                            1_800_000,
                            24,
                            periodic_idr || demanded,
                        ) {
                            video_bus.send_encoded_video(
                                &channel,
                                au,
                                is_kf,
                                capture_epoch.elapsed(),
                            );
                        }
                        video_frame_idx = video_frame_idx.wrapping_add(1);
                        ctx.request_repaint();
                    }
                }
            }

            if last_snap_push.elapsed() >= Duration::from_millis(450) {
                if let Ok(mut g) = snapshot.lock() {
                    g.position_seconds = cur_pos_s;
                    g.updated_at = crate::net::signaling::now_epoch_ms();
                }
                last_snap_push = Instant::now();
            }
            if last_site_sync.elapsed() >= Duration::from_secs(5) {
                dirty.store(true, Ordering::Release);
                last_site_sync = Instant::now();
            }

            if audio_eof && video_eof {
                // Avanca para a proxima faixa da lista (ou reinicia se unica)
                cur_idx = (cur_idx + 1) % tracks.len();
                audio_pcm_fifo.clear();
                continue 'track_loop;
            }

            if (audio_eof || cur_pos_s > target_s + 0.04) && video_eof {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    mixer.remove_source(&mixer_id);
}

fn read_audio_buffer_into_fifo(buf: &IMFMediaBuffer, out: &mut Vec<i16>) {
    unsafe {
        let mut ptr: *mut u8 = std::ptr::null_mut();
        let mut cur_len = 0u32;
        if buf.Lock(&mut ptr, None, Some(&mut cur_len)).is_ok() && !ptr.is_null() && cur_len >= 2 {
            let bytes = std::slice::from_raw_parts(ptr, cur_len as usize);
            for chunk in bytes.chunks_exact(2) {
                out.push(i16::from_le_bytes([chunk[0], chunk[1]]));
            }
            let _ = buf.Unlock();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn copy_and_scale_video_bgra(
    buf: &IMFMediaBuffer,
    src_w: usize,
    src_h: usize,
    stride: i32,
    dst_w: usize,
    dst_h: usize,
    dst_bgra: &mut [u8],
    dst_rgba: &mut [u8],
) {
    unsafe {
        let mut ptr: *mut u8 = std::ptr::null_mut();
        let mut cur_len = 0u32;
        if buf.Lock(&mut ptr, None, Some(&mut cur_len)).is_err() || ptr.is_null() {
            return;
        }
        let abs_stride = stride.unsigned_abs() as usize;
        if abs_stride < src_w * 4 || (cur_len as usize) < abs_stride * src_h.saturating_sub(1) + src_w * 4 {
            let _ = buf.Unlock();
            return;
        }
        let raw = std::slice::from_raw_parts(ptr, cur_len as usize);
        let flip_y = stride < 0;

        for dy in 0..dst_h {
            let sy_top = (dy * src_h) / dst_h;
            let sy = if flip_y { src_h - 1 - sy_top } else { sy_top };
            let src_row = sy * abs_stride;
            let dst_row = dy * dst_w * 4;
            for dx in 0..dst_w {
                let sx = (dx * src_w) / dst_w;
                let si = src_row + sx * 4;
                let di = dst_row + dx * 4;
                let b = raw[si];
                let g = raw[si + 1];
                let r = raw[si + 2];
                dst_bgra[di] = b;
                dst_bgra[di + 1] = g;
                dst_bgra[di + 2] = r;
                dst_bgra[di + 3] = 255;

                dst_rgba[di] = r;
                dst_rgba[di + 1] = g;
                dst_rgba[di + 2] = b;
                dst_rgba[di + 3] = 255;
            }
        }
        let _ = buf.Unlock();
    }
}

pub fn pick_local_media_files(music_only: bool) -> Vec<PathBuf> {
    let title = if music_only {
        "Selecionar audio(s) para transmitir"
    } else {
        "Selecionar video(s) ou audio(s) para transmitir"
    };
    crate::ui::file_pick::pick_files_blocking(title)
}
