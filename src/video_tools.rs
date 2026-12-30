//! Video tools: probe, preview, trim and convert MP4 files with Media
//! Foundation (H.264/AAC) and export GIFs from a selected time range.

use crate::app;
use crate::gfx::{Canvas, RenderError, Surface, TAlign, TVAlign, W_MEDIUM, W_REGULAR, W_SEMIBOLD};
use crate::icons::{draw_icon, Icon};
use crate::platform::*;
use crate::recording::{make_sample, mf_err, mf_start, packed_ratio, packed_size, Mp4Writer};
use crate::theme::Theme;
use crate::util::{format_bytes, format_duration, truncate_chars, Color, IntRect, Point, Rect};
use crate::widgets::{ButtonKind, Ctx, UiInput};
use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, RgbaImage};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Instant;
use windows::core::{GUID, Interface, PCWSTR, PROPVARIANT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS_VIDEO_TOOLS: &str = "RustSnipVideoTools";
const WM_APP_VT_DONE: u32 = WM_APP_BASE + 0x3D;
const TIMER_BUSY: usize = 1;

// ===========================================================================
// Media helpers
// ===========================================================================

#[derive(Clone, Debug)]
struct Probe {
    width: u32,
    height: u32,
    fps: u32,
    duration_ms: u64,
    has_audio: bool,
    size: u64,
}

struct Progress {
    pct: AtomicU32,
    cancel: AtomicBool,
}

impl Progress {
    fn new() -> Self {
        Self { pct: AtomicU32::new(0), cancel: AtomicBool::new(false) }
    }
}

#[derive(Debug)]
struct ExportSummary {
    path: PathBuf,
    width: u32,
    height: u32,
    frames: u32,
    warning: Option<String>,
}

struct ExportJob {
    src: PathBuf,
    dst: PathBuf,
    start_ms: u64,
    end_ms: u64,
    width: u32,
    height: u32,
    fps: u32,
    quality: u8,
    keep_audio: bool,
    source_has_audio: bool,
    gif: bool,
    gif_fps: u32,
    gif_width: u32,
}

unsafe fn reader_attrs() -> Result<IMFAttributes, String> {
    let mut opt: Option<IMFAttributes> = None;
    MFCreateAttributes(&mut opt, 4).map_err(mf_err)?;
    let attrs = opt.ok_or_else(|| "MFCreateAttributes failed".to_string())?;
    let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
    Ok(attrs)
}

fn probe_video(path: &Path) -> Result<Probe, String> {
    unsafe {
        mf_start()?;
        let attrs = reader_attrs()?;
        let pw = crate::util::wide(&path.to_string_lossy());
        let reader = MFCreateSourceReaderFromURL(PCWSTR(pw.as_ptr()), &attrs).map_err(|e| format!("Cannot open video: {e}"))?;
        let dur_100 = match reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION) {
            Ok(pv) => u64::try_from(&pv).unwrap_or(0),
            Err(_) => 0,
        };
        let mt = reader
            .GetNativeMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0)
            .map_err(|e| format!("No decodable video stream was found: {e}"))?;
        let fs = mt.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
        let w = (fs >> 32) as u32;
        let h = (fs & 0xFFFF_FFFF) as u32;
        if w < 2 || h < 2 {
            return Err("The video stream has an invalid frame size.".into());
        }
        let fr = mt.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(packed_ratio(30, 1));
        let num = fr >> 32;
        let den = (fr & 0xFFFF_FFFF).max(1);
        let fps = ((num as f64) / (den as f64)).round().clamp(1.0, 240.0) as u32;
        let has_audio = reader.GetNativeMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, 0).is_ok();
        let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        Ok(Probe { width: w, height: h, fps, duration_ms: dur_100 / 10_000, has_audio, size })
    }
}

/// Open a SourceReader with the video stream selected and RGB32 output at the
/// requested size. Returns the reader and the actual sample stride.
unsafe fn open_video_reader(path: &Path, w: u32, h: u32, fps: u32, start_100ns: u64, set_rate: bool) -> Result<(IMFSourceReader, i32), String> {
    let attrs = reader_attrs()?;
    let pw = crate::util::wide(&path.to_string_lossy());
    let reader = MFCreateSourceReaderFromURL(PCWSTR(pw.as_ptr()), &attrs).map_err(|e| format!("Cannot open video for decoding: {e}"))?;
    reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).map_err(mf_err)?;
    reader.SetStreamSelection(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, true).map_err(mf_err)?;
    let build = |with_rate: bool| -> Result<IMFMediaType, String> {
        let t = MFCreateMediaType().map_err(mf_err)?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(mf_err)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).map_err(mf_err)?;
        if with_rate {
            t.SetUINT64(&MF_MT_FRAME_RATE, packed_ratio(fps, 1)).map_err(mf_err)?;
        }
        t.SetUINT64(&MF_MT_FRAME_SIZE, packed_size(w, h)).map_err(mf_err)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(mf_err)?;
        t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, packed_ratio(1, 1)).map_err(mf_err)?;
        t.SetUINT32(&MF_MT_DEFAULT_STRIDE, w * 4).map_err(mf_err)?;
        Ok(t)
    };
    let video_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let mut result = if set_rate {
        let t = build(true)?;
        reader.SetCurrentMediaType(video_idx, None, &t)
    } else {
        Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
    };
    if result.is_err() {
        // Retry without forcing the frame rate; the source cadence is used.
        let t = build(false)?;
        result = reader.SetCurrentMediaType(video_idx, None, &t);
    }
    result.map_err(|e| format!("Cannot configure video conversion: {e}"))?;
    let actual = reader.GetCurrentMediaType(video_idx).map_err(mf_err)?;
    let stride = actual.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|v| v as i32).unwrap_or((w * 4) as i32);
    // SetCurrentPosition requires VT_I8; PROPVARIANT::from(u64) would be VT_UI8 and fail with E_INVALIDARG.
    let pos = PROPVARIANT::from(start_100ns as i64);
    reader.SetCurrentPosition(&GUID::from_u128(0), &pos).map_err(mf_err)?;
    Ok((reader, stride))
}

unsafe fn read_video(reader: &IMFSourceReader) -> Result<(Option<IMFSample>, i64, u32), String> {
    let mut actual = 0u32;
    let mut flags = 0u32;
    let mut ts = 0i64;
    let mut sample: Option<IMFSample> = None;
    reader
        .ReadSample(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, 0, Some(&mut actual), Some(&mut flags), Some(&mut ts), Some(&mut sample))
        .map_err(mf_err)?;
    Ok((sample, ts, flags))
}

/// Copy RGB32 scanlines into a top-down opaque BGRA buffer of `w × h`.
/// `stride` is the row pitch in bytes; a negative value means bottom-up rows.
fn copy_rgb32_to_bgra(bytes: &[u8], w: u32, h: u32, stride: i32) -> Result<Vec<u8>, String> {
    let row_bytes = (w * 4) as usize;
    let need = row_bytes * h as usize;
    if bytes.len() < need {
        return Err("Decoded frame buffer is smaller than expected.".into());
    }
    let stride = if stride == 0 { row_bytes as i32 } else { stride };
    let abs_s = stride.unsigned_abs() as usize;
    let mut out = vec![0u8; need];
    for y in 0..h as usize {
        let src_row = if stride > 0 { y } else { h as usize - 1 - y };
        let off = src_row * abs_s;
        if off + row_bytes > bytes.len() {
            return Err("Decoded frame buffer has an unexpected stride.".into());
        }
        out[y * row_bytes..(y + 1) * row_bytes].copy_from_slice(&bytes[off..off + row_bytes]);
    }
    let mut i = 3usize;
    while i < out.len() {
        out[i] = 255;
        i += 4;
    }
    Ok(out)
}

