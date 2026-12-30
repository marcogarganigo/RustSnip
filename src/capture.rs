//! Screen capture backends: DXGI Desktop Duplication (primary for full desktop
//! snapshots) and a GDI BitBlt fallback (also used for reusable region capture
//! during recording and scrolling capture).

use crate::platform::{monitors, virtual_screen, MonitorInfo};
use crate::util::IntRect;
use image::RgbaImage;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_MODE_ROTATION_IDENTITY;
use windows::Win32::Graphics::Gdi::*;

#[derive(Clone)]
pub struct CaptureFrame {
    pub rect: IntRect,
    pub width: u32,
    pub height: u32,
    /// Opaque top-down BGRA (alpha bytes set to 255).
    pub bgra: Vec<u8>,
    pub backend: &'static str,
    pub capture_ms: f64,
}

impl CaptureFrame {
    pub fn from_bgra(rect: IntRect, bgra: Vec<u8>, backend: &'static str, capture_ms: f64) -> Self {
        Self { rect, width: rect.w.max(0) as u32, height: rect.h.max(0) as u32, bgra, backend, capture_ms }
    }

    /// Copy the sub-rectangle (virtual-screen coordinates) as opaque BGRA.
    pub fn crop_bgra(&self, r: IntRect) -> Vec<u8> {
        let l = (r.x - self.rect.x).clamp(0, self.width as i32) as u32;
        let t = (r.y - self.rect.y).clamp(0, self.height as i32) as u32;
        let rr = (r.right() - self.rect.x).clamp(0, self.width as i32) as u32;
        let bb = (r.bottom() - self.rect.y).clamp(0, self.height as i32) as u32;
        let cw = rr.saturating_sub(l);
        let ch = bb.saturating_sub(t);
        let mut out = vec![0u8; (cw * ch * 4) as usize];
        if cw == 0 || ch == 0 {
            return out;
        }
        let src_stride = (self.width * 4) as usize;
        let dst_stride = (cw * 4) as usize;
        for y in 0..ch {
            let src = ((t + y) as usize) * src_stride + (l as usize) * 4;
            let dst = (y as usize) * dst_stride;
            out[dst..dst + dst_stride].copy_from_slice(&self.bgra[src..src + dst_stride]);
        }
        out
    }

    /// Copy the sub-rectangle as straight RGBA.
    pub fn crop_rgba(&self, r: IntRect) -> RgbaImage {
        let r = r.intersect(&self.rect);
        let cw = r.w.max(0) as u32;
        let ch = r.h.max(0) as u32;
        if cw == 0 || ch == 0 {
            return RgbaImage::new(1, 1);
        }
        let bgra = self.crop_bgra(r);
        let rgba = crate::util::bgra_to_rgba(&bgra);
        RgbaImage::from_raw(cw, ch, rgba).unwrap_or_else(|| RgbaImage::new(1, 1))
    }
}

/// Copy 32-bit BGRA pixels from `src` into `out` and force the alpha byte to
/// 255 in the same pass, one 32-bit word per pixel.
#[inline]
fn copy_force_opaque(src: *const u8, out: &mut [u8]) {
    debug_assert_eq!(out.len() % 4, 0);
    let n = out.len() / 4;
    let dst = out.as_mut_ptr();
    for i in 0..n {
        unsafe {
            let v = (src.add(i * 4) as *const u32).read_unaligned() | 0xFF00_0000;
            (dst.add(i * 4) as *mut u32).write_unaligned(v);
        }
    }
}

/// Force the alpha byte of a BGRA buffer to 255 in place.
#[inline]
fn force_opaque_in_place(buf: *mut u8, len: usize) {
    debug_assert_eq!(len % 4, 0);
    for i in 0..len / 4 {
        unsafe {
            let p = buf.add(i * 4) as *mut u32;
            p.write_unaligned(p.read_unaligned() | 0xFF00_0000);
        }
    }
}

