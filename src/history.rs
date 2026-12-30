//! Capture history store: SQLite-backed list with search, filter, thumbnails and
//! clipboard/OCR/file actions. The main window shows it in its History tab
//! (inspired by ShareX's task history).

use crate::app;
use crate::clipboard;
use crate::db::{self, CaptureRecord};
use crate::platform::*;
use image::RgbaImage;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::HWND;

/// Surface bitmap key base for history thumbnails (the record id is added).
pub const KEY_THUMB_BASE: u64 = 0x5400_0000;

/// Maximum number of decoded thumbnails kept in memory.
const MAX_THUMBS: usize = 96;

/// Page size used when reading the history list.
const PAGE: u32 = 500;

/// Ids of records whose preview is being generated in the background.
static THUMB_BACKFILL: OnceLock<Mutex<HashSet<i64>>> = OnceLock::new();

fn backfill_set() -> &'static Mutex<HashSet<i64>> {
    THUMB_BACKFILL.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Build the missing preview of an older video or GIF in the background, store
/// it in the history database and refresh the open History window.
fn request_thumb_backfill(id: i64, path: String) {
    {
        let mut pending = backfill_set().lock().unwrap_or_else(|e| e.into_inner());
        if !pending.insert(id) {
            return;
        }
    }
    std::thread::spawn(move || {
        let png = crate::pipeline::media_thumbnail_png(Path::new(&path));
        let mut stored = false;
        if let Some(png) = png {
            let db = app::paths().db_file;
            stored = db::set_capture_thumb(&db, id, &png).is_ok();
        }
        if let Ok(mut pending) = backfill_set().lock() {
            pending.remove(&id);
        }
        if stored {
            notify_changed();
        }
    });
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Images,
    Videos,
    Gifs,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::All, Filter::Images, Filter::Videos, Filter::Gifs];

    pub fn kind(&self) -> Option<&'static str> {
        match self {
            Filter::All => None,
            Filter::Images => Some("image"),
            Filter::Videos => Some("video"),
            Filter::Gifs => Some("gif"),
        }
    }
}

/// Short uppercase badge for non-image records (shown on thumbnails).
pub fn kind_badge(kind: &str) -> Option<&'static str> {
    match kind {
        "video" => Some("VIDEO"),
        "gif" => Some("GIF"),
        _ => None,
    }
}

/// Cached result of the search filter so `filtered_indices()` does not rebuild
/// strings for every record on every paint.
struct FilterCache {
    key: (u64, Filter, String, usize),
    indices: Vec<usize>,
}

impl Default for FilterCache {
    fn default() -> Self {
        Self { key: (u64::MAX, Filter::All, String::new(), 0), indices: Vec::new() }
    }
}

pub struct HistoryStore {
    pub records: Vec<CaptureRecord>,
    pub total: u32,
    pub filter: Filter,
    pub search: String,
    pub selected: Option<i64>,
    pub confirm_delete: Option<i64>,
    pub thumbs: HashMap<i64, Option<RgbaImage>>,
    pub drop_key: Option<u64>,
    pub status: String,
    pub error: Option<String>,
    /// Bumped whenever the record list is replaced or shrinks.
    gen: u64,
    cache: RefCell<FilterCache>,
}

impl Default for HistoryStore {
    fn default() -> Self {
        Self {
            records: Vec::new(),
            total: 0,
            filter: Filter::All,
            search: String::new(),
            selected: None,
            confirm_delete: None,
            thumbs: HashMap::new(),
            drop_key: None,
            status: String::new(),
            error: None,
            gen: 0,
            cache: RefCell::new(FilterCache::default()),
        }
    }
}

/// True when the record matches a lowercase search query (path, source, kind, width).
fn matches_query(r: &CaptureRecord, query_lower: &str) -> bool {
    format!("{} {} {} {}", r.path, r.source, r.kind, r.width)
        .to_lowercase()
        .contains(query_lower)
}

impl HistoryStore {
    pub fn reload(&mut self) {
        let paths = app::paths();
        let _ = db::init_db(&paths.db_file);
        match db::list_captures(&paths.db_file, PAGE, 0, self.filter.kind()) {
            Ok(list) => {
                let n = list.len() as u32;
                self.records = list;
                // With no filter and a short list, the page holds every record:
                // skip the second DB connection that `count_captures` would open.
                self.total = if self.filter == Filter::All && n < PAGE {
                    n
                } else {
                    db::count_captures(&paths.db_file).unwrap_or(n)
                };
                self.error = None;
                self.gen = self.gen.wrapping_add(1);
                // A background backfill may have stored a preview: drop the
                // cached empty result so the next paint decodes the new image.
                for r in &self.records {
                    if r.thumb_png.is_some() && matches!(self.thumbs.get(&r.id), Some(None)) {
                        self.thumbs.remove(&r.id);
                    }
                }
                if let Some(id) = self.selected {
                    if !self.records.iter().any(|r| r.id == id) {
                        self.selected = None;
                    }
                }
            }
            Err(e) => {
                self.records.clear();
                self.selected = None;
                self.thumbs.clear();
                self.gen = self.gen.wrapping_add(1);
                self.error = Some(format!("History error: {e}"));
            }
        }
        self.confirm_delete = None;
    }