/// Guess the real RGB32 row pitch when the buffer exposes no 2D description.
/// Media Foundation aligns scanlines (often to 64 bytes) and may pad the
/// height too, so the media type's default stride can be smaller than the pitch.
fn guess_rgb32_stride(len: usize, w: u32, h: u32, reported: i32) -> i32 {
    let row = (w * 4) as usize;
    for align in [64usize, 32, 16, 8, 4] {
        let pitch = (row + align - 1) & !(align - 1);
        if pitch * h as usize <= len {
            return pitch as i32;
        }
    }
    reported
}

/// Copy one RGB32 sample (as delivered by the source reader) into a top-down
/// opaque BGRA buffer of `w × h`. Uses IMF2DBuffer so the real row pitch is
/// honoured, with a conservative fallback for plain contiguous buffers.
unsafe fn sample_to_bgra(sample: &IMFSample, w: u32, h: u32, reported_stride: i32) -> Result<Vec<u8>, String> {
    let buf = sample.ConvertToContiguousBuffer().map_err(mf_err)?;
    if let Ok(buf2d) = buf.cast::<IMF2DBuffer>() {
        let mut ptr: *mut u8 = std::ptr::null_mut();
        let mut pitch = 0i32;
        if buf2d.Lock2D(&mut ptr, &mut pitch).is_ok() {
            let res = if ptr.is_null() || pitch == 0 {
                Err("Decoded frame buffer is empty.".to_string())
            } else {
                let len = pitch.unsigned_abs() as usize * h as usize;
                let bytes = std::slice::from_raw_parts(ptr, len);
                copy_rgb32_to_bgra(bytes, w, h, pitch)
            };
            let _ = buf2d.Unlock2D();
            return res;
        }
    }
    let mut ptr: *mut u8 = std::ptr::null_mut();
    let mut len = 0u32;
    buf.Lock(&mut ptr, None, Some(&mut len)).map_err(mf_err)?;
    let res = if ptr.is_null() || len == 0 {
        Err("Decoded frame buffer is empty.".to_string())
    } else {
        let bytes = std::slice::from_raw_parts(ptr, len as usize);
        let stride = guess_rgb32_stride(bytes.len(), w, h, reported_stride);
        copy_rgb32_to_bgra(bytes, w, h, stride)
    };
    let _ = buf.Unlock();
    res
}

fn bgra_to_rgba(bgra: &[u8], w: u32, h: u32) -> Result<RgbaImage, String> {
    let n = (w as usize) * (h as usize);
    if bgra.len() < n * 4 {
        return Err("Frame buffer too small.".into());
    }
    let mut rgba = vec![0u8; n * 4];
    for i in 0..n {
        rgba[i * 4] = bgra[i * 4 + 2];
        rgba[i * 4 + 1] = bgra[i * 4 + 1];
        rgba[i * 4 + 2] = bgra[i * 4];
        rgba[i * 4 + 3] = 255;
    }
    RgbaImage::from_raw(w, h, rgba).ok_or_else(|| "Invalid frame size.".into())
}

fn even_dims(w: u32, h: u32) -> (u32, u32) {
    let w = (w.max(16)) & !1;
    let h = (h.max(16)) & !1;
    (w, h)
}

fn scaled_even(w: u32, h: u32, scale: f32) -> (u32, u32) {
    let nw = ((w as f32) * scale).round().max(16.0) as u32;
    let nh = ((h as f32) * scale).round().max(16.0) as u32;
    even_dims(nw, nh)
}

fn fit_width(w: u32, h: u32, target_w: u32) -> (u32, u32) {
    if w <= target_w {
        let (ew, eh) = even_dims(w, h);
        return (ew, eh);
    }
    let nh = ((h as f64) * (target_w as f64) / (w as f64)).round().max(2.0) as u32;
    even_dims(target_w, nh)
}

/// Extract one preview frame near `at_ms` at up to ~480 px wide.
fn extract_preview(path: &Path, at_ms: u64, probe: &Probe) -> Option<RgbaImage> {
    unsafe {
        let _ = mf_start();
        let (pw, ph) = fit_width(probe.width, probe.height, 480);
        let (reader, stride) = match open_video_reader(path, pw, ph, probe.fps.min(30), at_ms * 10_000, false) {
            Ok(v) => v,
            Err(_) => return None,
        };
        for _ in 0..90 {
            let (sample, _ts, flags) = match read_video(&reader) {
                Ok(v) => v,
                Err(_) => return None,
            };
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return None;
            }
            let Some(sample) = sample else { continue };
            let Ok(bgra) = sample_to_bgra(&sample, pw, ph, stride) else { continue };
            return bgra_to_rgba(&bgra, pw, ph).ok();
        }
        None
    }
}

/// Decode one frame from a video file and return a history thumbnail PNG.
/// Used for exported files without a loaded preview and to backfill older
/// history records that were saved before recordings carried a preview.
pub(crate) fn video_thumbnail_png(path: &Path) -> Option<Vec<u8>> {
    let probe = probe_video(path).ok()?;
    let at = (probe.duration_ms / 4).min(1000);
    let img = extract_preview(path, at, &probe)?;
    crate::pipeline::thumbnail_png(&img)
}

struct Resampler {
    in_rate: u32,
    t: f64,
    prev: [f32; 2],
    have_prev: bool,
}

impl Resampler {
    fn new(in_rate: u32) -> Self {
        Self { in_rate: in_rate.max(8000), t: 0.0, prev: [0.0, 0.0], have_prev: false }
    }
    fn push(&mut self, cur: [f32; 2], out: &mut Vec<i16>) {
        if !self.have_prev {
            self.prev = cur;
            self.have_prev = true;
            self.t = 0.0;
            return;
        }
        let ratio = self.in_rate as f64 / 48000.0;
        let mut f = self.t;
        let mut guard = 0;
        while f < 1.0 && guard < 64 {
            let s0 = self.prev[0] + (cur[0] - self.prev[0]) * f as f32;
            let s1 = self.prev[1] + (cur[1] - self.prev[1]) * f as f32;
            out.push((s0.clamp(-1.0, 1.0) * 32767.0).round() as i16);
            out.push((s1.clamp(-1.0, 1.0) * 32767.0).round() as i16);
            f += ratio;
            guard += 1;
        }
        self.t = f - 1.0;
        self.prev = cur;
    }
}

fn decode_pcm_frames(bytes: &[u8], bits: u32, channels: usize, is_float: bool, out: &mut Vec<[f32; 2]>) {
    let ch = channels.max(1);
    match (bits, is_float) {
        (16, false) => {
            let bps = 2usize;
            let frames = bytes.len() / (bps * ch);
            for f in 0..frames {
                let base = f * ch * bps;
                let rd = |c: usize| -> f32 {
                    let i = base + c.min(ch - 1) * bps;
                    i16::from_le_bytes([bytes[i], bytes[i + 1]]) as f32 / 32768.0
                };
                let l = rd(0);
                let r = rd(1);
                out.push([l, r]);
            }
        }
        (24, false) => {
            let bps = 3usize;
            let frames = bytes.len() / (bps * ch);
            for f in 0..frames {
                let base = f * ch * bps;
                let rd = |c: usize| -> f32 {
                    let i = base + c.min(ch - 1) * bps;
                    let v = (bytes[i] as i32) | ((bytes[i + 1] as i32) << 8) | ((bytes[i + 2] as i8 as i32) << 16);
                    v as f32 / 8_388_608.0
                };
                out.push([rd(0), rd(1)]);
            }
        }
        (32, true) => {
            let bps = 4usize;
            let frames = bytes.len() / (bps * ch);
            for f in 0..frames {
                let base = f * ch * bps;
                let rd = |c: usize| -> f32 {
                    let i = base + c.min(ch - 1) * bps;
                    f32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]])
                };
                out.push([rd(0), rd(1)]);
            }
        }
        (32, false) => {
            let bps = 4usize;
            let frames = bytes.len() / (bps * ch);
            for f in 0..frames {
                let base = f * ch * bps;
                let rd = |c: usize| -> f32 {
                    let i = base + c.min(ch - 1) * bps;
                    i32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]) as f32 / 2_147_483_648.0
                };
                out.push([rd(0), rd(1)]);
            }
        }
        _ => {}
    }
}