fn gdi_capture_into(rect: IntRect) -> Result<Vec<u8>, String> {
    let w = rect.w.max(0) as i32;
    let h = rect.h.max(0) as i32;
    if w <= 0 || h <= 0 {
        return Err("Capture region is empty.".into());
    }
    unsafe {
        let screen_dc = GetDC(HWND(std::ptr::null_mut()));
        if screen_dc.is_invalid() {
            return Err("GetDC failed".into());
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_invalid() {
            ReleaseDC(HWND(std::ptr::null_mut()), screen_dc);
            return Err("CreateCompatibleDC failed".into());
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bitmap = match CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) => b,
            Err(e) => {
                let _ = DeleteDC(mem_dc);
                ReleaseDC(HWND(std::ptr::null_mut()), screen_dc);
                return Err(format!("CreateDIBSection failed: {e}"));
            }
        };
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            let _ = DeleteDC(mem_dc);
            ReleaseDC(HWND(std::ptr::null_mut()), screen_dc);
            return Err("DIB section has no pixels".into());
        }
        let old = SelectObject(mem_dc, HGDIOBJ(bitmap.0));
        let rop = ROP_CODE(SRCCOPY.0 | 0x4000_0000); // SRCCOPY | CAPTUREBLT
        let mut res = BitBlt(mem_dc, 0, 0, w, h, screen_dc, rect.x, rect.y, rop);
        if res.is_err() {
            res = BitBlt(mem_dc, 0, 0, w, h, screen_dc, rect.x, rect.y, SRCCOPY);
        }
        let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
        if res.is_ok() {
            copy_force_opaque(bits as *const u8, &mut out);
        }
        SelectObject(mem_dc, old);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(mem_dc);
        ReleaseDC(HWND(std::ptr::null_mut()), screen_dc);
        res.map_err(|e| format!("BitBlt failed: {e}"))?;
        Ok(out)
    }
}

/// Reusable GDI region capturer. Creating the DC and DIB once avoids per-frame
/// allocation in the recording loop.
pub struct GdiCapturer {
    width: i32,
    height: i32,
    screen_dc: HDC,
    mem_dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
}

unsafe impl Send for GdiCapturer {}

impl GdiCapturer {
    pub fn new(width: i32, height: i32) -> Result<Self, String> {
        if width <= 0 || height <= 0 || width > 16384 || height > 16384 {
            return Err("Invalid capture size.".into());
        }
        unsafe {
            let screen_dc = GetDC(HWND(std::ptr::null_mut()));
            if screen_dc.is_invalid() {
                return Err("GetDC failed".into());
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_invalid() {
                ReleaseDC(HWND(std::ptr::null_mut()), screen_dc);
                return Err("CreateCompatibleDC failed".into());
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(mem_dc);
                    ReleaseDC(HWND(std::ptr::null_mut()), screen_dc);
                    return Err(format!("CreateDIBSection failed: {e}"));
                }
            };
            if bits.is_null() {
                let _ = DeleteObject(HGDIOBJ(bitmap.0));
                let _ = DeleteDC(mem_dc);
                ReleaseDC(HWND(std::ptr::null_mut()), screen_dc);
                return Err("DIB section has no pixels".into());
            }
            let old = SelectObject(mem_dc, HGDIOBJ(bitmap.0));
            Ok(Self {
                width,
                height,
                screen_dc,
                mem_dc,
                bitmap,
                old,
                bits: bits as *mut u8,
            })
        }
    }

    /// Copy the rectangle at screen coordinates `(x, y)` of our fixed size into
    /// the DIB and return it as opaque BGRA. The alpha byte is forced in place,
    /// so no second full-frame buffer or copy is needed.
    pub fn capture(&mut self, x: i32, y: i32) -> Result<&[u8], String> {
        unsafe {
            let rop = ROP_CODE(SRCCOPY.0 | 0x4000_0000);
            let mut res = BitBlt(self.mem_dc, 0, 0, self.width, self.height, self.screen_dc, x, y, rop);
            if res.is_err() {
                res = BitBlt(self.mem_dc, 0, 0, self.width, self.height, self.screen_dc, x, y, SRCCOPY);
            }
            res.map_err(|e| format!("BitBlt failed: {e}"))?;
            let len = (self.width as usize) * (self.height as usize) * 4;
            force_opaque_in_place(self.bits, len);
            Ok(std::slice::from_raw_parts(self.bits, len))
        }
    }

