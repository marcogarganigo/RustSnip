//! Clipboard write/read helpers: PNG + DIB/DIBV5 images, Unicode text and HDROP files.

use image::RgbaImage;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;

const CF_DIB: u32 = 8;
const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIBV5: u32 = 17;

fn open_with_retry() -> Result<(), String> {
    for attempt in 0..16 {
        let res = unsafe { OpenClipboard(windows::Win32::Foundation::HWND(std::ptr::null_mut())) };
        if res.is_ok() {
            return Ok(());
        }
        // Another app may hold the clipboard for a few milliseconds (e.g. while
        // servicing delayed rendering); back off briefly and retry.
        std::thread::sleep(std::time::Duration::from_millis(4 + attempt * 2));
    }
    Err("The clipboard is busy. Try again.".into())
}

fn alloc_global(data: &[u8]) -> Result<HGLOBAL, String> {
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, data.len()).map_err(|e| format!("GlobalAlloc: {e}"))?;
        let p = GlobalLock(h);
        if p.is_null() {
            let _ = GlobalFree(h);
            return Err("GlobalLock failed".into());
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), p as *mut u8, data.len());
        let _ = GlobalUnlock(h);
        Ok(h)
    }
}

fn set_format(format: u32, data: &[u8]) -> bool {
    let h = match alloc_global(data) {
        Ok(h) => h,
        Err(_) => return false,
    };
    unsafe {
        if SetClipboardData(format, HANDLE(h.0)).is_ok() {
            true
        } else {
            // The system did not take ownership of the handle: free it.
            let _ = GlobalFree(h);
            false
        }
    }
}

pub fn copy_text(text: &str) -> Result<(), String> {
    let mut data: Vec<u8> = Vec::new();
    for u in text.encode_utf16() {
        data.extend_from_slice(&u.to_le_bytes());
    }
    data.extend_from_slice(&0u16.to_le_bytes());
    open_with_retry()?;
    let ok = unsafe { EmptyClipboard().is_ok() && set_format(CF_UNICODETEXT, &data) };
    unsafe {
        let _ = CloseClipboard();
    }
    if ok {
        Ok(())
    } else {
        Err("Could not write text to the clipboard.".into())
    }
}

fn build_dibv5(img: &RgbaImage) -> Vec<u8> {
    let w = img.width();
    let h = img.height();
    let image_size = w * h * 4;
    let mut out = Vec::with_capacity(124 + image_size as usize);
    out.extend_from_slice(&124u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&3u32.to_le_bytes()); // BI_BITFIELDS
    out.extend_from_slice(&image_size.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0x00FF_0000u32.to_le_bytes()); // R
    out.extend_from_slice(&0x0000_FF00u32.to_le_bytes()); // G
    out.extend_from_slice(&0x0000_00FFu32.to_le_bytes()); // B
    out.extend_from_slice(&0xFF00_0000u32.to_le_bytes()); // A
    out.extend_from_slice(&0x7352_4742u32.to_le_bytes()); // 'sRGB'
    out.extend_from_slice(&[0u8; 36]); // endpoints
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&4u32.to_le_bytes()); // LCS_GM_IMAGES
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    debug_assert_eq!(out.len(), 124);
    // bottom-up BGRA
    for y in (0..h).rev() {
        let row = img.as_raw();
        let start = (y * w * 4) as usize;
        for px in row[start..start + (w * 4) as usize].chunks_exact(4) {
            out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }
    out
}

fn build_dib(img: &RgbaImage) -> Vec<u8> {
    let w = img.width();
    let h = img.height();
    let image_size = w * h * 4;
    let mut out = Vec::with_capacity(40 + image_size as usize);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&image_size.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    debug_assert_eq!(out.len(), 40);
    for y in (0..h).rev() {
        let row = img.as_raw();
        let start = (y * w * 4) as usize;
        for px in row[start..start + (w * 4) as usize].chunks_exact(4) {
            // Standard CF_DIB has no alpha channel; make transparent pixels black.
            if px[3] == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                out.extend_from_slice(&[px[2], px[1], px[0], 255]);
            }
        }
    }
    out
}

pub fn copy_image(img: &RgbaImage) -> Result<(), String> {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return Err("The image is empty.".into());
    }
    let mut png = Vec::new();
    {
        let mut cursor = std::io::Cursor::new(&mut png);
        let enc = image::codecs::png::PngEncoder::new(&mut cursor);
        use image::ImageEncoder;
        enc.write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgba8)
            .map_err(|e| format!("PNG encode: {e}"))?;
    }
    let dib = build_dib(img);
    let dibv5 = build_dibv5(img);
    let png_fmt = unsafe { RegisterClipboardFormatW(windows::core::w!("PNG")) };
    open_with_retry()?;
    let mut any = false;
    unsafe {
        if EmptyClipboard().is_ok() {
            any |= set_format(CF_DIB, &dib);
            any |= set_format(CF_DIBV5, &dibv5);
            if png_fmt != 0 {
                any |= set_format(png_fmt, &png);
            }
        }
        let _ = CloseClipboard();
    }
    if any {
        Ok(())
    } else {
        Err("Could not write the image to the clipboard.".into())
    }
}