fn flush_audio_chunk(writer: &Mp4Writer, chunk: &mut Vec<i16>, written_frames: &mut u64) -> Result<(), String> {
    let frames = chunk.len() / 2;
    if frames == 0 {
        chunk.clear();
        return Ok(());
    }
    let ts = (*written_frames as i64) * 10_000_000 / 48000;
    let dur = (frames as i64) * 10_000_000 / 48000;
    writer.write_pcm(chunk, ts, dur)?;
    *written_frames += frames as u64;
    chunk.clear();
    Ok(())
}

/// Second pass: decode the audio stream to PCM 16-bit, convert to 48 kHz stereo
/// and write it into the MP4 writer.
fn audio_pass(job: &ExportJob, writer: &Mp4Writer, prog: &Progress, start_100: u64, end_100: u64) -> Result<u64, String> {
    unsafe {
        let attrs = reader_attrs()?;
        let pw = crate::util::wide(&job.src.to_string_lossy());
        let reader = MFCreateSourceReaderFromURL(PCWSTR(pw.as_ptr()), &attrs).map_err(mf_err)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).map_err(mf_err)?;
        reader.SetStreamSelection(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, true).map_err(mf_err)?;
        let audio_idx = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let want = MFCreateMediaType().map_err(mf_err)?;
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(mf_err)?;
        want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).map_err(mf_err)?;
        if reader.SetCurrentMediaType(audio_idx, None, &want).is_err() {
            let want2 = MFCreateMediaType().map_err(mf_err)?;
            want2.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(mf_err)?;
            want2.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).map_err(mf_err)?;
            want2.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(mf_err)?;
            want2.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000).map_err(mf_err)?;
            want2.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).map_err(mf_err)?;
            reader.SetCurrentMediaType(audio_idx, None, &want2).map_err(|e| format!("Cannot decode audio: {e}"))?;
        }
        let out_t = reader.GetCurrentMediaType(audio_idx).map_err(mf_err)?;
        let bits = out_t.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE).unwrap_or(16);
        let rate = out_t.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(48000);
        let channels = out_t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2).max(1) as usize;
        let is_float = out_t.GetGUID(&MF_MT_SUBTYPE).map(|g| g == MFAudioFormat_Float).unwrap_or(false);
        // VT_I8 as required by IMFSourceReader::SetCurrentPosition.
        let pos = PROPVARIANT::from(start_100 as i64);
        reader.SetCurrentPosition(&GUID::from_u128(0), &pos).map_err(mf_err)?;

        let range_ms = job.end_ms.saturating_sub(job.start_ms).max(1);
        let max_out_frames = range_ms * 48 + 4800;
        let mut resampler = Resampler::new(rate);
        let mut chunk: Vec<i16> = Vec::with_capacity(4800 * 2);
        let mut chunk_start_frames: u64 = 0;
        let mut written: u64 = 0;
        let mut frames_in: Vec<[f32; 2]> = Vec::new();
        let mut processed_any = false;
        loop {
            if prog.cancel.load(Ordering::SeqCst) {
                return Err("Export canceled.".into());
            }
            if written + ((chunk.len() / 2) as u64) >= max_out_frames {
                break;
            }
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample: Option<IMFSample> = None;
            reader
                .ReadSample(audio_idx, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))
                .map_err(mf_err)?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let st = sample.GetSampleTime().unwrap_or(ts);
            if processed_any && st >= end_100 as i64 {
                break;
            }
            processed_any = true;
            let buf = sample.ConvertToContiguousBuffer().map_err(mf_err)?;
            let mut ptr: *mut u8 = std::ptr::null_mut();
            let mut len = 0u32;
            buf.Lock(&mut ptr, None, Some(&mut len)).map_err(mf_err)?;
            frames_in.clear();
            if !ptr.is_null() && len > 0 {
                let slice = std::slice::from_raw_parts(ptr, len as usize);
                decode_pcm_frames(slice, bits, channels, is_float, &mut frames_in);
            }
            let _ = buf.Unlock();
            for fr in frames_in.iter() {
                resampler.push(*fr, &mut chunk);
            }
            if chunk.len() >= 4800 * 2 {
                if chunk_start_frames == 0 {
                    chunk_start_frames = 0;
                }
                flush_audio_chunk(writer, &mut chunk, &mut written)?;
            }
            let out_so_far = (written + (chunk.len() / 2) as u64) as f64 / max_out_frames as f64;
            let pct = 78.0 + out_so_far.clamp(0.0, 1.0) * 21.0;
            prog.pct.store(pct as u32, Ordering::SeqCst);
        }
        flush_audio_chunk(writer, &mut chunk, &mut written)?;
        let _ = chunk_start_frames;
        Ok(written)
    }
}

fn export_mp4(job: &ExportJob, prog: &Progress) -> Result<ExportSummary, String> {
    let _ = std::fs::remove_file(&job.dst);
    let (w, h) = even_dims(job.width, job.height);
    let fps = job.fps.clamp(5, 60);
    let start_100 = job.start_ms * 10_000;
    let end_100 = job.end_ms * 10_000;
    let range_ms = job.end_ms.saturating_sub(job.start_ms).max(1);
    let expected = (((range_ms as f64) * (fps as f64) / 1000.0).ceil() as u32).max(1) + 2;
    let want_audio = job.keep_audio && job.source_has_audio;

    let (reader, stride) = unsafe { open_video_reader(&job.src, w, h, fps, start_100, true)? };
    let writer = match Mp4Writer::open(&job.dst, w, h, fps, job.quality, want_audio, true) {
        Ok(wr) => wr,
        Err(e) => {
            let _ = std::fs::remove_file(&job.dst);
            return Err(format!("Could not create the MP4 encoder: {e}"));
        }
    };
    let fdur = writer.frame_duration_ns();
    let mut frames: u32 = 0;
    let mut first = true;
    let mut warning: Option<String> = None;
    loop {
        if prog.cancel.load(Ordering::SeqCst) {
            drop(writer);
            let _ = std::fs::remove_file(&job.dst);
            return Err("Export canceled.".into());
        }
        if frames >= expected {
            break;
        }
        let (sample, ts, flags) = unsafe { read_video(&reader)? };
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
        let Some(sample) = sample else { continue };
        if !first && ts > 0 && ts as u64 >= end_100 {
            break;
        }
        first = false;
        let Ok(bgra) = (unsafe { sample_to_bgra(&sample, w, h, stride) }) else { continue };
        writer.write_frame(&bgra, frames as i64 * fdur, fdur)?;
        frames += 1;
        if frames % 4 == 0 || frames == expected {
            let pct = (frames as f64 / expected as f64).clamp(0.0, 1.0) * 76.0;
            prog.pct.store(pct as u32, Ordering::SeqCst);
        }
    }
    drop(reader);
    if frames == 0 {
        drop(writer);
        let _ = std::fs::remove_file(&job.dst);
        return Err("No video frames could be decoded in the selected range.".into());
    }
    if writer.has_audio() {
        prog.pct.store(78, Ordering::SeqCst);
        match audio_pass(job, &writer, prog, start_100, end_100) {
            Ok(n) => {
                if n == 0 {
                    warning = Some("No audio samples were found in the selected range.".into());
                }
            }
            Err(e) if e == "Export canceled." => {
                drop(writer);
                let _ = std::fs::remove_file(&job.dst);
                return Err(e);
            }
            Err(e) => {
                warning = Some(format!("Audio was skipped: {e}"));
            }
        }
    }
    writer.finish().map_err(|e| {
        let _ = std::fs::remove_file(&job.dst);
        format!("Could not finalize the MP4 file: {e}")
    })?;
    prog.pct.store(100, Ordering::SeqCst);
    Ok(ExportSummary { path: job.dst.clone(), width: w, height: h, frames, warning })
}

