//! Image encoding, resizing, effects, redaction filters and scrolling capture
//! stitching. Kept free of Win32 so every operation can be unit-tested.

use crate::config::{Config, ImageFormat};
use crate::util::IntRect;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::imageops::{self, FilterType};
use image::{ExtendedColorType, ImageEncoder, RgbaImage};
use std::path::Path;

pub fn flatten_on_white(img: &RgbaImage) -> Vec<u8> {
    let mut rgb = Vec::with_capacity((img.width() * img.height() * 3) as usize);
    for p in img.as_raw().chunks_exact(4) {
        let a = p[3] as u32;
        let inv = 255 - a;
        rgb.push(((p[0] as u32 * a + 255 * inv + 127) / 255) as u8);
        rgb.push(((p[1] as u32 * a + 255 * inv + 127) / 255) as u8);
        rgb.push(((p[2] as u32 * a + 255 * inv + 127) / 255) as u8);
    }
    rgb
}

pub fn encode_to_vec(img: &RgbaImage, format: ImageFormat, quality: u8) -> Result<Vec<u8>, String> {
    let w = img.width();
    let h = img.height();
    if w == 0 || h == 0 {
        return Err("Cannot encode an empty image.".into());
    }
    let mut out = Vec::new();
    match format {
        ImageFormat::Png => {
            let enc = PngEncoder::new(&mut out);
            enc.write_image(img.as_raw(), w, h, ExtendedColorType::Rgba8)
                .map_err(|e| format!("PNG encoding failed: {e}"))?;
        }
        ImageFormat::Jpeg => {
            let rgb = flatten_on_white(img);
            let mut enc = JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100));
            enc.encode(&rgb, w, h, ExtendedColorType::Rgb8)
                .map_err(|e| format!("JPEG encoding failed: {e}"))?;
        }
        ImageFormat::Webp => {
            let enc = WebPEncoder::new_lossless(&mut out);
            enc.write_image(img.as_raw(), w, h, ExtendedColorType::Rgba8)
                .map_err(|e| format!("WebP encoding failed: {e}"))?;
        }
    }
    Ok(out)
}

pub fn encode_png(img: &RgbaImage) -> Result<Vec<u8>, String> {
    encode_to_vec(img, ImageFormat::Png, 100)
}

pub fn decode_file(path: &Path) -> Result<RgbaImage, String> {
    let reader = image::ImageReader::open(path)
        .map_err(|e| format!("open image: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("read image format: {e}"))?;
    let img = reader.decode().map_err(|e| format!("decode image: {e}"))?;
    Ok(img.to_rgba8())
}

pub fn decode_bytes(bytes: &[u8]) -> Result<RgbaImage, String> {
    image::load_from_memory(bytes).map(|d| d.to_rgba8()).map_err(|e| format!("decode image: {e}"))
}

pub fn save_capture_file(path: &Path, img: &RgbaImage, format: ImageFormat, quality: u8) -> Result<u64, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create folder: {e}"))?;
    }
    let bytes = encode_to_vec(img, format, quality)?;
    std::fs::write(path, &bytes).map_err(|e| format!("write file: {e}"))?;
    Ok(bytes.len() as u64)
}

/// Save an image using the format implied by its extension (fallback PNG).
pub fn save_image_auto(path: &Path, img: &RgbaImage, quality: u8) -> Result<u64, String> {
    let fmt = match path.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("jpg") | Some("jpeg") => ImageFormat::Jpeg,
        Some("webp") => ImageFormat::Webp,
        _ => ImageFormat::Png,
    };
    save_capture_file(path, img, fmt, quality)
}

pub fn format_from_extension(path: &Path) -> ImageFormat {
    match path.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("jpg") | Some("jpeg") => ImageFormat::Jpeg,
        Some("webp") => ImageFormat::Webp,
        _ => ImageFormat::Png,
    }
}

pub fn encode_with_config(img: &RgbaImage, cfg: &Config) -> Result<Vec<u8>, String> {
    encode_to_vec(img, cfg.image_format, cfg.image_quality)
}

pub fn resize_image(img: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    let w = width.clamp(1, 16384);
    let h = height.clamp(1, 16384);
    if w == img.width() && h == img.height() {
        return img.clone();
    }
    let filter = if w < img.width() || h < img.height() { FilterType::Lanczos3 } else { FilterType::CatmullRom };
    imageops::resize(img, w, h, filter)
}

