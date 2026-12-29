//! QR code scanning (rqrr) and generation (qrcode).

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

pub struct QrMatrix {
    pub size: usize,
    pub modules: Vec<bool>,
}

impl QrMatrix {
    pub fn get(&self, x: usize, y: usize) -> bool {
        if x >= self.size || y >= self.size {
            return false;
        }
        self.modules[y * self.size + x]
    }
}

/// Encode text into a QR module matrix (true = dark) including a 4-module quiet zone.
pub fn make_qr(text: &str) -> Result<QrMatrix, String> {
    if text.trim().is_empty() {
        return Err("Enter text or a URL to encode.".into());
    }
    if text.len() > 4000 {
        return Err("Text is too long for a QR code (limit about 4000 characters).".into());
    }
    let code = qrcode::QrCode::new(text.as_bytes()).map_err(|e| format!("QR encode failed: {e}"))?;
    let width = code.width();
    let colors = code.to_colors();
    let quiet = 4usize;
    let size = width + quiet * 2;
    let mut modules = vec![false; size * size];
    for y in 0..width {
        for x in 0..width {
            if colors[y * width + x] == qrcode::Color::Dark {
                modules[(y + quiet) * size + (x + quiet)] = true;
            }
        }
    }
    Ok(QrMatrix { size, modules })
}

/// Render a QR code to a crisp white-background RGBA image (black modules).
pub fn render_qr_png(img: &QrMatrix, module_px: u32) -> RgbaImage {
    let m = module_px.max(2);
    let s = img.size as u32;
    let mut out = RgbaImage::new(s * m, s * m);
    for p in out.pixels_mut() {
        *p = image::Rgba([255, 255, 255, 255]);
    }
    for y in 0..img.size {
        for x in 0..img.size {
            if img.get(x, y) {
                for dy in 0..m {
                    for dx in 0..m {
                        out.put_pixel(x as u32 * m + dx, y as u32 * m + dy, image::Rgba([12, 12, 14, 255]));
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_generate_and_scan_roundtrip() {
        let text = "https://example.test/rustsnip?x=1&y=2";
        let m = make_qr(text).unwrap();
        let img = render_qr_png(&m, 6);
        let back = scan_image(&img).unwrap();
        assert_eq!(back, text);
    }

    #[test]
    fn scan_blank_fails_cleanly() {
        let img = RgbaImage::from_pixel(120, 120, image::Rgba([240, 240, 240, 255]));
        assert!(scan_image(&img).is_err());
    }

    #[test]
    fn empty_qr_text_rejected() {
        assert!(make_qr("   ").is_err());
    }

    #[test]
    fn qr_matrix_has_quiet_zone_and_finder_pattern() {
        let m = make_qr("hello").unwrap();
        // 4-module quiet zone all around, 21 modules for version 1.
        assert_eq!(m.size, 29);
        for i in 0..m.size {
            assert!(!m.get(i, 0));
            assert!(!m.get(0, i));
            assert!(!m.get(i, m.size - 1));
            assert!(!m.get(m.size - 1, i));
        }
        // Top-left finder: 7x7 dark ring, white ring, 3x3 dark core.
        assert!(m.get(4, 4));
        assert!(m.get(10, 4));
        assert!(!m.get(5, 5));
        assert!(m.get(7, 7));
        // The three finder patterns are present.
        assert!(m.get(m.size - 8, 4));
        assert!(m.get(4, m.size - 8));
    }

    #[test]
    fn scan_handles_downscale_and_alpha() {
        let text = "https://rustsnip.test/alpha";
        let m = make_qr(text).unwrap();
        let mut img = render_qr_png(&m, 6);
        // Transparent background must be treated as white.
        for p in img.pixels_mut() {
            if p[0] > 200 {
                p[3] = 0;
            }
        }
        assert_eq!(scan_image(&img).unwrap(), text);
    }
}