fn export_gif(job: &ExportJob, prog: &Progress) -> Result<ExportSummary, String> {
    let _ = std::fs::remove_file(&job.dst);
    let (w, h) = fit_width(job.width, job.height, job.gif_width.clamp(160, 1920));
    let gif_fps = job.gif_fps.clamp(5, 30);
    let start_100 = job.start_ms * 10_000;
    let end_100 = job.end_ms * 10_000;
    let range_ms = job.end_ms.saturating_sub(job.start_ms).max(1);
    let expected = (((range_ms as f64) * (gif_fps as f64) / 1000.0).ceil() as u32).clamp(1, 1500);
    let (reader, stride) = unsafe { open_video_reader(&job.src, w, h, gif_fps, start_100, true)? };
    let file = std::fs::File::create(&job.dst).map_err(|e| format!("Cannot create GIF file: {e}"))?;
    let mut enc = GifEncoder::new_with_speed(BufWriter::new(file), 15);
    enc.set_repeat(Repeat::Infinite).map_err(|e| format!("GIF encoder: {e}"))?;
    let delay = Delay::from_numer_denom_ms(1000, gif_fps);
    let mut frames: u32 = 0;
    let mut first = true;
    loop {
        if prog.cancel.load(Ordering::SeqCst) {
            drop(enc);
            let _ = std::fs::remove_file(&job.dst);
            return Err("Export canceled.".into());
        }
        if frames >= expected {
            break;
        }
        let (sample, ts, flags) = unsafe { read_video(&reader)? };
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
        let Some(sample) = sample else { continue };
        if !first && ts > 0 && ts as u64 >= end_100 {
            break;
        }
        first = false;
        let Ok(bgra) = (unsafe { sample_to_bgra(&sample, w, h, stride) }) else { continue };
        let rgba = bgra_to_rgba(&bgra, w, h)?;
        enc.encode_frame(Frame::from_parts(rgba, 0, 0, delay)).map_err(|e| {
            let _ = std::fs::remove_file(&job.dst);
            format!("GIF encode failed: {e}")
        })?;
        frames += 1;
        let pct = (frames as f64 / expected as f64).clamp(0.0, 1.0) * 100.0;
        prog.pct.store(pct as u32, Ordering::SeqCst);
    }
    drop(reader);
    drop(enc);
    if frames == 0 {
        let _ = std::fs::remove_file(&job.dst);
        return Err("No video frames could be decoded in the selected range.".into());
    }
    prog.pct.store(100, Ordering::SeqCst);
    Ok(ExportSummary { path: job.dst.clone(), width: w, height: h, frames, warning: None })
}

fn run_export(job: ExportJob, prog: Arc<Progress>) -> Result<ExportSummary, String> {
    let res = if job.gif { export_gif(&job, &prog) } else { export_mp4(&job, &prog) };
    if res.is_err() {
        let _ = std::fs::remove_file(&job.dst);
    }
    res
}

fn unique_export_path(src: &Path, suffix: &str, ext: &str) -> PathBuf {
    let dir = src.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "video".into());
    let mut n = 0u32;
    loop {
        let name = if n == 0 { format!("{stem}{suffix}.{ext}") } else { format!("{stem}{suffix}-{n}.{ext}") };
        let p = dir.join(name);
        if !p.exists() {
            return p;
        }
        n += 1;
    }
}

// ===========================================================================
// Window state and drawing
// ===========================================================================

struct Busy {
    id: u64,
    progress: Arc<Progress>,
    started: Instant,
    gif: bool,
    out_w: u32,
    out_h: u32,
}

struct ExportDone {
    id: u64,
    gif: bool,
    result: Result<ExportSummary, String>,
}

struct VtState {
    hwnd: HWND,
    surface: Surface,
    input: UiInput,
    theme: Theme,
    s: f32,
    cursor_kind: CursorKind,
    path: Option<PathBuf>,
    probe: Option<Probe>,
    preview: Option<RgbaImage>,
    preview_key: u64,
    preview_drawn: Option<u64>,
    trim_start_ms: f32,
    trim_end_ms: f32,
    slider_drag: Option<u8>,
    quality: f32,
    scale_idx: usize,
    fps_idx: usize,
    keep_audio: bool,
    gif_w_idx: usize,
    gif_fps_idx: usize,
    busy: Option<Busy>,
    next_job: u64,
    last: Option<ExportSummary>,
    status: String,
    error: Option<String>,
}

const SCALES: [f32; 3] = [1.0, 0.75, 0.5];
const SCALE_LABELS: [&str; 3] = ["100%", "75%", "50%"];
const FPS_OPTS: [u32; 3] = [24, 30, 60];
const FPS_LABELS: [&str; 3] = ["24 fps", "30 fps", "60 fps"];
const GIF_WIDTHS: [u32; 3] = [480, 640, 960];
const GIF_WIDTH_LABELS: [&str; 3] = ["480 px", "640 px", "960 px"];
const GIF_FPS_OPTS: [u32; 3] = [10, 12, 15];
const GIF_FPS_LABELS: [&str; 3] = ["10 fps", "12 fps", "15 fps"];

pub fn register(icon: HICON) {
    unsafe {
        let class_w = crate::util::wide(CLASS_VIDEO_TOOLS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(vt_proc),
            hInstance: hinstance(),
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
}

fn win_size(s: f32) -> (i32, i32) {
    ((980.0 * s).round() as i32, (680.0 * s).round() as i32)
}

pub fn open_video_tools() {
    unsafe {
        let class_w = crate::util::wide(CLASS_VIDEO_TOOLS);
        if let Ok(existing) = FindWindowW(PCWSTR(class_w.as_ptr()), PCWSTR::null()) {
            if !existing.0.is_null() {
                let _ = ShowWindow(existing, SW_SHOW);
                force_foreground(existing.0 as isize);
                return;
            }
        }
        let (cx, cy) = cursor_pos();
        let s = scale_for_point(cx, cy).clamp(1.0, 4.0);
        let (w, h) = win_size(s);
        let r = center_on_primary_monitor(w, h);
        let st = Box::new(VtState {
            hwnd: null_hwnd(),
            surface: Surface::new(null_hwnd()),
            input: UiInput::default(),
            theme: app::theme(),
            s,
            cursor_kind: CursorKind::Arrow,
            path: None,
            probe: None,
            preview: None,
            preview_key: 0,
            preview_drawn: None,
            trim_start_ms: 0.0,
            trim_end_ms: 0.0,
            slider_drag: None,
            quality: 78.0,
            scale_idx: 0,
            fps_idx: 1,
            keep_audio: true,
            gif_w_idx: 1,
            gif_fps_idx: 1,
            busy: None,
            next_job: 1,
            last: None,
            status: String::new(),
            error: None,
        });
        let raw = Box::into_raw(st);
        let title_w = crate::util::wide("RustSnip — Video Tools");
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            r.x,
            r.y,
            w,
            h,
            None,
            None,
            hinstance(),
            Some(raw as *const std::ffi::c_void),
        ) {
            Ok(h) => h,
            Err(e) => {
                drop(Box::from_raw(raw));
                crate::toast::show("Video tools failed", &format!("{e}"), crate::toast::ToastKind::Error);
                return;
            }
        };
        if let Some(st) = state(hwnd) {
            st.hwnd = hwnd;
            st.surface.set_hwnd(hwnd);
            st.s = scale_for_window(hwnd).clamp(1.0, 4.0);
            dark_titlebar(hwnd, st.theme.dark);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        force_foreground(hwnd.0 as isize);
    }
}

fn state(hwnd: HWND) -> Option<&'static mut VtState> {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut VtState;
        if ptr.is_null() {
            None
        } else {
            Some(&mut *ptr)
        }
    }
}

