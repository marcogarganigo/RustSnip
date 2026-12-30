//! Screen recording: Media Foundation H.264/AAC MP4 (SinkWriter, hardware
//! transforms requested), WASAPI loopback + microphone audio capture/mixing,
//! streaming GIF recording, the record targets (window / full screen /
//! region), the on-screen record outline and the floating recorder control bar.

use crate::app;
use crate::capture::GdiCapturer;
use crate::config::{Config, Paths, unique_output_path};
use crate::gfx::{Canvas, RenderError, Surface, TAlign, TVAlign, W_MEDIUM, W_SEMIBOLD};
use crate::icons::{draw_icon, Icon};
use crate::imaging;
use crate::pipeline::{self, MediaKind};
use crate::platform::*;
use crate::theme::Theme;
use crate::util::{Color, IntRect, Point, Rect};
use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, RgbaImage};
use std::collections::VecDeque;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{GUID, PCWSTR};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS_RECORDER: &str = "RustSnipRecorder";
const CLASS_RECORD_FRAME: &str = "RustSnipRecordFrame";
pub const WM_APP_REC_DONE: u32 = WM_APP_BASE + 0x36;
const TIMER_RECORDER: usize = 1;
const TIMER_FRAME: usize = 1;
const CANCELED: &str = "Recording canceled.";

static ACTIVE: AtomicBool = AtomicBool::new(false);

/// What a recording captures. `window` != 0 makes the capture area follow the
/// live window bounds; `outline` draws the record frame around the area while
/// recording (it is never part of the video).
#[derive(Clone, Copy, Debug)]
pub struct RecordTarget {
    pub rect: IntRect,
    pub window: isize,
    pub outline: bool,
}

impl RecordTarget {
    /// Fixed screen region (with the on-screen outline).
    pub fn region(rect: IntRect) -> Self {
        Self { rect, window: 0, outline: true }
    }
    /// A window, followed while it moves.
    pub fn window(hwnd: isize, rect: IntRect) -> Self {
        Self { rect, window: hwnd, outline: true }
    }
    /// A whole monitor; no outline, the screen edge is the frame.
    pub fn screen(rect: IntRect) -> Self {
        Self { rect, window: 0, outline: false }
    }
}

/// Clamp a target to the virtual screen and make it recordable: at least
/// 16 x 16 px, and even width and height for the H.264 encoder.
fn record_rect(rect: IntRect, vs: IntRect, gif: bool) -> Option<IntRect> {
    let mut r = rect.intersect(&vs);
    if !gif {
        r.w &= !1;
        r.h &= !1;
    }
    if r.w < 16 || r.h < 16 {
        None
    } else {
        Some(r)
    }
}

/// Keep a capture rectangle of `size` fully inside the virtual screen.
fn clamp_origin(x: i32, y: i32, size: (i32, i32), vs: IntRect) -> (i32, i32) {
    let max_x = (vs.right() - size.0).max(vs.x);
    let max_y = (vs.bottom() - size.1).max(vs.y);
    (x.clamp(vs.x, max_x), y.clamp(vs.y, max_y))
}

/// Top-left corner of the capture rectangle. A window target follows the live
/// window position, kept on-screen; `previous` is kept when the window is
/// minimised or gone.
fn follow_origin(window: isize, size: (i32, i32), vs: IntRect, previous: (i32, i32)) -> (i32, i32) {
    if window == 0 {
        return previous;
    }
    match window_bounds(window) {
        Some(wb) => clamp_origin(wb.x, wb.y, size, vs),
        None => previous,
    }
}

// ===========================================================================
// Media Foundation helpers (shared with video tools)
// ===========================================================================

pub(crate) fn mf_start() -> Result<(), String> {
    unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.map_err(mf_err)
}

pub(crate) fn mf_err(e: windows::core::Error) -> String {
    format!("{e}")
}

pub(crate) fn packed_size(w: u32, h: u32) -> u64 {
    ((w as u64) << 32) | h as u64
}

pub(crate) fn packed_ratio(num: u32, den: u32) -> u64 {
    ((num as u64) << 32) | den.max(1) as u64
}

pub(crate) unsafe fn make_sample(bytes: &[u8], time: i64, duration: i64) -> Result<IMFSample, String> {
    if bytes.is_empty() {
        return Err("Empty media sample.".into());
    }
    let buffer = MFCreateMemoryBuffer(bytes.len() as u32).map_err(mf_err)?;
    let mut ptr: *mut u8 = std::ptr::null_mut();
    buffer.Lock(&mut ptr, None, None).map_err(mf_err)?;
    if ptr.is_null() {
        let _ = buffer.Unlock();
        return Err("Media buffer lock failed.".into());
    }
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
    buffer.Unlock().map_err(mf_err)?;
    buffer.SetCurrentLength(bytes.len() as u32).map_err(mf_err)?;
    let sample = MFCreateSample().map_err(mf_err)?;
    sample.AddBuffer(&buffer).map_err(mf_err)?;
    sample.SetSampleTime(time).map_err(mf_err)?;
    sample.SetSampleDuration(duration).map_err(mf_err)?;
    Ok(sample)
}

