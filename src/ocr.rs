//! Offline OCR using the built-in Windows.Media.Ocr API (WinRT).
//! Runs on a worker thread; COM/WinRT is initialized once per thread.
//!
//! Accuracy pipeline:
//! - dark screenshots are inverted (the engine is trained on dark ink on light paper);
//! - every tile is upscaled 2x (up to 3x for tiny crops) with a sharp filter,
//!   so 10-14 px UI text reaches the glyph size the engine reads best;
//! - large captures are cut into overlapping tiles kept at native detail
//!   instead of being shrunk to the engine limit;
//! - text lines crossing a tile seam are stitched back from their words, and
//!   lines clipped at a tile edge are dropped in favour of the neighbour tile
//!   that sees them whole.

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

// ---- tiling -----------------------------------------------------------------

/// Source pixels of overlap between two tiles: wider than a tall headline,
/// so a line clipped in one tile is always whole in its neighbour.
const TILE_OVERLAP: u32 = 160;
/// Normal upscale factor (2x turns 10-14 px UI text into 20-28 px glyphs).
const UPSCALE: f32 = 2.0;
/// Longest tile side in source pixels (tile bitmap = this x scale, well under
/// the 2600 px engine limit of Windows 10 and light on memory).
const MAX_TILE_SIDE: u32 = 1300;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Tile {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    col: usize,
    row: usize,
}

#[derive(Debug)]
struct Plan {
    scale: f32,
    cols: usize,
    rows: usize,
    tiles: Vec<Tile>,
}

/// Number of tiles needed along one axis so neighbours overlap by at least
/// `overlap` pixels.
fn axis_steps(total: u32, cell: u32, overlap: u32) -> usize {
    if total <= cell {
        return 1;
    }
    let step = cell.saturating_sub(overlap).max(1);
    1 + ((total - cell) as usize).div_ceil(step as usize)
}

/// Tile starts and lengths along one axis, spread evenly over the span.
fn axis_tiles(total: u32, cell: u32, steps: usize) -> Vec<(u32, u32)> {
    let len = cell.min(total);
    if steps <= 1 {
        return vec![(0, total)];
    }
    let span = total - len;
    (0..steps)
        .map(|i| (((span as u64 * i as u64) / (steps as u64 - 1)) as u32, len))
        .collect()
}

/// Pick the upscale factor and the tile grid for an image of `w x h` pixels.
fn plan_tiles(w: u32, h: u32, max_dim: u32) -> Plan {
    let max_dim = max_dim.max(600);
    // Tiny crops get the full 3x so 9-11 px glyphs become readable.
    let mut scale = if w < 480 || h < 160 { 3.0 } else { UPSCALE };
    // Keep the upscaled tile bitmap within the engine limit. A capture that
    // fits one tile is bounded by its own longest side, not by the tile cap.
    let bound = MAX_TILE_SIDE.min(w.max(h)).max(1) as f32;
    scale = scale.min(max_dim as f32 / bound).max(1.0);
    let cell = ((max_dim as f32 / scale).floor().min(MAX_TILE_SIDE as f32)).max(64.0) as u32;
    let overlap = TILE_OVERLAP.min(cell / 4);
    let cols = axis_steps(w, cell, overlap);
    let rows = axis_steps(h, cell, overlap);
    let xs = axis_tiles(w, cell, cols);
    let ys = axis_tiles(h, cell, rows);
    let mut tiles = Vec::with_capacity(cols * rows);
    for (row, &(y, th)) in ys.iter().enumerate() {
        for (col, &(x, tw)) in xs.iter().enumerate() {
            tiles.push(Tile { x, y, w: tw, h: th, col, row });
        }
    }
    Plan { scale, cols, rows, tiles }
}

// ---- pixel preparation ------------------------------------------------------

/// Dark captures (light ink on a dark background) are poorly recognized by
/// the engine. Measure the average luminance of a sampled grid and invert
/// when the page is dark. Transparent pixels count as white paper.
fn should_invert(img: &RgbaImage) -> bool {
    let raw = img.as_raw();
    let pixels = raw.len() / 4;
    if pixels == 0 {
        return false;
    }
    let step = (pixels / 40_000).max(1);
    let mut sum = 0u64;
    let mut n = 0u64;
    let mut i = 0;
    while i < pixels {
        let o = i * 4;
        let a = raw[o + 3] as u32;
        let luma = (raw[o] as u32 * 77 + raw[o + 1] as u32 * 150 + raw[o + 2] as u32 * 29) >> 8;
        let luma = (luma * a + 255 * (255 - a)) / 255;
        sum += luma as u64;
        n += 1;
        i += step;
    }
    n > 0 && (sum / n) < 110
}