impl VtState {
    fn load_video(&mut self, path: PathBuf) {
        self.cancel_busy();
        self.error = None;
        self.last = None;
        self.preview = None;
        self.preview_key += 1;
        match probe_video(&path) {
            Ok(p) => {
                let at = (p.duration_ms / 10).min(3000);
                self.preview = extract_preview(&path, at, &p);
                self.trim_start_ms = 0.0;
                self.trim_end_ms = p.duration_ms.max(1) as f32;
                self.fps_idx = if p.fps <= 26 { 0 } else if p.fps <= 40 { 1 } else { 2 };
                self.keep_audio = p.has_audio;
                self.status = format!("Loaded {} · {:.1}s · {} fps", truncate_chars(&path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), 40), p.duration_ms as f64 / 1000.0, p.fps);
                self.probe = Some(p);
                self.path = Some(path);
            }
            Err(e) => {
                self.probe = None;
                self.path = None;
                self.error = Some(e);
                self.status = "Could not open the video.".into();
            }
        }
    }

    fn cancel_busy(&mut self) {
        if let Some(b) = &self.busy {
            b.progress.cancel.store(true, Ordering::SeqCst);
        }
        self.busy = None;
        unsafe {
            let _ = KillTimer(self.hwnd, TIMER_BUSY);
        }
    }

    fn open_dialog(&mut self) {
        if self.busy.is_some() {
            return;
        }
        let pairs: [(&str, &str); 2] = [("Video files", "*.mp4;*.m4v;*.mov;*.wmv;*.avi;*.mkv"), ("All files", "*.*")];
        let init = self.path.as_ref().and_then(|p| p.parent().map(|d| d.to_path_buf()));
        if let Some(p) = open_file_dialog(self.hwnd.0 as isize, "Open video", &pairs, init.as_deref()) {
            self.load_video(p);
            unsafe {
                let _ = InvalidateRect(self.hwnd, None, false);
            }
        }
    }

    fn start_export(&mut self, gif: bool) {
        if self.busy.is_some() {
            return;
        }
        let Some(path) = self.path.clone() else { return };
        let Some(probe) = self.probe.clone() else { return };
        let dur = probe.duration_ms.max(1) as f32;
        let start_ms = self.trim_start_ms.clamp(0.0, dur) as u64;
        let mut end_ms = self.trim_end_ms.clamp(0.0, dur) as u64;
        if end_ms <= start_ms + 100 {
            self.error = Some("The selected range is too short. Move the trim handles apart.".into());
            return;
        }
        if end_ms > probe.duration_ms {
            end_ms = probe.duration_ms;
        }
        let scale = SCALES[self.scale_idx.min(2)];
        let (w, h) = scaled_even(probe.width, probe.height, scale);
        let fps = FPS_OPTS[self.fps_idx.min(2)];
        let gif_width = GIF_WIDTHS[self.gif_w_idx.min(2)];
        let gif_fps = GIF_FPS_OPTS[self.gif_fps_idx.min(2)];
        let dst: PathBuf;
        let (out_w, out_h);
        if gif {
            dst = unique_export_path(&path, "_anim", "gif");
            let (gw, gh) = fit_width(probe.width, probe.height, gif_width);
            out_w = gw;
            out_h = gh;
        } else {
            dst = unique_export_path(&path, "_trim", "mp4");
            out_w = w;
            out_h = h;
        }
        let job = ExportJob {
            src: path,
            dst,
            start_ms,
            end_ms,
            width: if gif { probe.width } else { w },
            height: if gif { probe.height } else { h },
            fps,
            quality: self.quality.round().clamp(10.0, 100.0) as u8,
            keep_audio: self.keep_audio,
            source_has_audio: probe.has_audio,
            gif,
            gif_fps,
            gif_width,
        };
        let prog = Arc::new(Progress::new());
        let prog_thread = prog.clone();
        let hwnd_isize = hwnd_to_isize(self.hwnd);
        let id = self.next_job;
        self.next_job = self.next_job.wrapping_add(1).max(1);
        self.error = None;
        self.last = None;
        self.slider_drag = None;
        self.status = if gif { "Encoding GIF…".into() } else { "Encoding MP4…".into() };
        self.busy = Some(Busy { id, progress: prog, started: Instant::now(), gif, out_w, out_h });
        unsafe {
            let _ = SetTimer(self.hwnd, TIMER_BUSY, 100, None);
        }
        std::thread::spawn(move || {
            let result = run_export(job, prog_thread);
            let raw = Box::into_raw(Box::new(ExportDone { id, gif, result }));
            let delivered = if hwnd_isize != 0 {
                unsafe { PostMessageW(hwnd_from_isize(hwnd_isize), WM_APP_VT_DONE, WPARAM(0), LPARAM(raw as isize)).is_ok() }
            } else {
                false
            };
            if !delivered {
                // Window is gone: reclaim the box so the result does not leak.
                unsafe {
                    drop(Box::from_raw(raw));
                }
            }
        });
    }

    fn finish_export(&mut self, done: ExportDone) {
        let was_current = self.busy.as_ref().map(|b| b.id == done.id).unwrap_or(false);
        if was_current {
            self.busy = None;
            unsafe {
                let _ = KillTimer(self.hwnd, TIMER_BUSY);
            }
        }
        match done.result {
            Ok(sum) => {
                // A completed file is always reported, even if the UI already moved on.
                self.finish_success(sum, done.gif, was_current);
            }
            Err(e) => {
                if !was_current {
                    // Result of a canceled or replaced job: ignore it.
                    return;
                }
                let canceled = e == "Export canceled.";
                self.error = Some(e.clone());
                self.status = if canceled { "Export canceled. The partial file was removed.".into() } else { "Export failed.".into() };
                if !canceled {
                    crate::toast::show("Export failed", &e, crate::toast::ToastKind::Error);
                }
            }
        }
    }

    fn finish_success(&mut self, sum: ExportSummary, gif: bool, update_ui: bool) {
        let short = truncate_chars(&sum.path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), 44);
        let mut msg = if sum.warning.is_some() {
            format!("Exported {short} ({} frames)", sum.frames)
        } else {
            format!("Exported {short} ({} frames, {}×{})", sum.frames, sum.width, sum.height)
        };
        if let Some(warn) = &sum.warning {
            msg.push_str(" · ");
            msg.push_str(warn);
        }
        // Register in history with the preview as thumbnail; when no preview
        // is loaded, decode a frame from the exported file instead.
        let cfg = app::cfg();
        let paths = app::paths();
        let thumb = self
            .preview
            .as_ref()
            .and_then(crate::pipeline::thumbnail_png)
            .or_else(|| crate::pipeline::media_thumbnail_png(&sum.path));
        let bytes = std::fs::metadata(&sum.path).map(|m| m.len()).unwrap_or(0);
        let kind = if gif { "gif" } else { "video" };
        if let Err(e) = crate::pipeline::register_history_media(&sum.path, kind, sum.width, sum.height, bytes, thumb, "video tools", &paths, &cfg) {
            paths.log(&format!("history insert (video tools) failed: {e}"));
        }
        app::notify_history_changed();
        crate::toast::show("Export complete", &format!("Saved to {}", sum.path.display()), crate::toast::ToastKind::Success);
        if update_ui {
            self.status = msg;
            self.error = None;
            self.last = Some(sum);
        }
    }

}

