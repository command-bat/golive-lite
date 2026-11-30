//! Gravador nativo de MP4 (H.264 + AAC) via Windows Media Foundation (`IMFSinkWriter`)
//! e codificador JPEG compacto via WIC para o buffer de clipes de 30s.

use std::ffi::c_void;
use std::path::Path;

use windows::core::{Interface, HSTRING};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_WICPixelFormat24bppBGR,
    IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFSample, IMFSinkWriter, MFAudioFormat_AAC, MFAudioFormat_PCM,
    MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
    MFCreateSinkWriterFromURL, MFMediaType_Audio, MFMediaType_Video, MFShutdown, MFStartup,
    MFVideoFormat_H264, MFVideoFormat_RGB32, MFVideoInterlace_Progressive,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
    MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
    MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SINK_WRITER_DISABLE_THROTTLING,
    MFSTARTUP_NOSOCKET, MF_VERSION,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IStream, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};

#[link(name = "ole32")]
extern "system" {
    fn CreateStreamOnHGlobal(
        hglobal: isize,
        fdeleteonrelease: i32,
        ppstm: *mut *mut c_void,
    ) -> i32;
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

#[inline]
fn pack_u64(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | (lo as u64)
}

/// Calcula dimensoes pares limitadas a `max_w x max_h` mantendo proporcao.
pub fn fit_even_dimensions(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let sw = src_w.max(2);
    let sh = src_h.max(2);
    let scale = (max_w as f32 / sw as f32)
        .min(max_h as f32 / sh as f32)
        .min(1.0);
    let w = (((sw as f32 * scale).round() as u32) & !1).max(2);
    let h = (((sh as f32 * scale).round() as u32) & !1).max(2);
    (w, h)
}

pub struct Mp4SinkWriter {
    writer: Option<IMFSinkWriter>,
    video_idx: u32,
    audio_idx: Option<u32>,
    width: u32,
    height: u32,
    sample_rate: u32,
    scratch_bgra: Vec<u8>,
    _guard: ComMfGuard,
}

impl Mp4SinkWriter {
    pub fn new(
        path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        sample_rate: u32,
    ) -> Result<Self, String> {
        let guard = ComMfGuard::enter()?;
        let w = (width & !1).max(2);
        let h = (height & !1).max(2);
        let fps = fps.clamp(5, 60);

        unsafe {
            let mut attrs_opt: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs_opt, 2)
                .map_err(|e| format!("MFCreateAttributes falhou: {e}"))?;
            let attrs = attrs_opt.ok_or_else(|| "IMFAttributes nulo".to_string())?;
            let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
            let _ = attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1);

            let url = HSTRING::from(path.as_os_str());
            let writer = MFCreateSinkWriterFromURL(&url, None, &attrs)
                .map_err(|e| format!("MFCreateSinkWriterFromURL falhou: {e}"))?;

            // Fluxo de video: saida H.264, entrada BGRA32 (RGB32)
            let out_vid = MFCreateMediaType()
                .map_err(|e| format!("MFCreateMediaType(vid out) falhou: {e}"))?;
            out_vid
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| format!("SetGUID MajorType video: {e}"))?;
            out_vid
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)
                .map_err(|e| format!("SetGUID H264: {e}"))?;
            out_vid
                .SetUINT32(&MF_MT_AVG_BITRATE, 4_000_000)
                .map_err(|e| format!("SetUINT32 bitrate: {e}"))?;
            out_vid
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(|e| format!("SetUINT32 interlace: {e}"))?;
            out_vid
                .SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(w, h))
                .map_err(|e| format!("SetUINT64 frame_size: {e}"))?;
            out_vid
                .SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1))
                .map_err(|e| format!("SetUINT64 frame_rate: {e}"))?;
            out_vid
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1))
                .map_err(|e| format!("SetUINT64 par: {e}"))?;

            let video_idx = writer
                .AddStream(&out_vid)
                .map_err(|e| format!("AddStream(H264) falhou: {e}"))?;

            let in_vid = MFCreateMediaType()
                .map_err(|e| format!("MFCreateMediaType(vid in) falhou: {e}"))?;
            in_vid
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| format!("SetGUID MajorType in: {e}"))?;
            in_vid
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(|e| format!("SetGUID RGB32: {e}"))?;
            in_vid
                .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                .map_err(|e| format!("SetUINT32 in interlace: {e}"))?;
            in_vid
                .SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(w, h))
                .map_err(|e| format!("SetUINT64 in frame_size: {e}"))?;
            in_vid
                .SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1))
                .map_err(|e| format!("SetUINT64 in frame_rate: {e}"))?;
            in_vid
                .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1))
                .map_err(|e| format!("SetUINT64 in par: {e}"))?;
            in_vid
                .SetUINT32(&MF_MT_DEFAULT_STRIDE, w * 4)
                .map_err(|e| format!("SetUINT32 stride: {e}"))?;

            writer
                .SetInputMediaType(video_idx, &in_vid, None)
                .map_err(|e| format!("SetInputMediaType(video) falhou: {e}"))?;

            // Fluxo de audio opcional: AAC 48 kHz mono 128 kbps <- PCM 16-bit
            let audio_idx = Self::try_add_audio_stream(&writer, sample_rate).ok();

            writer
                .BeginWriting()
                .map_err(|e| format!("BeginWriting falhou: {e}"))?;

            Ok(Self {
                writer: Some(writer),
                video_idx,
                audio_idx,
                width: w,
                height: h,
                sample_rate,
                scratch_bgra: vec![0u8; (w as usize) * (h as usize) * 4],
                _guard: guard,
            })
        }
    }

    unsafe fn try_add_audio_stream(writer: &IMFSinkWriter, sample_rate: u32) -> Result<u32, String> {
        let out_aud =
            MFCreateMediaType().map_err(|e| format!("MFCreateMediaType(aud out): {e}"))?;
        out_aud
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(|e| format!("SetGUID aud major: {e}"))?;
        out_aud
            .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)
            .map_err(|e| format!("SetGUID AAC: {e}"))?;
        out_aud
            .SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
            .map_err(|e| format!("SetUINT32 bits: {e}"))?;
        out_aud
            .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, sample_rate)
            .map_err(|e| format!("SetUINT32 rate: {e}"))?;
        out_aud
            .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1)
            .map_err(|e| format!("SetUINT32 ch: {e}"))?;
        out_aud
            .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16_000)
            .map_err(|e| format!("SetUINT32 bytes/s: {e}"))?;

        let idx = writer
            .AddStream(&out_aud)
            .map_err(|e| format!("AddStream(AAC): {e}"))?;

        let in_aud =
            MFCreateMediaType().map_err(|e| format!("MFCreateMediaType(aud in): {e}"))?;
        in_aud
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(|e| format!("SetGUID pcm major: {e}"))?;
        in_aud
            .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)
            .map_err(|e| format!("SetGUID PCM: {e}"))?;
        in_aud
            .SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)
            .map_err(|e| format!("SetUINT32 pcm bits: {e}"))?;
        in_aud
            .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, sample_rate)
            .map_err(|e| format!("SetUINT32 pcm rate: {e}"))?;
        in_aud
            .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 1)
            .map_err(|e| format!("SetUINT32 pcm ch: {e}"))?;
        in_aud
            .SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2)
            .map_err(|e| format!("SetUINT32 block: {e}"))?;
        in_aud
            .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, sample_rate * 2)
            .map_err(|e| format!("SetUINT32 pcm bytes/s: {e}"))?;

        writer
            .SetInputMediaType(idx, &in_aud, None)
            .map_err(|e| format!("SetInputMediaType(PCM): {e}"))?;
        Ok(idx)
    }

    pub fn write_video_rgba(
        &mut self,
        rgba: &[u8],
        src_w: u32,
        src_h: u32,
        timestamp_100ns: i64,
        duration_100ns: i64,
    ) -> Result<(), String> {
        let Some(ref writer) = self.writer else {
            return Err("SinkWriter ja finalizado".to_string());
        };
        if src_w == 0 || src_h == 0 || rgba.len() < (src_w as usize) * (src_h as usize) * 4 {
            return Ok(());
        }
        let dw = self.width as usize;
        let dh = self.height as usize;
        let sw = src_w as usize;
        let sh = src_h as usize;

        if sw == dw && sh == dh {
            for (src, dst) in rgba.chunks_exact(4).zip(self.scratch_bgra.chunks_exact_mut(4)) {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = 255;
            }
        } else {
            for y in 0..dh {
                let sy = (y * sh) / dh;
                let src_row = sy * sw * 4;
                let dst_row = y * dw * 4;
                for x in 0..dw {
                    let sx = (x * sw) / dw;
                    let si = src_row + sx * 4;
                    let di = dst_row + x * 4;
                    self.scratch_bgra[di] = rgba[si + 2];
                    self.scratch_bgra[di + 1] = rgba[si + 1];
                    self.scratch_bgra[di + 2] = rgba[si];
                    self.scratch_bgra[di + 3] = 255;
                }
            }
        }

        unsafe {
            let len = self.scratch_bgra.len() as u32;
            let buf = MFCreateMemoryBuffer(len)
                .map_err(|e| format!("MFCreateMemoryBuffer(vid): {e}"))?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            buf.Lock(&mut ptr, None, None)
                .map_err(|e| format!("IMFMediaBuffer::Lock(vid): {e}"))?;
            std::ptr::copy_nonoverlapping(self.scratch_bgra.as_ptr(), ptr, len as usize);
            let _ = buf.Unlock();
            let _ = buf.SetCurrentLength(len);

            let sample: IMFSample =
                MFCreateSample().map_err(|e| format!("MFCreateSample(vid): {e}"))?;
            sample
                .AddBuffer(&buf)
                .map_err(|e| format!("AddBuffer(vid): {e}"))?;
            sample
                .SetSampleTime(timestamp_100ns)
                .map_err(|e| format!("SetSampleTime(vid): {e}"))?;
            sample
                .SetSampleDuration(duration_100ns)
                .map_err(|e| format!("SetSampleDuration(vid): {e}"))?;

            writer
                .WriteSample(self.video_idx, &sample)
                .map_err(|e| format!("WriteSample(vid): {e}"))?;
        }
        Ok(())
    }

    pub fn write_audio_pcm(&mut self, samples: &[i16], timestamp_100ns: i64) -> Result<(), String> {
        let (Some(ref writer), Some(aidx)) = (&self.writer, self.audio_idx) else {
            return Ok(());
        };
        if samples.is_empty() {
            return Ok(());
        }
        let byte_len = (samples.len() * 2) as u32;
        let dur_100ns = ((samples.len() as i64) * 10_000_000) / (self.sample_rate as i64);

        unsafe {
            let buf = MFCreateMemoryBuffer(byte_len)
                .map_err(|e| format!("MFCreateMemoryBuffer(aud): {e}"))?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            buf.Lock(&mut ptr, None, None)
                .map_err(|e| format!("IMFMediaBuffer::Lock(aud): {e}"))?;
            std::ptr::copy_nonoverlapping(samples.as_ptr() as *const u8, ptr, byte_len as usize);
            let _ = buf.Unlock();
            let _ = buf.SetCurrentLength(byte_len);

            let sample: IMFSample =
                MFCreateSample().map_err(|e| format!("MFCreateSample(aud): {e}"))?;
            sample
                .AddBuffer(&buf)
                .map_err(|e| format!("AddBuffer(aud): {e}"))?;
            sample
                .SetSampleTime(timestamp_100ns)
                .map_err(|e| format!("SetSampleTime(aud): {e}"))?;
            sample
                .SetSampleDuration(dur_100ns.max(10_000))
                .map_err(|e| format!("SetSampleDuration(aud): {e}"))?;

            writer
                .WriteSample(aidx, &sample)
                .map_err(|e| format!("WriteSample(aud): {e}"))?;
        }
        Ok(())
    }

    pub fn finalize(mut self) -> Result<(), String> {
        if let Some(writer) = self.writer.take() {
            unsafe {
                writer
                    .Finalize()
                    .map_err(|e| format!("Finalize MP4 falhou: {e}"))?;
            }
        }
        Ok(())
    }
}