/// RGBA -> BGRA with opaque alpha (what SoftwareBitmap expects), optionally
/// inverted for dark backgrounds.
fn to_bgra_opaque(rgba: &[u8], invert: bool) -> Vec<u8> {
    let mut out = vec![0u8; rgba.len()];
    for (src, dst) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        if invert {
            dst[0] = 255 - src[2];
            dst[1] = 255 - src[1];
            dst[2] = 255 - src[0];
        } else {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
        }
        dst[3] = 255;
    }
    out
}

// ---- line model and stitching ----------------------------------------------

#[derive(Clone, Debug)]
struct Word {
    text: String,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

/// One text line as seen by the engine in one tile, in source pixel coords.
#[derive(Clone, Debug)]
struct LineFrag {
    text: String,
    /// Words fully inside the tile (words cut by a tile edge are removed).
    words: Vec<Word>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    /// The line runs past the left / right edge of a tile that is not on the
    /// image border, so this fragment is incomplete on that side.
    cut_l: bool,
    cut_r: bool,
    tile_r: f32,
}

fn same_row(a: &LineFrag, b: &LineFrag) -> bool {
    let v_overlap = (a.y1.min(b.y1) - a.y0.max(b.y0)).max(0.0);
    let min_h = (a.y1 - a.y0).min(b.y1 - b.y0).max(1.0);
    v_overlap / min_h > 0.5 && a.x0.max(b.x0) < a.x1.min(b.x1)
}

fn same_word(a: &Word, b: &Word) -> bool {
    let ox = a.x1.min(b.x1) - a.x0.max(b.x0);
    let oy = a.y1.min(b.y1) - a.y0.max(b.y0);
    let min_w = (a.x1 - a.x0).min(b.x1 - b.x0).max(1.0);
    let min_h = (a.y1 - a.y0).min(b.y1 - b.y0).max(1.0);
    ox / min_w > 0.6 && oy / min_h > 0.5
}

fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF
    )
}

/// Rebuild a line from words: single spaces between words, no space before
/// closing punctuation or after an opening bracket, no space between CJK glyphs.
fn join_words(words: &[Word]) -> String {
    let mut s = String::new();
    for w in words {
        if w.text.is_empty() {
            continue;
        }
        if !s.is_empty() {
            let prev = s.chars().last().unwrap_or(' ');
            let next = w.text.chars().next().unwrap_or(' ');
            let glued = matches!(next, ',' | '.' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '%' | '…')
                || matches!(prev, '(' | '[' | '{' | '“' | '‘')
                || (is_cjk(prev) && is_cjk(next));
            if !glued {
                s.push(' ');
            }
        }
        s.push_str(&w.text);
    }
    s
}

/// Merge the fragments of one tile row (tiles left to right) into whole lines.
fn merge_band(frags: Vec<LineFrag>, out: &mut Vec<LineFrag>) {
    let start = out.len();
    for b in frags {
        let found = (start..out.len()).find(|&i| same_row(&out[i], &b));
        let Some(i) = found else {
            out.push(b);
            continue;
        };
        let a = out[i].clone();
        match (a.cut_r, b.cut_l) {
            (true, true) => {
                // Seam inside the line: union of both clean word sets, in x order.
                let mut words = a.words;
                for w in b.words {
                    if !words.iter().any(|k| same_word(k, &w)) {
                        words.push(w);
                    }
                }
                words.sort_by(|p, q| p.x0.partial_cmp(&q.x0).unwrap_or(std::cmp::Ordering::Equal));
                let text = join_words(&words);
                out[i] = LineFrag {
                    text,
                    words,
                    x0: a.x0.min(b.x0),
                    y0: a.y0.min(b.y0),
                    x1: a.x1.max(b.x1),
                    y1: a.y1.max(b.y1),
                    cut_l: a.cut_l,
                    cut_r: b.cut_r,
                    tile_r: b.tile_r,
                };
            }
            (true, false) => {
                // The right tile sees the line whole: it replaces the clipped fragment.
                out[i] = b;
            }
            (false, true) => {
                // Left tile already holds the whole line; the tail is a duplicate.
                let a = &mut out[i];
                a.x1 = a.x1.max(b.x1);
                a.y1 = a.y1.max(b.y1);
                a.y0 = a.y0.min(b.y0);
            }
            (false, false) => {
                // Complete reading seen twice in the overlap: keep the richer one.
                if b.text.len() > a.text.len() {
                    out[i] = b;
                }
            }
        }
    }
}

