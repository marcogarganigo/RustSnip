//! QR code scanning (rqrr).

use image::RgbaImage;

/// Decode the first QR code found in an image.
pub fn scan_image(img: &RgbaImage) -> Result<String, String> {
    if img.width() == 0 || img.height() == 0 {
        return Err("The image is empty.".into());
    }
    // Try native resolution first. For very large captures, also try a downscaled
    // copy (faster grid detection, still robust for big codes). Small crops get a
    // 3x nearest upscale. No copy of the original pixels is made.
    let w = img.width();
    let h = img.height();
    let max_side = w.max(h);
    if let Some(text) = scan_gray(to_luma(img)) {
        return Ok(text);
    }
    if max_side > 1600 {
        let scale = 1600.0 / max_side as f32;
        let nw = ((w as f32 * scale).round() as u32).max(1);
        let nh = ((h as f32 * scale).round() as u32).max(1);
        let small = image::imageops::resize(img, nw, nh, image::imageops::FilterType::Triangle);
        if let Some(text) = scan_gray(to_luma(&small)) {
            return Ok(text);
        }
    }
    if max_side < 160 {
        let big = image::imageops::resize(img, w * 3, h * 3, image::imageops::FilterType::Nearest);
        if let Some(text) = scan_gray(to_luma(&big)) {
            return Ok(text);
        }
    }
    Err("No QR code was found in the selected area.".into())
}

fn scan_gray(gray: image::GrayImage) -> Option<String> {
    let mut prep = rqrr::PreparedImage::prepare(gray);
    for g in prep.detect_grids() {
        if let Ok((_meta, content)) = g.decode() {
            if !content.is_empty() {
                return Some(content);
            }
        }
    }
    None
}

fn to_luma(img: &RgbaImage) -> image::GrayImage {
    // Composite transparency over white so inverted/transparent captures still scan.
    // Single pass on the raw buffers (no per-pixel bounds checks).
    let src = img.as_raw();
    let mut buf = Vec::with_capacity(src.len() / 4);
    for p in src.chunks_exact(4) {
        let yv = if p[3] == 255 {
            0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32
        } else {
            let a = p[3] as f32 / 255.0;
            let inv = 255.0 * (1.0 - a);
            let r = p[0] as f32 * a + inv;
            let g = p[1] as f32 * a + inv;
            let b = p[2] as f32 * a + inv;
            0.299 * r + 0.587 * g + 0.114 * b
        };
        buf.push(yv.round().clamp(0.0, 255.0) as u8);
    }
    image::GrayImage::from_raw(img.width(), img.height(), buf).unwrap_or_else(|| image::GrayImage::new(img.width(), img.height()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_blank_fails_cleanly() {
        let img = RgbaImage::from_pixel(120, 120, image::Rgba([240, 240, 240, 255]));
        assert!(scan_image(&img).is_err());
    }
}