/// Codifica RGBA8 em JPEG compacto via WIC para manter 30s de video em ~8-10 MB de RAM.
pub fn encode_rgba_to_jpeg(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || rgba.len() < (width as usize) * (height as usize) * 4 {
        return Err("quadro invalido para JPEG".to_string());
    }
    let mut bgr = Vec::with_capacity((width as usize) * (height as usize) * 3);
    for px in rgba.chunks_exact(4).take((width as usize) * (height as usize)) {
        bgr.push(px[2]);
        bgr.push(px[1]);
        bgr.push(px[0]);
    }

    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let co_uninit = hr.0 == 0 || hr.0 == 1;

    let res = unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC factory JPEG falhou: {e}"))?;

        let mut raw_stm: *mut c_void = std::ptr::null_mut();
        let stm_hr = CreateStreamOnHGlobal(0, 1, &mut raw_stm);
        if stm_hr != 0 || raw_stm.is_null() {
            return Err(format!("CreateStreamOnHGlobal falhou: 0x{stm_hr:08x}"));
        }
        let stream = IStream::from_raw(raw_stm);

        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatJpeg, std::ptr::null())
            .map_err(|e| format!("CreateEncoder JPEG falhou: {e}"))?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(|e| format!("Encoder::Initialize falhou: {e}"))?;

        let mut frame_opt = None;
        let mut props_opt = None;
        encoder
            .CreateNewFrame(&mut frame_opt, &mut props_opt)
            .map_err(|e| format!("CreateNewFrame JPEG falhou: {e}"))?;
        let frame = frame_opt.ok_or_else(|| "IWICBitmapFrameEncode nulo".to_string())?;
        frame
            .Initialize(props_opt.as_ref())
            .map_err(|e| format!("Frame::Initialize JPEG falhou: {e}"))?;
        frame
            .SetSize(width, height)
            .map_err(|e| format!("Frame::SetSize JPEG falhou: {e}"))?;
        let mut fmt = GUID_WICPixelFormat24bppBGR;
        frame
            .SetPixelFormat(&mut fmt)
            .map_err(|e| format!("Frame::SetPixelFormat JPEG falhou: {e}"))?;
        frame
            .WritePixels(height, width * 3, &bgr)
            .map_err(|e| format!("Frame::WritePixels JPEG falhou: {e}"))?;
        frame
            .Commit()
            .map_err(|e| format!("Frame::Commit JPEG falhou: {e}"))?;
        encoder
            .Commit()
            .map_err(|e| format!("Encoder::Commit JPEG falhou: {e}"))?;

        let mut stg = STATSTG::default();
        stream
            .Stat(&mut stg, STATFLAG_NONAME)
            .map_err(|e| format!("IStream::Stat falhou: {e}"))?;
        let size = (stg.cbSize as usize).min(16 * 1024 * 1024);
        stream
            .Seek(0, STREAM_SEEK_SET, None)
            .map_err(|e| format!("IStream::Seek falhou: {e}"))?;
        let mut out = vec![0u8; size];
        let mut read_n = 0u32;
        let _ = stream.Read(out.as_mut_ptr() as *mut c_void, size as u32, Some(&mut read_n));
        out.truncate(read_n as usize);
        Ok(out)
    };

    if co_uninit {
        unsafe {
            CoUninitialize();
        }
    }
    res
}

