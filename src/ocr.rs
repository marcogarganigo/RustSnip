//! Offline OCR using the built-in Windows.Media.Ocr API (WinRT).
//! Runs on a worker thread; COM/WinRT is initialized once per thread.

use image::RgbaImage;
use std::cell::Cell;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

thread_local! {
    static WINRT_READY: Cell<bool> = const { Cell::new(false) };
}

/// CoInitializeEx once per thread (MTA). Repeated calls would leak per-thread state.
fn winrt_init() {
    WINRT_READY.with(|ready| {
        if !ready.get() {
            use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            ready.set(true);
        }
    });
}

fn available_languages() -> Vec<(String, Language)> {
    let mut out = Vec::new();
    if let Ok(list) = OcrEngine::AvailableRecognizerLanguages() {
        if let Ok(n) = list.Size() {
            for i in 0..n {
                if let Ok(lang) = list.GetAt(i) {
                    if let Ok(tag) = lang.LanguageTag() {
                        out.push((tag.to_string(), lang));
                    }
                }
            }
        }
    }
    out
}

/// Engine from the user profile languages, else from the first installed OCR
/// language, else a short explanation.
fn create_engine() -> Result<OcrEngine, String> {
    if let Ok(e) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok(e);
    }
    let langs = available_languages();
    for (_, lang) in &langs {
        if let Ok(e) = OcrEngine::TryCreateFromLanguage(lang) {
            return Ok(e);
        }
    }
    let hint = if langs.is_empty() {
        "Install a language pack in Windows Settings.".to_string()
    } else {
        format!("Installed languages: {}", langs.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(", "))
    };
    Err(format!("Windows OCR is not available. {hint}"))
}

/// Size to feed the OCR engine: upscale tiny captures so glyphs are large
/// enough, and downscale anything above `max_dim`. Returns the input size
/// when no resize is needed.
fn target_dims(w: u32, h: u32, max_dim: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (w, h);
    }
    let max_dim = max_dim.max(600);
    let (mut tw, mut th) = (w as f32, h as f32);
    if tw < 480.0 || th < 160.0 {
        let s = (480.0 / tw).max(160.0 / th).clamp(1.0, 3.0);
        tw = (tw * s).round().clamp(1.0, max_dim as f32);
        th = (th * s).round().clamp(1.0, max_dim as f32);
    }
    if tw > max_dim as f32 || th > max_dim as f32 {
        let s = (max_dim as f32 / tw).min(max_dim as f32 / th);
        tw = (tw * s).round().clamp(1.0, max_dim as f32);
        th = (th * s).round().clamp(1.0, max_dim as f32);
    }
    (tw as u32, th as u32)
}

/// RGBA -> BGRA with opaque alpha (what SoftwareBitmap expects).
fn to_bgra_opaque(rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; (rgba.len() / 4) * 4];
    for (src, dst) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = 255;
    }
    out
}

/// Recognized text lines joined with newlines.
pub fn recognize_image(img: &RgbaImage) -> Result<String, String> {
    if img.width() == 0 || img.height() == 0 {
        return Err("Empty image.".into());
    }
    winrt_init();
    let engine = create_engine()?;
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(2600).max(600);
    let (tw, th) = target_dims(img.width(), img.height(), max_dim);
    // Resize only when needed: full-size captures are converted without a copy.
    let resized = if (tw, th) != (img.width(), img.height()) {
        Some(image::imageops::resize(img, tw, th, image::imageops::FilterType::Triangle))
    } else {
        None
    };
    let work = resized.as_ref().unwrap_or(img);
    let w = work.width() as i32;
    let h = work.height() as i32;
    // SoftwareBitmap expects BGRA8. OCR ignores alpha, so use opaque Bgra8.
    let bgra = to_bgra_opaque(work.as_raw());
    let writer = DataWriter::new().map_err(|e| format!("OCR buffer: {e}"))?;
    writer.WriteBytes(&bgra).map_err(|e| format!("OCR buffer: {e}"))?;
    let buffer = writer.DetachBuffer().map_err(|e| format!("OCR buffer: {e}"))?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, w, h)
        .map_err(|e| format!("OCR bitmap: {e}"))?;
    let op = engine.RecognizeAsync(&bitmap).map_err(|e| format!("OCR start failed: {e}"))?;
    let result = op.get().map_err(|e| format!("OCR failed: {e}"))?;
    let text = result.Text().map_err(|e| format!("OCR text: {e}"))?.to_string();
    // Normalize line endings and trim space around lines while keeping paragraphs.
    let cleaned: Vec<String> = text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    Ok(cleaned.join("\n"))
}

/// OCR engine availability summary for Settings/About.
pub fn ocr_status() -> String {
    winrt_init();
    let langs = available_languages();
    if langs.is_empty() {
        "No Windows OCR language installed".into()
    } else {
        format!("Windows OCR ready ({})", langs.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>().join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reports_languages_or_none() {
        winrt_init();
        let langs = available_languages();
        // The list can be empty on minimal Windows installs; both outcomes are valid.
        if !langs.is_empty() {
            assert!(langs.iter().all(|(l, _)| !l.is_empty()));
        }
        let _ = ocr_status();
    }

    #[test]
    fn target_dims_scales_tiny_and_huge_images() {
        assert_eq!(target_dims(1920, 1080, 2600), (1920, 1080));
        // Tiny capture is upscaled, capped at 3x.
        assert_eq!(target_dims(100, 40, 2600), (300, 120));
        // Huge capture is downscaled to fit the engine limit, keeping aspect.
        assert_eq!(target_dims(4000, 3000, 2600), (2600, 1950));
        assert_eq!(target_dims(0, 10, 2600), (0, 10));
        // max_dim below 600 is clamped like in recognize_image.
        let (tw, th) = target_dims(1200, 800, 300);
        assert!(tw <= 600 && th <= 600);
    }

    #[test]
    fn bgra_swaps_red_and_blue_and_sets_alpha() {
        let rgba = [10u8, 20, 30, 40, 1, 2, 3, 255];
        assert_eq!(to_bgra_opaque(&rgba), vec![30, 20, 10, 255, 3, 2, 1, 255]);
    }
}