pub fn make_thumbnail(img: &RgbaImage, max_w: u32, max_h: u32) -> RgbaImage {
    let (w, h) = fit_size(img.width(), img.height(), max_w, max_h);
    if w == img.width() && h == img.height() {
        return img.clone();
    }
    imageops::resize(img, w, h, FilterType::Triangle)
}

/// Fit inside a box preserving aspect ratio. Returns at least 1x1.
pub fn fit_size(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if w == 0 || h == 0 || max_w == 0 || max_h == 0 {
        return (1, 1);
    }
    let scale = (max_w as f64 / w as f64).min(max_h as f64 / h as f64);
    let nw = ((w as f64 * scale).round() as u32).clamp(1, max_w);
    let nh = ((h as f64 * scale).round() as u32).clamp(1, max_h);
    (nw, nh)
}

/// Fill a box preserving aspect ratio (scale up or down). Returns scale factor.
pub fn fill_box(img: &RgbaImage, box_w: f32, box_h: f32) -> (f32, f32, f32) {
    if img.width() == 0 || img.height() == 0 || box_w <= 0.0 || box_h <= 0.0 {
        return (0.0, 0.0, 1.0);
    }
    let iw = img.width() as f32;
    let ih = img.height() as f32;
    let s = (box_w / iw).min(box_h / ih);
    ((box_w - iw * s) * 0.5, (box_h - ih * s) * 0.5, s)
}

pub fn crop_region(img: &RgbaImage, rect: IntRect) -> RgbaImage {
    let l = rect.x.max(0) as u32;
    let t = rect.y.max(0) as u32;
    let r = rect.right().clamp(0, img.width() as i32) as u32;
    let b = rect.bottom().clamp(0, img.height() as i32) as u32;
    if r <= l || b <= t {
        return RgbaImage::new(1, 1);
    }
    imageops::crop_imm(img, l, t, r - l, b - t).to_image()
}

pub fn rotate90(img: &RgbaImage, clockwise: bool) -> RgbaImage {
    if clockwise {
        imageops::rotate90(img)
    } else {
        imageops::rotate270(img)
    }
}

pub fn flip_horizontal(img: &RgbaImage) -> RgbaImage {
    imageops::flip_horizontal(img)
}

pub fn flip_vertical(img: &RgbaImage) -> RgbaImage {
    imageops::flip_vertical(img)
}

