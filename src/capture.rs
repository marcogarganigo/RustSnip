//! Screen capture: GDI BitBlt for one-shot snapshots and a reusable region
//! capturer for recording and scrolling capture.

use crate::platform::virtual_screen;
use crate::util::IntRect;
use image::RgbaImage;
use std::ffi::c_void;
use windows::Win32::Foundation::HWND;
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

/// Capture the full virtual desktop with one GDI BitBlt. Opening a DXGI
/// desktop duplication just for a snapshot costs a D3D11 device, a staging
/// texture and ~50 MB of private memory for ~10x the time, so the one-shot
/// snapshot uses GDI; scrolling capture and recording reuse their own GDI
/// capturer across frames.
pub fn capture_screen() -> Result<CaptureFrame, String> {
    let start = crate::util::high_res_now();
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