/// Drop whole lines recognized twice in the vertical overlap of two tile rows
/// (keep the richer reading when the two differ).
fn dedupe_lines(lines: Vec<LineFrag>) -> Vec<LineFrag> {
    let mut kept: Vec<LineFrag> = Vec::with_capacity(lines.len());
    for l in lines {
        let hit = kept.iter().position(|k| {
            let ox = k.x1.min(l.x1) - k.x0.max(l.x0);
            let oy = k.y1.min(l.y1) - k.y0.max(l.y0);
            let min_w = (k.x1 - k.x0).min(l.x1 - l.x0).max(1.0);
            let min_h = (k.y1 - k.y0).min(l.y1 - l.y0).max(1.0);
            ox / min_w > 0.6 && oy / min_h > 0.5
        });
        match hit {
            Some(i) => {
                if l.text.len() > kept[i].text.len() {
                    kept[i] = l;
                }
            }
            None => kept.push(l),
        }
    }
    kept
}

// ---- engine -----------------------------------------------------------------

/// Recognize one tile and return its lines in source pixel coordinates.
/// Lines clipped by a top/bottom tile edge are dropped (the neighbouring row
/// tile holds them whole); lines clipped left/right are flagged for stitching.
fn ocr_tile(
    engine: &OcrEngine,
    img: &RgbaImage,
    t: Tile,
    scale: f32,
    invert: bool,
) -> Result<Vec<LineFrag>, String> {
    let (img_w, img_h) = (img.width(), img.height());
    let crop = image::imageops::crop_imm(img, t.x, t.y, t.w, t.h).to_image();
    let sw = ((t.w as f32) * scale).round().max(1.0) as u32;
    let sh = ((t.h as f32) * scale).round().max(1.0) as u32;
    let resized;
    let work: &RgbaImage = if sw != t.w || sh != t.h {
        // Lanczos3 keeps thin strokes and dot separators crisp at 2x, which
        // measures best with the Windows engine (bilinear and Catmull-Rom
        // lose small digits and the middle dot in mixed label rows).
        resized = image::imageops::resize(&crop, sw, sh, image::imageops::FilterType::Lanczos3);
        &resized
    } else {
        &crop
    };
    let sx = sw as f32 / t.w as f32;
    let sy = sh as f32 / t.h as f32;
    let bgra = to_bgra_opaque(work.as_raw(), invert);
    let writer = DataWriter::new().map_err(|e| format!("OCR buffer: {e}"))?;
    writer.WriteBytes(&bgra).map_err(|e| format!("OCR buffer: {e}"))?;
    let buffer = writer.DetachBuffer().map_err(|e| format!("OCR buffer: {e}"))?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, sw as i32, sh as i32)
        .map_err(|e| format!("OCR bitmap: {e}"))?;
    let op = engine.RecognizeAsync(&bitmap).map_err(|e| format!("OCR start failed: {e}"))?;
    let result = op.get().map_err(|e| format!("OCR failed: {e}"))?;
    let lines = result.Lines().map_err(|e| format!("OCR lines: {e}"))?;
    let n = lines.Size().map_err(|e| format!("OCR lines: {e}"))?;
    let tx0 = t.x as f32;
    let ty0 = t.y as f32;
    let tx1 = (t.x + t.w) as f32;
    let ty1 = (t.y + t.h) as f32;
    let eps = 1.0;
    let mut out = Vec::new();
    for i in 0..n {
        let line = lines.GetAt(i).map_err(|e| format!("OCR line: {e}"))?;
        let text = line.Text().map_err(|e| format!("OCR text: {e}"))?.to_string();
        let words_v = line.Words().map_err(|e| format!("OCR words: {e}"))?;
        let wn = words_v.Size().map_err(|e| format!("OCR words: {e}"))?;
        let mut raw: Vec<Word> = Vec::with_capacity(wn as usize);
        let (mut bx0, mut by0, mut bx1, mut by1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for j in 0..wn {
            let wd = words_v.GetAt(j).map_err(|e| format!("OCR word: {e}"))?;
            let r = wd.BoundingRect().map_err(|e| format!("OCR word: {e}"))?;
            let w = Word {
                text: wd.Text().map_err(|e| format!("OCR word: {e}"))?.to_string(),
                x0: tx0 + r.X / sx,
                y0: ty0 + r.Y / sy,
                x1: tx0 + (r.X + r.Width) / sx,
                y1: ty0 + (r.Y + r.Height) / sy,
            };
            bx0 = bx0.min(w.x0);
            by0 = by0.min(w.y0);
            bx1 = bx1.max(w.x1);
            by1 = by1.max(w.y1);
            raw.push(w);
        }
        if raw.is_empty() {
            continue;
        }
        let cut_l = t.x > 0 && bx0 <= tx0 + eps;
        let cut_r = t.x + t.w < img_w && bx1 >= tx1 - eps;
        let cut_t = t.y > 0 && by0 <= ty0 + eps;
        let cut_b = t.y + t.h < img_h && by1 >= ty1 - eps;
        if cut_t || cut_b {
            continue;
        }
        let words: Vec<Word> = raw
            .into_iter()
            .filter(|w| !(cut_l && w.x0 <= tx0 + eps) && !(cut_r && w.x1 >= tx1 - eps))
            .collect();
        if text.trim().is_empty() {
            continue;
        }
        out.push(LineFrag {
            text: text.trim().to_string(),
            words,
            x0: bx0,
            y0: by0,
            x1: bx1,
            y1: by1,
            cut_l,
            cut_r,
            tile_r: tx1,
        });
    }
    Ok(out)
}