/// Fast box blur (one or more passes approximates a Gaussian). Alpha is
/// premultiplied during the blur so transparent edges do not bleed colour.
pub fn box_blur_rgba(img: &RgbaImage, radius: u32, passes: u32) -> RgbaImage {
    let w = img.width() as usize;
    let h = img.height() as usize;
    if radius == 0 || w == 0 || h == 0 {
        return img.clone();
    }
    let r = radius as usize;
    let mut pm: Vec<f32> = Vec::with_capacity(w * h * 4);
    for p in img.as_raw().chunks_exact(4) {
        let a = p[3] as f32;
        let m = a / 255.0;
        pm.extend_from_slice(&[p[0] as f32 * m, p[1] as f32 * m, p[2] as f32 * m, a]);
    }
    let mut tmp = vec![0.0f32; w * h * 4];
    // 1 / number of valid samples for each position: the window is clipped at
    // the borders instead of being padded with zeros, so edges do not darken
    // or fade to transparent.
    let inv_x: Vec<f32> = (0..w)
        .map(|x| {
            let left = x.saturating_sub(r);
            let right = (x + r).min(w - 1);
            1.0 / (right - left + 1) as f32
        })
        .collect();
    let inv_y: Vec<f32> = (0..h)
        .map(|y| {
            let top = y.saturating_sub(r);
            let bottom = (y + r).min(h - 1);
            1.0 / (bottom - top + 1) as f32
        })
        .collect();
    for _ in 0..passes.max(1) {
        // horizontal
        for y in 0..h {
            let row = y * w * 4;
            let mut sum = [0.0f32; 4];
            for i in 0..=r.min(w - 1) {
                for c in 0..4 {
                    sum[c] += pm[row + i * 4 + c];
                }
            }
            for x in 0..w {
                let inv = inv_x[x];
                let base = row + x * 4;
                for c in 0..4 {
                    tmp[base + c] = sum[c] * inv;
                }
                // slide window: remove x-r (if in range), add x+r+1 (if in range)
                if x >= r {
                    let rem = row + (x - r) * 4;
                    for c in 0..4 {
                        sum[c] -= pm[rem + c];
                    }
                }
                let add = x + r + 1;
                if add < w {
                    let ai = row + add * 4;
                    for c in 0..4 {
                        sum[c] += pm[ai + c];
                    }
                }
            }
        }
        // vertical into pm
        for x in 0..w {
            let mut sum = [0.0f32; 4];
            for i in 0..=r.min(h - 1) {
                let idx = (i * w + x) * 4;
                for c in 0..4 {
                    sum[c] += tmp[idx + c];
                }
            }
            for y in 0..h {
                let inv = inv_y[y];
                let base = (y * w + x) * 4;
                for c in 0..4 {
                    pm[base + c] = sum[c] * inv;
                }
                if y >= r {
                    let rem = ((y - r) * w + x) * 4;
                    for c in 0..4 {
                        sum[c] -= tmp[rem + c];
                    }
                }
                let add = y + r + 1;
                if add < h {
                    let ai = (add * w + x) * 4;
                    for c in 0..4 {
                        sum[c] += tmp[ai + c];
                    }
                }
            }
        }
    }
    let mut out = Vec::with_capacity(w * h * 4);
    for p in pm.chunks_exact(4) {
        let a = p[3].clamp(0.0, 255.0);
        if a < 0.5 {
            out.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let m = 255.0 / a;
            out.push((p[0] * m).round().clamp(0.0, 255.0) as u8);
            out.push((p[1] * m).round().clamp(0.0, 255.0) as u8);
            out.push((p[2] * m).round().clamp(0.0, 255.0) as u8);
            out.push(a.round() as u8);
        }
    }
    RgbaImage::from_raw(img.width(), img.height(), out).unwrap_or_else(|| img.clone())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageEffect {
    Grayscale,
    Invert,
    Blur,
    Sharpen,
    Pixelate,
    Vignette,
}

impl ImageEffect {
    pub const ALL: [ImageEffect; 6] = [
        ImageEffect::Grayscale,
        ImageEffect::Invert,
        ImageEffect::Blur,
        ImageEffect::Sharpen,
        ImageEffect::Pixelate,
        ImageEffect::Vignette,
    ];
    pub fn label(&self) -> &'static str {
        match self {
            ImageEffect::Grayscale => "Grayscale",
            ImageEffect::Invert => "Invert",
            ImageEffect::Blur => "Blur",
            ImageEffect::Sharpen => "Sharpen",
            ImageEffect::Pixelate => "Pixelate",
            ImageEffect::Vignette => "Vignette",
        }
    }
}

pub fn apply_effect(img: &RgbaImage, effect: ImageEffect) -> RgbaImage {
    let mut out = img.clone();
    match effect {
        ImageEffect::Grayscale => {
            let raw: &mut [u8] = out.as_mut();
            for p in raw.chunks_exact_mut(4) {
                let y = (0.2126_f32 * p[0] as f32 + 0.7152_f32 * p[1] as f32 + 0.0722_f32 * p[2] as f32).round() as u8;
                p[0] = y;
                p[1] = y;
                p[2] = y;
            }
        }
        ImageEffect::Invert => {
            let raw: &mut [u8] = out.as_mut();
            for p in raw.chunks_exact_mut(4) {
                p[0] = 255 - p[0];
                p[1] = 255 - p[1];
                p[2] = 255 - p[2];
            }
        }
        ImageEffect::Blur => {
            let r = ((img.width().min(img.height()) as f32) / 140.0).round().clamp(2.0, 18.0) as u32;
            out = box_blur_rgba(img, r, 2);
        }
        ImageEffect::Sharpen => {
            out = imageops::filter3x3(img, &[0.0, -1.0, 0.0, -1.0, 5.0, -1.0, 0.0, -1.0, 0.0]);
        }
        ImageEffect::Pixelate => {
            let block = (img.width().max(img.height()) / 90).clamp(6, 32);
            out = pixelate_whole(img, block);
        }
        ImageEffect::Vignette => {
            let w = img.width() as f32;
            let h = img.height() as f32;
            let cx = w * 0.5;
            let cy = h * 0.5;
            let maxd = (cx * cx + cy * cy).sqrt();
            if maxd <= 0.0 {
                return out;
            }
            for (x, y, p) in out.enumerate_pixels_mut() {
                let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() / maxd;
                let f = (1.0 - 0.65 * (d - 0.35).max(0.0).powf(1.6)).clamp(0.2, 1.0);
                p[0] = (p[0] as f32 * f) as u8;
                p[1] = (p[1] as f32 * f) as u8;
                p[2] = (p[2] as f32 * f) as u8;
            }
        }
    }
    out
}