pub(crate) struct Mp4Writer {
    writer: IMFSinkWriter,
    video_stream: u32,
    audio_stream: Option<u32>,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Mp4Writer {
    /// Create an MP4 SinkWriter with an H.264 video stream and, when possible,
    /// an AAC stereo 48 kHz audio stream fed with 16-bit PCM.
    pub fn open(path: &Path, width: u32, height: u32, fps: u32, quality: u8, want_audio: bool, prefer_hardware: bool) -> Result<Self, String> {
        let width = (width.max(16)) & !1;
        let height = (height.max(16)) & !1;
        let fps = fps.clamp(5, 60);
        unsafe {
            mf_start()?;
            match Self::open_inner(path, width, height, fps, quality, want_audio, prefer_hardware) {
                Ok(w) => Ok(w),
                Err(first) if want_audio => {
                    let _ = std::fs::remove_file(path);
                    Self::open_inner(path, width, height, fps, quality, false, prefer_hardware)
                        .map_err(|e| format!("{first}; video-only fallback failed: {e}"))
                }
                Err(e) => Err(e),
            }
        }
    }

    unsafe fn open_inner(path: &Path, width: u32, height: u32, fps: u32, quality: u8, want_audio: bool, prefer_hardware: bool) -> Result<Self, String> {
        let path_w = crate::util::wide(&path.to_string_lossy());
        let mut attrs_opt: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs_opt, 4).map_err(mf_err)?;
        let attrs = attrs_opt.ok_or_else(|| "MFCreateAttributes".to_string())?;
        let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, if prefer_hardware { 1 } else { 0 });
        let _ = attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1);

        let writer = MFCreateSinkWriterFromURL(PCWSTR(path_w.as_ptr()), None::<&IMFByteStream>, &attrs).map_err(mf_err)?;

        // Video output H.264.
        let q = (quality.clamp(10, 100) as f64) / 100.0;
        let bitrate_f = (width as f64) * (height as f64) * (fps as f64) * (0.03 + 0.09 * q);
        let bitrate = (bitrate_f.round() as u64).clamp(600_000, 60_000_000) as u32;
        let v_out = MFCreateMediaType().map_err(mf_err)?;
        v_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(mf_err)?;
        v_out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).map_err(mf_err)?;
        v_out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate).map_err(mf_err)?;
        v_out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(mf_err)?;
        v_out.SetUINT64(&MF_MT_FRAME_SIZE, packed_size(width, height)).map_err(mf_err)?;
        v_out.SetUINT64(&MF_MT_FRAME_RATE, packed_ratio(fps, 1)).map_err(mf_err)?;
        v_out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, packed_ratio(1, 1)).map_err(mf_err)?;
        let video_stream = writer.AddStream(&v_out).map_err(mf_err)?;

        // Video input RGB32 (BGRA bytes, top-down).
        let v_in = MFCreateMediaType().map_err(mf_err)?;
        v_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(mf_err)?;
        v_in.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).map_err(mf_err)?;
        v_in.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(mf_err)?;
        v_in.SetUINT64(&MF_MT_FRAME_SIZE, packed_size(width, height)).map_err(mf_err)?;
        v_in.SetUINT64(&MF_MT_FRAME_RATE, packed_ratio(fps, 1)).map_err(mf_err)?;
        v_in.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, packed_ratio(1, 1)).map_err(mf_err)?;
        v_in.SetUINT32(&MF_MT_DEFAULT_STRIDE, width * 4).map_err(mf_err)?;
        v_in.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1).map_err(mf_err)?;
        writer.SetInputMediaType(video_stream, &v_in, None::<&IMFAttributes>).map_err(mf_err)?;

        // Audio output AAC 48 kHz stereo.
        let mut audio_stream = None;
        if want_audio {
            let a_out = MFCreateMediaType().map_err(mf_err)?;
            a_out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(mf_err)?;
            a_out.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC).map_err(mf_err)?;
            a_out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(mf_err)?;
            a_out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000).map_err(mf_err)?;
            a_out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).map_err(mf_err)?;
            a_out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16000).map_err(mf_err)?;
            a_out.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29).map_err(mf_err)?;
            a_out.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0).map_err(mf_err)?;
            let stream = writer.AddStream(&a_out).map_err(|e| format!("audio stream: {e}"))?;
            let a_in = MFCreateMediaType().map_err(mf_err)?;
            a_in.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(mf_err)?;
            a_in.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).map_err(mf_err)?;
            a_in.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(mf_err)?;
            a_in.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48000).map_err(mf_err)?;
            a_in.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).map_err(mf_err)?;
            a_in.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4).map_err(mf_err)?;
            a_in.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 192000).map_err(mf_err)?;
            writer.SetInputMediaType(stream, &a_in, None::<&IMFAttributes>).map_err(|e| format!("audio input: {e}"))?;
            audio_stream = Some(stream);
        }
        writer.BeginWriting().map_err(mf_err)?;
        Ok(Self { writer, video_stream, audio_stream, width, height, fps })
    }

    pub fn has_audio(&self) -> bool {
        self.audio_stream.is_some()
    }

    pub fn write_frame(&self, bgra_top_down: &[u8], timestamp: i64, duration: i64) -> Result<(), String> {
        let need = (self.width as usize) * (self.height as usize) * 4;
        if bgra_top_down.len() < need {
            return Err("Video frame buffer is too small.".into());
        }
        unsafe {
            let sample = make_sample(&bgra_top_down[..need], timestamp, duration)?;
            self.writer.WriteSample(self.video_stream, &sample).map_err(mf_err)
        }
    }

    /// Write interleaved stereo 16-bit PCM samples (48 kHz).
    pub fn write_pcm(&self, samples: &[i16], timestamp: i64, duration: i64) -> Result<(), String> {
        let Some(stream) = self.audio_stream else { return Ok(()) };
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for s in samples {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        unsafe {
            let sample = make_sample(&bytes, timestamp, duration)?;
            self.writer.WriteSample(stream, &sample).map_err(mf_err)
        }
    }

    pub fn frame_duration_ns(&self) -> i64 {
        10_000_000 / self.fps.max(1) as i64
    }

    pub fn finish(self) -> Result<(), String> {
        unsafe { self.writer.Finalize().map_err(mf_err) }
    }
}

// ===========================================================================
// WASAPI audio capture
// ===========================================================================

type AudioQueue = Arc<Mutex<VecDeque<i16>>>;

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
        // Guard against long bursts from an unusual rate.
        let mut guard = 0;
        while f < 1.0 && guard < 32 {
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

#[derive(Clone, Copy)]
enum SampleKind {
    Float32,
    Pcm16,
    Pcm24,
    Pcm32,
}

fn format_kind(pwfx: *const WAVEFORMATEX) -> SampleKind {
    unsafe {
        let fmt = &*pwfx;
        let tag = fmt.wFormatTag;
        let mut float = tag == 3;
        if tag == 0xFFFE {
            let ext = &*(pwfx as *const WAVEFORMATEXTENSIBLE);
            let sub = std::ptr::addr_of!(ext.SubFormat).read_unaligned();
            let float_guid = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
            let pcm_guid = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
            if sub == float_guid {
                float = true;
            } else if sub != pcm_guid {
                float = false;
            }
        }
        if float {
            SampleKind::Float32
        } else {
            match fmt.wBitsPerSample {
                16 => SampleKind::Pcm16,
                24 => SampleKind::Pcm24,
                32 => SampleKind::Pcm32,
                _ => SampleKind::Pcm16,
            }
        }
    }
}

fn run_audio_capture(flow: EDataFlow, loopback: bool, queue: AudioQueue, stop: Arc<AtomicBool>) -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = (|| -> Result<(), String> {
            let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| format!("audio enumerator: {e}"))?;
            let device = enumerator.GetDefaultAudioEndpoint(flow, eConsole).map_err(|e| format!("audio endpoint: {e}"))?;
            let client: IAudioClient = device.Activate::<IAudioClient>(CLSCTX_ALL, None).map_err(|e| format!("audio activate: {e}"))?;
            let pwfx = client.GetMixFormat().map_err(|e| format!("audio format: {e}"))?;
            if pwfx.is_null() {
                return Err("audio mix format is null".into());
            }
            let fmt = *pwfx;
            let kind = format_kind(pwfx);
            let flags = if loopback { AUDCLNT_STREAMFLAGS_LOOPBACK } else { 0 };
            let init = client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 0, 0, pwfx, None);
            CoTaskMemFree(Some(pwfx as *const std::ffi::c_void));
            init.map_err(|e| format!("audio initialize: {e}"))?;
            let capture: IAudioCaptureClient = client.GetService().map_err(|e| format!("audio capture service: {e}"))?;
            client.Start().map_err(|e| format!("audio start: {e}"))?;
            let channels = fmt.nChannels.max(1) as usize;
            let block_align = (fmt.nBlockAlign as usize).max(1);
            let bytes_per_sample = (fmt.wBitsPerSample as usize / 8).max(1);
            let mut resampler = Resampler::new(fmt.nSamplesPerSec);
            let mut out: Vec<i16> = Vec::with_capacity(4096);
            let mut silent_packet: u32 = 0;
            while !stop.load(Ordering::SeqCst) {
                let mut packet = match capture.GetNextPacketSize() {
                    Ok(n) => n,
                    Err(_) => break,
                };
                if packet == 0 {
                    std::thread::sleep(Duration::from_millis(4));
                    continue;
                }
                while packet > 0 && !stop.load(Ordering::SeqCst) {
                    let mut data: *mut u8 = std::ptr::null_mut();
                    let mut frames: u32 = 0;
                    let mut cflags: u32 = 0;
                    if capture.GetBuffer(&mut data, &mut frames, &mut cflags, None, None).is_err() {
                        break;
                    }
                    if frames == 0 {
                        let _ = capture.ReleaseBuffer(0);
                        break;
                    }
                    out.clear();
                    {
                        let silent = (cflags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null();
                        if silent {
                            silent_packet = silent_packet.wrapping_add(frames);
                            // Add silence at the device rate to keep timing.
                            let ratio = fmt.nSamplesPerSec as f64 / 48000.0;
                            let n_out = ((frames as f64) / ratio).round() as usize;
                            for _ in 0..n_out {
                                resampler.push([0.0, 0.0], &mut out);
                            }
                        } else {
                            for i in 0..frames as usize {
                                let base = i * block_align;
                                let read_ch = |ch: usize| -> f32 {
                                    let off = base + ch * bytes_per_sample;
                                    match kind {
                                        SampleKind::Float32 => {
                                            if off + 4 <= frames as usize * block_align {
                                                let p = data.add(off) as *const f32;
                                                *p
                                            } else {
                                                0.0
                                            }
                                        }
                                        SampleKind::Pcm16 => {
                                            let p = data.add(off) as *const i16;
                                            *p as f32 / 32768.0
                                        }
                                        SampleKind::Pcm24 => {
                                            let b0 = *data.add(off) as i32;
                                            let b1 = *data.add(off + 1) as i32;
                                            let b2 = *data.add(off + 2) as i8 as i32;
                                            ((b0 | (b1 << 8) | (b2 << 16)) as f32) / 8_388_608.0
                                        }
                                        SampleKind::Pcm32 => {
                                            let p = data.add(off) as *const i32;
                                            *p as f32 / 2_147_483_648.0
                                        }
                                    }
                                };
                                let l = read_ch(0);
                                let r = if channels > 1 { read_ch(1) } else { l };
                                resampler.push([l, r], &mut out);
                            }
                        }
                    }
                    let _ = capture.ReleaseBuffer(frames);
                    let _ = silent_packet;
                    if !out.is_empty() {
                        let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
                        q.extend(out.iter().copied());
                        let cap_len = 48000 * 2 * 5;
                        if q.len() > cap_len {
                            let drop = q.len() - cap_len;
                            q.drain(..drop);
                        }
                    }
                    packet = match capture.GetNextPacketSize() {
                        Ok(n) => n,
                        Err(_) => 0,
                    };
                }
            }
            let _ = client.Stop();
            Ok(())
        })();
        CoUninitialize();
        result
    }
}