/// Recognized text lines joined with newlines.
pub fn recognize_image(img: &RgbaImage) -> Result<String, String> {
    if img.width() == 0 || img.height() == 0 {
        return Err("Empty image.".into());
    }
    winrt_init();
    let engine = create_engine()?;
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(2600).max(600);
    let plan = plan_tiles(img.width(), img.height(), max_dim);
    let invert = should_invert(img);
    let mut lines: Vec<LineFrag> = Vec::new();
    for row in 0..plan.rows {
        let mut band: Vec<LineFrag> = Vec::new();
        for t in plan.tiles.iter().filter(|t| t.row == row) {
            band.extend(ocr_tile(&engine, img, *t, plan.scale, invert)?);
        }
        merge_band(band, &mut lines);
    }
    let mut lines = dedupe_lines(lines);
    // Reading order: group lines into visual rows by vertical centre, then
    // order each row left to right (side-by-side labels and values stay on
    // one text row).
    let cy = |l: &LineFrag| (l.y0 + l.y1) * 0.5;
    lines.sort_by(|a, b| cy(a).partial_cmp(&cy(b)).unwrap_or(std::cmp::Ordering::Equal));
    let mut rows: Vec<Vec<LineFrag>> = Vec::new();
    let (mut row_cy, mut row_h) = (0.0f32, 0.0f32);
    for l in lines {
        let h = (l.y1 - l.y0).max(1.0);
        let same_row = !rows.is_empty() && (cy(&l) - row_cy).abs() <= 0.5 * row_h.min(h);
        if same_row {
            row_h = row_h.min(h);
            rows.last_mut().unwrap().push(l);
        } else {
            row_cy = cy(&l);
            row_h = h;
            rows.push(vec![l]);
        }
    }
    let mut text: Vec<String> = Vec::new();
    for mut row in rows {
        row.sort_by(|a, b| a.x0.partial_cmp(&b.x0).unwrap_or(std::cmp::Ordering::Equal));
        for l in row {
            if !l.text.is_empty() {
                text.push(l.text);
            }
        }
    }
    Ok(text.join("\n"))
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

    fn word(text: &str, x0: f32, y0: f32, x1: f32, y1: f32) -> Word {
        Word { text: text.into(), x0, y0, x1, y1 }
    }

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
    fn plan_keeps_tiles_under_the_engine_limit_and_overlapping() {
        let p = plan_tiles(1920, 1080, 2600);
        assert_eq!((p.scale, p.cols, p.rows), (2.0, 2, 1));
        assert_eq!(p.tiles.len(), 2);
        for t in &p.tiles {
            assert!(((t.w as f32) * p.scale).round() <= 2600.0 && ((t.h as f32) * p.scale).round() <= 2600.0);
        }
        // Adjacent tiles overlap by at least TILE_OVERLAP and cover the image.
        let a = p.tiles[0];
        let b = p.tiles[1];
        assert_eq!(a.x, 0);
        assert_eq!(b.x + b.w, 1920);
        assert!(a.x + a.w - b.x >= TILE_OVERLAP);
        // A 4K capture is tiled on both axes, still within the limit.
        let p = plan_tiles(3840, 2160, 2600);
        assert_eq!(p.scale, 2.0);
        assert!(p.cols >= 3 && p.rows >= 2);
        assert_eq!(p.tiles.len(), p.cols * p.rows);
        assert!(p.tiles.iter().all(|t| t.w <= MAX_TILE_SIDE && t.h <= MAX_TILE_SIDE));
        let first_row: Vec<&Tile> = p.tiles.iter().filter(|t| t.row == 0).collect();
        assert_eq!(first_row.first().unwrap().x, 0);
        assert_eq!(first_row.last().unwrap().x + first_row.last().unwrap().w, 3840);
        for pair in first_row.windows(2) {
            let overlap = pair[0].x + pair[0].w - pair[1].x;
            assert!(overlap >= TILE_OVERLAP, "overlap {overlap}");
        }
        // Small captures stay in one tile and are enlarged.
        let p = plan_tiles(100, 40, 2600);
        assert_eq!((p.tiles.len(), p.scale), (1, 3.0));
        let p = plan_tiles(320, 120, 2600);
        assert_eq!((p.tiles.len(), p.scale), (1, 3.0));
        let p = plan_tiles(800, 600, 2600);
        assert_eq!((p.tiles.len(), p.scale), (1, 2.0));
        // A narrow strip is tiled along its length and its bitmap stays in the limit.
        let p = plan_tiles(1920, 50, 2600);
        assert_eq!(p.tiles.len(), 2);
        assert!(p.tiles.iter().all(|t| (t.w as f32 * p.scale).round() <= 2600.0 && (t.h as f32 * p.scale).round() <= 2600.0));
    }

    #[test]
    fn dark_images_are_inverted_and_light_ones_stay() {
        let dark = RgbaImage::from_pixel(8, 8, image::Rgba([18, 18, 22, 255]));
        assert!(should_invert(&dark));
        let light = RgbaImage::from_pixel(8, 8, image::Rgba([247, 247, 248, 255]));
        assert!(!should_invert(&light));
        // Transparent pixels behave like white paper.
        let clear = RgbaImage::from_pixel(8, 8, image::Rgba([0, 0, 0, 0]));
        assert!(!should_invert(&clear));
    }

    #[test]
    fn bgra_swaps_red_and_blue_sets_alpha_and_inverts() {
        let rgba = [10u8, 20, 30, 40, 1, 2, 3, 255];
        assert_eq!(to_bgra_opaque(&rgba, false), vec![30, 20, 10, 255, 3, 2, 1, 255]);
        assert_eq!(to_bgra_opaque(&rgba, true), vec![225, 235, 245, 255, 252, 253, 254, 255]);
    }

    #[test]
    fn words_join_with_typographic_spacing() {
        let ws = vec![
            word("Hello", 0.0, 0.0, 40.0, 20.0),
            word(",", 41.0, 0.0, 45.0, 20.0),
            word("world", 50.0, 0.0, 90.0, 20.0),
            word("!", 91.0, 0.0, 95.0, 20.0),
        ];
        assert_eq!(join_words(&ws), "Hello, world!");
        let ws = vec![word("(", 0.0, 0.0, 5.0, 20.0), word("test", 6.0, 0.0, 30.0, 20.0), word(")", 31.0, 0.0, 35.0, 20.0)];
        assert_eq!(join_words(&ws), "(test)");
        let ws = vec![word("你好", 0.0, 0.0, 20.0, 20.0), word("世界", 21.0, 0.0, 41.0, 20.0)];
        assert_eq!(join_words(&ws), "你好世界");
        let ws = vec![word("Rust", 0.0, 0.0, 20.0, 20.0), word("Snip", 25.0, 0.0, 45.0, 20.0)];
        assert_eq!(join_words(&ws), "Rust Snip");
    }

    #[test]
    fn seam_fragments_stitch_into_one_whole_line() {
        // Tile A: 0..1300, tile B: 1000..1920. Line "The quick brown fox" spans the seam.
        let a = LineFrag {
            text: "The quick bro".into(),
            words: vec![word("The", 200.0, 100.0, 230.0, 120.0), word("quick", 236.0, 100.0, 280.0, 120.0)],
            x0: 200.0,
            y0: 100.0,
            x1: 1290.0,
            y1: 120.0,
            cut_l: false,
            cut_r: true,
            tile_r: 1300.0,
        };
        let b = LineFrag {
            text: "own fox".into(),
            words: vec![word("brown", 1150.0, 100.0, 1200.0, 120.0), word("fox", 1206.0, 100.0, 1240.0, 120.0)],
            x0: 1010.0,
            y0: 100.0,
            x1: 1240.0,
            y1: 120.0,
            cut_l: true,
            cut_r: false,
            tile_r: 1920.0,
        };
        let mut out = Vec::new();
        merge_band(vec![a, b], &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "The quick brown fox");
        assert!(!out[0].cut_l && !out[0].cut_r);
    }

    #[test]
    fn complete_fragment_beats_clipped_neighbour_and_duplicates_collapse() {
        let complete = LineFrag {
            text: "Save changes".into(),
            words: vec![word("Save", 1100.0, 50.0, 1140.0, 70.0), word("changes", 1146.0, 50.0, 1200.0, 70.0)],
            x0: 1100.0,
            y0: 50.0,
            x1: 1200.0,
            y1: 70.0,
            cut_l: false,
            cut_r: false,
            tile_r: 1300.0,
        };
        let tail = LineFrag {
            text: "changes".into(),
            words: vec![word("changes", 1146.0, 50.0, 1200.0, 70.0)],
            x0: 1146.0,
            y0: 50.0,
            x1: 1200.0,
            y1: 70.0,
            cut_l: true,
            cut_r: false,
            tile_r: 1920.0,
        };
        let mut out = Vec::new();
        merge_band(vec![complete, tail], &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "Save changes");

        // A clipped left fragment is replaced by the whole line from the right tile.
        let clipped = LineFrag {
            text: "Save cha".into(),
            words: vec![word("Save", 900.0, 50.0, 940.0, 70.0)],
            x0: 900.0,
            y0: 50.0,
            x1: 1295.0,
            y1: 70.0,
            cut_l: false,
            cut_r: true,
            tile_r: 1300.0,
        };
        let whole = LineFrag {
            text: "Save changes".into(),
            words: vec![word("Save", 900.0, 50.0, 940.0, 70.0), word("changes", 946.0, 50.0, 1000.0, 70.0)],
            x0: 900.0,
            y0: 50.0,
            x1: 1000.0,
            y1: 70.0,
            cut_l: false,
            cut_r: false,
            tile_r: 1920.0,
        };
        let mut out = Vec::new();
        merge_band(vec![clipped, whole], &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "Save changes");

        // A duplicate word present in both tiles is kept once.
        let a = LineFrag {
            text: "alpha beta gamma delta".into(),
            words: vec![word("alpha", 100.0, 10.0, 140.0, 30.0), word("beta", 146.0, 10.0, 180.0, 30.0)],
            x0: 100.0,
            y0: 10.0,
            x1: 1298.0,
            y1: 30.0,
            cut_l: false,
            cut_r: true,
            tile_r: 1300.0,
        };
        let b = LineFrag {
            text: "gamma delta".into(),
            words: vec![word("beta", 146.0, 10.0, 180.0, 30.0), word("gamma", 186.0, 10.0, 230.0, 30.0), word("delta", 236.0, 10.0, 280.0, 30.0)],
            x0: 1010.0,
            y0: 10.0,
            x1: 1240.0,
            y1: 30.0,
            cut_l: true,
            cut_r: false,
            tile_r: 1920.0,
        };
        let mut out = Vec::new();
        merge_band(vec![a, b], &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].text, "alpha beta gamma delta");
    }

    #[test]
    fn lines_on_the_same_row_in_different_columns_stay_separate() {
        let left = LineFrag {
            text: "Cancel".into(),
            words: vec![word("Cancel", 100.0, 100.0, 160.0, 120.0)],
            x0: 100.0,
            y0: 100.0,
            x1: 160.0,
            y1: 120.0,
            cut_l: false,
            cut_r: false,
            tile_r: 1300.0,
        };
        let right = LineFrag {
            text: "Save".into(),
            words: vec![word("Save", 700.0, 100.0, 750.0, 120.0)],
            x0: 700.0,
            y0: 100.0,
            x1: 750.0,
            y1: 120.0,
            cut_l: false,
            cut_r: false,
            tile_r: 1300.0,
        };
        let mut out = Vec::new();
        merge_band(vec![left, right], &mut out);
        assert_eq!(out.len(), 2);
    }
}