// ===========================================================================
// Painting
// ===========================================================================

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let _ = BeginPaint(hwnd, &mut ps);
    let (cw, ch) = client_size(hwnd);
    if cw > 0 && ch > 0 {
        if let Some(st) = state(hwnd) {
            if crate::gfx::snapshot_to_env("video-tools", cw as u32, ch as u32, |c| draw(c, st)) {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                let _ = EndPaint(hwnd, &ps);
                return;
            }
            let mut surf = std::mem::replace(&mut st.surface, Surface::new(hwnd));
            let res = surf.render(cw as u32, ch as u32, |c| draw(c, st));
            st.surface = surf;
            st.cursor_kind = st.input.cursor;
            st.input.finish_frame();
            if matches!(res, Err(RenderError::Recreate)) {
                let _ = InvalidateRect(hwnd, None, false);
            }
        }
    }
    let _ = EndPaint(hwnd, &ps);
}

fn draw(c: &mut Canvas, st: &mut VtState) {
    let s = st.s;
    let (cw, ch) = c.size();
    let theme = st.theme.clone();
    c.clear(theme.bg);
    let mut input = std::mem::take(&mut st.input);
    {
        let mut ui = Ctx { c, input: &mut input, theme: &theme, s };
        ui.c.label_w("Video Tools", Rect::new(24.0 * s, 18.0 * s, 300.0 * s, 28.0 * s), 20.0 * s, W_SEMIBOLD, theme.text);

        // ---- Left column: preview surface + flat details ----
        let prev = Rect::new(24.0 * s, 58.0 * s, 392.0 * s, 240.0 * s);
        ui.c.fill_round(prev, 6.0 * s, theme.surface);
        ui.c.stroke_round(prev.inset(0.5), 5.5 * s, theme.border, 1.0);
        ui.c.push_clip(prev);
        if let Some(probe) = st.probe.clone() {
            let box_r = Rect::new(prev.x + 1.0, prev.y + 1.0, prev.w - 2.0, prev.h - 2.0);
            if let Some(img) = &st.preview {
                let (iw, ih) = (img.width() as f32, img.height() as f32);
                let ar = iw / ih.max(1.0);
                let mut dw = box_r.w;
                let mut dh = dw / ar;
                if dh > box_r.h {
                    dh = box_r.h;
                    dw = dh * ar;
                }
                let dest = Rect::new(box_r.x + (box_r.w - dw) * 0.5, box_r.y + (box_r.h - dh) * 0.5, dw, dh);
                let key = 0x7600_0000 + st.preview_key;
                if st.preview_drawn != Some(key) {
                    if let Some(old) = st.preview_drawn {
                        ui.c.drop_image(old);
                    }
                    st.preview_drawn = Some(key);
                }
                if st.preview_key > 0 {
                    ui.c.ensure_rgba(key, img);
                }
                ui.c.draw_image(key, dest, None, 1.0, true);
            } else {
                ui.c.center_text("Preview unavailable for this file", box_r, 13.0 * s, W_REGULAR, theme.text_secondary);
            }
            let _ = probe;
        } else {
            draw_icon(&mut *ui.c, Icon::Video, Rect::new(prev.center().x - 22.0 * s, prev.center().y - 34.0 * s, 44.0 * s, 44.0 * s), theme.text_disabled, 1.0);
            ui.c.center_text("No video loaded", Rect::new(prev.x, prev.center().y + 16.0 * s, prev.w, 20.0 * s), 13.0 * s, W_REGULAR, theme.text_secondary);
        }
        ui.c.pop_clip();

        let btn_y = prev.bottom() + 12.0 * s;
        let has_video = st.probe.is_some();
        let enabled_open = st.busy.is_none();
        if ui.button_icon(Rect::new(prev.x, btn_y, 190.0 * s, 36.0 * s), Icon::FolderOpen, "Open video…", ButtonKind::Primary, enabled_open) {
            st.open_dialog();
        }
        if ui.button_icon(Rect::new(prev.x + 200.0 * s, btn_y, 192.0 * s, 36.0 * s), Icon::Play, "Play original", ButtonKind::Secondary, has_video && enabled_open) {
            if let Some(p) = &st.path {
                let _ = shell_open_path(&p.to_string_lossy());
            }
        }

        let mut my = btn_y + 52.0 * s;
        if let Some(probe) = st.probe.clone() {
            ui.divider(prev.x, prev.right(), my);
            my += 14.0 * s;
            let rows: Vec<(&str, String)> = vec![
                ("File", st.path.as_ref().and_then(|p| p.file_name()).map(|n| truncate_chars(&n.to_string_lossy(), 30)).unwrap_or_default()),
                ("Duration", format_duration(probe.duration_ms)),
                ("Resolution", format!("{} × {}  ·  {:.0} fps", probe.width, probe.height, probe.fps)),
                ("Audio", if probe.has_audio { "Present".into() } else { "None".into() }),
                ("Size", format_bytes(probe.size)),
            ];
            for (k, v) in rows {
                ui.c.label(k, Rect::new(prev.x, my, 78.0 * s, 20.0 * s), 12.0 * s, theme.text_secondary);
                ui.c.label_w(&v, Rect::new(prev.x + 84.0 * s, my, prev.w - 84.0 * s, 20.0 * s), 12.5 * s, W_MEDIUM, theme.text);
                my += 23.0 * s;
            }
        } else {
            ui.c.label("MP4 · MOV · M4V · WMV · AVI · MKV", Rect::new(prev.x, my, prev.w, 20.0 * s), 12.0 * s, theme.text_secondary);
        }
        let _ = my;

        // ---- Right column: flat sections on the canvas (no panel card) ----
        let rx = 448.0 * s;
        let rw = (cw - rx - 24.0 * s).max(320.0 * s);
        let area = Rect::new(rx, 58.0 * s, rw, (ch - 58.0 * s - 84.0 * s).max(300.0 * s));
        let px = rx;
        let pw = rw;

        if !has_video {
            let cx = area.center().x;
            let cy = area.center().y;
            draw_icon(&mut *ui.c, Icon::Video, Rect::new(cx - 20.0 * s, cy - 46.0 * s, 40.0 * s, 40.0 * s), theme.text_disabled, 1.0);
            ui.c.center_text("Open a video to start.", Rect::new(area.x, cy + 2.0 * s, area.w, 24.0 * s), 14.0 * s, W_REGULAR, theme.text_secondary);
        } else {
            let probe = st.probe.clone().unwrap();
            let dur = probe.duration_ms.max(1) as f32;
            let busy = st.busy.is_some();
            let mut y = area.y + 2.0 * s;

            ui.c.text("TRIM RANGE", Rect::new(px, y, pw, 16.0 * s), 11.0 * s, W_SEMIBOLD, theme.text_secondary, TAlign::Left, TVAlign::Middle, false);
            let range_txt = format!("{:.1}s – {:.1}s  ({:.1}s selected)", st.trim_start_ms / 1000.0, st.trim_end_ms / 1000.0, (st.trim_end_ms - st.trim_start_ms).max(0.0) / 1000.0);
            ui.c.text(&range_txt, Rect::new(px, y, pw, 16.0 * s), 12.0 * s, W_MEDIUM, theme.text, TAlign::Right, TVAlign::Middle, false);
            y += 24.0 * s;

            // Timeline bar with selected range and two handles.
            let track = Rect::new(px + 8.0 * s, y, pw - 16.0 * s, 34.0 * s);
            let x0 = track.x + 2.0 * s;
            let x1 = track.right() - 2.0 * s;
            let sx = x0 + (x1 - x0) * (st.trim_start_ms / dur).clamp(0.0, 1.0);
            let ex = x0 + (x1 - x0) * (st.trim_end_ms / dur).clamp(0.0, 1.0);
            ui.c.fill_round(Rect::new(track.x, track.center().y - 3.0 * s, track.w, 6.0 * s), 3.0 * s, theme.surface_active);
            ui.c.fill_round(Rect::new(sx, track.center().y - 3.0 * s, (ex - sx).max(2.0), 6.0 * s), 3.0 * s, theme.accent);
            let mut drag: Option<u8> = None;
            let min_gap = 100.0f32.min(dur * 0.5);
            if !busy {
                let down = ui.input.mouse_down;
                let p = ui.input.click.or(if down { Some(ui.input.mouse) } else { None });
                if let Some(p) = p {
                    if st.slider_drag.is_some() && !down {
                        st.slider_drag = None;
                    }
                    let hit = track.inset(-8.0 * s);
                    if hit.contains(p) && (down || ui.input.click.is_some()) {
                        let frac = ((p.x - x0) / (x1 - x0)).clamp(0.0, 1.0);
                        let t = frac * dur;
                        let which = match st.slider_drag {
                            Some(h) => h,
                            None => {
                                if (p.x - sx).abs() <= (p.x - ex).abs() + 0.5 { 0 } else { 1 }
                            }
                        };
                        st.slider_drag = Some(which);
                        drag = Some(which);
                        if which == 0 {
                            st.trim_start_ms = t.min(st.trim_end_ms - min_gap).max(0.0);
                        } else {
                            st.trim_end_ms = t.max(st.trim_start_ms + min_gap).min(dur);
                        }
                    } else if ui.input.click.is_some() && !track.inset(-12.0 * s).contains(p) {
                        st.slider_drag = None;
                    }
                    if !down && st.slider_drag.is_some() {
                        // Mouse released: stop dragging after this frame.
                    }
                } else {
                    st.slider_drag = None;
                }
            } else {
                st.slider_drag = None;
            }
            let ty = track.y + 5.0 * s;
            ui.c.fill_round(Rect::new(sx - 5.0 * s, ty, 10.0 * s, 24.0 * s), 4.0 * s, theme.accent_hover);
            ui.c.fill_round(Rect::new(ex - 5.0 * s, ty, 10.0 * s, 24.0 * s), 4.0 * s, theme.accent_hover);
            y += 44.0 * s;

            // Start / end sliders as accessible coarse controls.
            let half = (pw - 16.0 * s) / 2.0;
            ui.c.label("Start", Rect::new(px, y, 50.0 * s, 24.0 * s), 12.0 * s, theme.text_secondary);
            let mut sv = st.trim_start_ms / 1000.0;
            if ui.slider(Rect::new(px + 44.0 * s, y, half - 52.0 * s, 24.0 * s), &mut sv, 0.0, dur / 1000.0, !busy) {
                let t = (sv * 1000.0).clamp(0.0, (st.trim_end_ms - min_gap).max(0.0));
                st.trim_start_ms = t;
            }
            let ex2 = px + half + 16.0 * s;
            ui.c.label("End", Rect::new(ex2, y, 36.0 * s, 24.0 * s), 12.0 * s, theme.text_secondary);
            let mut ev = st.trim_end_ms / 1000.0;
            if ui.slider(Rect::new(ex2 + 32.0 * s, y, half - 40.0 * s, 24.0 * s), &mut ev, 0.0, dur / 1000.0, !busy) {
                let t = (ev * 1000.0).clamp(st.trim_start_ms + min_gap, dur);
                st.trim_end_ms = t;
            }
            let _ = drag;
            y += 40.0 * s;
            ui.divider(px, px + pw, y);
            y += 14.0 * s;

            // ---- MP4 section ----
            ui.c.label_w("EXPORT MP4 · H.264 + AAC", Rect::new(px, y, pw, 16.0 * s), 11.0 * s, W_SEMIBOLD, theme.text_secondary);
            y += 24.0 * s;
            let mp4_enabled = !busy;
            ui.c.label("Quality", Rect::new(px, y, 90.0 * s, 30.0 * s), 13.0 * s, if mp4_enabled { theme.text } else { theme.text_disabled });
            let mut qv = st.quality;
            if ui.slider(Rect::new(px + 86.0 * s, y, 220.0 * s, 30.0 * s), &mut qv, 20.0, 100.0, mp4_enabled) {
                st.quality = qv.round().clamp(20.0, 100.0);
            }
            ui.c.label(&format!("{:.0}%", st.quality), Rect::new(px + 316.0 * s, y, 60.0 * s, 30.0 * s), 12.5 * s, if mp4_enabled { theme.text } else { theme.text_disabled });
            y += 36.0 * s;
            ui.c.label("Resolution", Rect::new(px, y, 90.0 * s, 32.0 * s), 13.0 * s, if mp4_enabled { theme.text } else { theme.text_disabled });
            if let Some(i) = ui.segmented(Rect::new(px + 86.0 * s, y, 200.0 * s, 32.0 * s), &SCALE_LABELS, st.scale_idx.min(2)) {
                if mp4_enabled {
                    st.scale_idx = i;
                }
            }
            y += 40.0 * s;
            ui.c.label("Frame rate", Rect::new(px, y, 90.0 * s, 32.0 * s), 13.0 * s, if mp4_enabled { theme.text } else { theme.text_disabled });
            if let Some(i) = ui.segmented(Rect::new(px + 86.0 * s, y, 258.0 * s, 32.0 * s), &FPS_LABELS, st.fps_idx.min(2)) {
                if mp4_enabled {
                    st.fps_idx = i;
                }
            }
            y += 40.0 * s;
            let mut ka = st.keep_audio && probe.has_audio;
            let audio_available = probe.has_audio && mp4_enabled;
            if !probe.has_audio {
                ui.c.label("Keep audio (source has no audio track)", Rect::new(px, y, pw, 30.0 * s), 12.0 * s, theme.text_disabled);
            } else if ui.checkbox(Rect::new(px, y, pw, 26.0 * s), "Keep audio (AAC 48 kHz stereo)", ka, audio_available) {
                ka = !ka;
                st.keep_audio = ka;
            }
            y += 32.0 * s;
            let out_dims = scaled_even(probe.width, probe.height, SCALES[st.scale_idx.min(2)]);
            let mp4_btn_label = format!("Export MP4  ·  {}×{} @ {}", out_dims.0, out_dims.1, FPS_OPTS[st.fps_idx.min(2)]);
            if ui.button_icon(Rect::new(px, y, 230.0 * s, 36.0 * s), Icon::Video, &mp4_btn_label, ButtonKind::Primary, !busy && has_video) {
                st.start_export(false);
            }
            y += 48.0 * s;
            ui.divider(px, px + pw, y);
            y += 14.0 * s;

            // ---- GIF section ----
            ui.c.label_w("EXPORT GIF", Rect::new(px, y, pw, 16.0 * s), 11.0 * s, W_SEMIBOLD, theme.text_secondary);
            y += 24.0 * s;
            ui.c.label("Width", Rect::new(px, y, 90.0 * s, 32.0 * s), 13.0 * s, if mp4_enabled { theme.text } else { theme.text_disabled });
            if let Some(i) = ui.segmented(Rect::new(px + 86.0 * s, y, 220.0 * s, 32.0 * s), &GIF_WIDTH_LABELS, st.gif_w_idx.min(2)) {
                if mp4_enabled {
                    st.gif_w_idx = i;
                }
            }
            y += 38.0 * s;
            ui.c.label("Frame rate", Rect::new(px, y, 90.0 * s, 32.0 * s), 13.0 * s, if mp4_enabled { theme.text } else { theme.text_disabled });
            if let Some(i) = ui.segmented(Rect::new(px + 86.0 * s, y, 258.0 * s, 32.0 * s), &GIF_FPS_LABELS, st.gif_fps_idx.min(2)) {
                if mp4_enabled {
                    st.gif_fps_idx = i;
                }
            }
            y += 38.0 * s;
            let gd = fit_width(probe.width, probe.height, GIF_WIDTHS[st.gif_w_idx.min(2)]);
            if ui.button_icon(Rect::new(px, y, 230.0 * s, 36.0 * s), Icon::Gif, &format!("Export GIF  ·  {}×{}", gd.0, gd.1), ButtonKind::Secondary, !busy && has_video) {
                st.start_export(true);
            }
            y += 44.0 * s;
            let _ = y;
            // Busy overlay strip at the bottom of the column.
            if let Some(b) = &st.busy {
                let pct = b.progress.pct.load(Ordering::SeqCst).min(100);
                let canceling = b.progress.cancel.load(Ordering::SeqCst);
                let bar = Rect::new(px, area.bottom() - 62.0 * s, pw - 190.0 * s, 10.0 * s);
                ui.c.fill_round(bar, 5.0 * s, theme.surface_active);
                ui.c.fill_round(Rect::new(bar.x, bar.y, (bar.w * pct as f32 / 100.0).max(4.0), bar.h), 5.0 * s, theme.accent);
                let el = b.started.elapsed().as_secs_f32();
                let what = if b.gif { "GIF" } else { "MP4" };
                let line = if canceling {
                    format!("Canceling… {pct}%  ·  {:.1}s", el)
                } else {
                    format!("Encoding {what}… {pct}%  ·  {:.1}s", el)
                };
                ui.c.label(&line, Rect::new(px, area.bottom() - 44.0 * s, pw - 200.0 * s, 20.0 * s), 12.0 * s, theme.text_secondary);
                let cancel_label = if canceling { "Canceling…" } else { "Cancel export" };
                if ui.button(Rect::new(area.right() - 150.0 * s, area.bottom() - 58.0 * s, 130.0 * s, 34.0 * s), cancel_label, ButtonKind::Danger, !canceling) {
                    b.progress.cancel.store(true, Ordering::SeqCst);
                    st.status = "Canceling…".into();
                }
            }
        }

        // ---- Bottom status line (flat, hairline on top) ----
        let bar = Rect::new(24.0 * s, ch - 68.0 * s, cw - 48.0 * s, 48.0 * s);
        ui.divider(bar.x, bar.right(), bar.y);
        let mut tx = bar.x;
        if st.busy.is_some() {
            let pct = st.busy.as_ref().map(|b| b.progress.pct.load(Ordering::SeqCst).min(100)).unwrap_or(0);
            let prog = Rect::new(tx, bar.center().y - 4.0 * s, 180.0 * s, 8.0 * s);
            ui.c.fill_round(prog, 4.0 * s, theme.surface_active);
            ui.c.fill_round(Rect::new(prog.x, prog.y, (prog.w * pct as f32 / 100.0).max(4.0), prog.h), 4.0 * s, theme.accent);
            tx += 194.0 * s;
        }
        let has_last = st.last.is_some() && st.busy.is_none();
        let btns_w = if has_last { 340.0 * s } else { 0.0 };
        let msg_w = (bar.right() - 16.0 * s - tx - btns_w).max(120.0 * s);
        let (msg, col) = if let Some(e) = &st.error {
            (e.clone(), theme.warning)
        } else {
            (st.status.clone(), theme.text_secondary)
        };
        ui.c.label(&truncate_chars(&msg, 110), Rect::new(tx, bar.y, msg_w, bar.h), 12.5 * s, col);
        if has_last {
            let last_path = st.last.as_ref().map(|l| l.path.clone()).unwrap_or_default();
            if ui.button_icon(Rect::new(bar.right() - 16.0 * s - 326.0 * s, bar.y + 8.0 * s, 156.0 * s, 32.0 * s), Icon::Open, "Open exported", ButtonKind::Secondary, true) {
                let _ = shell_open_path(&last_path.to_string_lossy());
            }
            if ui.button_icon(Rect::new(bar.right() - 16.0 * s - 160.0 * s, bar.y + 8.0 * s, 160.0 * s, 32.0 * s), Icon::Folder, "Show in folder", ButtonKind::Secondary, true) {
                let _ = reveal_in_explorer(&last_path);
            }
        }
        ui.draw_tooltip();
    }
    let _ = cw;
    st.cursor_kind = input.cursor;
    input.finish_frame();
    st.input = input;
}