fn spawn_audio(flow: EDataFlow, loopback: bool, stop: Arc<AtomicBool>, log: Arc<Mutex<Vec<String>>>) -> (AudioQueue, std::thread::JoinHandle<()>) {
    let queue: AudioQueue = Arc::new(Mutex::new(VecDeque::new()));
    let q2 = queue.clone();
    let h = std::thread::spawn(move || {
        if let Err(e) = run_audio_capture(flow, loopback, q2, stop) {
            log.lock().unwrap_or_else(|x| x.into_inner()).push(e);
        }
    });
    (queue, h)
}

/// Drain up to `out.len()` samples from the queue into `out`, zero-filling the rest.
fn take_audio_into(queue: &AudioQueue, out: &mut [i16]) {
    out.fill(0);
    let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
    let take = q.len().min(out.len());
    for (dst, src) in out.iter_mut().zip(q.drain(..take)) {
        *dst = src;
    }
}

/// Mix two queues into `out` using `tmp` as scratch (no per-call allocation).
fn mix_audio_into(a: &AudioQueue, b: &AudioQueue, out: &mut [i16], tmp: &mut [i16]) {
    take_audio_into(a, out);
    take_audio_into(b, tmp);
    for (dst, add) in out.iter_mut().zip(tmp.iter()) {
        *dst = ((*dst as i32) + (*add as i32)).clamp(-32768, 32767) as i16;
    }
}

fn clear_audio(queue: &AudioQueue) {
    let mut q = queue.lock().unwrap_or_else(|e| e.into_inner());
    q.clear();
}

// ===========================================================================
// Recorder control bar window
// ===========================================================================

struct RecorderShared {
    stop: AtomicBool,
    /// True when the user discards the recording: stop and delete, do not save.
    cancel: AtomicBool,
    paused: AtomicBool,
    saving: AtomicBool,
    frames: AtomicU64,
    elapsed_ms: AtomicU64,
    countdown_ms: AtomicU32,
    audio_sys: AtomicBool,
    audio_mic: AtomicBool,
    /// True when the MP4 writer really opened an audio stream.
    audio_active: AtomicBool,
    /// On-screen record outline window, or 0 when the target has no outline.
    frame_hwnd: AtomicIsize,
}

impl RecorderShared {
    fn new() -> Self {
        Self {
            stop: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            saving: AtomicBool::new(false),
            frames: AtomicU64::new(0),
            elapsed_ms: AtomicU64::new(0),
            countdown_ms: AtomicU32::new(0),
            audio_sys: AtomicBool::new(false),
            audio_mic: AtomicBool::new(false),
            audio_active: AtomicBool::new(false),
            frame_hwnd: AtomicIsize::new(0),
        }
    }
}

struct CtlState {
    hwnd: HWND,
    surface: Surface,
    theme: Theme,
    s: f32,
    rect: IntRect,
    is_gif: bool,
    fps: u32,
    shared: Arc<RecorderShared>,
    pause_rect: Rect,
    stop_rect: Rect,
    discard_rect: Rect,
    mouse: Point,
}

fn ctl_size(s: f32) -> (i32, i32) {
    ((512.0 * s).round() as i32, (44.0 * s).round() as i32)
}

type WndProc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

pub fn register(icon: HICON) {
    let classes: [(&str, WndProc); 2] = [
        (CLASS_RECORDER, ctl_proc),
        (CLASS_RECORD_FRAME, frame_proc),
    ];
    for (class, proc) in classes {
        unsafe {
            let class_w = crate::util::wide(class);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(proc),
                hInstance: hinstance(),
                hIcon: icon,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: PCWSTR(class_w.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);
        }
    }
}

fn fmt_elapsed(ms: u64) -> String {
    let total_s = ms / 1000;
    let m = total_s / 60;
    let s = total_s % 60;
    format!("{:02}:{:02}", m, s)
}