    /// Copy the rectangle at screen coordinates into a caller-provided buffer.
    pub fn capture_into(&mut self, x: i32, y: i32, out: &mut [u8]) -> Result<(), String> {
        let src = self.capture(x, y)?;
        if out.len() != src.len() {
            return Err("Output buffer size mismatch.".into());
        }
        out.copy_from_slice(src);
        Ok(())
    }
}

impl Drop for GdiCapturer {
    fn drop(&mut self) {
        unsafe {
            if !self.mem_dc.is_invalid() {
                SelectObject(self.mem_dc, self.old);
                let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
                let _ = DeleteDC(self.mem_dc);
            }
            if !self.screen_dc.is_invalid() {
                ReleaseDC(HWND(std::ptr::null_mut()), self.screen_dc);
            }
        }
    }
}

pub fn capture_screen_gdi() -> Result<CaptureFrame, String> {
    let start = crate::util::high_res_now();
    let rect = virtual_screen();
    let bgra = gdi_capture_into(rect)?;
    Ok(CaptureFrame::from_bgra(rect, bgra, "GDI", start.elapsed().as_secs_f64() * 1000.0))
}

/// One warm desktop-duplication session for a single monitor. Keeping the D3D11
/// device, the duplication object and the staging texture between captures
/// removes most of the per-screenshot setup cost. Entries are dropped after a
/// few seconds of inactivity or when DXGI reports that they are stale.
struct Duplicator {
    hmonitor: isize,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    staging: Option<ID3D11Texture2D>,
    staging_w: u32,
    staging_h: u32,
    last_used: Instant,
}

// The wrapped COM interfaces are only touched while the cache mutex is held.
unsafe impl Send for Duplicator {}

const IDLE_RELEASE: Duration = Duration::from_secs(15);
const MAX_CACHED: usize = 4;
static DXGI_CACHE: OnceLock<Mutex<Vec<Duplicator>>> = OnceLock::new();

fn dxgi_cache() -> &'static Mutex<Vec<Duplicator>> {
    DXGI_CACHE.get_or_init(|| Mutex::new(Vec::new()))
}