/// Copy PNG bytes to the clipboard under the registered "PNG" format as well as
/// decoding them for the standard DIB formats.
pub fn copy_png_bytes(png: &[u8]) -> Result<(), String> {
    let img = image::load_from_memory(png).map_err(|e| format!("decode PNG: {e}"))?.to_rgba8();
    copy_image(&img)
}

pub fn copy_files(paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("No files to copy.".into());
    }
    let mut data: Vec<u8> = Vec::new();
    // DROPFILES { DWORD pFiles; POINT pt; BOOL fNC; BOOL fWide; }
    data.extend_from_slice(&20u32.to_le_bytes());
    data.extend_from_slice(&[0u8; 8]); // pt
    data.extend_from_slice(&0u32.to_le_bytes()); // fNC
    data.extend_from_slice(&1u32.to_le_bytes()); // fWide
    for p in paths {
        for u in p.encode_utf16() {
            data.extend_from_slice(&u.to_le_bytes());
        }
        data.extend_from_slice(&0u16.to_le_bytes());
    }
    data.extend_from_slice(&0u16.to_le_bytes());
    open_with_retry()?;
    let ok = unsafe { EmptyClipboard().is_ok() && set_format(CF_HDROP, &data) };
    unsafe {
        let _ = CloseClipboard();
    }
    if ok {
        Ok(())
    } else {
        Err("Could not copy the file list to the clipboard.".into())
    }
}

pub fn get_clipboard_text() -> Option<String> {
    open_with_retry().ok()?;
    // Never use `?` before CloseClipboard: an early return would leave the
    // clipboard open and block other applications.
    let result = unsafe {
        match GetClipboardData(CF_UNICODETEXT) {
            Ok(h) => {
                let p = GlobalLock(HGLOBAL(h.0));
                if p.is_null() {
                    None
                } else {
                    let mut len = 0usize;
                    let ptr = p as *const u16;
                    while len < 1_000_000 && *ptr.add(len) != 0 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(ptr, len);
                    let s = String::from_utf16_lossy(slice);
                    let _ = GlobalUnlock(HGLOBAL(h.0));
                    Some(s)
                }
            }
            Err(_) => None,
        }
    };
    unsafe {
        let _ = CloseClipboard();
    }
    result
}

/// Encode a BMP file (used in tests and quick self-checks).
pub fn encode_bmp(img: &RgbaImage) -> Vec<u8> {
    use image::ImageEncoder;
    let mut out = Vec::new();
    let enc = image::codecs::bmp::BmpEncoder::new(&mut out);
    let _ = enc.write_image(img.as_raw(), img.width(), img.height(), image::ExtendedColorType::Rgba8);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dib_headers() {
        let mut img = RgbaImage::new(3, 2);
        img.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        img.put_pixel(2, 1, image::Rgba([0, 0, 255, 128]));
        let d = build_dib(&img);
        assert_eq!(d.len(), 40 + 3 * 2 * 4);
        assert_eq!(u32::from_le_bytes(d[0..4].try_into().unwrap()), 40);
        // bottom-up: first row is the bottom image row; pixel (2,1) is blue-ish (alpha forced opaque in CF_DIB)
        assert_eq!(&d[40..44], &[0, 0, 0, 0]);
        assert_eq!(&d[48..52], &[255, 0, 0, 255]);
        let v5 = build_dibv5(&img);
        assert_eq!(v5.len(), 124 + 24);
        assert_eq!(u32::from_le_bytes(v5[0..4].try_into().unwrap()), 124);
        // BI_BITFIELDS masks and bottom-up BGRA order with alpha preserved.
        assert_eq!(u32::from_le_bytes(v5[40..44].try_into().unwrap()), 0x00FF_0000);
        assert_eq!(u32::from_le_bytes(v5[52..56].try_into().unwrap()), 0xFF00_0000);
        // Header is 124 bytes, so the first pixel row starts at 124.
        // Bottom row is image row 1: pixel (0,1) is transparent, pixel (2,1) is B,G,R,A = 255,0,0,128.
        assert_eq!(&v5[124..128], &[0, 0, 0, 0]);
        assert_eq!(&v5[124 + 8..124 + 12], &[255, 0, 0, 128]);
        // Top row is image row 0: pixel (0,0) is red.
        assert_eq!(&v5[124 + 12..124 + 16], &[0, 0, 255, 255]);
    }

    #[test]
    fn dib_dimensions_are_bottom_up_and_padded_none() {
        let mut img = RgbaImage::new(2, 1);
        img.put_pixel(0, 0, image::Rgba([10, 20, 30, 0]));
        img.put_pixel(1, 0, image::Rgba([40, 50, 60, 77]));
        let d = build_dib(&img);
        // height is positive (bottom-up); 32bpp BI_RGB needs no row padding at width 2.
        assert_eq!(i32::from_le_bytes(d[8..12].try_into().unwrap()), 1);
        assert_eq!(d.len(), 40 + 2 * 4);
        assert_eq!(&d[40..44], &[0, 0, 0, 0]);
        assert_eq!(&d[44..48], &[60, 50, 40, 255]);
    }
}