pub fn start_recording(target: RecordTarget, gif: bool) {
    if ACTIVE.swap(true, Ordering::SeqCst) {
        crate::toast::show("Recording in progress", "Stop the current recording before starting another.", crate::toast::ToastKind::Warning);
        return;
    }
    let window = target.window;
    let mut base = target.rect;
    if window != 0 {
        // The window may have moved since it was picked.
        match window_bounds(window) {
            Some(r) => base = r,
            None => {
                ACTIVE.store(false, Ordering::SeqCst);
                crate::toast::show("Recording", "The selected window is no longer on screen.", crate::toast::ToastKind::Warning);
                return;
            }
        }
    }
    let vs = virtual_screen();
    let Some(rect) = record_rect(base, vs, gif) else {
        ACTIVE.store(false, Ordering::SeqCst);
        crate::toast::show("Recording", "The selected area is too small to record.", crate::toast::ToastKind::Warning);
        return;
    };
    {
        let mut sh = app::lock_shared();
        if sh.recording_active {
            drop(sh);
            ACTIVE.store(false, Ordering::SeqCst);
            crate::toast::show("Recording in progress", "Stop the current recording before starting another.", crate::toast::ToastKind::Warning);
            return;
        }
        sh.recording_active = true;
    }
    let cfg = app::cfg();
    let paths = app::paths();
    let rec = cfg.recording.clone();
    let dir = paths.effective_save_dir(&cfg);
    let _ = std::fs::create_dir_all(&dir);
    let ext = if gif { "gif" } else { "mp4" };
    let output = unique_output_path(&dir, &cfg.file_name_pattern, ext);

    let cx = rect.x + rect.w / 2;
    let cy = rect.y + rect.h / 2;
    let mon = monitor_from_point(cx, cy).unwrap_or_else(primary_monitor);
    let s = (mon.dpi as f32 / 96.0).clamp(1.0, 4.0);
    let (w, h) = ctl_size(s);
    let x = mon.work.x + (mon.work.w - w) / 2;
    let y = mon.work.bottom() - h - 24;
    let shared = Arc::new(RecorderShared::new());
    let mut countdown = rec.countdown_ms.min(10_000);
    if gif {
        countdown = countdown.min(10_000);
    }
    shared.countdown_ms.store(countdown, Ordering::SeqCst);
    let fps = if gif { rec.gif_fps.clamp(2, 30) } else { rec.fps.clamp(5, 60) };
    let st = Box::new(CtlState {
        hwnd: null_hwnd(),
        surface: Surface::new(null_hwnd()),
        theme: Theme::from_mode(cfg.theme),
        s,
        rect,
        is_gif: gif,
        fps,
        shared: shared.clone(),
        pause_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
        stop_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
        discard_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
        mouse: Point::new(-1000.0, -1000.0),
    });
    let raw = Box::into_raw(st);
    let class_w = crate::util::wide(CLASS_RECORDER);
    let title_w = crate::util::wide("RustSnip Recorder");
    let created = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            hinstance(),
            Some(raw as *const std::ffi::c_void),
        )
    };
    let hwnd = match created {
        Ok(h) => h,
        Err(e) => {
            unsafe {
                drop(Box::from_raw(raw));
            }
            ACTIVE.store(false, Ordering::SeqCst);
            app::lock_shared().recording_active = false;
            crate::toast::show("Recording failed", &format!("Could not open the recorder bar: {e}"), crate::toast::ToastKind::Error);
            return;
        }
    };
    unsafe {
        if let Some(cs) = ctl_state(hwnd) {
            cs.hwnd = hwnd;
            cs.surface.set_hwnd(hwnd);
        }
        round_window_region(hwnd, w, h, (6.0 * s) as i32);
        let _ = hide_from_capture(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOW);
        force_foreground(hwnd.0 as isize);
        let _ = SetFocus(hwnd);
        let _ = SetTimer(hwnd, TIMER_RECORDER, 100, None);
    }
    if target.outline {
        // Shown while recording, click-through and excluded from capture.
        let frame = open_record_frame(rect, window);
        shared.frame_hwnd.store(frame, Ordering::SeqCst);
    }
    let job = RecJob {
        rect,
        window,
        vs,
        ctl_hwnd: hwnd_to_isize(hwnd),
        cfg,
        paths,
        output,
        shared,
        thumb: Mutex::new(None),
    };
    // catch_unwind guarantees finish_job always runs, so the recorder bar always
    // closes and the "recording active" flags are always cleared, even on a panic.
    if gif {
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| record_gif_inner(&job)))
                .unwrap_or_else(|_| Err("Recording failed unexpectedly.".to_string()));
            finish_job(job, result, MediaKind::RecordGif);
        });
    } else {
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| record_mp4_inner(&job)))
                .unwrap_or_else(|_| Err("Recording failed unexpectedly.".to_string()));
            finish_job(job, result, MediaKind::RecordMp4);
        });
    }
}

struct RecJob {
    rect: IntRect,
    /// Followed window, or 0 for a fixed rect.
    window: isize,
    vs: IntRect,
    ctl_hwnd: isize,
    cfg: Config,
    paths: Paths,
    output: PathBuf,
    shared: Arc<RecorderShared>,
    /// PNG preview built from the first captured frame, stored in history so
    /// recordings show a real thumbnail next to images.
    thumb: Mutex<Option<Vec<u8>>>,
}

/// Keep a small PNG of the first frame for the history grid.
fn store_first_frame_thumb(job: &RecJob, img: &RgbaImage) {
    if let Ok(mut slot) = job.thumb.lock() {
        if slot.is_none() {
            *slot = pipeline::thumbnail_png(img);
        }
    }
}

fn run_countdown(shared: &RecorderShared, ms: u32) -> Result<(), String> {
    if ms == 0 {
        return Ok(());
    }
    let start = Instant::now();
    let total = Duration::from_millis(ms as u64);
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            shared.countdown_ms.store(0, Ordering::SeqCst);
            return Err(CANCELED.to_string());
        }
        let el = start.elapsed();
        if el >= total {
            break;
        }
        let remain = (total - el).as_millis() as u32;
        shared.countdown_ms.store(remain, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(20));
    }
    shared.countdown_ms.store(0, Ordering::SeqCst);
    Ok(())
}

fn record_mp4_inner(job: &RecJob) -> Result<(), String> {
    let rec = &job.cfg.recording;
    let shared = &job.shared;
    run_countdown(shared, rec.countdown_ms.min(10_000))?;
    let w = job.rect.w as u32;
    let h = job.rect.h as u32;
    let fps = rec.fps.clamp(5, 60);

    let audio_stop = Arc::new(AtomicBool::new(false));
    let audio_log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let mut audio_threads: Vec<std::thread::JoinHandle<()>> = Vec::new();
    let mut sys_q: Option<AudioQueue> = None;
    let mut mic_q: Option<AudioQueue> = None;
    if rec.capture_system_audio {
        shared.audio_sys.store(true, Ordering::SeqCst);
        let (q, hnd) = spawn_audio(eRender, true, audio_stop.clone(), audio_log.clone());
        sys_q = Some(q);
        audio_threads.push(hnd);
    }
    if rec.capture_microphone {
        shared.audio_mic.store(true, Ordering::SeqCst);
        let (q, hnd) = spawn_audio(eCapture, false, audio_stop.clone(), audio_log.clone());
        mic_q = Some(q);
        audio_threads.push(hnd);
    }
    let want_audio = sys_q.is_some() || mic_q.is_some();

    let writer = match Mp4Writer::open(&job.output, w, h, fps, rec.quality, want_audio, rec.prefer_hardware) {
        Ok(wr) => wr,
        Err(e) => {
            audio_stop.store(true, Ordering::SeqCst);
            for hnd in audio_threads {
                let _ = hnd.join();
            }
            return Err(e);
        }
    };
    let writer_has_audio = writer.has_audio();
    shared.audio_active.store(writer_has_audio, Ordering::SeqCst);
    let mut cap = match GdiCapturer::new(job.rect.w, job.rect.h) {
        Ok(c) => c,
        Err(e) => {
            // Stop the audio threads so they do not leak when capture setup fails.
            audio_stop.store(true, Ordering::SeqCst);
            for hnd in audio_threads {
                let _ = hnd.join();
            }
            return Err(e);
        }
    };
    // `frame_ns` is in 100-nanosecond units (the Media Foundation sample time
    // unit), so the wall-clock frame interval is 100 times larger. Using the
    // raw value here made the capture loop run up to 100x too fast and the
    // on-screen timer count several seconds per real second.
    let frame_ns = 10_000_000i64 / fps as i64;
    let frame_dur = Duration::from_nanos((frame_ns * 100) as u64);
    let audio_frames_per_frame = (48000 / fps).max(1) as usize;
    let audio_ns = (audio_frames_per_frame as i64) * 10_000_000 / 48000;
    let mut index: u64 = 0;
    let mut next = Instant::now();
    let mut failure: Option<String> = None;
    // Capture origin: fixed for a region, following the window for a window target.
    let cap_size = (job.rect.w, job.rect.h);
    let mut origin = (job.rect.x, job.rect.y);
    // Reused audio buffers: no allocation per video frame.
    let mut mix_buf = vec![0i16; audio_frames_per_frame * 2];
    let mut tmp_buf = vec![0i16; audio_frames_per_frame * 2];

    loop {
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        if shared.paused.load(Ordering::SeqCst) {
            if let Some(q) = &sys_q {
                clear_audio(q);
            }
            if let Some(q) = &mic_q {
                clear_audio(q);
            }
            std::thread::sleep(Duration::from_millis(12));
            next = Instant::now();
            continue;
        }
        let now = Instant::now();
        if now < next {
            let wait = (next - now).min(Duration::from_millis(4));
            std::thread::sleep(wait);
            continue;
        }
        // Write straight from the capturer's reusable buffer (no extra full-frame copy).
        origin = follow_origin(job.window, cap_size, job.vs, origin);
        let frame_buf = match cap.capture(origin.0, origin.1) {
            Ok(b) => b,
            Err(e) => {
                failure = Some(e);
                break;
            }
        };
        if index == 0 {
            let rgba = crate::util::bgra_to_rgba(frame_buf);
            if let Some(img) = RgbaImage::from_raw(w, h, rgba) {
                store_first_frame_thumb(job, &img);
            }
        }
        let ts = index as i64 * frame_ns;
        if let Err(e) = writer.write_frame(frame_buf, ts, frame_ns) {
            failure = Some(e);
            break;
        }
        if writer_has_audio {
            match (&sys_q, &mic_q) {
                (Some(a), Some(b)) => mix_audio_into(a, b, &mut mix_buf, &mut tmp_buf),
                (Some(a), None) => take_audio_into(a, &mut mix_buf),
                (None, Some(b)) => take_audio_into(b, &mut mix_buf),
                (None, None) => mix_buf.fill(0),
            }
            if let Err(e) = writer.write_pcm(&mix_buf, ts, audio_ns) {
                failure = Some(e);
                break;
            }
        }
        index += 1;
        shared.frames.store(index, Ordering::SeqCst);
        shared.elapsed_ms.store(index * 1000 / fps as u64, Ordering::SeqCst);
        next += frame_dur;
        if next + frame_dur < Instant::now() {
            next = Instant::now();
        }
    }
    drop(cap);
    audio_stop.store(true, Ordering::SeqCst);
    for hnd in audio_threads {
        let _ = hnd.join();
    }
    if let Some(e) = failure {
        return Err(e);
    }
    if shared.cancel.load(Ordering::SeqCst) {
        // Discarded: close the file cleanly so finish_job can delete it on Windows.
        let _ = writer.finish();
        return Err(CANCELED.to_string());
    }
    if index == 0 {
        return Err(CANCELED.to_string());
    }
    writer.finish()?;
    Ok(())
}

