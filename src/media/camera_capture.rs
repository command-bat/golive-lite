//! Captura de webcam nativa via Windows Media Foundation (`MFEnumDeviceSources` + `IMFSourceReader`).
//! Se nenhuma webcam fisica estiver conectada ou houver bloqueio de permissao, usa fallback visual leve GoLive.

use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFActivate, IMFMediaSource, IMFSample, IMFSourceReader, MFCreateAttributes,
    MFCreateMediaType, MFCreateSourceReaderFromMediaSource, MFEnumDeviceSources, MFMediaType_Video,
    MFShutdown, MFStartup, MFVideoFormat_RGB32, MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MFSTARTUP_NOSOCKET, MF_VERSION,
};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
};

#[derive(Debug, Clone)]
pub struct CameraDevice {
    pub index: usize,
    pub name: String,
    pub is_hardware: bool,
}

struct MfGuard {
    co_uninit: bool,
    mf_shutdown: bool,
}

impl MfGuard {
    fn enter() -> Option<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let co_uninit = hr.0 == 0 || hr.0 == 1;
        if unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) }.is_err() {
            if co_uninit {
                unsafe { CoUninitialize() };
            }
            return None;
        }
        Some(Self {
            co_uninit,
            mf_shutdown: true,
        })
    }
}

impl Drop for MfGuard {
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

unsafe fn enumerate_mf_activates() -> Vec<IMFActivate> {
    let mut attrs_opt: Option<IMFAttributes> = None;
    if MFCreateAttributes(&mut attrs_opt, 1).is_err() {
        return Vec::new();
    }
    let Some(attrs) = attrs_opt else {
        return Vec::new();
    };
    if attrs
        .SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )
        .is_err()
    {
        return Vec::new();
    }
    let mut raw_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count: u32 = 0;
    if MFEnumDeviceSources(&attrs, &mut raw_ptr, &mut count).is_err() || raw_ptr.is_null() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(count as usize);
    let slice = std::slice::from_raw_parts_mut(raw_ptr, count as usize);
    for slot in slice.iter_mut() {
        if let Some(act) = slot.take() {
            out.push(act);
        }
    }
    CoTaskMemFree(Some(raw_ptr as *const std::ffi::c_void));
    out
}

unsafe fn activate_friendly_name(act: &IMFActivate, idx: usize) -> String {
    let mut pw = windows::core::PWSTR::null();
    let mut len = 0u32;
    if act
        .GetAllocatedString(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &mut pw, &mut len)
        .is_ok()
        && !pw.is_null()
    {
        let s = pw.to_string().unwrap_or_else(|_| format!("Câmera {}", idx + 1));
        CoTaskMemFree(Some(pw.0 as *const std::ffi::c_void));
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    format!("Câmera {}", idx + 1)
}

pub fn list_cameras() -> Vec<CameraDevice> {
    let Some(_guard) = MfGuard::enter() else {
        return vec![CameraDevice {
            index: 0,
            name: "Câmera Padrão do Sistema".to_string(),
            is_hardware: false,
        }];
    };
    let activates = unsafe { enumerate_mf_activates() };
    if activates.is_empty() {
        return vec![CameraDevice {
            index: 0,
            name: "Câmera Virtual / Sem Webcam Física".to_string(),
            is_hardware: false,
        }];
    }
    activates
        .iter()
        .enumerate()
        .map(|(i, act)| CameraDevice {
            index: i,
            name: unsafe { activate_friendly_name(act, i) },
            is_hardware: true,
        })
        .collect()
}

struct MfWebcamStream {
    reader: IMFSourceReader,
    src_w: usize,
    src_h: usize,
    stride: i32,
    last_rgba: Vec<u8>,
    last_dims: (usize, usize),
}

pub struct CameraCapturer {
    buf: Vec<u8>,
    tick: u32,
    device_name: String,
    stream: Option<MfWebcamStream>,
    _guard: Option<MfGuard>,
}

impl CameraCapturer {
    pub fn new() -> Self {
        Self::new_with_index(0)
    }

    pub fn new_with_index(selected_index: usize) -> Self {
        let guard = MfGuard::enter();
        let mut device_name = "Câmera Padrão do Sistema".to_string();
        let mut stream = None;

        if guard.is_some() {
            unsafe {
                let activates = enumerate_mf_activates();
                if let Some(act) = activates
                    .get(selected_index)
                    .or_else(|| activates.first())
                {
                    let real_idx = if selected_index < activates.len() {
                        selected_index
                    } else {
                        0
                    };
                    device_name = activate_friendly_name(act, real_idx);
                    if let Ok(source) = act.ActivateObject::<IMFMediaSource>() {
                        if let Some(s) = open_webcam_reader(&source) {
                            stream = Some(s);
                        }
                    }
                }
            }
        }

        Self {
            buf: Vec::new(),
            tick: 0,
            device_name,
            stream,
            _guard: guard,
        }
    }

    pub fn is_hardware(&self) -> bool {
        self.stream.is_some()
    }

    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    pub fn capture_frame(&mut self, width: u32, height: u32) -> &[u8] {
        let w = width.clamp(160, 1280) as usize;
        let h = height.clamp(90, 720) as usize;
        let needed = w * h * 4;
        if self.buf.len() != needed {
            self.buf.resize(needed, 255);
        }
        self.tick = self.tick.wrapping_add(1);

        if let Some(ref mut cam) = self.stream {
            if read_webcam_rgba_into(cam, w, h, &mut self.buf) {
                cam.last_rgba.resize(needed, 255);
                cam.last_rgba.copy_from_slice(&self.buf);
                cam.last_dims = (w, h);
                return &self.buf;
            }
            if cam.last_dims == (w, h) && cam.last_rgba.len() == needed {
                self.buf.copy_from_slice(&cam.last_rgba);
                return &self.buf;
            }
        }

        // Fallback leve caso nao haja webcam fisica conectada
        for y in 0..h {
            let gy = ((y * 36) / h) as u8;
            for x in 0..w {
                let idx = (y * w + x) * 4;
                let gx = ((x * 24) / w) as u8;
                let cx = (x as isize - (w / 2) as isize).abs();
                let cy = (y as isize - (h / 2) as isize).abs();
                let dist = ((cx * cx + cy * cy) as f32).sqrt();
                let r_pulse = 42.0 + ((self.tick as f32 * 0.15).sin() * 4.0);
                if (dist - r_pulse).abs() < 3.0 {
                    self.buf[idx] = 16;
                    self.buf[idx + 1] = 185;
                    self.buf[idx + 2] = 129;
                } else {
                    self.buf[idx] = 18 + gx / 2;
                    self.buf[idx + 1] = 20 + gy / 2;
                    self.buf[idx + 2] = 28 + gy;
                }
                self.buf[idx + 3] = 255;
            }
        }
        &self.buf
    }
}

unsafe fn open_webcam_reader(source: &IMFMediaSource) -> Option<MfWebcamStream> {
    let mut attrs_opt: Option<IMFAttributes> = None;
    MFCreateAttributes(&mut attrs_opt, 2).ok()?;
    let attrs = attrs_opt?;
    let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
    let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);

    let reader = MFCreateSourceReaderFromMediaSource(source, &attrs).ok()?;
    let vtype = MFCreateMediaType().ok()?;
    vtype.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok()?;
    vtype.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).ok()?;
    let _ = reader.SetCurrentMediaType(
        MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
        None,
        &vtype,
    );

    let cur = reader
        .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
        .ok()?;
    let sz = cur.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
    let src_w = ((sz >> 32) as usize).max(2);
    let src_h = ((sz & 0xFFFF_FFFF) as usize).max(2);
    let stride = cur
        .GetUINT32(&MF_MT_DEFAULT_STRIDE)
        .map(|v| v as i32)
        .ok()
        .filter(|&s| s != 0)
        .unwrap_or((src_w * 4) as i32);

    Some(MfWebcamStream {
        reader,
        src_w,
        src_h,
        stride,
        last_rgba: Vec::new(),
        last_dims: (0, 0),
    })
}