    pub fn filtered_indices(&self) -> Vec<usize> {
        let query = self.search.trim().to_string();
        let key = (self.gen, self.filter, query, self.records.len());
        if let Ok(cache) = self.cache.try_borrow() {
            if cache.key == key {
                return cache.indices.clone();
            }
        }
        let q = key.2.to_lowercase();
        let mut out = Vec::with_capacity(self.records.len());
        for (i, r) in self.records.iter().enumerate() {
            if !q.is_empty() && !matches_query(r, &q) {
                continue;
            }
            out.push(i);
        }
        if let Ok(mut cache) = self.cache.try_borrow_mut() {
            *cache = FilterCache { key: (self.gen, self.filter, self.search.trim().to_string(), self.records.len()), indices: out.clone() };
        }
        out
    }

    /// Decode the stored thumbnail of one record when the preview needs it.
    /// Recordings saved without a preview get one built in the background.
    pub fn ensure_thumb(&mut self, id: i64) {
        if self.thumbs.contains_key(&id) {
            return;
        }
        let rec = self.records.iter().find(|r| r.id == id).cloned();
        let img = rec
            .as_ref()
            .and_then(|r| r.thumb_png.as_deref())
            .and_then(|b| image::load_from_memory(b).ok())
            .map(|d| d.to_rgba8());
        if img.is_none() {
            if let Some(r) = &rec {
                if matches!(r.kind.as_str(), "video" | "gif") {
                    request_thumb_backfill(r.id, r.path.clone());
                }
            }
        }
        if self.thumbs.len() >= MAX_THUMBS {
            let keep = self.selected;
            self.thumbs.retain(|k, _| Some(*k) == keep);
        }
        self.thumbs.insert(id, img);
    }

    pub fn selected_record(&self) -> Option<&CaptureRecord> {
        let id = self.selected?;
        self.records.iter().find(|r| r.id == id)
    }

    pub fn select(&mut self, id: i64) {
        if self.selected != Some(id) {
            self.confirm_delete = None;
            self.error = None;
        }
        self.selected = Some(id);
    }

    pub fn act_copy(&mut self) {
        let Some(rec) = self.selected_record().cloned() else { return };
        let path = Path::new(&rec.path);
        if !path.exists() {
            self.error = Some("File no longer exists.".into());
            return;
        }
        if rec.kind == "image" {
            match crate::imaging::decode_file(path) {
                Ok(img) => match clipboard::copy_image(&img) {
                    Ok(()) => {
                        self.status = "Image copied to clipboard".into();
                        self.error = None;
                    }
                    Err(e) => self.error = Some(format!("Clipboard error: {e}")),
                },
                Err(e) => self.error = Some(format!("Could not decode image: {e}")),
            }
        } else {
            match clipboard::copy_text(&rec.path) {
                Ok(()) => {
                    self.status = "File path copied to clipboard".into();
                    self.error = None;
                }
                Err(e) => self.error = Some(format!("Clipboard error: {e}")),
            }
        }
    }