fn record_gif_inner(job: &RecJob) -> Result<(), String> {
    let rec = &job.cfg.recording;
    let shared = &job.shared;
    run_countdown(shared, rec.countdown_ms.min(10_000))?;
    let fps = rec.gif_fps.clamp(2, 30);
    let max_frames = (rec.gif_max_seconds.clamp(1, 300) * fps).max(1) as u64;
    let (tw, th) = imaging::fit_size(job.rect.w as u32, job.rect.h as u32, 960, 960);
    let tw = tw.max(2);
    let th = th.max(2);
    let src_w = job.rect.w as u32;
    let src_h = job.rect.h as u32;
    let need_resize = tw != src_w || th != src_h;

    // Set up capture before creating the file or the encoder thread, so a setup
    // failure never leaves a stray file or a dangling encoder.
    let mut cap = GdiCapturer::new(job.rect.w, job.rect.h)?;

    let path = job.output.clone();
    let (tx, rx) = sync_channel::<RgbaImage>(6);
    let encoder = std::thread::spawn(move || -> Result<(), String> {
        let file = File::create(&path).map_err(|e| format!("create GIF: {e}"))?;
        let mut enc = GifEncoder::new_with_speed(BufWriter::new(file), 15);
        enc.set_repeat(Repeat::Infinite).map_err(|e| format!("GIF header: {e}"))?;
        let delay = Delay::from_numer_denom_ms(1000, fps.max(1));
        for frame in rx.iter() {
            enc.encode_frame(Frame::from_parts(frame, 0, 0, delay)).map_err(|e| format!("GIF encode: {e}"))?;
        }
        drop(enc);
        Ok(())
    });

    let interval = Duration::from_micros(1_000_000 / fps.max(1) as u64);
    let mut next = Instant::now();
    let cap_size = (job.rect.w, job.rect.h);
    let mut origin = (job.rect.x, job.rect.y);
    let mut frames: u64 = 0;
    let mut skipped: u64 = 0;
    let mut failure: Option<String> = None;
    loop {
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        if shared.paused.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(12));
            next = Instant::now();
            continue;
        }
        let now = Instant::now();
        if now < next {
            std::thread::sleep((next - now).min(Duration::from_millis(4)));
            continue;
        }
        origin = follow_origin(job.window, cap_size, job.vs, origin);
        let src = match cap.capture(origin.0, origin.1) {
            Ok(s) => s,
            Err(e) => {
                failure = Some(e);
                break;
            }
        };
        let rgba = crate::util::bgra_to_rgba(src);
        let mut img = match RgbaImage::from_raw(src_w, src_h, rgba) {
            Some(i) => i,
            None => {
                failure = Some("Invalid GIF frame buffer.".to_string());
                break;
            }
        };
        if need_resize {
            img = imaging::resize_image(&img, tw, th);
        }
        if frames == 0 {
            store_first_frame_thumb(job, &img);
        }
        match tx.try_send(img) {
            Ok(()) => {}
            Err(std::sync::mpsc::TrySendError::Full(_)) => {
                skipped += 1;
            }
            // The encoder ended (error): leave the loop and report it below.
            Err(std::sync::mpsc::TrySendError::Disconnected(_)) => break,
        }
        frames += 1;
        shared.frames.store(frames, Ordering::SeqCst);
        let displayed = frames.saturating_sub(skipped);
        shared.elapsed_ms.store(displayed.saturating_mul(1000 / fps as u64), Ordering::SeqCst);
        if frames >= max_frames {
            break;
        }
        next += interval;
        if next + interval < Instant::now() {
            next = Instant::now();
        }
    }
    drop(cap);
    drop(tx);
    // Always wait for the encoder so the file is closed before finish_job keeps or removes it.
    let enc_res = encoder.join().map_err(|_| "GIF encoder stopped unexpectedly.".to_string())?;
    if let Some(e) = failure {
        return Err(e);
    }
    if shared.cancel.load(Ordering::SeqCst) {
        return Err(CANCELED.to_string());
    }
    if frames == 0 && enc_res.is_ok() {
        return Err(CANCELED.to_string());
    }
    enc_res?;
    Ok(())
}

fn finish_job(job: RecJob, result: Result<(), String>, kind: MediaKind) {
    let w = job.rect.w as u32;
    let h = job.rect.h as u32;
    let rec = &job.cfg.recording;
    let notify = job.cfg.show_notifications;
    let thumb = job.thumb.lock().ok().and_then(|mut slot| slot.take());
    match result {
        Ok(()) => {
            let detail = match kind {
                MediaKind::RecordGif => {
                    let (tw, th) = imaging::fit_size(w, h, 960, 960);
                    format!("GIF · {}×{} · {} fps", tw, th, rec.gif_fps.clamp(2, 30))
                }
                _ => {
                    let audio = if job.shared.audio_active.load(Ordering::SeqCst) {
                        " · AAC audio"
                    } else {
                        ""
                    };
                    format!("H.264 · {}×{} · {} fps{}", w, h, rec.fps.clamp(5, 60), audio)
                }
            };
            crate::app::lock_shared().recording_active = false;
            pipeline::finish_media(kind, Ok(job.output.clone()), detail, notify, w, h, thumb, &job.cfg, &job.paths);
        }
        Err(e) if e == CANCELED => {
            // Delete the discarded file; the control window shows the toast on the
            // UI thread (WM_APP_REC_DONE), where the toast window is pumped.
            let _ = std::fs::remove_file(&job.output);
            crate::app::lock_shared().recording_active = false;
        }
        Err(e) => {
            let _ = std::fs::remove_file(&job.output);
            crate::app::lock_shared().recording_active = false;
            pipeline::finish_media(kind, Err(e), String::new(), notify, w, h, None, &job.cfg, &job.paths);
        }
    }
    ACTIVE.store(false, Ordering::SeqCst);
    crate::scrolling::post_raw(job.ctl_hwnd, WM_APP_REC_DONE, 0);
}