/// Drop every cached desktop-duplication session (D3D11 device, duplication
/// object and staging texture). Called when RustSnip goes idle so the GPU
/// capture resources do not stay in memory between screenshots.
pub fn release_capture_cache() {
    if let Some(cache) = DXGI_CACHE.get() {
        cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

fn dxgi_open(mon: &MonitorInfo) -> Result<Duplicator, String> {
    if mon.hmonitor == 0 {
        return Err("monitor handle unavailable".into());
    }
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(|e| format!("DXGI factory: {e}"))?;
        let mut found: Option<(IDXGIAdapter1, IDXGIOutput)> = None;
        'outer: for ai in 0..16u32 {
            let Ok(adapter) = factory.EnumAdapters1(ai) else { break };
            for oi in 0..8u32 {
                let Ok(output) = adapter.EnumOutputs(oi) else { break };
                let Ok(desc) = output.GetDesc() else { continue };
                if desc.Monitor.0 as isize == mon.hmonitor && desc.AttachedToDesktop.as_bool() {
                    found = Some((adapter.clone(), output));
                    break 'outer;
                }
            }
        }
        let (adapter, output) = found.ok_or_else(|| "monitor is not attached to a DXGI output".to_string())?;
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        D3D11CreateDevice(
            &adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .map_err(|e| format!("D3D11CreateDevice: {e}"))?;
        let device = device.ok_or_else(|| "no D3D11 device".to_string())?;
        let context = context.ok_or_else(|| "no D3D11 context".to_string())?;
        let output1: IDXGIOutput1 = output.cast().map_err(|e| format!("IDXGIOutput1: {e}"))?;
        let duplication = output1.DuplicateOutput(&device).map_err(|e| format!("DuplicateOutput: {e}"))?;
        let odesc = duplication.GetDesc();
        if odesc.Rotation != DXGI_MODE_ROTATION_IDENTITY {
            return Err("rotated monitor requires fallback".into());
        }
        Ok(Duplicator {
            hmonitor: mon.hmonitor,
            device,
            context,
            duplication,
            staging: None,
            staging_w: 0,
            staging_h: 0,
            last_used: Instant::now(),
        })
    }
}

/// Grab one frame and copy it into an opaque BGRA buffer. Copying, the non-zero
/// check and the alpha fix-up happen in a single pass over the pixels.
/// `fresh` enables the short retry budget used right after a duplication is
/// created (the very first frames can still be empty); a warm duplication gets
/// one non-blocking try because a static desktop never produces a new frame.
fn dxgi_grab(dup: &mut Duplicator, fresh: bool) -> Result<Vec<u8>, String> {
    unsafe {
    const FRESH_WAITS: [u32; 6] = [0, 10, 15, 20, 30, 40];
    const WARM_WAITS: [u32; 1] = [0];
    let waits: &[u32] = if fresh { &FRESH_WAITS } else { &WARM_WAITS };
    let mut last_err = String::from("no desktop frame available");
    for (attempt, &timeout) in waits.iter().enumerate() {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        if let Err(e) = dup.duplication.AcquireNextFrame(timeout, &mut info, &mut resource) {
            last_err = format!("AcquireNextFrame: {e}");
            if e.code() == DXGI_ERROR_WAIT_TIMEOUT {
                continue;
            }
            return Err(last_err);
        }
        let acquired = (|| -> Result<Vec<u8>, String> {
            let resource = resource.ok_or_else(|| "no desktop resource".to_string())?;
            let texture: ID3D11Texture2D = resource.cast().map_err(|e| format!("texture cast: {e}"))?;
            let mut tdesc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut tdesc);
            let width = tdesc.Width;
            let height = tdesc.Height;
            if width == 0 || height == 0 {
                return Err("desktop frame has no size".into());
            }
            if dup.staging.is_none() || dup.staging_w != width || dup.staging_h != height {
                let mut sdesc = tdesc;
                sdesc.Usage = D3D11_USAGE_STAGING;
                sdesc.BindFlags = 0;
                sdesc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
                sdesc.MiscFlags = 0;
                let mut staging: Option<ID3D11Texture2D> = None;
                dup.device
                    .CreateTexture2D(&sdesc, None, Some(&mut staging))
                    .map_err(|e| format!("staging texture: {e}"))?;
                dup.staging = Some(staging.ok_or_else(|| "no staging texture".to_string())?);
                dup.staging_w = width;
                dup.staging_h = height;
            }
            let staging = dup.staging.as_ref().ok_or_else(|| "no staging texture".to_string())?;
            dup.context.CopyResource(staging, &texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            dup.context
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| format!("Map staging: {e}"))?;
            let w = width as usize;
            let row_bytes = w * 4;
            let mut out = vec![0u8; row_bytes * height as usize];
            let mut acc: u32 = 0;
            if !mapped.pData.is_null() {
                let pitch = mapped.RowPitch as usize;
                let src = mapped.pData as *const u8;
                let dst = out.as_mut_ptr();
                // Copy, OR every original byte (alpha included) so an all-zero
                // frame is rejected, and force alpha to 255: one word per pixel.
                for y in 0..height as usize {
                    let srow = src.add(y * pitch);
                    let drow = dst.add(y * row_bytes);
                    for x in 0..w {
                        let v = (srow.add(x * 4) as *const u32).read_unaligned();
                        acc |= v;
                        (drow.add(x * 4) as *mut u32).write_unaligned(v | 0xFF00_0000);
                    }
                }
            }
            dup.context.Unmap(staging, 0);
            if acc == 0 {
                return Err("desktop frame was empty".into());
            }
            Ok(out)
        })();
        // Release the acquired image (and its texture) before handing the frame back.
        let _ = dup.duplication.ReleaseFrame();
        match acquired {
            Ok(out) => return Ok(out),
            Err(e) => {
                last_err = e;
                if attempt + 1 < waits.len() {
                    std::thread::sleep(Duration::from_millis(8));
                }
            }
        }
    }
    Err(last_err)
    }
}