    pub fn act_save_as(&mut self, hwnd: HWND) {
        let Some(rec) = self.selected_record().cloned() else { return };
        let src = Path::new(&rec.path);
        if !src.exists() {
            self.error = Some("File no longer exists.".into());
            return;
        }
        let ext = src.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| "png".into());
        let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "capture".into());
        let default_name = format!("{stem}-copy.{ext}");
        let pairs = match ext.to_lowercase().as_str() {
            "png" => vec![("PNG image", "*.png")],
            "jpg" | "jpeg" => vec![("JPEG image", "*.jpg;*.jpeg")],
            "webp" => vec![("WebP image", "*.webp")],
            "gif" => vec![("GIF image", "*.gif")],
            "mp4" => vec![("MP4 video", "*.mp4")],
            _ => vec![("All files", "*.*")],
        };
        let dir = app::paths().effective_save_dir(&app::cfg());
        let Some(dest) = save_file_dialog(hwnd.0 as isize, "Save a copy", &pairs, &ext, &default_name, Some(&dir)) else { return };
        match std::fs::copy(src, &dest) {
            Ok(bytes) => {
                self.status = format!("Saved a copy ({})", crate::util::format_bytes(bytes));
                self.error = None;
                crate::toast::show("Saved a copy", &dest.to_string_lossy(), crate::toast::ToastKind::Success);
            }
            Err(e) => {
                self.error = Some(format!("Save failed: {e}"));
                crate::toast::show("Save failed", &e.to_string(), crate::toast::ToastKind::Error);
            }
        }
    }

    pub fn act_ocr(&mut self) {
        let Some(rec) = self.selected_record().cloned() else { return };
        if rec.kind != "image" {
            self.error = Some("OCR works on images only.".into());
            return;
        }
        let path = Path::new(&rec.path);
        if !path.exists() {
            self.error = Some("File no longer exists.".into());
            return;
        }
        match crate::imaging::decode_file(path) {
            Ok(img) => {
                crate::pipeline::ocr_async(img, true);
                self.status = "Reading text…".into();
                self.error = None;
            }
            Err(e) => self.error = Some(format!("Could not open image: {e}")),
        }
    }

    pub fn act_open_file(&mut self) {
        let Some(rec) = self.selected_record().cloned() else { return };
        if !Path::new(&rec.path).exists() {
            self.error = Some("File no longer exists.".into());
            return;
        }
        if shell_open_path(&rec.path) {
            self.error = None;
        } else {
            self.error = Some("Windows could not open the file.".into());
        }
    }

    pub fn act_reveal(&mut self) {
        let Some(rec) = self.selected_record().cloned() else { return };
        if !Path::new(&rec.path).exists() {
            self.error = Some("File no longer exists.".into());
            return;
        }
        if reveal_in_explorer(Path::new(&rec.path)) {
            self.error = None;
        }
    }

    pub fn act_open_folder(&mut self) {
        let dir = app::paths().effective_save_dir(&app::cfg());
        let _ = std::fs::create_dir_all(&dir);
        if shell_open_path(&dir.to_string_lossy()) {
            self.error = None;
        } else {
            self.error = Some("Could not open the folder.".into());
        }
    }

    pub fn act_delete(&mut self) {
        let Some(id) = self.selected else { return };
        if self.confirm_delete != Some(id) {
            self.confirm_delete = Some(id);
            self.status = "Click Delete again to remove it. The file is kept.".into();
            return;
        }
        let paths = app::paths();
        match db::delete_capture(&paths.db_file, id) {
            Ok(_removed_path) => {
                self.records.retain(|r| r.id != id);
                self.thumbs.remove(&id);
                self.drop_key = Some(KEY_THUMB_BASE + id as u64);
                self.selected = None;
                self.confirm_delete = None;
                self.total = self.total.saturating_sub(1);
                self.status = "Removed from history".into();
                self.error = None;
                self.gen = self.gen.wrapping_add(1);
                app::notify_history_changed();
            }
            Err(e) => {
                self.error = Some(format!("Delete failed: {e}"));
            }
        }
    }
}

/// Open the main window on its History tab.
pub fn open_history() {
    crate::settings::open_settings_tab(crate::settings::Tab::History);
}

/// Called by the host when history changed (new capture, upload, etc.).
pub fn notify_changed() {
    crate::settings::notify_history_changed();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: i64, kind: &str, path: &str, w: u32) -> CaptureRecord {
        CaptureRecord {
            id,
            created_at: 0,
            kind: kind.into(),
            path: path.into(),
            width: w,
            height: 1080,
            bytes: 1024,
            thumb_png: None,
            source: "region".into(),
        }
    }

    #[test]
    fn search_and_cache_follow_store_changes() {
        let mut st = HistoryStore::default();
        st.records.push(rec(3, "image", "C:/caps/RustSnip_2026-12-28_14-23-15.png", 1920));
        st.records.push(rec(2, "image", "C:/caps/RustSnip_2026-12-27_19-02-00.png", 2560));
        st.records.push(rec(1, "video", "C:/caps/RustSnip_2026-12-26_10-00-00.mp4", 1280));
        assert_eq!(st.filtered_indices(), vec![0, 1, 2]);

        st.search = "14-23".into();
        assert_eq!(st.filtered_indices(), vec![0]);
        st.search = "  VIDEO ".into();
        assert_eq!(st.filtered_indices(), vec![2]);
        st.search = "2560".into();
        assert_eq!(st.filtered_indices(), vec![1]);
        st.search = "nope".into();
        assert!(st.filtered_indices().is_empty());

        // Same search, records grow: the cache must notice the new length.
        st.search = "image".into();
        assert_eq!(st.filtered_indices(), vec![0, 1]);
        st.records.push(rec(0, "image", "C:/caps/new.png", 800));
        assert_eq!(st.filtered_indices(), vec![0, 1, 3]);
    }

    #[test]
    fn thumb_cache_decodes_once_and_stays_bounded() {
        let mut st = HistoryStore::default();
        let img = RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]));
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let mut r = rec(1, "image", "a.png", 2);
        r.thumb_png = Some(png);
        st.records.push(r);
        st.ensure_thumb(1);
        assert!(matches!(st.thumbs.get(&1), Some(Some(im)) if im.dimensions() == (2, 2)));
        st.ensure_thumb(1);
        assert_eq!(st.thumbs.len(), 1);

        st.selected = Some(1000);
        for id in 2..140 {
            st.records.push(rec(id, "image", "x.png", 2));
            st.ensure_thumb(id);
        }
        assert!(st.thumbs.len() <= MAX_THUMBS, "thumb cache grew to {}", st.thumbs.len());
        assert!(st.thumbs.contains_key(&139));
        assert!(!st.thumbs.contains_key(&1), "old thumbs must be dropped when the cache is trimmed");
    }
}