// ---- control window -------------------------------------------------------

fn ctl_state(hwnd: HWND) -> Option<&'static mut CtlState> {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CtlState;
        if ptr.is_null() {
            None
        } else {
            Some(&mut *ptr)
        }
    }
}

unsafe fn ctl_paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let _ = BeginPaint(hwnd, &mut ps);
    let size = ctl_state(hwnd).map(|s| ctl_size(s.s)).unwrap_or((0, 0));
    if size.0 > 0 {
        if let Some(st) = ctl_state(hwnd) {
            let mut surf = std::mem::replace(&mut st.surface, Surface::new(hwnd));
            let res = surf.render(size.0 as u32, size.1 as u32, |c| ctl_draw(c, st));
            st.surface = surf;
            if matches!(res, Err(RenderError::Recreate)) {
                let _ = InvalidateRect(hwnd, None, false);
            }
        }
    }
    let _ = EndPaint(hwnd, &ps);
}

fn ctl_draw(c: &mut Canvas, st: &mut CtlState) {
    let s = st.s;
    let (w, h) = (ctl_size(s).0 as f32, ctl_size(s).1 as f32);
    c.clear(Color::new(0.0, 0.0, 0.0, 0.0));
    let bar = Rect::new(0.0, 0.0, w, h);
    let dark = st.theme.dark;
    let border = if dark { Color::new(1.0, 1.0, 1.0, 0.11) } else { st.theme.border_strong };
    // Squared single-row toolbar in the RustSnip style: surface tone, hairline border, 6 px radius.
    c.fill_round(bar, 6.0 * s, st.theme.surface.alpha(0.98));
    c.stroke_round(bar.inset(0.5), 5.5 * s, border, 1.0);
    let fg = st.theme.text;
    let sub = st.theme.text_secondary;
    let wash = if dark { Color::new(1.0, 1.0, 1.0, 0.08) } else { Color::new(0.0, 0.0, 0.0, 0.06) };
    let sh = &st.shared;
    let paused = sh.paused.load(Ordering::SeqCst);
    let canceling = sh.cancel.load(Ordering::SeqCst);
    let stopping = sh.stop.load(Ordering::SeqCst) || sh.saving.load(Ordering::SeqCst);
    let countdown = sh.countdown_ms.load(Ordering::SeqCst);

    // ---- right cluster, laid out from the right edge: [Discard] [Pause] [Stop] ----
    let stop_label = if stopping {
        if canceling { "Discarding…" } else { "Saving…" }
    } else {
        "Stop"
    };
    let stop_w = if stopping {
        c.measure_text(stop_label, 11.5 * s, W_SEMIBOLD).0 + 24.0 * s
    } else {
        76.0 * s
    };
    let stop_btn = Rect::new(w - 10.0 * s - stop_w, (h - 28.0 * s) * 0.5, stop_w, 28.0 * s);
    st.stop_rect = stop_btn;
    let pause_btn = Rect::new(stop_btn.x - 6.0 * s - 28.0 * s, (h - 28.0 * s) * 0.5, 28.0 * s, 28.0 * s);
    st.pause_rect = pause_btn;
    let discard_label = "Discard";
    let discard_w = 12.0 * s + 14.0 * s + 6.0 * s + c.measure_text(discard_label, 12.0 * s, W_MEDIUM).0 + 11.0 * s;
    let discard_btn = Rect::new(pause_btn.x - 6.0 * s - discard_w, (h - 28.0 * s) * 0.5, discard_w, 28.0 * s);
    st.discard_rect = discard_btn;

    // ---- left block: status dot, timer, divider, format detail ----
    let dot_c = Point::new(18.0 * s, h * 0.5);
    if stopping {
        c.fill_circle(dot_c, 4.0 * s, sub.alpha(0.45));
    } else if countdown > 0 {
        c.fill_circle(dot_c, 4.5 * s, st.theme.accent.alpha(0.9));
    } else if paused {
        c.fill_round(Rect::new(dot_c.x - 4.0 * s, dot_c.y - 4.5 * s, 2.6 * s, 9.0 * s), 1.0 * s, sub.alpha(0.7));
        c.fill_round(Rect::new(dot_c.x + 1.4 * s, dot_c.y - 4.5 * s, 2.6 * s, 9.0 * s), 1.0 * s, sub.alpha(0.7));
    } else {
        let phase = (sh.frames.load(Ordering::SeqCst) / 3) % 2;
        c.fill_circle(dot_c, 4.5 * s, Color::hex(0xFF5A50, if phase == 0 { 1.0 } else { 0.55 }));
    }
    if countdown > 0 {
        let txt = format!("Starts in {:.1}s", countdown as f32 / 1000.0);
        c.text(&txt, Rect::new(32.0 * s, 0.0, 150.0 * s, h), 12.5 * s, W_SEMIBOLD, fg, TAlign::Left, TVAlign::Middle, false);
    } else {
        // Elapsed time in monospace so the width does not jitter.
        let elapsed = fmt_elapsed(sh.elapsed_ms.load(Ordering::SeqCst));
        c.text_mono(&elapsed, Rect::new(30.0 * s, 0.0, 48.0 * s, h), 13.5 * s, if stopping { sub } else { fg }, TAlign::Left, TVAlign::Middle, false);
    }
    // Audio indicators (MP4 only) sit just left of the Discard button.
    let mut ax = discard_btn.x - 8.0 * s;
    let icon_y = (h - 14.0 * s) * 0.5;
    let ai_col = if stopping { sub.alpha(0.5) } else { sub };
    if !st.is_gif && sh.audio_mic.load(Ordering::SeqCst) {
        ax -= 14.0 * s;
        draw_icon(c, Icon::Mic, Rect::new(ax, icon_y, 14.0 * s, 14.0 * s), ai_col, 1.0);
        ax -= 5.0 * s;
    }
    if !st.is_gif && sh.audio_sys.load(Ordering::SeqCst) {
        ax -= 14.0 * s;
        draw_icon(c, Icon::Speaker, Rect::new(ax, icon_y, 14.0 * s, 14.0 * s), ai_col, 1.0);
    }
    if countdown == 0 {
        let mut div_x = 82.0 * s;
        c.fill_rect(Rect::new(div_x, (h - 16.0 * s) * 0.5, 1.0, 16.0 * s), if dark { Color::new(1.0, 1.0, 1.0, 0.10) } else { st.theme.border });
        div_x += 11.0 * s;
        let audio_left = discard_btn.x - 8.0 * s - if st.is_gif { 0.0 } else if ax < discard_btn.x - 8.0 * s { discard_btn.x - 8.0 * s - ax } else { 0.0 };
        let dw = (audio_left - 8.0 * s - div_x).max(0.0);
        if paused && !stopping {
            let txt = ellipsize_text(c, "Paused", 11.5 * s, W_SEMIBOLD, dw);
            c.text(&txt, Rect::new(div_x, 0.0, dw, h), 11.5 * s, W_SEMIBOLD, st.theme.accent, TAlign::Left, TVAlign::Middle, false);
        } else {
            let detail = if st.is_gif {
                format!("GIF · {} fps · {}×{}", st.fps, st.rect.w, st.rect.h)
            } else {
                format!("MP4 · {}×{} · {} fps", st.rect.w, st.rect.h, st.fps)
            };
            let col = if stopping { sub.alpha(0.6) } else { sub };
            let txt = ellipsize_text(c, &detail, 11.5 * s, W_MEDIUM, dw);
            c.text(&txt, Rect::new(div_x, 0.0, dw, h), 11.5 * s, W_MEDIUM, col, TAlign::Left, TVAlign::Middle, false);
        }
    }

    // ---- Discard: labelled ghost button, red wash on hover. Stops and deletes the file. ----
    let discard_hover = !stopping && discard_btn.contains(st.mouse);
    if discard_hover {
        c.fill_round(discard_btn, 4.0 * s, st.theme.danger_soft);
    }
    let dcol = if stopping { st.theme.text_disabled } else if discard_hover { st.theme.danger } else { sub };
    draw_icon(c, Icon::Trash, Rect::new(discard_btn.x + 11.0 * s, (h - 14.0 * s) * 0.5, 14.0 * s, 14.0 * s), dcol, 1.0);
    c.text(discard_label, Rect::new(discard_btn.x + 31.0 * s, discard_btn.y, discard_btn.w - 36.0 * s, discard_btn.h), 12.0 * s, W_MEDIUM, dcol, TAlign::Left, TVAlign::Middle, false);

    // ---- Pause: ghost icon button ----
    let pause_hover = !stopping && pause_btn.contains(st.mouse);
    if pause_hover {
        c.fill_round(pause_btn, 4.0 * s, wash);
    }
    draw_icon(
        c,
        if paused { Icon::Play } else { Icon::Pause },
        pause_btn.inset(7.0 * s),
        if stopping { st.theme.text_disabled } else if pause_hover { fg } else { fg.alpha(0.82) },
        1.0,
    );

    // ---- Stop: primary button, saves the recording ----
    let stop_hover = !stopping && stop_btn.contains(st.mouse);
    if stopping {
        c.fill_round(stop_btn, 4.0 * s, wash);
        c.center_text(stop_label, stop_btn, 11.5 * s, W_SEMIBOLD, sub);
    } else {
        c.fill_round(stop_btn, 4.0 * s, if stop_hover { st.theme.accent_hover } else { st.theme.accent });
        let sq = Rect::new(stop_btn.x + 15.0 * s, stop_btn.center().y - 4.0 * s, 8.0 * s, 8.0 * s);
        c.fill_round(sq, 1.5 * s, st.theme.on_accent);
        c.center_text("Stop", Rect::new(stop_btn.x + 28.0 * s, stop_btn.y, stop_btn.w - 30.0 * s, stop_btn.h), 12.0 * s, W_SEMIBOLD, st.theme.on_accent);
    }
}