fn dxgi_capture_monitor(mon: &MonitorInfo) -> Result<Vec<u8>, String> {
    if mon.hmonitor == 0 {
        return Err("monitor handle unavailable".into());
    }
    let mut guard = dxgi_cache().lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    guard.retain(|d| now.duration_since(d.last_used) < IDLE_RELEASE);
    if let Some(idx) = guard.iter().position(|d| d.hmonitor == mon.hmonitor) {
        let mut dup = guard.remove(idx);
        if let Ok(buf) = dxgi_grab(&mut dup, false) {
            dup.last_used = Instant::now();
            guard.push(dup);
            return Ok(buf);
        }
        // Stale duplication (static desktop, mode change, lock screen): drop it
        // and open a fresh one once. A failure here falls back to GDI upstream.
    }
    let mut dup = dxgi_open(mon)?;
    let buf = dxgi_grab(&mut dup, true)?;
    dup.last_used = Instant::now();
    if guard.len() >= MAX_CACHED {
        guard.remove(0);
    }
    guard.push(dup);
    Ok(buf)
}

fn capture_screen_dxgi(vs: IntRect) -> Result<Vec<u8>, String> {
    let mons = monitors();
    if mons.is_empty() {
        return Err("no monitors".into());
    }
    // Single monitor covering the virtual screen (the normal desktop): hand the
    // grabbed buffer back directly, with no full-screen zero-fill and copy.
    if mons.len() == 1 && mons[0].rect == vs {
        return dxgi_capture_monitor(&mons[0]);
    }
    let vw = vs.w.max(0) as u32;
    let vh = vs.h.max(0) as u32;
    let mut out = vec![0u8; (vw as usize) * (vh as usize) * 4];
    let mut any = false;
    for m in &mons {
        let inter = m.rect.intersect(&vs);
        if inter.w <= 0 || inter.h <= 0 {
            continue;
        }
        let mon_bgra = dxgi_capture_monitor(m)?;
        let mw = m.rect.w.max(0) as u32;
        let mh = m.rect.h.max(0) as u32;
        if mon_bgra.len() != (mw * mh * 4) as usize {
            return Err("unexpected monitor frame size".into());
        }
        let off_x = inter.x - vs.x;
        let off_y = inter.y - vs.y;
        let src_x = inter.x - m.rect.x;
        let src_y = inter.y - m.rect.y;
        let row_bytes = (inter.w as usize) * 4;
        for y in 0..inter.h as usize {
            let src = ((src_y as u32 + y as u32) as usize) * (mw as usize * 4) + (src_x as usize) * 4;
            let dst = ((off_y as u32 + y as u32) as usize) * (vw as usize * 4) + (off_x as usize) * 4;
            out[dst..dst + row_bytes].copy_from_slice(&mon_bgra[src..src + row_bytes]);
        }
        any = true;
    }
    if any {
        Ok(out)
    } else {
        Err("no monitor overlapped the virtual screen".into())
    }
}