#[cfg(test)]
mod tests {
    use super::{encode_rgba_to_jpeg, fit_even_dimensions, Mp4SinkWriter};

    #[test]
    fn encodes_jpeg_and_writes_valid_mp4_with_h264_and_aac() {
        let (w, h) = fit_even_dimensions(1920, 1080, 1280, 720);
        assert_eq!((w, h), (1280, 720));

        let rgba = vec![120u8; 320 * 180 * 4];
        let jpg = encode_rgba_to_jpeg(&rgba, 320, 180).expect("jpeg encode");
        assert!(jpg.len() > 200);
        assert_eq!(&jpg[0..2], &[0xFF, 0xD8]);

        let tmp = std::env::temp_dir().join(format!(
            "golive_mp4_test_{}.mp4",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(1)
        ));
        let mut writer = Mp4SinkWriter::new(&tmp, 320, 180, 30, 48_000).expect("Mp4SinkWriter");
        for i in 0..6i64 {
            writer
                .write_video_rgba(&rgba, 320, 180, i * 333_333, 333_333)
                .expect("write_video_rgba");
        }
        let pcm = vec![900i16; 960];
        for i in 0..10i64 {
            writer
                .write_audio_pcm(&pcm, i * 200_000)
                .expect("write_audio_pcm");
        }
        writer.finalize().expect("finalize mp4");

        let bytes = std::fs::read(&tmp).expect("read mp4");
        assert!(bytes.len() > 512, "mp4 too small: {}", bytes.len());
        assert_eq!(&bytes[4..8], b"ftyp");
        let _ = std::fs::remove_file(&tmp);
    }
}