/// Cut `text` with an ellipsis so that it fits into `max_w` pixels.
fn ellipsize_text(c: &Canvas, text: &str, size: f32, weight: i32, max_w: f32) -> String {
    let (w, _) = c.measure_text(text, size, weight);
    if w <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 1 {
        n -= 1;
        let mut t: String = chars[..n].iter().collect();
        t.push('…');
        if c.measure_text(&t, size, weight).0 <= max_w {
            return t;
        }
    }
    String::new()
}

unsafe extern "system" fn ctl_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            ctl_paint(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            // Keep the control bar above other topmost windows (fullscreen
            // video players and games can otherwise cover it) and repaint.
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            if let Some(st) = ctl_state(hwnd) {
                let fh = st.shared.frame_hwnd.load(Ordering::SeqCst);
                if fh != 0 {
                    let _ = SetWindowPos(hwnd_from_isize(fh), HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                }
            }
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(st) = ctl_state(hwnd) {
                // Ask for WM_MOUSELEAVE so hover states clear when the pointer leaves.
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                });
                st.mouse = Point::new((lparam.0 & 0xFFFF) as u16 as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(st) = ctl_state(hwnd) {
                st.mouse = Point::new(-1000.0, -1000.0);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(st) = ctl_state(hwnd) {
                let p = Point::new((lparam.0 & 0xFFFF) as u16 as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
                if st.stop_rect.contains(p) {
                    st.shared.stop.store(true, Ordering::SeqCst);
                    st.shared.saving.store(true, Ordering::SeqCst);
                } else if st.discard_rect.contains(p) && !st.shared.stop.load(Ordering::SeqCst) {
                    // Discard: stop the capture and drop the file instead of saving it.
                    st.shared.cancel.store(true, Ordering::SeqCst);
                    st.shared.stop.store(true, Ordering::SeqCst);
                    st.shared.saving.store(true, Ordering::SeqCst);
                } else if st.pause_rect.contains(p) && !st.shared.stop.load(Ordering::SeqCst) {
                    let p_now = st.shared.paused.load(Ordering::SeqCst);
                    st.shared.paused.store(!p_now, Ordering::SeqCst);
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u32 == VK_ESCAPE.0 as u32 {
                if let Some(st) = ctl_state(hwnd) {
                    st.shared.stop.store(true, Ordering::SeqCst);
                    st.shared.saving.store(true, Ordering::SeqCst);
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Some(st) = ctl_state(hwnd) {
                st.shared.stop.store(true, Ordering::SeqCst);
                st.shared.saving.store(true, Ordering::SeqCst);
            }
            LRESULT(0)
        }
        WM_APP_REFRESH => {
            if let Some(st) = ctl_state(hwnd) {
                st.theme = app::theme();
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_APP_REC_DONE => {
            if let Some(st) = ctl_state(hwnd) {
                if st.shared.cancel.load(Ordering::SeqCst) {
                    crate::toast::show("Recording canceled", "No file was saved.", crate::toast::ToastKind::Info);
                }
                // The record outline lives exactly as long as the control bar.
                let fh = st.shared.frame_hwnd.swap(0, Ordering::SeqCst);
                if fh != 0 {
                    let _ = DestroyWindow(hwnd_from_isize(fh));
                }
            }
            let _ = KillTimer(hwnd, TIMER_RECORDER);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut CtlState;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if !ptr.is_null() {
                let mut st = Box::from_raw(ptr);
                st.surface.clear_images();
                drop(st);
            }
            crate::app::on_ui_window_destroyed(hwnd.0 as isize);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ===========================================================================
// Record outline: click-through ring window around the recorded area
// ===========================================================================

struct FrameState {
    hwnd: HWND,
    surface: Surface,
    theme: Theme,
    s: f32,
    /// Recorded rect (screen coords) currently outlined.
    rect: IntRect,
    /// Window followed while recording; 0 = static region.
    window: isize,
    vs: IntRect,
    /// Ring thickness around the recorded rect, in pixels.
    pad: i32,
    /// Fixed output size: a followed window keeps the initial size.
    size: (i32, i32),
}

fn frame_state(hwnd: HWND) -> Option<&'static mut FrameState> {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut FrameState;
        if ptr.is_null() {
            None
        } else {
            Some(&mut *ptr)
        }
    }
}

/// Build the click-through ring region (rounded outer rect minus the recorded
/// rect) and hand it to the window. False when GDI refuses.
unsafe fn apply_frame_region(hwnd: HWND, fw: i32, fh: i32, rw: i32, rh: i32, pad: i32, s: f32) -> bool {
    let outer_r = (8.0 * s).round().max(2.0) as i32;
    let inner_r = (4.0 * s).round().max(1.0) as i32;
    let outer = CreateRoundRectRgn(0, 0, fw + 1, fh + 1, outer_r * 2, outer_r * 2);
    let hole = CreateRoundRectRgn(pad, pad, pad + rw, pad + rh, inner_r * 2, inner_r * 2);
    if outer.is_invalid() || hole.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(outer.0));
        let _ = DeleteObject(HGDIOBJ(hole.0));
        return false;
    }
    let ring = CreateRectRgn(0, 0, fw + 1, fh + 1);
    let ok = !ring.is_invalid() && CombineRgn(ring, outer, hole, RGN_DIFF).0 != 0 && SetWindowRgn(hwnd, ring, true) != 0;
    if !ok {
        let _ = DeleteObject(HGDIOBJ(ring.0));
    }
    let _ = DeleteObject(HGDIOBJ(outer.0));
    let _ = DeleteObject(HGDIOBJ(hole.0));
    ok
}

/// Create the outline window for `rect` and return its handle (0 on failure).
fn open_record_frame(rect: IntRect, window: isize) -> isize {
    let s = monitor_from_rect(rect).map(|m| (m.dpi as f32 / 96.0).clamp(1.0, 4.0)).unwrap_or(1.0);
    let pad = (6.0 * s).round().max(2.0) as i32;
    let (fw, fh) = (rect.w + pad * 2, rect.h + pad * 2);
    let st = Box::new(FrameState {
        hwnd: null_hwnd(),
        surface: Surface::new(null_hwnd()),
        theme: app::theme(),
        s,
        rect,
        window,
        vs: virtual_screen(),
        pad,
        size: (rect.w, rect.h),
    });
    let raw = Box::into_raw(st);
    let class_w = crate::util::wide(CLASS_RECORD_FRAME);
    let title_w = crate::util::wide("RustSnip Record Frame");
    let created = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP,
            rect.x - pad,
            rect.y - pad,
            fw,
            fh,
            None,
            None,
            hinstance(),
            Some(raw as *const std::ffi::c_void),
        )
    };
    let hwnd = match created {
        Ok(h) => h,
        Err(_) => {
            unsafe {
                drop(Box::from_raw(raw));
            }
            return 0;
        }
    };
    unsafe {
        if let Some(fs) = frame_state(hwnd) {
            fs.hwnd = hwnd;
            fs.surface.set_hwnd(hwnd);
        }
        // Without the ring the window would be an opaque block: never show it then.
        if !apply_frame_region(hwnd, fw, fh, rect.w, rect.h, pad, s) {
            let _ = DestroyWindow(hwnd);
            return 0;
        }
        hide_from_capture(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        if window != 0 {
            let _ = SetTimer(hwnd, TIMER_FRAME, 40, None);
        }
    }
    hwnd_to_isize(hwnd)
}

fn frame_draw(c: &mut Canvas, st: &FrameState) {
    let s = st.s;
    let pad = st.pad as f32;
    let rw = st.size.0 as f32;
    let rh = st.size.1 as f32;
    let (cw, ch) = (rw + pad * 2.0, rh + pad * 2.0);
    // Accent band with dark hairlines on both edges so it reads on any background.
    c.clear(st.theme.accent.alpha(0.90));
    let edge = Color::new(0.0, 0.0, 0.0, 0.60);
    let outer = Rect::new(0.5, 0.5, cw - 1.0, ch - 1.0);
    c.stroke_round(outer, (8.0 * s - 0.5).max(1.0), edge, (1.0 * s).max(1.0));
    let boundary = Rect::new(pad, pad, rw, rh);
    c.stroke_round(boundary, (4.0 * s).max(1.0), edge, (1.0 * s).max(1.0));
}

unsafe extern "system" fn frame_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            if let Some(st) = frame_state(hwnd) {
                let (cw, ch) = (st.size.0 + st.pad * 2, st.size.1 + st.pad * 2);
                let mut surf = std::mem::replace(&mut st.surface, Surface::new(hwnd));
                let res = surf.render(cw as u32, ch as u32, |c| frame_draw(c, st));
                st.surface = surf;
                if matches!(res, Err(RenderError::Recreate)) {
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_TIMER => {
            // Follow the recorded window: keep the ring glued to its bounds.
            if let Some(st) = frame_state(hwnd) {
                if st.window != 0 {
                    let (x, y) = follow_origin(st.window, st.size, st.vs, (st.rect.x, st.rect.y));
                    if x != st.rect.x || y != st.rect.y {
                        st.rect.x = x;
                        st.rect.y = y;
                        let _ = SetWindowPos(hwnd, HWND_TOPMOST, x - st.pad, y - st.pad, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
                    }
                }
            }
            LRESULT(0)
        }
        // The ring belongs to the screen, not to the pointer: clicks go through.
        WM_NCHITTEST => LRESULT(-1),
        WM_APP_REFRESH => {
            if let Some(st) = frame_state(hwnd) {
                st.theme = app::theme();
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut FrameState;
            if !ptr.is_null() {
                let mut st = Box::from_raw(ptr);
                st.surface.clear_images();
                drop(st);
            }
            crate::app::on_ui_window_destroyed(hwnd.0 as isize);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: i32, h: i32) -> IntRect {
        IntRect { x, y, w, h }
    }

    #[test]
    fn record_rect_clamps_and_aligns() {
        let vs = r(0, 0, 1920, 1080);
        assert_eq!(record_rect(r(10, 20, 101, 51), vs, false), Some(r(10, 20, 100, 50)));
        assert_eq!(record_rect(r(10, 20, 101, 51), vs, true), Some(r(10, 20, 101, 51)));
        // Partly off-screen: clipped to the virtual screen, then aligned.
        assert_eq!(record_rect(r(1900, 1000, 100, 100), vs, false), Some(r(1900, 1000, 20, 80)));
        // Tiny or fully off-screen areas are rejected.
        assert_eq!(record_rect(r(10, 10, 15, 40), vs, true), None);
        assert_eq!(record_rect(r(3000, 10, 100, 100), vs, false), None);
        assert_eq!(record_rect(r(10, 10, 16, 16), vs, false), Some(r(10, 10, 16, 16)));
    }

    #[test]
    fn clamp_origin_keeps_area_on_screen() {
        let vs = r(-1920, 0, 3840, 1080);
        assert_eq!(clamp_origin(100, 100, (800, 600), vs), (100, 100));
        assert_eq!(clamp_origin(2000, 900, (800, 600), vs), (1120, 480));
        assert_eq!(clamp_origin(-5000, -50, (800, 600), vs), (-1920, 0));
        // A capture as big as the virtual screen pins to its corner.
        assert_eq!(clamp_origin(50, 50, (3840, 1080), vs), (-1920, 0));
    }

    #[test]
    fn follow_origin_static_never_moves() {
        let vs = r(0, 0, 1920, 1080);
        assert_eq!(follow_origin(0, (400, 300), vs, (12, 34)), (12, 34));
    }

    #[test]
    fn outline_renders_offscreen() {
        let _gfx = crate::gfx::test_gfx_lock();
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let dump = std::env::var_os("RS_DUMP_UI");
        use crate::config::ThemeMode;
        // Record outline: accent band with dark hairlines on both edges.
        let st = FrameState {
            hwnd: null_hwnd(),
            surface: Surface::new(null_hwnd()),
            theme: Theme::from_mode(ThemeMode::Dark),
            s: 1.0,
            rect: r(100, 100, 200, 100),
            window: 0,
            vs: r(0, 0, 1920, 1080),
            pad: 6,
            size: (200, 100),
        };
        let (cw, ch) = (212u32, 112u32);
        let (_, img) = crate::gfx::render_offscreen_rgba(cw, ch, |c| frame_draw(c, &st)).expect("offscreen outline render");
        if dump.is_some() {
            let _ = img.save(std::env::temp_dir().join("rs_frame.png"));
        }
        let mid = ch / 2;
        let band = img.get_pixel(3, mid);
        assert!(band[0] > 180 && band[1] > 80 && band[1] < 190 && band[2] < 150, "band not accent: {band:?}");
        let outer = img.get_pixel(0, mid);
        assert!(outer[0] < 100 && outer[1] < 70 && outer[2] < 70, "outer hairline missing: {outer:?}");
        assert_eq!(img.get_pixel(cw / 2, mid), band, "hole centre should match the accent fill");
    }
}