/// Capture the full virtual desktop. Tries GPU desktop duplication first and
/// falls back to GDI when DXGI is unavailable (remote sessions, rotated output,
/// driver reset, secure desktop, etc.).
pub fn capture_screen() -> Result<CaptureFrame, String> {
    let start = crate::util::high_res_now();
    let vs = virtual_screen();
    match capture_screen_dxgi(vs) {
        // dxgi_grab already rejects an all-zero frame, so no second full-buffer scan.
        Ok(bgra) => {
            return Ok(CaptureFrame::from_bgra(vs, bgra, "DXGI", start.elapsed().as_secs_f64() * 1000.0));
        }
        Err(e) => crate::app::paths().log(&format!("DXGI snapshot unavailable ({e}); falling back to GDI.")),
    }
    let frame = capture_screen_gdi_with_start(start);
    if let Err(e) = &frame {
        crate::app::paths().log(&format!("GDI snapshot failed: {e}"));
    }
    frame
}

fn capture_screen_gdi_with_start(start: std::time::Instant) -> Result<CaptureFrame, String> {
    let rect = virtual_screen();
    let bgra = gdi_capture_into(rect)?;
    Ok(CaptureFrame::from_bgra(rect, bgra, "GDI", start.elapsed().as_secs_f64() * 1000.0))
}

/// Force GDI capture (used by the benchmark and when a fast non-DXGI path is
/// desired).
pub fn capture_screen_gdi_timed() -> Result<CaptureFrame, String> {
    let start = crate::util::high_res_now();
    capture_screen_gdi_with_start(start)
}

/// Capture a region as opaque BGRA directly from the screen (GDI).
pub fn capture_region_bgra(rect: IntRect) -> Result<Vec<u8>, String> {
    gdi_capture_into(rect)
}

/// Capture a region as RGBA directly from the screen (GDI).
pub fn capture_region_rgba(rect: IntRect) -> Result<RgbaImage, String> {
    let bgra = gdi_capture_into(rect)?;
    let w = rect.w.max(0) as u32;
    let h = rect.h.max(0) as u32;
    let mut rgba = Vec::with_capacity(bgra.len());
    for p in bgra.chunks_exact(4) {
        rgba.extend_from_slice(&[p[2], p[1], p[0], 255]);
    }
    RgbaImage::from_raw(w, h, rgba).ok_or_else(|| "invalid capture buffer".to_string())
}

/// True when the DXGI desktop-duplication path works on this machine right now.
pub fn dxgi_available() -> bool {
    let vs = virtual_screen();
    capture_screen_dxgi(vs).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn force_opaque_sets_alpha_and_keeps_bgr() {
        let src: Vec<u8> = vec![10, 20, 30, 0, 1, 2, 3, 77, 0, 0, 0, 0];
        let mut out = vec![0u8; src.len()];
        copy_force_opaque(src.as_ptr(), &mut out);
        assert_eq!(&out[0..4], &[10, 20, 30, 255]);
        assert_eq!(&out[4..8], &[1, 2, 3, 255]);
        assert_eq!(&out[8..12], &[0, 0, 0, 255]);
    }

    #[test]
    fn crop_bgra_clamps_to_frame_bounds() {
        let mut bgra = vec![0u8; 4 * 3 * 4];
        for (i, px) in bgra.chunks_exact_mut(4).enumerate() {
            px[0] = i as u8;
            px[3] = 255;
        }
        let f = CaptureFrame::from_bgra(IntRect::new(100, 100, 4, 3), bgra, "test", 0.0);
        // Partly outside on the left/top: only the inside part is returned.
        let c = f.crop_bgra(IntRect::new(98, 101, 4, 2));
        assert_eq!(c.len(), 2 * 2 * 4);
        // 2x2 pixels: frame (row 1, col 0) = 4, (row 1, col 1) = 5, (row 2, col 0) = 8.
        assert_eq!(c[0], 4);
        assert_eq!(c[4], 5);
        assert_eq!(c[8], 8);
        // Completely outside gives an empty buffer, not a panic.
        assert!(f.crop_bgra(IntRect::new(0, 0, 50, 50)).is_empty());
    }
}
