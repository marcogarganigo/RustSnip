//! Post-capture pipeline: saving, thumbnail generation, history insertion,
//! uploads, OCR and QR scanning. Slow work runs on short-lived worker threads
//! and reports back to the host window with boxed payloads.

use crate::app::post_boxed;
use crate::config::{unique_output_path, Config, Paths};
use crate::platform::WM_APP_BASE;
use crate::util::unix_secs;
use crate::{clipboard, db, imaging, ocr, qr, upload};
use image::RgbaImage;
use std::path::{Path, PathBuf};

pub const WM_SAVE_DONE: u32 = WM_APP_BASE + 10;
pub const WM_UPLOAD_DONE: u32 = WM_APP_BASE + 11;
pub const WM_OCR_DONE: u32 = WM_APP_BASE + 12;
pub const WM_QR_DONE: u32 = WM_APP_BASE + 13;
pub const WM_MEDIA_DONE: u32 = WM_APP_BASE + 14;
pub const WM_HISTORY_CHANGED: u32 = WM_APP_BASE + 17;

#[derive(Clone, Debug)]
pub struct SavedCapture {
    pub path: PathBuf,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub format_ext: String,
}

#[derive(Debug)]
pub struct SaveDone {
    pub outcome: Result<PathBuf, String>,
    pub source: String,
    pub silent: bool,
}

#[derive(Debug)]
pub struct UploadOutcome {
    pub url: String,
    pub saved_path: Option<PathBuf>,
}

#[derive(Debug)]
pub struct UploadDone {
    pub outcome: Result<UploadOutcome, String>,
    pub dest_name: String,
    pub copy_url: bool,
    pub notify: bool,
    pub source: String,
}

#[derive(Debug)]
pub struct OcrDone {
    pub outcome: Result<String, String>,
    pub copy: bool,
}

#[derive(Debug)]
pub struct QrDone {
    pub outcome: Result<String, String>,
    pub copy: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    RecordMp4,
    RecordGif,
    Conversion,
}

#[derive(Debug)]
pub struct MediaDone {
    pub kind: MediaKind,
    pub outcome: Result<PathBuf, String>,
    pub detail: String,
    pub notify: bool,
}

pub fn thumbnail_png(img: &RgbaImage) -> Option<Vec<u8>> {
    let th = imaging::make_thumbnail(img, 400, 240);
    imaging::encode_png(&th).ok()
}

/// Build a history thumbnail from a video or GIF file. Recordings carry a
/// preview from their first frame; this covers older records and exported
/// files that reach history without one.
pub fn media_thumbnail_png(path: &Path) -> Option<Vec<u8>> {
    if !path.is_file() {
        return None;
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if ext == "gif" {
        let img = image::open(path).ok()?.to_rgba8();
        return thumbnail_png(&img);
    }
    crate::video_tools::video_thumbnail_png(path)
}

pub fn register_history_image(path: &Path, img: &RgbaImage, bytes: u64, source: &str, paths: &Paths, cfg: &Config) -> Result<i64, String> {
    let rec = db::NewCapture {
        created_at: unix_secs(),
        kind: "image".into(),
        path: path.to_string_lossy().to_string(),
        width: img.width(),
        height: img.height(),
        bytes,
        thumb_png: thumbnail_png(img),
        source: source.to_string(),
    };
    let id = db::insert_capture(&paths.db_file, &rec)?;
    let _ = db::trim_history(&paths.db_file, cfg.history_limit);
    Ok(id)
}

pub fn register_history_media(path: &Path, kind: &str, width: u32, height: u32, bytes: u64, thumb_png: Option<Vec<u8>>, source: &str, paths: &Paths, cfg: &Config) -> Result<i64, String> {
    let rec = db::NewCapture {
        created_at: unix_secs(),
        kind: kind.to_string(),
        path: path.to_string_lossy().to_string(),
        width,
        height,
        bytes,
        thumb_png,
        source: source.to_string(),
    };
    let id = db::insert_capture(&paths.db_file, &rec)?;
    let _ = db::trim_history(&paths.db_file, cfg.history_limit);
    Ok(id)
}

/// Save an image now (worker thread or, for quick saves, the caller thread).
pub fn save_capture_sync(img: &RgbaImage, cfg: &Config, paths: &Paths, source: &str) -> Result<SavedCapture, String> {
    let dir = paths.effective_save_dir(cfg);
    std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot create save folder: {e}"))?;
    let path = unique_output_path(&dir, &cfg.file_name_pattern, cfg.image_format.ext());
    let bytes = imaging::save_capture_file(&path, img, cfg.image_format, cfg.image_quality)?;
    if let Err(e) = register_history_image(&path, img, bytes, source, paths, cfg) {
        paths.log(&format!("history insert failed: {e}"));
    }
    Ok(SavedCapture { path, bytes, width: img.width(), height: img.height(), format_ext: cfg.image_format.ext().to_string() })
}

pub fn save_async(img: RgbaImage, cfg: Config, paths: Paths, source: &str, silent: bool) {
    let source_owned = source.to_string();
    std::thread::spawn(move || {
        let outcome = save_capture_sync(&img, &cfg, &paths, &source_owned).map(|s| s.path);
        let changed = outcome.is_ok();
        post_boxed(WM_SAVE_DONE, Box::new(SaveDone { outcome, source: source_owned, silent }));
        if changed {
            crate::app::notify_history_changed();
        }
    });
}

/// File name for an upload that is not saved locally: the bytes are always PNG.
fn default_upload_name(cfg: &Config) -> String {
    unique_output_path(Path::new("."), &cfg.file_name_pattern, "png")
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "RustSnip.png".to_string())
}