fn pixelate_whole(img: &RgbaImage, block: u32) -> RgbaImage {
    let w = img.width();
    let h = img.height();
    let mut out = img.clone();
    let b = block.max(1);
    let mut by = 0;
    while by < h {
        let mut bx = 0;
        while bx < w {
            let x1 = (bx + b).min(w);
            let y1 = (by + b).min(h);
            let mut sum = [0u64; 4];
            let mut n = 0u64;
            for y in by..y1 {
                for x in bx..x1 {
                    let p = img.get_pixel(x, y);
                    for c in 0..4 {
                        sum[c] += p[c] as u64;
                    }
                    n += 1;
                }
            }
            if n > 0 {
                let avg = [ (sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, (sum[3] / n) as u8 ];
                for y in by..y1 {
                    for x in bx..x1 {
                        out.put_pixel(x, y, image::Rgba(avg));
                    }
                }
            }
            bx += b;
        }
        by += b;
    }
    out
}

/// Pixelate the pixels inside `rect` (in image coordinates), using blocks
/// anchored at the rect's top-left corner so the whole area is uniformly hidden.
pub fn pixelate_patch(base: &RgbaImage, rect: IntRect, block: u32) -> RgbaImage {
    let l = rect.x.max(0) as u32;
    let t = rect.y.max(0) as u32;
    let r = rect.right().clamp(0, base.width() as i32) as u32;
    let b = rect.bottom().clamp(0, base.height() as i32) as u32;
    if r <= l || b <= t {
        return RgbaImage::new(1, 1);
    }
    let w = r - l;
    let h = b - t;
    let mut out = RgbaImage::new(w, h);
    let bs = block.max(2);
    let mut oy = 0;
    while oy < h {
        let mut ox = 0;
        while ox < w {
            let x1 = (ox + bs).min(w);
            let y1 = (oy + bs).min(h);
            let mut sum = [0u64; 4];
            let mut n = 0u64;
            for y in oy..y1 {
                for x in ox..x1 {
                    let p = base.get_pixel(l + x, t + y);
                    for c in 0..4 {
                        sum[c] += p[c] as u64;
                    }
                    n += 1;
                }
            }
            let avg = [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, 255];
            for y in oy..y1 {
                for x in ox..x1 {
                    out.put_pixel(x, y, image::Rgba(avg));
                }
            }
            ox += bs;
        }
        oy += bs;
    }
    out
}

/// Blur the pixels inside `rect` using a fast box blur. The patch edges behave
/// as clamped edges, so anything inside the rectangle is unreadable.
pub fn blur_patch(base: &RgbaImage, rect: IntRect, radius: u32) -> RgbaImage {
    let l = rect.x.max(0) as u32;
    let t = rect.y.max(0) as u32;
    let r = rect.right().clamp(0, base.width() as i32) as u32;
    let b = rect.bottom().clamp(0, base.height() as i32) as u32;
    if r <= l || b <= t {
        return RgbaImage::new(1, 1);
    }
    let patch = imageops::crop_imm(base, l, t, r - l, b - t).to_image();
    box_blur_rgba(&patch, radius.max(1), 3)
}

// ---- scrolling capture stitching ------------------------------------------

fn row_signature(img: &RgbaImage, y: u32) -> [i32; 24] {
    let w = img.width();
    let mut sig = [0i32; 24];
    if w == 0 {
        return sig;
    }
    for i in 0..8 {
        let x = ((i as u64 * (w.saturating_sub(1)) as u64) / 7) as u32;
        let p = img.get_pixel(x.min(w - 1), y);
        sig[i * 3] = p[0] as i32;
        sig[i * 3 + 1] = p[1] as i32;
        sig[i * 3 + 2] = p[2] as i32;
    }
    sig
}

fn sig_diff(a: &[i32; 24], b: &[i32; 24]) -> i64 {
    let mut s = 0i64;
    for i in 0..24 {
        s += (a[i] - b[i]).abs() as i64;
    }
    s
}

fn pixel_mad(prev: &RgbaImage, curr: &RgbaImage, shift: u32, rows: &[u32]) -> f32 {
    let w = prev.width();
    let h = prev.height();
    let overlap = h.saturating_sub(shift);
    if w == 0 || overlap == 0 {
        return 999.0;
    }
    let cols = 160u32.min(w);
    let step_x = (w / cols).max(1);
    let mut total = 0i64;
    let mut n = 0i64;
    for &r in rows {
        let ry = r % overlap;
        for i in 0..cols {
            let x = (i * step_x).min(w - 1);
            let a = prev.get_pixel(x, shift + ry);
            let b = curr.get_pixel(x, ry);
            total += (a[0] as i32 - b[0] as i32).abs() as i64;
            total += (a[1] as i32 - b[1] as i32).abs() as i64;
            total += (a[2] as i32 - b[2] as i32).abs() as i64;
            n += 3;
        }
    }
    if n == 0 {
        999.0
    } else {
        total as f32 / n as f32
    }
}

/// Result of comparing two consecutive scrolling frames:
/// `Some(0)` means identical frames, `Some(s)` means the content moved up by
/// `s` pixels (so the last `s` rows of the new frame are new), `None` means no
/// trustworthy overlap was found.
pub fn find_scroll_shift(prev: &RgbaImage, curr: &RgbaImage) -> Option<u32> {
    let h = prev.height().min(curr.height());
    let w = prev.width().min(curr.width());
    if w == 0 || h < 16 {
        return None;
    }
    // identical frames (use signatures of 32 evenly spaced rows first)
    let mut same_sig = true;
    for i in 0..32 {
        let y = ((i as u64 * (h - 1) as u64) / 31) as u32;
        if sig_diff(&row_signature(prev, y), &row_signature(curr, y)) > 12 {
            same_sig = false;
            break;
        }
    }
    if same_sig {
        // verify on pixels
        let rows: Vec<u32> = (0..24).map(|i| ((i as u64 * (h - 1) as u64) / 23) as u32).collect();
        let mut total = 0i64;
        let mut n = 0i64;
        for &y in &rows {
            let cols = 120u32.min(w);
            for i in 0..cols {
                let x = ((i as u64 * (w - 1) as u64) / (cols - 1).max(1) as u64) as u32;
                let a = prev.get_pixel(x, y);
                let b = curr.get_pixel(x, y);
                total += (a[0] as i32 - b[0] as i32).abs() as i64 + (a[1] as i32 - b[1] as i32).abs() as i64 + (a[2] as i32 - b[2] as i32).abs() as i64;
                n += 3;
            }
        }
        if n == 0 || (total as f32 / n as f32) < 3.0 {
            return Some(0);
        }
    }
    let min_overlap = (h / 5).max(24);
    let max_shift = h.saturating_sub(min_overlap);
    if max_shift == 0 {
        return None;
    }
    // Candidate scoring with row signatures.
    let mut prev_sig = Vec::with_capacity(h as usize);
    let mut curr_sig = Vec::with_capacity(h as usize);
    for y in 0..h {
        prev_sig.push(row_signature(prev, y));
        curr_sig.push(row_signature(curr, y));
    }
    let mut best: Vec<(i64, u32)> = Vec::new();
    let check_rows = 24u32.min(min_overlap);
    for s in 1..=max_shift {
        let overlap = h - s;
        let mut score = 0i64;
        for i in 0..check_rows {
            let r = ((i as u64 * (overlap - 1) as u64) / (check_rows - 1).max(1) as u64) as usize;
            score += sig_diff(&prev_sig[s as usize + r], &curr_sig[r]);
        }
        best.push((score, s));
    }
    best.sort_by_key(|x| x.0);
    let mut candidates: Vec<u32> = Vec::new();
    for (_, s) in best.iter().take(4) {
        for d in -1i32..=1 {
            let cs = *s as i32 + d;
            if cs >= 1 && cs <= max_shift as i32 {
                candidates.push(cs as u32);
            }
        }
    }
    candidates.sort_unstable();
    candidates.dedup();
    let mut best_mad = f32::MAX;
    let mut best_s: Option<u32> = None;
    for s in candidates {
        let overlap = h - s;
        let rows: Vec<u32> = (0..12).map(|i| ((i as u64 * (overlap - 1) as u64) / 11) as u32).collect();
        let mad = pixel_mad(prev, curr, s, &rows);
        if mad < best_mad {
            best_mad = mad;
            best_s = Some(s);
        }
    }
    if best_mad <= 7.0 {
        best_s
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StitchOutcome {
    Done,
}

pub struct StitchResult {
    pub image: RgbaImage,
    pub frames_used: usize,
    pub stopped_on_repeat: bool,
    pub truncated: bool,
}

/// Stitch a sequence of captured frames (all the same size) into one tall
/// scrolling screenshot. Consecutive identical frames stop the stitch.
pub fn stitch_scrolling(frames: &[RgbaImage], max_height: u32) -> Result<StitchResult, String> {
    let first = frames.first().ok_or_else(|| "No frames were captured.".to_string())?;
    let w = first.width();
    let h = first.height();
    if w == 0 || h == 0 {
        return Err("Empty frame.".into());
    }
    for f in frames {
        if f.width() != w || f.height() != h {
            return Err("Scrolling frames have different sizes.".into());
        }
    }
    let mut data: Vec<u8> = first.as_raw().clone();
    let mut total_h = h;
    let mut prev = first;
    let mut used = 1usize;
    let mut repeated = 0usize;
    let mut truncated = false;
    for f in frames.iter().skip(1) {
        let shift = find_scroll_shift(prev, f);
        let start_row = match shift {
            Some(0) => {
                repeated += 1;
                if repeated >= 2 {
                    break;
                }
                prev = f;
                continue;
            }
            Some(s) => h.saturating_sub(s),
            None => 0,
        };
        repeated = 0;
        let add = h - start_row;
        if add == 0 {
            prev = f;
            continue;
        }
        let mut add = add;
        let mut start_row = start_row;
        if total_h + add > max_height {
            let allowed = max_height.saturating_sub(total_h);
            if allowed == 0 {
                truncated = true;
                break;
            }
            add = allowed;
            start_row = h - add;
            truncated = true;
        }
        let row_bytes = (w * 4) as usize;
        for y in start_row..(start_row + add) {
            let start = y as usize * row_bytes;
            data.extend_from_slice(&f.as_raw()[start..start + row_bytes]);
        }
        total_h += add;
        used += 1;
        prev = f;
        if truncated {
            break;
        }
    }
    let img = RgbaImage::from_raw(w, total_h, data).ok_or_else(|| "Invalid stitched buffer.".to_string())?;
    Ok(StitchResult { image: img, frames_used: used, stopped_on_repeat: repeated >= 2, truncated })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_image(w: u32, h: u32) -> RgbaImage {
        let mut img = RgbaImage::new(w, h);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = image::Rgba([(x * 3 % 256) as u8, (y * 5 % 256) as u8, ((x * 7 + y * 11) % 256) as u8, 255]);
        }
        img
    }

    #[test]
    fn blur_keeps_uniform_edges() {
        let img = RgbaImage::from_pixel(40, 30, image::Rgba([100, 150, 200, 255]));
        let b = box_blur_rgba(&img, 5, 2);
        for &(x, y) in &[(0u32, 0u32), (39, 0), (0, 29), (39, 29), (20, 15)] {
            let p = b.get_pixel(x, y);
            assert!((p[0] as i32 - 100).abs() <= 1, "R at {x},{y} = {p:?}");
            assert!((p[1] as i32 - 150).abs() <= 1, "G at {x},{y} = {p:?}");
            assert!((p[2] as i32 - 200).abs() <= 1, "B at {x},{y} = {p:?}");
            assert_eq!(p[3], 255, "A at {x},{y}");
        }
        // radius larger than the image must not panic or darken
        let big = box_blur_rgba(&img, 64, 1);
        let p = big.get_pixel(0, 0);
        assert!((p[0] as i32 - 100).abs() <= 1 && p[3] == 255, "{p:?}");
    }

    #[test]
    fn crop_clamps_to_image() {
        let img = test_image(20, 10);
        let c = crop_region(&img, IntRect::new(-5, -5, 10, 10));
        assert_eq!(c.dimensions(), (5, 5));
        assert_eq!(c.get_pixel(0, 0), img.get_pixel(0, 0));
        assert_eq!(crop_region(&img, IntRect::new(18, 8, 10, 10)).dimensions(), (2, 2));
        assert_eq!(crop_region(&img, IntRect::new(30, 30, 10, 10)).dimensions(), (1, 1));
        assert_eq!(crop_region(&img, IntRect::new(0, 0, 0, 0)).dimensions(), (1, 1));
    }

    #[test]
    fn encode_roundtrip_formats() {
        let img = test_image(32, 24);
        for (fmt, magic) in [(ImageFormat::Png, &[0x89u8, b'P', b'N', b'G'][..]), (ImageFormat::Jpeg, &[0xFF, 0xD8][..]), (ImageFormat::Webp, &[b'R', b'I', b'F', b'F'][..])] {
            let bytes = encode_to_vec(&img, fmt, 80).unwrap();
            assert!(bytes.starts_with(magic), "bad magic for {fmt:?}");
            if fmt != ImageFormat::Jpeg {
                let back = decode_bytes(&bytes).unwrap();
                assert_eq!(back.dimensions(), (32, 24));
                assert_eq!(back.get_pixel(5, 5), img.get_pixel(5, 5));
            }
        }
    }

    #[test]
    fn resize_fit_and_crop() {
        let img = test_image(200, 100);
        assert_eq!(resize_image(&img, 50, 25).dimensions(), (50, 25));
        assert_eq!(fit_size(1920, 1080, 800, 800), (800, 450));
        assert_eq!(make_thumbnail(&img, 50, 50).dimensions(), (50, 25));
        let c = crop_region(&img, IntRect::new(10, 10, 20, 30));
        assert_eq!(c.dimensions(), (20, 30));
        assert_eq!(c.get_pixel(0, 0), img.get_pixel(10, 10));
    }

    #[test]
    fn filters_hide_details_in_rect() {
        let img = test_image(160, 120);
        let r = IntRect::new(30, 20, 60, 40);
        let p = pixelate_patch(&img, r, 12);
        assert_eq!(p.dimensions(), (60, 40));
        // values inside each 12x12 block are identical
        assert_eq!(p.get_pixel(0, 0), p.get_pixel(11, 11));
        assert_ne!(p.get_pixel(0, 0), p.get_pixel(12, 0));
        let b = blur_patch(&img, r, 6);
        assert_eq!(b.dimensions(), (60, 40));
        assert_ne!(b.get_pixel(20, 20), img.get_pixel(50, 40));
    }

    #[test]
    fn effects_change_pixels() {
        let img = test_image(64, 64);
        let g = apply_effect(&img, ImageEffect::Grayscale);
        let p = g.get_pixel(10, 10);
        assert_eq!(p[0], p[1]);
        assert_eq!(p[1], p[2]);
        let inv = apply_effect(&img, ImageEffect::Invert);
        assert_eq!(inv.get_pixel(10, 10)[0], 255 - img.get_pixel(10, 10)[0]);
        assert_eq!(apply_effect(&img, ImageEffect::Blur).dimensions(), (64, 64));
    }

    fn tall_frame(full: &RgbaImage, y0: u32, h: u32) -> RgbaImage {
        imageops::crop_imm(full, 0, y0, full.width(), h).to_image()
    }

    #[test]
    fn scroll_shift_and_stitch() {
        // tall content with strong unique rows
        let mut full = RgbaImage::new(96, 460);
        for (x, y, p) in full.enumerate_pixels_mut() {
            let v = ((x * 13 + y * 29 + (x * y) % 97) % 251) as u8;
            *p = image::Rgba([v, v.wrapping_mul(3), v.wrapping_add((y * 7) as u8), 255]);
        }
        let f0 = tall_frame(&full, 0, 200);
        let f1 = tall_frame(&full, 60, 200);
        let f2 = tall_frame(&full, 125, 200);
        let f3 = tall_frame(&full, 125, 200); // repeat at bottom
        assert_eq!(find_scroll_shift(&f0, &f1), Some(60));
        assert_eq!(find_scroll_shift(&f1, &f2), Some(65));
        assert_eq!(find_scroll_shift(&f2, &f3), Some(0));
        let res = stitch_scrolling(&[f0.clone(), f1.clone(), f2.clone(), f3.clone(), f3.clone()], 20000).unwrap();
        assert_eq!(res.image.dimensions(), (96, 125 + 200));
        assert_eq!(res.frames_used, 3);
        assert_eq!(res.image.get_pixel(10, 0), full.get_pixel(10, 0));
        assert_eq!(res.image.get_pixel(10, 320), full.get_pixel(10, 320));
        // max height truncation
        let res2 = stitch_scrolling(&[f0, f1], 230).unwrap();
        assert_eq!(res2.image.height(), 230);
        assert!(res2.truncated);
    }
}
