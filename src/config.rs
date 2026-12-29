//! Configuration model, portable-aware paths and atomic JSON persistence.

use crate::util::IntRect;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
    /// Catppuccin Mocha pastel dark palette.
    Mocha,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    Png,
    Jpeg,
    Webp,
}

impl ImageFormat {
    pub fn ext(&self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
            ImageFormat::Webp => "webp",
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            ImageFormat::Png => "PNG",
            ImageFormat::Jpeg => "JPEG",
            ImageFormat::Webp => "WebP",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RecorderConfig {
    pub fps: u32,
    pub quality: u8,
    pub capture_system_audio: bool,
    pub capture_microphone: bool,
    pub gif_fps: u32,
    pub gif_max_seconds: u32,
    pub countdown_ms: u32,
    pub prefer_hardware: bool,
    pub record_monitor_audio: bool,
}

impl Default for RecorderConfig {
    fn default() -> Self {
        Self {
            fps: 30,
            quality: 78,
            capture_system_audio: true,
            capture_microphone: false,
            gif_fps: 12,
            gif_max_seconds: 30,
            countdown_ms: 0,
            prefer_hardware: true,
            record_monitor_audio: true,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct HotkeysConfig {
    pub region: String,
    pub window: String,
    pub fullscreen: String,
    pub last_region: String,
    pub scrolling: String,
    pub record_mp4: String,
    pub record_gif: String,
    pub color_picker: String,
    pub ocr: String,
    pub qr_scan: String,
    pub history: String,
}

impl Default for HotkeysConfig {
    fn default() -> Self {
        Self {
            region: "PrintScreen".into(),
            window: "Alt+PrintScreen".into(),
            fullscreen: "Ctrl+PrintScreen".into(),
            last_region: "Shift+PrintScreen".into(),
            scrolling: "Ctrl+Shift+S".into(),
            record_mp4: "Ctrl+Shift+R".into(),
            record_gif: "Ctrl+Shift+G".into(),
            color_picker: "Ctrl+Shift+C".into(),
            ocr: "Ctrl+Shift+O".into(),
            qr_scan: "Ctrl+Shift+Q".into(),
            history: "Ctrl+Shift+H".into(),
        }
    }
}

impl HotkeysConfig {
    /// Ordered list of (action key, label, value) used by registration and the UI.
    pub fn entries(&self) -> Vec<(&'static str, &'static str, String)> {
        vec![
            ("region", "Region capture", self.region.clone()),
            ("window", "Window capture", self.window.clone()),
            ("fullscreen", "Fullscreen capture", self.fullscreen.clone()),
            ("last_region", "Last region capture", self.last_region.clone()),
            ("scrolling", "Scrolling capture", self.scrolling.clone()),
            ("record_mp4", "Record MP4 (region)", self.record_mp4.clone()),
            ("record_gif", "Record GIF (region)", self.record_gif.clone()),
            ("color_picker", "Color picker", self.color_picker.clone()),
            ("ocr", "OCR from region", self.ocr.clone()),
            ("qr_scan", "Scan QR from region", self.qr_scan.clone()),
            ("history", "Capture history", self.history.clone()),
        ]
    }
    pub fn set(&mut self, key: &str, value: String) {
        match key {
            "region" => self.region = value,
            "window" => self.window = value,
            "fullscreen" => self.fullscreen = value,
            "last_region" => self.last_region = value,
            "scrolling" => self.scrolling = value,
            "record_mp4" => self.record_mp4 = value,
            "record_gif" => self.record_gif = value,
            "color_picker" => self.color_picker = value,
            "ocr" => self.ocr = value,
            "qr_scan" => self.qr_scan = value,
            "history" => self.history = value,
            _ => {}
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UploadKind {
    Folder { folder: String },
    Imgur { client_id: String },
    Http {
        url: String,
        method: String,
        field: String,
        headers: Vec<(String, String)>,
        response_path: String,
        response_header: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UploadDestination {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub kind: UploadKind,
}

impl Default for UploadDestination {
    fn default() -> Self {
        Self {
            id: "local".into(),
            name: "Local / network folder".into(),
            enabled: true,
            kind: UploadKind::Folder { folder: String::new() },
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Tasks {
    pub copy_image: bool,
    pub save_file: bool,
    pub upload: bool,
    pub copy_url: bool,
    pub pin: bool,
    pub ocr: bool,
    pub qr_scan: bool,
    pub notify: bool,
}

impl Default for Tasks {
    fn default() -> Self {
        // Copy-first: Enter copies the capture, saving is opt-in.
        Self { copy_image: true, save_file: false, upload: false, copy_url: false, pin: false, ocr: false, qr_scan: false, notify: true }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowMode {
    Region,
    Window,
    Monitor,
    Fullscreen,
    Freeform,
    MultiRegion,
    Scrolling,
    LastRegion,
}

impl WorkflowMode {
    pub fn label(&self) -> &'static str {
        match self {
            WorkflowMode::Region => "Region",
            WorkflowMode::Window => "Window",
            WorkflowMode::Monitor => "Monitor",
            WorkflowMode::Fullscreen => "Fullscreen",
            WorkflowMode::Freeform => "Freeform",
            WorkflowMode::MultiRegion => "Multi-region",
            WorkflowMode::Scrolling => "Scrolling",
            WorkflowMode::LastRegion => "Last region",
        }
    }
    pub const ALL: [WorkflowMode; 8] = [
        WorkflowMode::Region,
        WorkflowMode::Window,
        WorkflowMode::Monitor,
        WorkflowMode::Fullscreen,
        WorkflowMode::Freeform,
        WorkflowMode::MultiRegion,
        WorkflowMode::Scrolling,
        WorkflowMode::LastRegion,
    ];
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Workflow {
    pub id: String,
    pub name: String,
    pub hotkey: String,
    pub mode: WorkflowMode,
    pub delay_ms: u32,
    pub tasks: Tasks,
    pub upload_destination: String,
}

impl Default for Workflow {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "New workflow".into(),
            hotkey: String::new(),
            mode: WorkflowMode::Region,
            delay_ms: 0,
            tasks: Tasks::default(),
            upload_destination: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub theme: ThemeMode,
    /// Empty means the default pictures folder (or portable data/Captures).
    pub save_dir: String,
    pub file_name_pattern: String,
    pub image_format: ImageFormat,
    pub image_quality: u8,
    pub auto_save_after_copy: bool,
    pub auto_copy_after_save: bool,
    pub capture_delay_ms: u32,
    pub overlay_dim: f32,
    pub overlay_magnifier: bool,
    pub overlay_hints: bool,
    pub annot_color: String,
    pub annot_width: u8,
    pub recording: RecorderConfig,
    pub hotkeys: HotkeysConfig,
    pub uploads: Vec<UploadDestination>,
    pub default_upload: String,
    pub quick_tasks: Tasks,
    pub workflows: Vec<Workflow>,
    pub last_region: Option<IntRect>,
    pub recent_colors: Vec<String>,
    pub history_limit: u32,
    pub show_notifications: bool,
    /// When true RustSnip takes over the Print Screen key: Windows no longer
    /// opens its own screenshot tool and RustSnip starts with Windows.
    pub default_screenshot_tool: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 3,
            theme: ThemeMode::Dark,
            save_dir: String::new(),
            file_name_pattern: "RustSnip_{yyyy}-{MM}-{dd}_{HH}-{mm}-{ss}".into(),
            image_format: ImageFormat::Png,
            image_quality: 90,
            auto_save_after_copy: false,
            auto_copy_after_save: false,
            capture_delay_ms: 3000,
            overlay_dim: 0.45,
            overlay_magnifier: true,
            overlay_hints: true,
            annot_color: "#FF5252".into(),
            annot_width: 1,
            recording: RecorderConfig::default(),
            hotkeys: HotkeysConfig::default(),
            uploads: vec![UploadDestination::default()],
            default_upload: "local".into(),
            quick_tasks: Tasks::default(),
            workflows: vec![
                Workflow {
                    id: "wf-fullscreen".into(),
                    name: "Fullscreen → copy".into(),
                    hotkey: String::new(),
                    mode: WorkflowMode::Fullscreen,
                    delay_ms: 0,
                    tasks: Tasks { copy_image: true, save_file: false, notify: true, ..Tasks::default() },
                    upload_destination: String::new(),
                },
                Workflow {
                    id: "wf-upload".into(),
                    name: "Region → upload".into(),
                    hotkey: String::new(),
                    mode: WorkflowMode::Region,
                    delay_ms: 0,
                    tasks: Tasks { copy_image: false, save_file: false, upload: true, copy_url: true, notify: true, ..Tasks::default() },
                    upload_destination: String::new(),
                },
            ],
            last_region: None,
            recent_colors: Vec::new(),
            history_limit: 500,
            show_notifications: true,
            default_screenshot_tool: false,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> (Self, Option<String>) {
        match fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str::<Config>(&text) {
                Ok(mut cfg) => {
                    // v1 configs were written before the black ShadCN-style theme.
                    // Move them to Dark once so existing installs get the new look;
                    // after that the user's own choice in Settings is kept.
                    if cfg.version < 2 {
                        cfg.theme = ThemeMode::Dark;
                        cfg.version = 2;
                    }
                    // v2 configs saved every capture after copying. Saving is now
                    // opt-in: Enter copies only, Ctrl+S saves (or the explicit
                    // "Save file after copy" toggle in Settings).
                    if cfg.version < 3 {
                        cfg.auto_save_after_copy = false;
                        cfg.auto_copy_after_save = false;
                        cfg.quick_tasks.save_file = false;
                        for wf in cfg.workflows.iter_mut() {
                            let old_default_name = wf.name == "Fullscreen → copy + save";
                            if old_default_name || (wf.mode == WorkflowMode::Fullscreen && wf.tasks.save_file && wf.name.starts_with("Fullscreen")) {
                                wf.name = "Fullscreen → copy".into();
                                wf.tasks.save_file = false;
                            }
                        }
                        cfg.version = 3;
                    }
                    cfg.sanitize();
                    (cfg, None)
                }
                Err(e) => {
                    let bak = path.with_extension("json.bak");
                    let _ = fs::copy(path, &bak);
                    (Config::default(), Some(format!("Config was invalid and was reset (backup: {}): {e}", bak.display())))
                }
            },
            Err(_) => (Config::default(), None),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create config folder: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| format!("serialize config: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json.as_bytes()).map_err(|e| format!("write config: {e}"))?;
        if fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(path);
            fs::rename(&tmp, path).map_err(|e| format!("replace config: {e}"))?;
        }
        Ok(())
    }

    pub fn sanitize(&mut self) {
        self.version = 3;
        self.image_quality = self.image_quality.clamp(1, 100);
        self.recording.fps = self.recording.fps.clamp(5, 60);
        self.recording.quality = self.recording.quality.clamp(10, 100);
        self.recording.gif_fps = self.recording.gif_fps.clamp(2, 30);
        self.recording.gif_max_seconds = self.recording.gif_max_seconds.clamp(1, 300);
        self.recording.countdown_ms = self.recording.countdown_ms.min(10_000);
        self.capture_delay_ms = self.capture_delay_ms.min(60_000);
        self.overlay_dim = self.overlay_dim.clamp(0.0, 0.85);
        if self.annot_width > 2 {
            self.annot_width = 2;
        }
        if self.file_name_pattern.trim().is_empty() {
            self.file_name_pattern = "RustSnip_{yyyy}-{MM}-{dd}_{HH}-{mm}-{ss}".into();
        }
        // Remove characters that are illegal in Windows file names.
        let cleaned: String = self
            .file_name_pattern
            .chars()
            .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '_' } else { c })
            .collect();
        self.file_name_pattern = cleaned;
        if self.uploads.is_empty() {
            self.uploads.push(UploadDestination::default());
        }
        let mut seen = std::collections::HashSet::new();
        for (i, u) in self.uploads.iter_mut().enumerate() {
            if u.id.trim().is_empty() || !seen.insert(u.id.clone()) {
                u.id = format!("destination-{}", i + 1);
                seen.insert(u.id.clone());
            }
            if u.name.trim().is_empty() {
                u.name = format!("Destination {}", i + 1);
            }
        }
        if !self.uploads.iter().any(|u| u.id == self.default_upload && u.enabled) {
            self.default_upload = self.uploads.iter().find(|u| u.enabled).map(|u| u.id.clone()).unwrap_or_default();
        }
        for w in self.workflows.iter_mut() {
            if w.name.trim().is_empty() {
                w.name = "Workflow".into();
            }
            w.delay_ms = w.delay_ms.min(60_000);
        }
        self.recent_colors.truncate(12);
        self.history_limit = self.history_limit.clamp(20, 100_000);
    }

    pub fn default_upload_destination(&self) -> Option<&UploadDestination> {
        self.uploads.iter().find(|u| u.id == self.default_upload && u.enabled).or_else(|| self.uploads.iter().find(|u| u.enabled))
    }
}

#[derive(Clone, Debug)]
pub struct Paths {
    pub portable: bool,
    pub data_dir: PathBuf,
    pub config_file: PathBuf,
    pub db_file: PathBuf,
    pub captures_dir: PathBuf,
    pub uploads_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub log_file: PathBuf,
    pub exe_dir: PathBuf,
}

fn env_dir(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from)
}

impl Paths {
    pub fn detect() -> Self {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("rustsnip.exe"));
        let exe_dir = exe.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
        let forced = std::env::args().any(|a| a.eq_ignore_ascii_case("--portable"));
        let marker = exe_dir.join("portable.flag").exists() || exe_dir.join("rustsnip.portable").exists();
        let portable = forced || marker;
        if portable {
            let data_dir = exe_dir.join("RustSnipData");
            Self::from_data_dir(data_dir, true)
        } else {
            let data_dir = env_dir("LOCALAPPDATA")
                .or_else(|| env_dir("APPDATA"))
                .unwrap_or_else(|| exe_dir.clone())
                .join("RustSnip");
            Self::from_data_dir(data_dir, false)
        }
    }

    fn from_data_dir(data_dir: PathBuf, portable: bool) -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        let captures_dir = if portable {
            data_dir.join("Captures")
        } else {
            env_dir("USERPROFILE")
                .map(|p| p.join("Pictures").join("RustSnip"))
                .unwrap_or_else(|| data_dir.join("Captures"))
        };
        Self {
            portable,
            config_file: data_dir.join("config.json"),
            db_file: data_dir.join("history.db"),
            uploads_dir: data_dir.join("Uploads"),
            cache_dir: data_dir.join("Cache"),
            log_file: data_dir.join("rustsnip.log"),
            captures_dir,
            data_dir,
            exe_dir,
        }
    }

    pub fn ensure_dirs(&self) {
        let _ = fs::create_dir_all(&self.data_dir);
        let _ = fs::create_dir_all(&self.cache_dir);
        let _ = fs::create_dir_all(&self.uploads_dir);
    }

    pub fn effective_save_dir(&self, cfg: &Config) -> PathBuf {
        if cfg.save_dir.trim().is_empty() {
            self.captures_dir.clone()
        } else {
            PathBuf::from(cfg.save_dir.trim())
        }
    }

    pub fn log(&self, msg: &str) {
        use std::io::Write;
        let n = crate::util::LocalTime::now();
        let stamp = format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", n.year, n.month, n.day, n.hour, n.minute, n.second);
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(&self.log_file) {
            let _ = writeln!(f, "[{stamp}] {msg}");
        }
    }
}

/// Default file name from a pattern, e.g. `RustSnip_{yyyy}-{MM}-{dd}_{HH}-{mm}-{ss}`.
pub fn render_filename(pattern: &str, now: crate::util::LocalTime, ext: &str, counter: u32) -> String {
    let mut s = pattern.to_string();
    let pairs = [
        ("{yyyy}", format!("{:04}", now.year)),
        ("{yy}", format!("{:02}", now.year % 100)),
        ("{MM}", format!("{:02}", now.month)),
        ("{dd}", format!("{:02}", now.day)),
        ("{HH}", format!("{:02}", now.hour)),
        ("{mm}", format!("{:02}", now.minute)),
        ("{ss}", format!("{:02}", now.second)),
        ("{fff}", format!("{:03}", now.millis)),
    ];
    for (k, v) in pairs {
        s = s.replace(k, &v);
    }
    if counter > 0 {
        s.push('_');
        s.push_str(&counter.to_string());
    }
    s.push('.');
    s.push_str(ext);
    s
}

/// Pick an unused file path in `dir` using the configured pattern.
pub fn unique_output_path(dir: &Path, pattern: &str, ext: &str) -> PathBuf {
    let now = crate::util::LocalTime::now();
    let mut counter = 0;
    loop {
        let name = render_filename(pattern, now, ext, counter);
        let candidate = dir.join(&name);
        if !candidate.exists() {
            return candidate;
        }
        counter += 1;
        if counter > 9999 {
            return dir.join(format!("capture_{}.{}", crate::util::unix_secs(), ext));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid_and_roundtrips() {
        let cfg = Config::default();
        let json = serde_json::to_string(&cfg).unwrap();
        let back: Config = serde_json::from_str(&json).unwrap();
        assert_eq!(cfg, back);
        assert!(cfg.default_upload_destination().is_some());
    }

    #[test]
    fn missing_fields_use_defaults() {
        let cfg: Config = serde_json::from_str(r#"{"image_quality": 200, "theme":"dark"}"#).unwrap();
        assert_eq!(cfg.theme, ThemeMode::Dark);
        // Parsed values are sanitized by load(), not deserialization.
        let mut cfg = cfg;
        cfg.sanitize();
        assert_eq!(cfg.image_quality, 100);
        assert!(!cfg.hotkeys.region.is_empty());
    }

    #[test]
    fn filename_tokens() {
        let dt = crate::util::LocalTime { year: 2026, month: 12, day: 24, hour: 15, minute: 4, second: 5, millis: 7 };
        assert_eq!(render_filename("QC_{yyyy}{MM}{dd}_{HH}{mm}{ss}", dt, "png", 0), "QC_20261224_150405.png");
        assert_eq!(render_filename("x_{yy}_{fff}", dt, "jpg", 3), "x_26_007_3.jpg");
    }

    #[test]
    fn defaults_are_copy_first() {
        let cfg = Config::default();
        assert!(cfg.quick_tasks.copy_image);
        assert!(!cfg.quick_tasks.save_file);
        assert!(!cfg.auto_save_after_copy);
        assert!(!cfg.auto_copy_after_save);
        assert_eq!(cfg.workflows[0].name, "Fullscreen → copy");
        assert!(cfg.workflows[0].tasks.copy_image);
        assert!(!cfg.workflows[0].tasks.save_file);
        assert_eq!(cfg.version, 3);
    }

    #[test]
    fn v2_config_is_migrated_to_copy_first_and_v3_keeps_choices() {
        let mut old = Config::default();
        old.version = 2;
        old.auto_save_after_copy = true;
        old.auto_copy_after_save = true;
        old.quick_tasks.save_file = true;
        old.workflows[0].name = "Fullscreen → copy + save".into();
        old.workflows[0].tasks.save_file = true;
        let tmp = std::env::temp_dir().join(format!("qc_cfg_mig_{}.json", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        std::fs::write(&tmp, serde_json::to_string(&old).unwrap()).unwrap();
        let (cfg, err) = Config::load(&tmp);
        assert!(err.is_none());
        assert_eq!(cfg.version, 3);
        assert!(!cfg.auto_save_after_copy);
        assert!(!cfg.auto_copy_after_save);
        assert!(!cfg.quick_tasks.save_file);
        assert_eq!(cfg.workflows[0].name, "Fullscreen → copy");
        assert!(cfg.workflows[0].tasks.copy_image);
        assert!(!cfg.workflows[0].tasks.save_file);
        assert!(cfg.workflows[1].tasks.upload);
        // Once migrated (v3), an explicit user choice is kept on the next load.
        let mut custom = cfg.clone();
        custom.auto_save_after_copy = true;
        std::fs::write(&tmp, serde_json::to_string(&custom).unwrap()).unwrap();
        let (again, _) = Config::load(&tmp);
        let _ = std::fs::remove_file(&tmp);
        assert!(again.auto_save_after_copy);
    }

    #[test]
    fn duplicate_workflow_destination_ids_are_repaired() {
        let mut cfg = Config::default();
        cfg.uploads = vec![UploadDestination::default(), UploadDestination::default()];
        cfg.default_upload = "missing".into();
        cfg.sanitize();
        assert_ne!(cfg.uploads[0].id, cfg.uploads[1].id);
        assert_eq!(cfg.default_upload, cfg.uploads[0].id);
    }
}