// ===========================================================================
// Window procedure
// ===========================================================================

unsafe extern "system" fn vt_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            // Let DefWindowProc store the caption so taskbar and Alt+Tab show it.
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_SIZE => {
            if let Some(st) = state(hwnd) {
                st.s = scale_for_window(hwnd).clamp(1.0, 4.0);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(st) = state(hwnd) {
                st.input.mouse = Point::new((lparam.0 & 0xFFFF) as u16 as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
                if st.input.mouse_down {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some(st) = state(hwnd) {
                st.input.mouse = Point::new((lparam.0 & 0xFFFF) as u16 as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
                st.input.mouse_down = true;
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(st) = state(hwnd) {
                let p = Point::new((lparam.0 & 0xFFFF) as u16 as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
                st.input.mouse = p;
                st.input.mouse_down = false;
                st.input.click = Some(p);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_BUSY && state(hwnd).is_some() {
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_APP_VT_DONE => {
            if lparam.0 != 0 {
                let done = *Box::from_raw(lparam.0 as *mut ExportDone);
                if let Some(st) = state(hwnd) {
                    st.finish_export(done);
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_APP_REFRESH => {
            if let Some(st) = state(hwnd) {
                st.theme = app::theme();
                dark_titlebar(hwnd, st.theme.dark);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u32 == VK_ESCAPE.0 as u32 {
                if let Some(st) = state(hwnd) {
                    if st.busy.is_some() {
                        st.cancel_busy();
                        st.status = "Export canceled. The partial file was removed.".into();
                        let _ = InvalidateRect(hwnd, None, false);
                        return LRESULT(0);
                    }
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SETCURSOR => {
            if (lparam.0 & 0xFFFF) == 1 {
                if let Some(st) = state(hwnd) {
                    apply_cursor(st.cursor_kind);
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut VtState;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if !ptr.is_null() {
                let mut st = Box::from_raw(ptr);
                if let Some(b) = &st.busy {
                    b.progress.cancel.store(true, Ordering::SeqCst);
                }
                let _ = KillTimer(hwnd, TIMER_BUSY);
                st.surface.clear_images();
                drop(st);
            }
            crate::app::on_ui_window_destroyed(hwnd.0 as isize);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[allow(dead_code)]
fn _unsupported(_: &[IntRect], _: Color, _: TAlign, _: TVAlign, _: &dyn Fn(&mut Ctx, Rect), _: Mp4Writer) {}
#[allow(dead_code)]
fn _keep_make_sample() -> Result<(), String> {
    unsafe { make_sample(&[0u8; 4], 0, 1).map(|_| ()) }
}