fn read_webcam_rgba_into(
    cam: &mut MfWebcamStream,
    dst_w: usize,
    dst_h: usize,
    dst_rgba: &mut [u8],
) -> bool {
    let mut flags = 0u32;
    let mut ts = 0i64;
    let mut sample_opt: Option<IMFSample> = None;
    let hr = unsafe {
        cam.reader.ReadSample(
            MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
            0,
            None,
            Some(&mut flags),
            Some(&mut ts),
            Some(&mut sample_opt),
        )
    };
    if hr.is_err() {
        return false;
    }
    let Some(sample) = sample_opt else {
        return false;
    };
    unsafe {
        let Ok(buf) = sample.ConvertToContiguousBuffer() else {
            return false;
        };
        let mut ptr: *mut u8 = std::ptr::null_mut();
        let mut cur_len = 0u32;
        if buf.Lock(&mut ptr, None, Some(&mut cur_len)).is_err() || ptr.is_null() {
            return false;
        }
        let abs_stride = cam.stride.unsigned_abs() as usize;
        let min_bytes = abs_stride
            .saturating_mul(cam.src_h.saturating_sub(1))
            .saturating_add(cam.src_w * 4);
        if abs_stride < cam.src_w * 4 || (cur_len as usize) < min_bytes {
            let _ = buf.Unlock();
            return false;
        }
        let raw = std::slice::from_raw_parts(ptr, cur_len as usize);
        let flip_y = cam.stride < 0;
        for dy in 0..dst_h {
            let sy_top = (dy * cam.src_h) / dst_h;
            let sy = if flip_y {
                cam.src_h - 1 - sy_top
            } else {
                sy_top
            };
            let srow = sy * abs_stride;
            let drow = dy * dst_w * 4;
            for dx in 0..dst_w {
                let sx = (dx * cam.src_w) / dst_w;
                let si = srow + sx * 4;
                let di = drow + dx * 4;
                dst_rgba[di] = raw[si + 2];
                dst_rgba[di + 1] = raw[si + 1];
                dst_rgba[di + 2] = raw[si];
                dst_rgba[di + 3] = 255;
            }
        }
        let _ = buf.Unlock();
    }
    true
}

/// Captura um unico quadro RGBA da webcam selecionada (chame fora da thread de UI).
pub fn capture_photo_rgba(selected_index: usize) -> Result<(u32, u32, Vec<u8>), String> {
    let mut cap = CameraCapturer::new_with_index(selected_index);
    if !cap.is_hardware() {
        return Err("Nenhuma webcam física disponível (ou já está em uso).".to_string());
    }
    let (w, h) = (640u32, 360u32);
    for _ in 0..6 {
        let _ = cap.capture_frame(w, h);
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let rgba = cap.capture_frame(w, h).to_vec();
    Ok((w, h, rgba))
}