/// Save locally if requested, upload, and report back to the host. The host
/// copies the URL if `copy_url` is set.
pub fn upload_async(img: RgbaImage, cfg: Config, paths: Paths, dest_id: String, save_local: bool, copy_url: bool, notify: bool, source: &str) {
    let src = source.to_string();
    std::thread::spawn(move || {
        let dest = upload::resolve_destination(&cfg, &dest_id);
        let dest_name = dest.map(|d| d.name.clone()).unwrap_or_default();
        let mut saved_path: Option<PathBuf> = None;
        let outcome = (|| -> Result<UploadOutcome, String> {
            let dest = dest.ok_or_else(|| "No upload destination is enabled. Add one in the Uploads tab.".to_string())?;
            let (file_name, bytes) = if save_local {
                let saved = save_capture_sync(&img, &cfg, &paths, &src)?;
                let name = saved.path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "capture.png".into());
                let data = std::fs::read(&saved.path).map_err(|e| format!("Read saved file: {e}"))?;
                saved_path = Some(saved.path);
                (name, data)
            } else {
                let data = imaging::encode_png(&img)?;
                (default_upload_name(&cfg), data)
            };
            let url = upload::upload_image(&cfg, &paths, dest, &file_name, &bytes, saved_path.as_deref())?;
            Ok(UploadOutcome { url, saved_path: saved_path.clone() })
        })();
        let notify_hist = saved_path.is_some();
        post_boxed(WM_UPLOAD_DONE, Box::new(UploadDone { outcome, dest_name, copy_url, notify, source: src }));
        if notify_hist {
            crate::app::notify_history_changed();
        }
    });
}

pub fn ocr_async(img: RgbaImage, copy: bool) {
    std::thread::spawn(move || {
        let outcome = ocr::recognize_image(&img).and_then(|t| if t.trim().is_empty() { Err("No text found.".to_string()) } else { Ok(t) });
        post_boxed(WM_OCR_DONE, Box::new(OcrDone { outcome, copy }));
    });
}

pub fn qr_scan_async(img: RgbaImage, copy: bool) {
    std::thread::spawn(move || {
        let outcome = qr::scan_image(&img);
        post_boxed(WM_QR_DONE, Box::new(QrDone { outcome, copy }));
    });
}

/// Insert a finished recording/conversion into history and notify the host.
pub fn finish_media(kind: MediaKind, outcome: Result<PathBuf, String>, detail: String, notify: bool, width: u32, height: u32, thumb: Option<Vec<u8>>, cfg: &Config, paths: &Paths) {
    let mut changed = false;
    if let Ok(path) = &outcome {
        let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let (db_kind, source) = match kind {
            MediaKind::RecordMp4 => ("video", "recording"),
            MediaKind::RecordGif => ("gif", "recording"),
            MediaKind::Conversion => ("video", "conversion"),
        };
        if let Err(e) = register_history_media(path, db_kind, width, height, bytes, thumb, source, paths, cfg) {
            paths.log(&format!("history insert (media) failed: {e}"));
        }
        changed = true;
    }
    post_boxed(WM_MEDIA_DONE, Box::new(MediaDone { kind, outcome, detail, notify }));
    if changed {
        crate::app::notify_history_changed();
    }
}

// clipboard is used by the host when uploads complete; re-export to keep the
// dependency explicit here for tests and callers.
#[allow(dead_code)]
pub fn copy_text_for_upload(url: &str) -> Result<(), String> {
    clipboard::copy_text(url)
}
