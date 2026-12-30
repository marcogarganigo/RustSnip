//! Main RustSnip window: capture history plus the settings pages (Capture,
//! Video, Appearance, Shortcuts and About). Top search box with a `/`
//! shortcut, a centred tab bar, and pages laid out in sections with captions
//! on the left and controls on the right. Every change applies and saves at
//! once. It keeps the default Windows frame and caption, with the dark title
//! bar hint when the theme is dark.

use crate::app;
use crate::clipboard;
use crate::config::{Config, HotkeysConfig, ImageFormat, Paths, ThemeMode};
use crate::gfx::{Canvas, RenderError, Surface, TAlign, TVAlign, W_MEDIUM, W_REGULAR, W_SEMIBOLD};
use crate::history::{Filter, HistoryStore, KEY_THUMB_BASE};
use crate::hotkeys;
use crate::icons::{draw_icon, Icon};
use crate::platform::*;
use crate::theme::Theme;
use crate::util::{Color, Point, Rect};
use crate::widgets::{ButtonKind, Ctx, IconButtonKind, UiInput, H_CTL, R_LG, R_MD, R_SM, T_TINY};
use std::path::Path;
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS_SETTINGS: &str = "RustSnipSettings";
const WM_APP_SET_TAB: u32 = WM_APP_BASE + 0x40;
const WM_APP_HISTORY_REFRESH: u32 = WM_APP_BASE + 0x37;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    History,
    Capture,
    Video,
    Appearance,
    Shortcuts,
    About,
}

const TABS: [(Tab, Icon, &str); 6] = [
    (Tab::History, Icon::History, "History"),
    (Tab::Capture, Icon::Region, "Capture"),
    (Tab::Video, Icon::Record, "Video"),
    (Tab::Appearance, Icon::Wand, "Appearance"),
    (Tab::Shortcuts, Icon::Settings, "Shortcuts"),
    (Tab::About, Icon::Info, "About"),
];

impl Tab {
    fn index(self) -> usize {
        TABS.iter().position(|(t, _, _)| *t == self).unwrap_or(1)
    }
    fn from_index(i: usize) -> Tab {
        TABS.get(i).map(|(t, _, _)| *t).unwrap_or(Tab::Capture)
    }
}

fn tab_icon(t: Tab) -> Icon {
    TABS.iter().find(|(x, _, _)| *x == t).map(|(_, i, _)| *i).unwrap_or(Icon::Info)
}

fn tab_label(t: Tab) -> &'static str {
    TABS.iter().find(|(x, _, _)| *x == t).map(|(_, _, l)| *l).unwrap_or("")
}

#[derive(Clone, PartialEq, Eq)]
enum Focus {
    Search,
    HistSearch,
    SaveDir,
    FilePattern,
    HistoryLimit,
    Delay,
    RecFps,
    RecGifFps,
    RecGifMax,
    RecCountdown,
}

impl Focus {
    fn is_numeric(&self) -> bool {
        matches!(self, Focus::HistoryLimit | Focus::Delay | Focus::RecFps | Focus::RecGifFps | Focus::RecGifMax | Focus::RecCountdown)
    }
    fn max_len(&self) -> usize {
        match self {
            Focus::Search => 80,
            Focus::SaveDir => 260,
            Focus::FilePattern => 120,
            _ => 120,
        }
    }
}

/// What a header-search result does. `Goto` switches tab and scrolls to the
/// row whose anchor key matches; the History actions drive the History tab.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchDo {
    Goto(&'static str),
    HistorySearch,
    HistoryGrid,
    HistoryList,
    OpenCaptures,
}

struct SearchEntry {
    tab: Tab,
    group: &'static str,
    label: &'static str,
    keywords: &'static str,
    action: SearchDo,
}

/// Search index for the top search box: every settings row plus the History
/// actions. Keywords hold extra words users may type (synonyms, old names).
const SEARCH: &[SearchEntry] = &[
    // History
    SearchEntry { tab: Tab::History, group: "History", label: "Search captures", keywords: "history find filter search", action: SearchDo::HistorySearch },
    SearchEntry { tab: Tab::History, group: "History", label: "Grid view", keywords: "history thumbnails tiles", action: SearchDo::HistoryGrid },
    SearchEntry { tab: Tab::History, group: "History", label: "List view", keywords: "history rows compact", action: SearchDo::HistoryList },
    SearchEntry { tab: Tab::History, group: "History", label: "Open captures folder", keywords: "history folder explorer", action: SearchDo::OpenCaptures },
    // Capture
    SearchEntry { tab: Tab::Capture, group: "Files", label: "Image format", keywords: "capture png jpeg webp screenshot file type", action: SearchDo::Goto("capture.format") },
    SearchEntry { tab: Tab::Capture, group: "Files", label: "Image quality", keywords: "capture jpeg webp compression size", action: SearchDo::Goto("capture.quality") },
    SearchEntry { tab: Tab::Capture, group: "Files", label: "Save folder", keywords: "capture folder path destination where saved", action: SearchDo::Goto("capture.folder") },
    SearchEntry { tab: Tab::Capture, group: "Files", label: "File name", keywords: "capture pattern tokens rename", action: SearchDo::Goto("capture.filename") },
    SearchEntry { tab: Tab::Capture, group: "After capture", label: "Save a file after capture", keywords: "capture auto save enter", action: SearchDo::Goto("capture.autosave") },
    SearchEntry { tab: Tab::Capture, group: "After capture", label: "Copy the image after saving", keywords: "capture clipboard ctrl+s", action: SearchDo::Goto("capture.autocopy") },
    SearchEntry { tab: Tab::Capture, group: "After capture", label: "Show notifications", keywords: "capture toast alerts messages", action: SearchDo::Goto("capture.notifications") },
    SearchEntry { tab: Tab::Capture, group: "Overlay", label: "Capture delay", keywords: "overlay milliseconds timer delayed screenshot", action: SearchDo::Goto("capture.delay") },
    SearchEntry { tab: Tab::Capture, group: "Overlay", label: "Dimming", keywords: "overlay darken backdrop selection", action: SearchDo::Goto("capture.dimming") },
    SearchEntry { tab: Tab::Capture, group: "Overlay", label: "Pixel loupe", keywords: "overlay magnifier zoom color picker readout", action: SearchDo::Goto("capture.loupe") },
    SearchEntry { tab: Tab::Capture, group: "Overlay", label: "Shortcut hints", keywords: "overlay keys hints", action: SearchDo::Goto("capture.hints") },
    // Video
    SearchEntry { tab: Tab::Video, group: "MP4 video", label: "Frame rate", keywords: "video mp4 recording fps frames", action: SearchDo::Goto("video.fps") },
    SearchEntry { tab: Tab::Video, group: "MP4 video", label: "Video quality", keywords: "video mp4 recording bitrate compression", action: SearchDo::Goto("video.quality") },
    SearchEntry { tab: Tab::Video, group: "MP4 video", label: "Countdown", keywords: "video recording delay milliseconds", action: SearchDo::Goto("video.countdown") },
    SearchEntry { tab: Tab::Video, group: "MP4 video", label: "System audio", keywords: "video recording sound speaker loopback", action: SearchDo::Goto("video.sysaudio") },
    SearchEntry { tab: Tab::Video, group: "MP4 video", label: "Microphone", keywords: "video recording voice audio mic", action: SearchDo::Goto("video.mic") },
    SearchEntry { tab: Tab::Video, group: "MP4 video", label: "Hardware encoder", keywords: "video recording gpu acceleration", action: SearchDo::Goto("video.hw") },
    SearchEntry { tab: Tab::Video, group: "GIF", label: "GIF frame rate", keywords: "gif animation fps recording", action: SearchDo::Goto("video.giffps") },
    SearchEntry { tab: Tab::Video, group: "GIF", label: "GIF max duration", keywords: "gif seconds limit recording", action: SearchDo::Goto("video.gifmax") },
    // Appearance
    SearchEntry { tab: Tab::Appearance, group: "Theme", label: "Theme", keywords: "appearance dark light system auto colors look", action: SearchDo::Goto("appearance.theme") },
    // Shortcuts
    SearchEntry { tab: Tab::Shortcuts, group: "Print Screen", label: "Use RustSnip for Print Screen", keywords: "shortcuts win+shift+s default screenshot tool takeover", action: SearchDo::Goto("shortcuts.printscreen") },
    SearchEntry { tab: Tab::Shortcuts, group: "Hotkeys", label: "Region capture", keywords: "shortcut hotkey key binding", action: SearchDo::Goto("shortcuts.region") },
    SearchEntry { tab: Tab::Shortcuts, group: "Hotkeys", label: "Window capture", keywords: "shortcut hotkey key binding", action: SearchDo::Goto("shortcuts.window") },
    SearchEntry { tab: Tab::Shortcuts, group: "Hotkeys", label: "Fullscreen capture", keywords: "shortcut hotkey key binding", action: SearchDo::Goto("shortcuts.fullscreen") },
    SearchEntry { tab: Tab::Shortcuts, group: "Hotkeys", label: "Last region capture", keywords: "shortcut hotkey key binding", action: SearchDo::Goto("shortcuts.lastregion") },
    SearchEntry { tab: Tab::Shortcuts, group: "Hotkeys", label: "Scrolling capture", keywords: "shortcut hotkey key binding", action: SearchDo::Goto("shortcuts.scrolling") },
    SearchEntry { tab: Tab::Shortcuts, group: "Hotkeys", label: "Record video (MP4)", keywords: "shortcut hotkey recording", action: SearchDo::Goto("shortcuts.recmp4") },
    SearchEntry { tab: Tab::Shortcuts, group: "Hotkeys", label: "Record animated GIF", keywords: "shortcut hotkey recording", action: SearchDo::Goto("shortcuts.recgif") },
    SearchEntry { tab: Tab::Shortcuts, group: "Hotkeys", label: "Color picker", keywords: "shortcut hotkey picker", action: SearchDo::Goto("shortcuts.color") },
    SearchEntry { tab: Tab::Shortcuts, group: "Hotkeys", label: "OCR from region", keywords: "shortcut hotkey text recognition", action: SearchDo::Goto("shortcuts.ocr") },
    SearchEntry { tab: Tab::Shortcuts, group: "Hotkeys", label: "Scan QR from region", keywords: "shortcut hotkey qr code", action: SearchDo::Goto("shortcuts.qr") },
    SearchEntry { tab: Tab::Shortcuts, group: "Hotkeys", label: "Capture history", keywords: "shortcut hotkey history", action: SearchDo::Goto("shortcuts.history") },
    SearchEntry { tab: Tab::Shortcuts, group: "Hotkeys", label: "Reset shortcuts", keywords: "shortcut hotkey defaults restore", action: SearchDo::Goto("shortcuts.reset") },
    // About
    SearchEntry { tab: Tab::About, group: "RustSnip", label: "About RustSnip", keywords: "version license mit rustsnip about", action: SearchDo::Goto("about.identity") },
    SearchEntry { tab: Tab::About, group: "Support", label: "Support RustSnip", keywords: "donate coffee github sponsor support", action: SearchDo::Goto("about.support") },
    SearchEntry { tab: Tab::About, group: "Storage", label: "History limit", keywords: "captures database keep count history storage", action: SearchDo::Goto("about.historylimit") },
    SearchEntry { tab: Tab::About, group: "Storage", label: "Config folder", keywords: "settings folder open reveal storage path", action: SearchDo::Goto("about.config") },
    SearchEntry { tab: Tab::About, group: "Storage", label: "Captures folder", keywords: "screenshots save folder open storage path", action: SearchDo::Goto("about.captures") },
    SearchEntry { tab: Tab::About, group: "Storage", label: "Log file", keywords: "diagnostics log open storage path", action: SearchDo::Goto("about.log") },
];

/// Two-column layout used by the settings pages: group captions on the left
/// (`cap_x`), rows from `rows_x` to `right`.
#[derive(Clone, Copy)]
struct Group {
    cap_x: f32,
    rows_x: f32,
    right: f32,
}

struct SettingsState {
    hwnd: HWND,
    surface: Surface,
    input: UiInput,
    theme: Theme,
    s: f32,
    cursor_kind: CursorKind,
    tab: Tab,
    draft: Config,
    /// Last applied configuration; `draft != applied` means there is a change to apply.
    applied: Config,
    /// Set by any control that changes `draft`; applied and saved at the end of the frame.
    dirty: bool,
    paths: Paths,
    focus: Option<Focus>,
    fbuf: String,
    capturing: Option<&'static str>,
    scroll: f32,
    hist: HistoryStore,
    hist_scroll: f32,
    /// History layout: false = thumbnail grid (file manager), true = list.
    hist_view_list: bool,
    status: String,
    error: Option<String>,
    /// RustSnip logo shown on the About page (decoded once per process).
    logo: &'static image::RgbaImage,
    /// Top search box: query, cached result indexes (into SEARCH), selection.
    search_query: String,
    search_results: Vec<usize>,
    search_sel: usize,
    search_panel: Rect,
    search_rect: Rect,
    /// Search jump: scroll to this anchor on the next frame and flash the row;
    /// `anchors` collects row positions during the draw.
    goto: Option<&'static str>,
    flash: Option<&'static str>,
    anchors: Vec<(&'static str, f32)>,
}

/// Decoded 256 px logo shared by every Settings window open.
fn logo_image() -> &'static image::RgbaImage {
    static LOGO: std::sync::OnceLock<image::RgbaImage> = std::sync::OnceLock::new();
    LOGO.get_or_init(|| app_icon_image(256))
}

pub fn register(icon: HICON) {
    unsafe {
        let class_w = crate::util::wide(CLASS_SETTINGS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            // CS_DBLCLKS is needed for WM_LBUTTONDBLCLK (double-click to open).
            style: CS_DBLCLKS,
            lpfnWndProc: Some(settings_proc),
            hInstance: hinstance(),
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
}

fn win_size(s: f32) -> (i32, i32) {
    ((1080.0 * s).round() as i32, (760.0 * s).round() as i32)
}

const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
/// Footer height in logical pixels.
const FOOTER_H: f32 = 48.0;
/// Settings page layout in logical pixels: centred column width, caption
/// column, row heights (plain and with a description line), gaps, page header
/// and section heading blocks.
const PAGE_COL: f32 = 820.0;
const ROW_H: f32 = 42.0;
const ROW_H_DESC: f32 = 50.0;
const CAPTION_W: f32 = 132.0;
const GROUP_GAP: f32 = 10.0;
const HAIR_GAP: f32 = 12.0;
const TITLE_BLOCK: f32 = 58.0;
const SECTION_HEAD: f32 = 28.0;

/// Default Windows frame (caption, resize border, DWM shadow).
fn main_style() -> WINDOW_STYLE {
    WS_OVERLAPPEDWINDOW
}

/// Outer window size that gives a client area of `cw` × `ch` logical pixels
/// at the given DPI.
fn outer_size_for_dpi(cw: i32, ch: i32, dpi: u32) -> (i32, i32) {
    unsafe {
        let mut r = windows::Win32::Foundation::RECT { left: 0, top: 0, right: cw, bottom: ch };
        if AdjustWindowRectExForDpi(&mut r, main_style(), false, WINDOW_EX_STYLE(0), dpi.max(96)).is_ok() {
            (r.right - r.left, r.bottom - r.top)
        } else {
            (cw, ch)
        }
    }
}

pub fn open_settings() {
    open_settings_tab(Tab::Capture);
}

/// Open the main window, or switch the open window, to the given tab.
pub fn open_settings_tab(tab: Tab) {
    unsafe {
        let class_w = crate::util::wide(CLASS_SETTINGS);
        // Developer snapshots always open their own offscreen window, never a live one.
        let reuse = if std::env::var_os("RUSTSNIP_SNAPSHOT_DIR").is_some() {
            None
        } else {
            FindWindowW(PCWSTR(class_w.as_ptr()), PCWSTR::null()).ok().filter(|h| !h.0.is_null())
        };
        if let Some(existing) = reuse {
            {
                if IsIconic(existing).as_bool() {
                    let _ = ShowWindow(existing, SW_RESTORE);
                } else {
                    let _ = ShowWindow(existing, SW_SHOW);
                }
                force_foreground(existing.0 as isize);
                let _ = PostMessageW(existing, WM_APP_SET_TAB, WPARAM(tab.index()), LPARAM(0));
                return;
            }
        }
        let s = scale_for_point(cursor_pos().0, cursor_pos().1).clamp(1.0, 4.0);
        let (cw, ch) = win_size(s);
        // The window size includes the native caption and borders, so the
        // client area keeps exactly the requested size.
        let (w, h) = outer_size_for_dpi(cw, ch, (96.0 * s).round() as u32);
        let r = center_on_primary_monitor(w, h);
        let (x, y) = (r.x, r.y);
        let cfg = app::cfg();
        let theme = Theme::from_mode(cfg.theme);
        let st = Box::new(SettingsState {
            hwnd: null_hwnd(),
            surface: Surface::new(null_hwnd()),
            input: UiInput::default(),
            theme,
            s,
            cursor_kind: CursorKind::Arrow,
            tab,
            draft: cfg.clone(),
            applied: cfg,
            dirty: false,
            paths: app::paths(),
            focus: None,
            fbuf: String::new(),
            capturing: None,
            scroll: 0.0,
            hist: HistoryStore::default(),
            hist_scroll: 0.0,
            hist_view_list: false,
            status: String::new(),
            error: None,
            logo: logo_image(),
            search_query: String::new(),
            search_results: Vec::new(),
            search_sel: 0,
            search_panel: Rect::new(0.0, 0.0, 0.0, 0.0),
            search_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            goto: None,
            flash: None,
            anchors: Vec::new(),
        });
        let raw = Box::into_raw(st);
        let title_w = crate::util::wide("RustSnip");
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            main_style(),
            x,
            y,
            w,
            h,
            None,
            None,
            hinstance(),
            Some(raw as *const std::ffi::c_void),
        ) {
            Ok(h) => h,
            Err(e) => {
                drop(Box::from_raw(raw));
                crate::toast::show("RustSnip failed", &format!("{e}"), crate::toast::ToastKind::Error);
                return;
            }
        };
        if let Some(s_ref) = state(hwnd) {
            s_ref.hwnd = hwnd;
            s_ref.surface.set_hwnd(hwnd);
            s_ref.s = scale_for_window(hwnd).clamp(1.0, 4.0);
            dark_titlebar(hwnd, s_ref.theme.dark);
            if s_ref.tab == Tab::History {
                s_ref.hist.reload();
            }
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        force_foreground(hwnd.0 as isize);
        let _ = SetFocus(hwnd);
    }
}

/// Refresh the History tab when the capture history changes.
pub fn notify_history_changed() {
    unsafe {
        let class_w = crate::util::wide(CLASS_SETTINGS);
        if let Ok(h) = FindWindowW(PCWSTR(class_w.as_ptr()), PCWSTR::null()) {
            if !h.0.is_null() {
                let _ = PostMessageW(h, WM_APP_HISTORY_REFRESH, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn state(hwnd: HWND) -> Option<&'static mut SettingsState> {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsState;
        if ptr.is_null() {
            None
        } else {
            Some(&mut *ptr)
        }
    }
}

// ---- text field plumbing ---------------------------------------------------

impl SettingsState {
    fn field_text(&self, f: &Focus) -> String {
        match f {
            Focus::Search => self.search_query.clone(),
            Focus::HistSearch => self.hist.search.clone(),
            Focus::SaveDir => self.draft.save_dir.clone(),
            Focus::FilePattern => self.draft.file_name_pattern.clone(),
            Focus::HistoryLimit => self.fbuf.clone(),
            Focus::Delay => self.fbuf.clone(),
            Focus::RecFps | Focus::RecGifFps | Focus::RecGifMax | Focus::RecCountdown => self.fbuf.clone(),
        }
    }

    fn set_field_text(&mut self, f: &Focus, text: String) {
        match f {
            Focus::Search => self.search_query = text,
            Focus::HistSearch => self.hist.search = text,
            Focus::SaveDir => self.draft.save_dir = text,
            Focus::FilePattern => self.draft.file_name_pattern = text,
            _ => {}
        }
    }

    fn numeric_value(&self, f: &Focus) -> u32 {
        match f {
            Focus::HistoryLimit => self.draft.history_limit,
            Focus::Delay => self.draft.capture_delay_ms,
            Focus::RecFps => self.draft.recording.fps,
            Focus::RecGifFps => self.draft.recording.gif_fps,
            Focus::RecGifMax => self.draft.recording.gif_max_seconds,
            Focus::RecCountdown => self.draft.recording.countdown_ms,
            _ => 0,
        }
    }

    fn numeric_set(&mut self, f: &Focus, v: u32) {
        match f {
            Focus::HistoryLimit => self.draft.history_limit = v.clamp(1, 100_000),
            Focus::Delay => self.draft.capture_delay_ms = v.min(60_000),
            Focus::RecFps => self.draft.recording.fps = v.clamp(5, 60),
            Focus::RecGifFps => self.draft.recording.gif_fps = v.clamp(2, 30),
            Focus::RecGifMax => self.draft.recording.gif_max_seconds = v.clamp(1, 300),
            Focus::RecCountdown => self.draft.recording.countdown_ms = v.min(10_000),
            _ => {}
        }
    }

    fn set_focus(&mut self, f: Focus) {
        self.commit_focus();
        if f.is_numeric() {
            self.fbuf = self.numeric_value(&f).to_string();
        }
        self.focus = Some(f);
    }

    /// Commit the focused field. Text and numeric fields apply when committed
    /// (Enter, Tab or a click elsewhere); every other control applies at once.
    fn commit_focus(&mut self) {
        let Some(f) = self.focus.take() else { return };
        if f == Focus::Search || f == Focus::HistSearch {
            return;
        }
        if f.is_numeric() {
            let parsed = self.fbuf.trim().parse::<u32>().ok();
            if let Some(v) = parsed {
                self.numeric_set(&f, v);
            }
        }
        if self.draft != self.applied {
            self.dirty = true;
        }
    }

    fn text_field(&mut self, ui: &mut Ctx, rect: Rect, f: Focus, placeholder: &str) {
        let focused = self.focus.as_ref() == Some(&f);
        let txt = if f.is_numeric() {
            if focused {
                self.fbuf.clone()
            } else {
                self.numeric_value(&f).to_string()
            }
        } else {
            self.field_text(&f)
        };
        if ui.text_input(rect, &txt, focused, placeholder, true) {
            self.set_focus(f);
        }
    }

    fn on_char(&mut self, ch: char) {
        if self.capturing.is_some() {
            return;
        }
        let Some(f) = self.focus.clone() else {
            // "/" anywhere outside a field opens the top search box.
            if ch == '/' {
                self.set_focus(Focus::Search);
                self.flash = None;
            }
            return;
        };
        if f == Focus::Search {
            if ch == '\r' || ch == '\n' {
                if !self.search_results.is_empty() {
                    self.activate_search(self.search_sel);
                }
                return;
            }
            if ch == '\u{8}' {
                if self.search_query.pop().is_some() {
                    self.refresh_search();
                }
                return;
            }
            if ch < ' ' || ch == '\u{7f}' {
                return;
            }
            if self.search_query.chars().count() < f.max_len() {
                self.search_query.push(ch);
                self.refresh_search();
            }
            return;
        }
        if ch == '\r' || ch == '\n' {
            self.commit_focus();
            return;
        }
        if ch == '\u{8}' {
            if f.is_numeric() {
                self.fbuf.pop();
            } else {
                let mut t = self.field_text(&f);
                t.pop();
                self.set_field_text(&f, t);
            }
            return;
        }
        if ch < ' ' || ch == '\u{7f}' {
            return;
        }
        if f.is_numeric() {
            if ch.is_ascii_digit() && self.fbuf.chars().count() < 9 {
                self.fbuf.push(ch);
            }
        } else {
            let mut t = self.field_text(&f);
            if t.chars().count() < f.max_len() {
                t.push(ch);
                self.set_field_text(&f, t);
            }
        }
    }

    fn paste_into_focus(&mut self) {
        let Some(f) = self.focus.clone() else { return };
        let Some(t) = clipboard::get_clipboard_text() else { return };
        let clean: String = t.chars().map(|c| if c == '\r' || c == '\n' || c == '\t' { ' ' } else { c }).collect();
        if f == Focus::Search {
            let text: String = clean.trim().chars().take(f.max_len()).collect();
            self.search_query = text;
            self.refresh_search();
            return;
        }
        if f.is_numeric() {
            let digits: String = clean.chars().filter(|c| c.is_ascii_digit()).take(9).collect();
            if !digits.is_empty() {
                self.fbuf = digits;
            }
        } else {
            let max = f.max_len();
            let text: String = clean.trim().chars().take(max).collect();
            self.set_field_text(&f, text);
        }
    }

    // ---- hotkey capture ---------------------------------------------------

    fn start_capture(&mut self, key: &'static str) {
        self.commit_focus();
        if self.capturing.is_some() {
            return;
        }
        app::suspend_hotkeys_for_capture();
        self.capturing = Some(key);
        self.error = None;
        self.status = "Press a shortcut · Backspace clears · Esc cancels".into();
    }

    fn cancel_capture(&mut self) {
        if self.capturing.take().is_some() {
            app::resume_hotkeys_after_capture();
        }
    }

    fn is_modifier_vk(vk: u32) -> bool {
        let v = vk as u16;
        v == VK_SHIFT.0
            || v == VK_LSHIFT.0
            || v == VK_RSHIFT.0
            || v == VK_CONTROL.0
            || v == VK_LCONTROL.0
            || v == VK_RCONTROL.0
            || v == VK_MENU.0
            || v == VK_LMENU.0
            || v == VK_RMENU.0
            || v == VK_LWIN.0
            || v == VK_RWIN.0
    }

    fn process_capture_key(&mut self, vk: u32) {
        let Some(key) = self.capturing else { return };
        if vk == VK_ESCAPE.0 as u32 {
            self.cancel_capture();
            self.status = "Shortcut recording canceled.".into();
            return;
        }
        if Self::is_modifier_vk(vk) {
            return;
        }
        let new_hk = if vk == VK_BACK.0 as u32 || vk == VK_DELETE.0 as u32 {
            String::new()
        } else {
            let (ctrl, alt, shift, win) = hotkeys::current_modifiers();
            match hotkeys::capture_hotkey_string(vk, ctrl, alt, shift, win) {
                Some(s) => s,
                None => {
                    self.cancel_capture();
                    self.error = Some("That key cannot be used.".into());
                    return;
                }
            }
        };
        if !new_hk.is_empty() {
            match hotkeys::parse_hotkey(&new_hk) {
                Ok(Some(p)) => {
                    let mut dup: Option<String> = None;
                    for (k, label, val) in self.draft.hotkeys.entries() {
                        if k == key {
                            continue;
                        }
                        if let Ok(Some(q)) = hotkeys::parse_hotkey(&val) {
                            if q == p {
                                dup = Some(format!("`{label}`"));
                                break;
                            }
                        }
                    }
                    if let Some(d) = dup {
                        self.cancel_capture();
                        self.error = Some(format!("{new_hk} is already used by {d}."));
                        return;
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    self.cancel_capture();
                    self.error = Some(e);
                    return;
                }
            }
        }
        self.draft.hotkeys.set(key, new_hk.clone());
        self.cancel_capture();
        self.dirty = true;
        self.error = None;
        self.status = if new_hk.is_empty() {
            "Shortcut cleared.".into()
        } else {
            format!("Shortcut set to {new_hk}.")
        };
    }

    // ---- applying and saving ----------------------------------------------

    /// Apply and save the current draft at once. Called at the end of any
    /// frame in which a control changed a setting.
    fn apply_now(&mut self) {
        // Taking over the Windows Print Screen key only works with the Print Screen
        // region shortcut, so point that shortcut at Print Screen when the switch is on.
        if self.draft.default_screenshot_tool && self.draft.hotkeys.region.trim() != "PrintScreen" {
            self.draft.hotkeys.region = "PrintScreen".into();
        }
        self.draft.sanitize();
        let old = self.applied.clone();
        let theme_changed = old.theme != self.draft.theme;
        let hotkeys_changed = old.hotkeys != self.draft.hotkeys || old.default_screenshot_tool != self.draft.default_screenshot_tool;
        // System-level integration: Windows Print Screen switch + start with Windows.
        let mut sys_error: Option<String> = None;
        if old.default_screenshot_tool != self.draft.default_screenshot_tool {
            let res = if self.draft.default_screenshot_tool {
                set_print_screen_opens_windows_tool(false).and_then(|_| set_autostart(true))
            } else {
                set_print_screen_opens_windows_tool(true).and_then(|_| set_autostart(false))
            };
            if let Err(e) = res {
                sys_error = Some(format!("Windows setting not changed: {e}"));
            }
        }
        {
            let mut sh = app::lock_shared();
            sh.cfg = self.draft.clone();
        }
        match app::save_config_file(&self.draft, &self.paths) {
            Ok(()) => {
                app::apply_config_change(theme_changed, hotkeys_changed);
                self.applied = self.draft.clone();
                self.theme = app::theme();
                dark_titlebar(self.hwnd, self.theme.dark);
                if let Some(e) = sys_error {
                    self.status = String::new();
                    self.error = Some(e.clone());
                    crate::toast::show("Saved with a warning", &e, crate::toast::ToastKind::Warning);
                } else {
                    self.status = if self.draft.default_screenshot_tool {
                        "Saved · RustSnip now handles Print Screen".into()
                    } else {
                        "Saved".into()
                    };
                    self.error = None;
                }
            }
            Err(e) => {
                self.error = Some(format!("Could not save: {e}"));
                crate::toast::show("Not saved", &e, crate::toast::ToastKind::Error);
            }
        }
        self.dirty = false;
    }

    // ---- settings page helpers ---------------------------------------------

    fn group(col_x: f32, col_w: f32, s: f32) -> Group {
        let cap_w = CAPTION_W * s;
        Group { cap_x: col_x, rows_x: col_x + cap_w, right: col_x + col_w }
    }

    fn hint(&self, ui: &mut Ctx, x: f32, y: f32, w: f32, text: &str) {
        let s = ui.s;
        let tc = ui.theme.text_secondary;
        ui.c.text(text, Rect::new(x, y, w, 16.0 * s), 11.5 * s, W_REGULAR, tc, TAlign::Left, TVAlign::Middle, false);
    }

    fn row_rect(&self, g: &Group, y: f32, desc: bool, s: f32) -> Rect {
        Rect::new(g.rows_x, y, (g.right - g.rows_x).max(120.0 * s), (if desc { ROW_H_DESC } else { ROW_H }) * s)
    }

    fn caption(&self, ui: &mut Ctx, g: &Group, y: f32, text: &str) {
        let s = ui.s;
        ui.c.text(
            text,
            Rect::new(g.cap_x, y + 6.0 * s, (g.rows_x - g.cap_x - 12.0 * s).max(0.0), 18.0 * s),
            12.0 * s,
            W_MEDIUM,
            ui.theme.text_secondary,
            TAlign::Left,
            TVAlign::Middle,
            false,
        );
    }

    /// Big page header inside the scrolling column: title and one-line
    /// subtitle. Returns the next y.
    fn page_header(&self, ui: &mut Ctx, col_x: f32, col_w: f32, y: f32, title: &str, subtitle: &str) -> f32 {
        let s = ui.s;
        let th = *ui.theme;
        ui.c.text(title, Rect::new(col_x, y, col_w, 30.0 * s), 23.0 * s, W_SEMIBOLD, th.text, TAlign::Left, TVAlign::Middle, false);
        if !subtitle.is_empty() {
            ui.c.text(subtitle, Rect::new(col_x, y + 30.0 * s, col_w, 18.0 * s), 12.5 * s, W_REGULAR, th.text_secondary, TAlign::Left, TVAlign::Middle, false);
        }
        y + TITLE_BLOCK * s
    }

    fn section_heading(&self, ui: &mut Ctx, x: f32, y: f32, w: f32, text: &str) -> f32 {
        let s = ui.s;
        ui.c.text(text, Rect::new(x, y, w, 24.0 * s), 16.0 * s, W_SEMIBOLD, ui.theme.text, TAlign::Left, TVAlign::Middle, false);
        y + SECTION_HEAD * s
    }

    /// Group separator: gap, hairline across the rows column, gap.
    fn hair_gap(&self, ui: &mut Ctx, g: &Group, y: &mut f32) {
        let s = ui.s;
        *y += GROUP_GAP * s;
        self.hairline(ui, g.rows_x, g.right - g.rows_x, *y);
        *y += HAIR_GAP * s;
    }

    /// Draws a settings row label, records its anchor for the search jump and
    /// paints the flash/hover wash. `hot` marks rows whose whole area clicks.
    #[allow(clippy::too_many_arguments)]
    fn row_text(&mut self, ui: &mut Ctx, g: &Group, r: Rect, key: &'static str, title: &str, desc: &str, label_w: f32, hot: bool) {
        let s = ui.s;
        let th = *ui.theme;
        self.anchors.push((key, r.y + self.scroll));
        let hover = hot && r.contains(ui.input.mouse) && ui.input.scroll_drag.is_none();
        let wash_r = Rect::new(g.rows_x - 10.0 * s, r.y + 1.0 * s, (g.right - g.rows_x) + 20.0 * s, r.h - 2.0 * s);
        if self.flash == Some(key) {
            ui.c.fill_round(wash_r, R_LG * s, th.accent_soft);
        } else if hover {
            let wash = if th.dark { Color::new(1.0, 1.0, 1.0, 0.04) } else { Color::new(0.0, 0.0, 0.0, 0.03) };
            ui.c.fill_round(wash_r, R_LG * s, wash);
        }
        if desc.is_empty() {
            ui.c.text(title, Rect::new(r.x, r.y, label_w, r.h), 14.0 * s, W_MEDIUM, th.text, TAlign::Left, TVAlign::Middle, false);
        } else {
            ui.c.text(title, Rect::new(r.x, r.y + 6.0 * s, label_w, 20.0 * s), 14.0 * s, W_MEDIUM, th.text, TAlign::Left, TVAlign::Middle, false);
            let d = ellipsize(ui.c, desc, 12.0 * s, W_REGULAR, label_w);
            ui.c.label(&d, Rect::new(r.x, r.y + 26.0 * s, label_w, 17.0 * s), 12.0 * s, th.text_secondary);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn toggle_row_setting(&mut self, ui: &mut Ctx, g: &Group, y: &mut f32, key: &'static str, title: &str, desc: &str, value: bool) -> bool {
        let s = ui.s;
        let r = self.row_rect(g, *y, !desc.is_empty(), s);
        let sw = 34.0 * s;
        let sh = 18.0 * s;
        let track = Rect::new(r.right() - 10.0 * s - sw, r.y + (r.h - sh) * 0.5, sw, sh);
        let label_w = (track.x - r.x - 16.0 * s).max(80.0 * s);
        self.row_text(ui, g, r, key, title, desc, label_w, true);
        let hover = r.contains(ui.input.mouse) && ui.input.scroll_drag.is_none();
        let clicked = ui.clicked(r);
        ui.switch_control(track, value, hover, true);
        *y += r.h;
        if clicked { !value } else { value }
    }

    // ---- search and dropdown state -----------------------------------------

    fn search_open(&self) -> bool {
        self.focus == Some(Focus::Search) && !self.search_query.trim().is_empty()
    }

    /// Recompute the cached search results (called only when the query changes).
    fn refresh_search(&mut self) {
        self.search_results.clear();
        self.search_sel = 0;
        let q = self.search_query.trim().to_lowercase();
        if q.is_empty() {
            return;
        }
        let mut hits: Vec<(u8, usize)> = Vec::new();
        for (i, e) in SEARCH.iter().enumerate() {
            let label = e.label.to_lowercase();
            let page = tab_label(e.tab).to_lowercase();
            let group = e.group.to_lowercase();
            let hay = format!("{label} {group} {} {page}", e.keywords);
            if !hay.contains(&q) {
                continue;
            }
            let score = if label.starts_with(&q) {
                0
            } else if label.split(' ').any(|w| w.starts_with(&q)) {
                1
            } else if label.contains(&q) {
                2
            } else if group.contains(&q) || page.contains(&q) {
                3
            } else {
                4
            };
            hits.push((score, i));
        }
        hits.sort_unstable();
        self.search_results.extend(hits.into_iter().take(40).map(|(_, i)| i));
    }

    /// Jump to a search result: switch tab, scroll to its anchor on the next
    /// frame and highlight the row; history results drive the History tab.
    fn activate_search(&mut self, sel: usize) {
        let Some(&ei) = self.search_results.get(sel) else { return };
        let e = &SEARCH[ei];
        let (tab, action) = (e.tab, e.action);
        self.focus = None;
        self.search_query.clear();
        self.search_results.clear();
        self.search_sel = 0;
        self.search_panel = Rect::new(0.0, 0.0, 0.0, 0.0);
        match action {
            SearchDo::Goto(key) => {
                self.switch_tab(tab);
                self.scroll = 0.0;
                self.goto = Some(key);
                self.flash = Some(key);
            }
            SearchDo::HistorySearch => {
                self.switch_tab(Tab::History);
                self.focus = Some(Focus::HistSearch);
            }
            SearchDo::HistoryGrid => {
                self.switch_tab(Tab::History);
                self.hist_view_list = false;
                self.hist_scroll = 0.0;
                self.flash = None;
            }
            SearchDo::HistoryList => {
                self.switch_tab(Tab::History);
                self.hist_view_list = true;
                self.hist_scroll = 0.0;
                self.flash = None;
            }
            SearchDo::OpenCaptures => {
                self.switch_tab(Tab::History);
                self.hist.act_open_folder();
                self.flash = None;
            }
        }
    }

    /// Shared tab switch: commits the focused field, cancels hotkey capture,
    /// resets scroll and any search state, reloads History on demand.
    fn switch_tab(&mut self, t: Tab) {
        self.commit_focus();
        self.cancel_capture();
        self.tab = t;
        self.scroll = 0.0;
        self.hist_scroll = 0.0;
        self.focus = None;
        self.goto = None;
        self.flash = None;
        self.search_query.clear();
        self.search_results.clear();
        self.search_sel = 0;
        self.search_panel = Rect::new(0.0, 0.0, 0.0, 0.0);
        if t == Tab::History {
            self.hist.reload();
        }
    }

    /// Floating results panel under the search box. Drawn above the page; the
    /// click that lands here was captured before the page saw it.
    fn draw_search_panel(&mut self, ui: &mut Ctx) {
        let s = ui.s;
        let th = *ui.theme;
        let (cw, ch) = ui.c.size();
        let search_rect = self.search_rect;
        let w = (search_rect.w + 16.0 * s).min(cw - 24.0 * s);
        let x = (search_rect.center().x - w * 0.5).clamp(12.0 * s, (cw - w - 12.0 * s).max(12.0 * s));
        let y = search_rect.bottom() + 6.0 * s;
        let pad = 5.0 * s;
        let item_h = 34.0 * s;
        let total = self.search_results.len();
        let shown = total.min(8);
        let more = total > shown;
        let empty = total == 0;
        let h = if empty { 44.0 * s } else { pad * 2.0 + shown as f32 * item_h + if more { 22.0 * s } else { 0.0 } };
        let rect = Rect::new(x, y, w, h.min((ch - y - 8.0 * s).max(40.0 * s)));
        ui.c.drop_shadow(rect, R_LG * s, 12.0 * s, 0.45);
        ui.c.fill_round(rect, R_LG * s, th.surface);
        ui.c.stroke_round(rect.inset(0.5), (R_LG - 0.5) * s, th.border_strong, 1.0);
        if empty {
            ui.c.text(
                "No settings match.",
                Rect::new(rect.x + 14.0 * s, rect.y, rect.w - 28.0 * s, rect.h),
                12.5 * s,
                W_REGULAR,
                th.text_secondary,
                TAlign::Left,
                TVAlign::Middle,
                false,
            );
            self.search_panel = rect;
            return;
        }
        let mut iy = rect.y + pad;
        let mouse = ui.input.mouse;
        for i in 0..shown {
            let ei = self.search_results[i];
            let e = &SEARCH[ei];
            let r = Rect::new(rect.x + pad, iy, rect.w - pad * 2.0, item_h);
            let hovered = r.contains(mouse);
            if hovered {
                self.search_sel = i;
            }
            let selected = i == self.search_sel;
            if selected || hovered {
                ui.c.fill_round(r, R_MD * s, th.surface_hover);
            }
            let isz = 15.0 * s;
            let ic = if selected { th.accent } else { th.text_secondary };
            draw_icon(ui.c, tab_icon(e.tab), Rect::new(r.x + 8.0 * s, r.y + (item_h - isz) * 0.5, isz, isz), ic, 1.0);
            let page_lbl = tab_label(e.tab);
            let (pw, _) = ui.c.measure_text(page_lbl, 11.0 * s, W_REGULAR);
            let cap_w = pw + 10.0 * s;
            let lx = r.x + 8.0 * s + isz + 9.0 * s;
            let label_w = (r.right() - 8.0 * s - cap_w - lx).max(40.0 * s);
            let lbl = ellipsize(ui.c, e.label, 12.5 * s, W_MEDIUM, label_w);
            ui.c.text(&lbl, Rect::new(lx, r.y, label_w, item_h), 12.5 * s, W_MEDIUM, th.text, TAlign::Left, TVAlign::Middle, false);
            ui.c.right_text(page_lbl, Rect::new(r.right() - 10.0 * s - cap_w, r.y, cap_w, item_h), 11.0 * s, W_REGULAR, th.text_secondary);
            if ui.clicked(r) {
                self.search_panel = rect;
                self.activate_search(i);
                return;
            }
            iy += item_h;
        }
        if more {
            let fr = Rect::new(rect.x + 14.0 * s, iy, rect.w - 28.0 * s, 22.0 * s);
            ui.c.text(
                &format!("{} more · type more to narrow the list", total - shown),
                fr,
                11.0 * s,
                W_REGULAR,
                th.text_secondary,
                TAlign::Left,
                TVAlign::Middle,
                false,
            );
        }
        if rect.contains(mouse) {
            ui.input.cursor = CursorKind::Arrow;
        }
        self.search_panel = rect;
    }

    // ---- page heights --------------------------------------------------------

    fn tab_height(&self, tab: Tab, s: f32) -> f32 {
        match tab {
            Tab::History => 560.0 * s,
            Tab::Capture => {
                let mut h = TITLE_BLOCK;
                h += ROW_H; // format
                if self.draft.image_format != ImageFormat::Png {
                    h += ROW_H; // quality
                }
                h += ROW_H_DESC * 2.0; // folder, file name
                h += GROUP_GAP + HAIR_GAP;
                h += ROW_H_DESC * 3.0; // after capture toggles
                h += GROUP_GAP + HAIR_GAP;
                h += ROW_H_DESC * 4.0; // overlay rows
                h += 14.0;
                h * s
            }
            Tab::Video => {
                let mut h = TITLE_BLOCK;
                h += ROW_H_DESC * 3.0; // frame rate, quality, countdown
                h += ROW_H_DESC * 3.0; // audio, microphone, encoder
                h += GROUP_GAP + HAIR_GAP;
                h += ROW_H_DESC * 2.0; // gif frame rate, max duration
                h += 14.0;
                h * s
            }
            Tab::Appearance => (TITLE_BLOCK + 112.0 + 30.0 + 4.0 + 22.0) * s,
            Tab::Shortcuts => {
                let fails = app::hotkey_status().failures.len().min(4) as f32;
                let mut h = TITLE_BLOCK + 104.0 + GROUP_GAP + HAIR_GAP + 22.0 + fails * 18.0 + if fails > 0.0 { 4.0 } else { 0.0 };
                h += 11.0 * 40.0 + 6.0 + 44.0 + 12.0;
                h * s
            }
            Tab::About => {
                let h = TITLE_BLOCK + SECTION_HEAD + 76.0 + GROUP_GAP + HAIR_GAP + 74.0 + GROUP_GAP + HAIR_GAP + ROW_H_DESC + ROW_H * 3.0 + 14.0;
                h * s
            }
        }
    }

    // ---- History (file-manager style) -------------------------------------

    /// Draw one record thumbnail (cover-cropped and rounded) inside `rect`.
    fn draw_thumb(&mut self, ui: &mut Ctx, rec: &crate::db::CaptureRecord, rect: Rect, radius: f32, border: Color, border_w: f32) {
        let s = ui.s;
        let th = *ui.theme;
        ui.c.fill_round(rect, radius, th.surface);
        self.hist.ensure_thumb(rec.id);
        let key = KEY_THUMB_BASE + rec.id as u64;
        let mut drew = false;
        if let Some(Some(img)) = self.hist.thumbs.get(&rec.id) {
            if ui.c.ensure_rgba(key, img) {
                let (iw, ih) = (img.width() as f32, img.height() as f32);
                if iw > 0.0 && ih > 0.0 {
                    let da = rect.w / rect.h.max(1.0);
                    let ia = iw / ih;
                    let src = if ia > da {
                        let sw = ih * da;
                        Rect::new((iw - sw) * 0.5, 0.0, sw, ih)
                    } else {
                        let sh = iw / da;
                        Rect::new(0.0, (ih - sh) * 0.5, iw, sh)
                    };
                    let clip_r = (radius - border_w).max(0.0);
                    if ui.c.push_round_clip(rect.inset(border_w), clip_r) {
                        ui.c.draw_image(key, rect, Some(src), 1.0, true);
                        ui.c.pop_polygon_clip();
                    } else {
                        ui.c.draw_image(key, rect, Some(src), 1.0, true);
                    }
                    drew = true;
                }
            }
        }
        if !drew {
            let icon = kind_icon(&rec.kind);
            let isz = (rect.w.min(rect.h) * 0.32).clamp(16.0 * s, 36.0 * s);
            draw_icon(
                ui.c,
                icon,
                Rect::new(rect.center().x - isz * 0.5, rect.center().y - isz * 0.5, isz, isz),
                th.text_disabled,
                1.0,
            );
        }
        if border_w > 0.0 {
            ui.c.stroke_round(rect.inset(border_w * 0.5), (radius - border_w * 0.5).max(1.0), border, border_w);
        }
    }

    /// File-manager style history: toolbar, selection action bar and a grid of
    /// thumbnails (or a compact list).
    fn draw_history(&mut self, ui: &mut Ctx, view: Rect) {
        let s = ui.s;
        let th = *ui.theme;
        let x = view.x;
        let w = view.w;
        let click_pt = ui.input.click.or(ui.input.dbl_click);

        if let Some(k) = self.hist.drop_key.take() {
            ui.c.drop_image(k);
        }

        // ---- toolbar ---------------------------------------------------------
        let bar_y = view.y;
        let bar_h = H_CTL * s;
        let open_w = 108.0 * s;
        let open_r = Rect::new(x + w - open_w, bar_y, open_w, bar_h);
        let refresh_r = Rect::new(open_r.x - 6.0 * s - bar_h, bar_y, bar_h, bar_h);
        let toggle_w = 60.0 * s;
        let toggle_r = Rect::new(refresh_r.x - 8.0 * s - toggle_w, bar_y, toggle_w, bar_h);

        let search_r = Rect::new(x, bar_y, 208.0 * s, bar_h);
        let sf = Focus::HistSearch;
        let focused = self.focus.as_ref() == Some(&sf);
        let stxt = self.hist.search.clone();
        if ui.text_input(search_r, &stxt, focused, "Search captures…", true) {
            self.set_focus(sf);
        }
        let filters = Filter::ALL;
        let sel_idx = filters.iter().position(|f| *f == self.hist.filter).unwrap_or(0);
        let seg_x = search_r.right() + 10.0 * s;
        let seg_w = (toggle_r.x - 12.0 * s - seg_x).clamp(216.0 * s, 272.0 * s);
        let seg_r = Rect::new(seg_x, bar_y, seg_w, bar_h);
        if let Some(i) = ui.segmented(seg_r, &["All", "Images", "Videos", "GIFs"], sel_idx) {
            self.hist.filter = filters[i];
            self.hist.selected = None;
            self.hist.confirm_delete = None;
            self.hist_scroll = 0.0;
            self.hist.reload();
        }

        // Grid / list toggle.
        ui.c.fill_round(toggle_r, R_LG * s, th.bg_alt);
        ui.c.stroke_round(toggle_r.inset(0.5), (R_LG - 0.5) * s, th.border, 1.0);
        let half_w = (toggle_w - 4.0 * s) * 0.5;
        for (i, (icon, tip)) in [(Icon::LayoutGrid, "Grid view"), (Icon::Step, "List view")].into_iter().enumerate() {
            let r = Rect::new(toggle_r.x + 2.0 * s + i as f32 * half_w, toggle_r.y + 2.0 * s, half_w, bar_h - 4.0 * s);
            let active = (i == 1) == self.hist_view_list;
            if active {
                ui.c.fill_round(r, R_MD * s, th.surface);
                if !th.dark {
                    ui.c.stroke_round(r.inset(0.5), (R_MD - 0.5) * s, th.border_strong, 1.0);
                }
            } else if ui.hover(r) {
                ui.c.fill_round(r, R_MD * s, th.surface_hover);
            }
            let isz = 15.0 * s;
            draw_icon(
                ui.c,
                icon,
                Rect::new(r.center().x - isz * 0.5, r.center().y - isz * 0.5, isz, isz),
                if active { th.accent } else { th.text_secondary },
                1.0,
            );
            if ui.clicked(r) && !active {
                self.hist_view_list = i == 1;
                self.hist_scroll = 0.0;
            }
            ui.set_tooltip(r, tip);
        }
        if ui.icon_button(refresh_r, Icon::RefreshCw, "Refresh", false, true, IconButtonKind::Standard) {
            self.hist.reload();
        }
        if ui.button(open_r, "Open folder", ButtonKind::Secondary, true) {
            self.hist.act_open_folder();
        }

        // ---- selection action bar -------------------------------------------
        let visible = self.hist.filtered_indices();
        let act_y = bar_y + bar_h + 10.0 * s;
        let act_h = 40.0 * s;
        let mut select_id: Option<i64> = None;
        let mut open_id: Option<i64> = None;
        if let Some(rec) = self.hist.selected_record().cloned() {
            let confirming = self.hist.confirm_delete == Some(rec.id);
            let bh = 28.0 * s;
            let by = act_y + (act_h - bh) * 0.5;
            let mut btns: Vec<(Icon, &str, CompactKind)> = Vec::new();
            btns.push((Icon::Trash, if confirming { "Confirm" } else { "Delete" }, CompactKind::DangerGhost));
            if rec.kind == "image" {
                btns.push((Icon::Ocr, "OCR", CompactKind::Ghost));
            }
            btns.push((Icon::Folder, "Reveal", CompactKind::Ghost));
            btns.push((Icon::Download, "Save as…", CompactKind::Ghost));
            btns.push((Icon::Copy, "Copy", CompactKind::Ghost));
            btns.push((Icon::Open, "Open", CompactKind::Primary));
            let mut rx = x + w;
            let mut rects: Vec<Rect> = Vec::with_capacity(btns.len());
            for (_, label, _) in &btns {
                let bw = compact_btn_w(ui.c, s, label);
                rx -= bw;
                rects.push(Rect::new(rx, by, bw, bh));
                rx -= 4.0 * s;
            }
            let text_w = (rx - x).max(60.0 * s);
            let name = file_name_of(&rec.path);
            let name_s = ellipsize(ui.c, &name, 13.0 * s, W_MEDIUM, text_w);
            ui.c.text(&name_s, Rect::new(x, act_y + 2.0 * s, text_w, 20.0 * s), 13.0 * s, W_MEDIUM, th.text, TAlign::Left, TVAlign::Middle, false);
            let kind_lbl = match rec.kind.as_str() {
                "video" => "Video",
                "gif" => "GIF",
                _ => "Image",
            };
            let meta = format!(
                "{kind_lbl} · {}×{} · {} · {}",
                rec.width,
                rec.height,
                crate::util::format_bytes(rec.bytes),
                format_date(rec.created_at)
            );
            let meta_s = ellipsize(ui.c, &meta, 11.5 * s, W_REGULAR, text_w);
            ui.c.label(&meta_s, Rect::new(x, act_y + 22.0 * s, text_w, 17.0 * s), 11.5 * s, th.text_secondary);
            for ((icon, label, kind), r) in btns.iter().zip(rects.iter()) {
                if compact_btn(ui, *r, *icon, label, *kind, true) {
                    match *label {
                        "Open" => self.hist.act_open_file(),
                        "Copy" => self.hist.act_copy(),
                        "Save as…" => self.hist.act_save_as(self.hwnd),
                        "Reveal" => self.hist.act_reveal(),
                        "OCR" => self.hist.act_ocr(),
                        _ => self.hist.act_delete(),
                    }
                }
            }
        } else if !visible.is_empty() {
            ui.c.label(
                "Select a capture to copy, save, or open it.",
                Rect::new(x, act_y, w, act_h),
                12.0 * s,
                th.text_secondary,
            );
        }

        // ---- body: grid or list ---------------------------------------------
        let body_y = act_y + act_h + 8.0 * s;
        let body = Rect::new(x, body_y, w, (view.bottom() - body_y).max(80.0 * s));
        if visible.is_empty() {
            let (icon, title, sub) = if self.hist.error.is_some() {
                (Icon::Warning, "Could not read the history database.", "")
            } else if !self.hist.search.trim().is_empty() {
                (Icon::Search, "No matches.", "Try a different search.")
            } else if self.hist.total == 0 {
                (Icon::History, "No captures yet", "Press Print Screen to start.")
            } else {
                (Icon::History, "Nothing in this filter.", "")
            };
            let cy = body.y + body.h * 0.40;
            let isz = 34.0 * s;
            draw_icon(ui.c, icon, Rect::new(body.center().x - isz * 0.5, cy - isz - 12.0 * s, isz, isz), th.text_disabled, 1.0);
            ui.c.center_text(title, Rect::new(body.x + 20.0 * s, cy + 4.0 * s, body.w - 40.0 * s, 24.0 * s), 14.0 * s, W_MEDIUM, th.text_secondary);
            if !sub.is_empty() {
                ui.c.center_text(sub, Rect::new(body.x + 20.0 * s, cy + 28.0 * s, body.w - 40.0 * s, 20.0 * s), 12.0 * s, W_REGULAR, th.text_disabled);
            }
            if self.hist.error.is_some() {
                let bw = compact_btn_w(ui.c, s, "Open folder");
                let br = Rect::new(body.center().x - bw * 0.5, cy + 58.0 * s, bw, 30.0 * s);
                if compact_btn(ui, br, Icon::Folder, "Open folder", CompactKind::Ghost, true) {
                    self.hist.act_open_folder();
                }
            }
        } else if self.hist_view_list {
            let (sel, opn) = self.draw_history_list(ui, body, &visible);
            select_id = sel;
            open_id = opn;
        } else {
            let (sel, opn) = self.draw_history_grid(ui, body, &visible);
            select_id = sel;
            open_id = opn;
        }
        if let Some(id) = select_id {
            self.hist.select(id);
        }
        if let Some(id) = open_id {
            self.hist.select(id);
            self.hist.act_open_file();
        }

        // Any click outside the search box drops its focus.
        if self.focus == Some(Focus::HistSearch) {
            if let Some(p) = click_pt {
                if !search_r.contains(p) {
                    self.focus = None;
                }
            }
        }
    }

    /// Thumbnail grid (file-manager look). Returns (selected id, open id).
    fn draw_history_grid(&mut self, ui: &mut Ctx, body: Rect, visible: &[usize]) -> (Option<i64>, Option<i64>) {
        let s = ui.s;
        let th = *ui.theme;
        let mut select_id: Option<i64> = None;
        let mut open_id: Option<i64> = None;
        let gap = 12.0 * s;
        let min_w = 176.0 * s;
        let area = Rect::new(body.x, body.y, body.w - 10.0 * s, body.h);
        let cols = (((area.w + gap) / (min_w + gap)).floor() as usize).max(1);
        let tile_w = ((area.w - gap * (cols as f32 - 1.0)) / cols as f32).max(60.0 * s);
        let thumb_h = tile_w * 0.625;
        let cap_h = 58.0 * s;
        let tile_h = thumb_h + cap_h;
        let pad = 6.0 * s;
        let row_gap = 12.0 * s;
        let rows = visible.len().div_ceil(cols);
        let content_h = pad * 2.0 + rows as f32 * tile_h + rows.saturating_sub(1) as f32 * row_gap;
        let view = Rect::new(body.x, body.y, body.w, body.h);
        ui.scroll_region(view, &mut self.hist_scroll, content_h.max(body.h));
        let hover_wash = if th.dark { Color::new(1.0, 1.0, 1.0, 0.045) } else { Color::new(0.0, 0.0, 0.0, 0.035) };
        ui.c.push_clip(Rect::new(body.x, body.y, body.w - 12.0 * s, body.h));
        for (vi, &ri) in visible.iter().enumerate() {
            let col = vi % cols;
            let row = vi / cols;
            let tile = Rect::new(
                area.x + col as f32 * (tile_w + gap),
                body.y + pad + row as f32 * (tile_h + row_gap) - self.hist_scroll,
                tile_w,
                tile_h,
            );
            if tile.bottom() < body.y - 8.0 * s || tile.y > body.bottom() + 8.0 * s {
                continue;
            }
            let rec = self.hist.records[ri].clone();
            let outer = Rect::new(tile.x - 6.0 * s, tile.y - 6.0 * s, tile.w + 12.0 * s, tile.h + 12.0 * s);
            let hit = outer.intersect(&Rect::new(body.x, body.y, body.w, body.h));
            if hit.w <= 1.0 || hit.h <= 1.0 {
                continue;
            }
            let selected = self.hist.selected == Some(rec.id);
            let hover = hit.contains(ui.input.mouse) && ui.input.scroll_drag.is_none();
            if selected {
                ui.c.fill_round(outer, R_LG * s, th.surface);
            } else if hover {
                ui.c.fill_round(outer, R_LG * s, hover_wash);
            }
            let thumb = Rect::new(tile.x, tile.y, tile.w, thumb_h);
            let border = if selected { th.accent } else if hover { th.border_strong } else { th.border };
            self.draw_thumb(ui, &rec, thumb, R_SM * s, border, if selected { 2.0 } else { 1.0 });
            if selected {
                // RustSnip signature: small capture brackets on the corners of the selected tile.
                draw_brackets(ui.c, outer, th.accent, 6.0 * s, 2.0 * s);
            }
            if let Some(badge) = crate::history::kind_badge(&rec.kind) {
                let bs = 9.5 * s;
                let (tw, _) = ui.c.measure_text(badge, bs, W_SEMIBOLD);
                let br = Rect::new(thumb.x + 6.0 * s, thumb.bottom() - 6.0 * s - 16.0 * s, tw + 10.0 * s, 16.0 * s);
                ui.c.fill_round(br, R_SM * s, Color::new(0.0, 0.0, 0.0, 0.66));
                ui.c.center_text(badge, br, bs, W_SEMIBOLD, Color::new(1.0, 1.0, 1.0, 1.0));
            }
            let cap_w = tile.w - 4.0 * s;
            let name = file_name_of(&rec.path);
            let name_s = ellipsize(ui.c, &name, 12.0 * s, W_MEDIUM, cap_w);
            ui.c.text(&name_s, Rect::new(tile.x + 2.0 * s, thumb.bottom() + 7.0 * s, cap_w, 18.0 * s), 12.0 * s, W_MEDIUM, th.text, TAlign::Left, TVAlign::Middle, false);
            let m1 = format!("{}×{} · {}", rec.width, rec.height, crate::util::format_bytes(rec.bytes));
            ui.c.label(&m1, Rect::new(tile.x + 2.0 * s, thumb.bottom() + 25.0 * s, cap_w, 14.0 * s), 11.0 * s, th.text_secondary);
            ui.c.label(&format_date(rec.created_at), Rect::new(tile.x + 2.0 * s, thumb.bottom() + 39.0 * s, cap_w, 14.0 * s), 11.0 * s, th.text_secondary);
            if ui.double_clicked(hit) {
                ui.clicked(hit);
                select_id = Some(rec.id);
                open_id = Some(rec.id);
            } else if ui.clicked(hit) {
                select_id = Some(rec.id);
            }
        }
        ui.c.pop_clip();
        (select_id, open_id)
    }

    /// Compact list view. Returns (selected id, open id).
    fn draw_history_list(&mut self, ui: &mut Ctx, body: Rect, visible: &[usize]) -> (Option<i64>, Option<i64>) {
        let s = ui.s;
        let th = *ui.theme;
        let mut select_id: Option<i64> = None;
        let mut open_id: Option<i64> = None;
        let row_h = 50.0 * s;
        let pad = 2.0 * s;
        let content_h = pad * 2.0 + visible.len() as f32 * row_h;
        let view = Rect::new(body.x, body.y, body.w, body.h);
        ui.scroll_region(view, &mut self.hist_scroll, content_h.max(body.h));
        let hover_wash = if th.dark { Color::new(1.0, 1.0, 1.0, 0.045) } else { Color::new(0.0, 0.0, 0.0, 0.035) };
        ui.c.push_clip(Rect::new(body.x, body.y, body.w - 12.0 * s, body.h));
        for (vi, &ri) in visible.iter().enumerate() {
            let row = Rect::new(body.x, body.y + pad + vi as f32 * row_h - self.hist_scroll, body.w - 14.0 * s, row_h - 4.0 * s);
            if row.bottom() < body.y || row.y > body.bottom() {
                continue;
            }
            let rec = self.hist.records[ri].clone();
            let clipped = row.intersect(&Rect::new(body.x, body.y, body.w, body.h));
            if clipped.w <= 1.0 || clipped.h <= 1.0 {
                continue;
            }
            let selected = self.hist.selected == Some(rec.id);
            let hover = clipped.contains(ui.input.mouse) && ui.input.scroll_drag.is_none();
            if selected {
                ui.c.fill_round(row, R_MD * s, th.surface);
            } else if hover {
                ui.c.fill_round(row, R_MD * s, hover_wash);
            }
            let thumb = Rect::new(row.x + 8.0 * s, row.y + (row.h - 36.0 * s) * 0.5, 56.0 * s, 36.0 * s);
            let border = if selected { th.accent } else { th.border };
            self.draw_thumb(ui, &rec, thumb, R_SM * s, border, if selected { 1.5 } else { 1.0 });
            let isz = 16.0 * s;
            let text_x = thumb.right() + 12.0 * s;
            let text_w = (row.right() - 12.0 * s - isz - 8.0 * s - text_x).max(80.0 * s);
            let name = file_name_of(&rec.path);
            let name_s = ellipsize(ui.c, &name, 12.5 * s, W_MEDIUM, text_w);
            ui.c.text(&name_s, Rect::new(text_x, row.y + 4.0 * s, text_w, 20.0 * s), 12.5 * s, W_MEDIUM, th.text, TAlign::Left, TVAlign::Middle, false);
            let kind_lbl = match rec.kind.as_str() {
                "video" => "Video",
                "gif" => "GIF",
                _ => "Image",
            };
            let meta = format!(
                "{kind_lbl} · {}×{} · {} · {}",
                rec.width,
                rec.height,
                crate::util::format_bytes(rec.bytes),
                format_date(rec.created_at)
            );
            let meta_s = ellipsize(ui.c, &meta, 11.0 * s, W_REGULAR, text_w);
            ui.c.label(&meta_s, Rect::new(text_x, row.y + 24.0 * s, text_w, 18.0 * s), 11.0 * s, th.text_secondary);
            let icon = kind_icon(&rec.kind);
            draw_icon(ui.c, icon, Rect::new(row.right() - 12.0 * s - isz, row.y + (row.h - isz) * 0.5, isz, isz), th.text_disabled, 1.0);
            if ui.double_clicked(clipped) {
                ui.clicked(clipped);
                select_id = Some(rec.id);
                open_id = Some(rec.id);
            } else if ui.clicked(clipped) {
                select_id = Some(rec.id);
            }
        }
        ui.c.pop_clip();
        (select_id, open_id)
    }

    // ---- flat page helpers ---------------------------------------------------

    /// Soft hairline used under section titles and list separators.
    fn hairline(&self, ui: &mut Ctx, x: f32, w: f32, y: f32) {
        let b = ui.theme.border;
        ui.c.fill_rect(Rect::new(x, y, w, 1.0), Color { a: (b.a * 0.7).max(0.05), ..b });
    }

    /// Neutral hover wash for flat list rows.
    fn row_wash(&self, ui: &Ctx) -> Color {
        if ui.theme.dark {
            Color::new(1.0, 1.0, 1.0, 0.045)
        } else {
            Color::new(0.0, 0.0, 0.0, 0.035)
        }
    }

    /// Row label on the left: 14 px title plus an optional 12 px helper line.
    fn field_label(&self, ui: &mut Ctx, x: f32, y: f32, w: f32, title: &str, helper: &str) {
        let s = ui.s;
        let th = *ui.theme;
        if helper.is_empty() {
            ui.c.text(title, Rect::new(x, y, w, 36.0 * s), 14.0 * s, W_MEDIUM, th.text, TAlign::Left, TVAlign::Middle, false);
        } else {
            ui.c.text(title, Rect::new(x, y, w, 20.0 * s), 14.0 * s, W_MEDIUM, th.text, TAlign::Left, TVAlign::Middle, false);
            ui.c.text(helper, Rect::new(x, y + 20.0 * s, w, 16.0 * s), 12.0 * s, W_REGULAR, th.text_secondary, TAlign::Left, TVAlign::Middle, false);
        }
    }

    /// Small field caption shown above an input in the two-column editors.
    fn form_label(&self, ui: &mut Ctx, x: f32, y: f32, w: f32, text: &str) {
        let s = ui.s;
        ui.c.text(text, Rect::new(x, y, w, 16.0 * s), 12.0 * s, W_MEDIUM, ui.theme.text_secondary, TAlign::Left, TVAlign::Middle, false);
    }

    fn hotkey_help(key: &str) -> &'static str {
        match key {
            "region" => "Drag a rectangle to capture.",
            "window" => "Click a window to capture it.",
            "fullscreen" => "Capture the whole screen at once.",
            "last_region" => "Repeat the last selected area.",
            "scrolling" => "Scroll to capture a long page.",
            "record_mp4" => "Record a window, monitor or region as MP4 video.",
            "record_gif" => "Record a window, monitor or region as an animated GIF.",
            "color_picker" => "Pick a color from the screen.",
            "ocr" => "Read text from a selected area.",
            "qr_scan" => "Read a QR code from the screen.",
            "history" => "Open the History tab.",
            _ => "",
        }
    }

    // ---- Capture -------------------------------------------------------------

    fn draw_capture(&mut self, ui: &mut Ctx, view: Rect, col_x: f32, col_w: f32) {
        let s = ui.s;
        let th = *ui.theme;
        let g = Self::group(col_x, col_w, s);
        let mut y = view.y - self.scroll + 4.0 * s;

        y = self.page_header(ui, col_x, col_w, y, "Capture", "Screenshots: file, format and overlay.");
        self.caption(ui, &g, y, "Files");

        // Format: segmented control, right aligned.
        let ctl_w = 228.0 * s;
        let r = self.row_rect(&g, y, false, s);
        let seg = Rect::new(r.right() - 10.0 * s - ctl_w, r.y + (r.h - H_CTL * s) * 0.5, ctl_w, H_CTL * s);
        self.row_text(ui, &g, r, "capture.format", "Format", "", (seg.x - r.x - 16.0 * s).max(80.0 * s), false);
        let fmts = [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::Webp];
        let fsel = fmts.iter().position(|f| *f == self.draft.image_format).unwrap_or(0);
        if let Some(i) = ui.segmented(seg, &["PNG", "JPEG", "WebP"], fsel) {
            self.draft.image_format = fmts[i];
            self.dirty = true;
        }
        y += r.h;

        // Quality: only for lossy formats.
        if self.draft.image_format != ImageFormat::Png {
            let r = self.row_rect(&g, y, false, s);
            let sw = 210.0 * s;
            let val_w = 48.0 * s;
            let val_r = Rect::new(r.right() - 10.0 * s - val_w, r.y, val_w, r.h);
            let sl_r = Rect::new(val_r.x - 4.0 * s - sw, r.y + (r.h - H_CTL * s) * 0.5, sw, H_CTL * s);
            self.row_text(ui, &g, r, "capture.quality", "Quality", "", (sl_r.x - r.x - 16.0 * s).max(80.0 * s), false);
            let mut qv = self.draft.image_quality as f32;
            if ui.slider(sl_r, &mut qv, 10.0, 100.0, true) {
                self.draft.image_quality = qv.round().clamp(1.0, 100.0) as u8;
                self.dirty = true;
            }
            ui.c.right_text(&format!("{}%", self.draft.image_quality), val_r, 13.0 * s, W_MEDIUM, th.text_secondary);
            y += r.h;
        }

        // Folder: text input plus the Default reset button.
        let r = self.row_rect(&g, y, true, s);
        let btn_w = 76.0 * s;
        let inp_w = 292.0 * s;
        let btn_r = Rect::new(r.right() - 10.0 * s - btn_w, r.y + (r.h - H_CTL * s) * 0.5, btn_w, H_CTL * s);
        let inp_r = Rect::new(btn_r.x - 8.0 * s - inp_w, btn_r.y, inp_w, H_CTL * s);
        self.row_text(ui, &g, r, "capture.folder", "Folder", "Where captures are saved.", (inp_r.x - r.x - 16.0 * s).max(80.0 * s), false);
        self.text_field(ui, inp_r, Focus::SaveDir, "Default captures folder");
        if ui.button(btn_r, "Default", ButtonKind::Secondary, !self.draft.save_dir.trim().is_empty()) {
            self.draft.save_dir.clear();
            self.dirty = true;
            if self.focus == Some(Focus::SaveDir) {
                self.focus = None;
            }
        }
        y += r.h;

        // File name pattern.
        let r = self.row_rect(&g, y, true, s);
        let inp_w = 340.0 * s;
        let inp_r = Rect::new(r.right() - 10.0 * s - inp_w, r.y + (r.h - H_CTL * s) * 0.5, inp_w, H_CTL * s);
        self.row_text(ui, &g, r, "capture.filename", "File name", "Tokens: {yyyy} {MM} {dd} {HH} {mm} {ss}", (inp_r.x - r.x - 16.0 * s).max(80.0 * s), false);
        self.text_field(ui, inp_r, Focus::FilePattern, "RustSnip_{yyyy}-{MM}-{dd}_{HH}-{mm}-{ss}");
        y += r.h;

        self.hair_gap(ui, &g, &mut y);
        self.caption(ui, &g, y, "After capture");
        let nv = self.toggle_row_setting(ui, &g, &mut y, "capture.autosave", "Save a file after capture", "Off: Enter copies the image. On: it also saves a file.", self.draft.auto_save_after_copy);
        if nv != self.draft.auto_save_after_copy {
            self.draft.auto_save_after_copy = nv;
            self.dirty = true;
        }
        let nv = self.toggle_row_setting(ui, &g, &mut y, "capture.autocopy", "Copy the image after saving", "Also copy the image when you save with Ctrl+S.", self.draft.auto_copy_after_save);
        if nv != self.draft.auto_copy_after_save {
            self.draft.auto_copy_after_save = nv;
            self.dirty = true;
        }
        let nv = self.toggle_row_setting(ui, &g, &mut y, "capture.notifications", "Show notifications", "A small message when a capture finishes.", self.draft.show_notifications);
        if nv != self.draft.show_notifications {
            self.draft.show_notifications = nv;
            self.dirty = true;
        }

        self.hair_gap(ui, &g, &mut y);
        self.caption(ui, &g, y, "Overlay");

        // Capture delay.
        let r = self.row_rect(&g, y, true, s);
        let inp_r = Rect::new(r.right() - 10.0 * s - 80.0 * s, r.y + (r.h - H_CTL * s) * 0.5, 80.0 * s, H_CTL * s);
        self.row_text(ui, &g, r, "capture.delay", "Capture delay", "Milliseconds before a delayed capture. 0 is instant.", (inp_r.x - r.x - 16.0 * s).max(80.0 * s), false);
        self.text_field(ui, inp_r, Focus::Delay, "0");
        ui.c.text("ms", Rect::new(inp_r.right() + 8.0 * s, r.y, 40.0 * s, r.h), 12.5 * s, W_REGULAR, th.text_secondary, TAlign::Left, TVAlign::Middle, false);
        y += r.h;

        // Dimming slider.
        let r = self.row_rect(&g, y, true, s);
        let sw = 210.0 * s;
        let val_w = 48.0 * s;
        let val_r = Rect::new(r.right() - 10.0 * s - val_w, r.y, val_w, r.h);
        let sl_r = Rect::new(val_r.x - 4.0 * s - sw, r.y + (r.h - H_CTL * s) * 0.5, sw, H_CTL * s);
        self.row_text(ui, &g, r, "capture.dimming", "Dimming", "Darkens the screen behind the selection.", (sl_r.x - r.x - 16.0 * s).max(80.0 * s), false);
        let mut dv = self.draft.overlay_dim;
        if ui.slider(sl_r, &mut dv, 0.0, 0.85, true) {
            self.draft.overlay_dim = dv.clamp(0.0, 0.85);
            self.dirty = true;
        }
        ui.c.right_text(&format!("{:.0}%", self.draft.overlay_dim * 100.0), val_r, 13.0 * s, W_MEDIUM, th.text_secondary);
        y += r.h;

        let nv = self.toggle_row_setting(ui, &g, &mut y, "capture.loupe", "Pixel loupe", "Magnifier with a color readout near the cursor.", self.draft.overlay_magnifier);
        if nv != self.draft.overlay_magnifier {
            self.draft.overlay_magnifier = nv;
            self.dirty = true;
        }
        let nv = self.toggle_row_setting(ui, &g, &mut y, "capture.hints", "Shortcut hints", "Show keys and mode hints in the overlay.", self.draft.overlay_hints);
        if nv != self.draft.overlay_hints {
            self.draft.overlay_hints = nv;
            self.dirty = true;
        }
        let _ = y;
    }

    // ---- Video ---------------------------------------------------------------

    fn draw_video(&mut self, ui: &mut Ctx, view: Rect, col_x: f32, col_w: f32) {
        let s = ui.s;
        let th = *ui.theme;
        let g = Self::group(col_x, col_w, s);
        let mut y = view.y - self.scroll + 4.0 * s;

        y = self.page_header(ui, col_x, col_w, y, "Video", "MP4 video and GIF defaults.");
        self.caption(ui, &g, y, "MP4 video");

        // Frame rate.
        let r = self.row_rect(&g, y, true, s);
        let inp_r = Rect::new(r.right() - 10.0 * s - 80.0 * s, r.y + (r.h - H_CTL * s) * 0.5, 80.0 * s, H_CTL * s);
        self.row_text(ui, &g, r, "video.fps", "Frame rate", "Frames per second, 5 to 60.", (inp_r.x - r.x - 16.0 * s).max(80.0 * s), false);
        self.text_field(ui, inp_r, Focus::RecFps, "30");
        ui.c.text("fps", Rect::new(inp_r.right() + 8.0 * s, r.y, 40.0 * s, r.h), 12.5 * s, W_REGULAR, th.text_secondary, TAlign::Left, TVAlign::Middle, false);
        y += r.h;

        // Quality slider.
        let r = self.row_rect(&g, y, true, s);
        let sw = 210.0 * s;
        let val_w = 48.0 * s;
        let val_r = Rect::new(r.right() - 10.0 * s - val_w, r.y, val_w, r.h);
        let sl_r = Rect::new(val_r.x - 4.0 * s - sw, r.y + (r.h - H_CTL * s) * 0.5, sw, H_CTL * s);
        self.row_text(ui, &g, r, "video.quality", "Quality", "Higher means better quality and bigger files.", (sl_r.x - r.x - 16.0 * s).max(80.0 * s), false);
        let mut qv = self.draft.recording.quality as f32;
        if ui.slider(sl_r, &mut qv, 10.0, 100.0, true) {
            self.draft.recording.quality = qv.round().clamp(10.0, 100.0) as u8;
            self.dirty = true;
        }
        ui.c.right_text(&format!("{}%", self.draft.recording.quality), val_r, 13.0 * s, W_MEDIUM, th.text_secondary);
        y += r.h;

        // Countdown.
        let r = self.row_rect(&g, y, true, s);
        let inp_r = Rect::new(r.right() - 10.0 * s - 80.0 * s, r.y + (r.h - H_CTL * s) * 0.5, 80.0 * s, H_CTL * s);
        self.row_text(ui, &g, r, "video.countdown", "Countdown", "Milliseconds before recording starts.", (inp_r.x - r.x - 16.0 * s).max(80.0 * s), false);
        self.text_field(ui, inp_r, Focus::RecCountdown, "0");
        ui.c.text("ms", Rect::new(inp_r.right() + 8.0 * s, r.y, 40.0 * s, r.h), 12.5 * s, W_REGULAR, th.text_secondary, TAlign::Left, TVAlign::Middle, false);
        y += r.h;

        let nv = self.toggle_row_setting(ui, &g, &mut y, "video.sysaudio", "System audio", "Record the sounds playing on this PC.", self.draft.recording.capture_system_audio);
        if nv != self.draft.recording.capture_system_audio {
            self.draft.recording.capture_system_audio = nv;
            self.dirty = true;
        }
        let nv = self.toggle_row_setting(ui, &g, &mut y, "video.mic", "Microphone", "Record from the default microphone.", self.draft.recording.capture_microphone);
        if nv != self.draft.recording.capture_microphone {
            self.draft.recording.capture_microphone = nv;
            self.dirty = true;
        }
        let nv = self.toggle_row_setting(ui, &g, &mut y, "video.hw", "Hardware encoder", "Use the GPU when available. Faster, less CPU.", self.draft.recording.prefer_hardware);
        if nv != self.draft.recording.prefer_hardware {
            self.draft.recording.prefer_hardware = nv;
            self.dirty = true;
        }

        self.hair_gap(ui, &g, &mut y);
        self.caption(ui, &g, y, "GIF");

        // GIF frame rate.
        let r = self.row_rect(&g, y, true, s);
        let inp_r = Rect::new(r.right() - 10.0 * s - 80.0 * s, r.y + (r.h - H_CTL * s) * 0.5, 80.0 * s, H_CTL * s);
        self.row_text(ui, &g, r, "video.giffps", "Frame rate", "Frames per second, 2 to 30.", (inp_r.x - r.x - 16.0 * s).max(80.0 * s), false);
        self.text_field(ui, inp_r, Focus::RecGifFps, "12");
        ui.c.text("fps", Rect::new(inp_r.right() + 8.0 * s, r.y, 40.0 * s, r.h), 12.5 * s, W_REGULAR, th.text_secondary, TAlign::Left, TVAlign::Middle, false);
        y += r.h;

        // GIF max duration.
        let r = self.row_rect(&g, y, true, s);
        let inp_r = Rect::new(r.right() - 10.0 * s - 80.0 * s, r.y + (r.h - H_CTL * s) * 0.5, 80.0 * s, H_CTL * s);
        let unit_w = 66.0 * s;
        let unit_r = Rect::new(inp_r.right() + 8.0 * s, r.y, unit_w, r.h);
        self.row_text(ui, &g, r, "video.gifmax", "Max duration", "Stop automatically after this time.", (inp_r.x - r.x - 16.0 * s).max(80.0 * s), false);
        self.text_field(ui, inp_r, Focus::RecGifMax, "30");
        ui.c.text("seconds", unit_r, 12.5 * s, W_REGULAR, th.text_secondary, TAlign::Left, TVAlign::Middle, false);
        let _ = y;
    }

    // ---- Appearance ----------------------------------------------------------

    fn draw_appearance(&mut self, ui: &mut Ctx, view: Rect, col_x: f32, col_w: f32) {
        let s = ui.s;
        let th = *ui.theme;
        let g = Self::group(col_x, col_w, s);
        let mut y = view.y - self.scroll + 4.0 * s;

        y = self.page_header(ui, col_x, col_w, y, "Appearance", "Theme and contrast.");
        self.caption(ui, &g, y, "Theme");

        let modes = [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark];
        let labels = ["System", "Light", "Dark"];
        let gap = 14.0 * s;
        let card_w = ((g.right - g.rows_x - 10.0 * s - gap * 2.0) / 3.0).max(120.0 * s);
        let card_h = 112.0 * s;
        let cur = if self.draft.theme == ThemeMode::Mocha {
            2
        } else {
            modes.iter().position(|m| *m == self.draft.theme).unwrap_or(2)
        };
        let row = Rect::new(g.rows_x, y, g.right - g.rows_x, card_h + 30.0 * s);
        self.anchors.push(("appearance.theme", row.y + self.scroll));
        if self.flash == Some("appearance.theme") {
            ui.c.fill_round(Rect::new(row.x - 10.0 * s, row.y + 1.0 * s, row.w + 20.0 * s, row.h - 2.0 * s), R_LG * s, th.accent_soft);
        }
        for (i, mode) in modes.iter().enumerate() {
            let cr = Rect::new(row.x + i as f32 * (card_w + gap), row.y + 4.0 * s, card_w, card_h);
            let selected = i == cur;
            let hover = cr.contains(ui.input.mouse) && ui.input.scroll_drag.is_none();
            self.draw_theme_card(ui, cr, *mode, selected, hover);
            let lr = Rect::new(cr.x, cr.bottom() + 6.0 * s, cr.w, 20.0 * s);
            ui.c.center_text(
                labels[i],
                lr,
                12.5 * s,
                if selected { W_SEMIBOLD } else { W_MEDIUM },
                if selected { th.text } else { th.text_secondary },
            );
            let hit = Rect::new(cr.x, cr.y, cr.w, card_h + 30.0 * s);
            if hit.contains(ui.input.mouse) {
                ui.input.cursor = CursorKind::Hand;
            }
            // Clicking the active card is a no-op; either way the click stays here.
            if ui.clicked(hit) && !selected {
                self.draft.theme = *mode;
                self.dirty = true;
            }
        }
        y += row.h + 4.0 * s;
        self.hint(ui, g.rows_x, y, g.right - g.rows_x - 10.0 * s, "The theme applies at once.");
        let _ = y;
    }

    fn draw_theme_card(&self, ui: &mut Ctx, rect: Rect, mode: ThemeMode, selected: bool, hover: bool) {
        let s = ui.s;
        let th = *ui.theme;
        let rad = R_LG * s;
        ui.c.fill_round(rect, rad, if hover && !selected { th.surface_hover } else { th.surface });
        let inner = rect.inset(8.0 * s);
        if mode == ThemeMode::System {
            let half = (inner.w - 3.0 * s) * 0.5;
            let dark = Theme::new(true, None);
            let light = Theme::new(false, None);
            Self::mini_window(ui.c, Rect::new(inner.x, inner.y, half, inner.h), &dark, s);
            Self::mini_window(ui.c, Rect::new(inner.x + half + 3.0 * s, inner.y, half, inner.h), &light, s);
        } else {
            let pal = Theme::new(matches!(mode, ThemeMode::Dark), None);
            Self::mini_window(ui.c, inner, &pal, s);
        }
        if selected {
            ui.c.stroke_round(rect.inset(1.0 * s), (R_LG - 1.0) * s, th.accent, 2.0 * s);
        } else {
            ui.c.stroke_round(rect.inset(0.5), (R_LG - 0.5) * s, if hover { th.border_strong } else { th.border }, 1.0);
        }
    }

    /// Miniature window drawn with a theme palette for the Appearance cards.
    fn mini_window(c: &mut Canvas, r: Rect, pal: &Theme, s: f32) {
        let rad = R_MD * s;
        c.fill_round(r, rad, pal.bg);
        // Title bar strip.
        c.fill_round(Rect::new(r.x, r.y, r.w, 14.0 * s), rad, pal.bg_alt);
        // Squared tabs.
        let tab_w = (r.w * 0.30).max(8.0 * s);
        c.fill_round(Rect::new(r.x + 8.0 * s, r.y + 21.0 * s, tab_w, 6.0 * s), 2.0 * s, pal.accent);
        c.fill_round(Rect::new(r.x + 12.0 * s + tab_w, r.y + 21.0 * s, tab_w * 0.7, 6.0 * s), 2.0 * s, pal.surface_active);
        // Two setting rows: text bar plus a squared switch.
        let line_w = (r.w - 44.0 * s).max(6.0 * s);
        let row_y = r.y + 40.0 * s;
        c.fill_round(Rect::new(r.x + 10.0 * s, row_y, line_w * 0.55, 5.0 * s), 2.0 * s, pal.text_secondary.alpha(0.55));
        c.fill_round(Rect::new(r.x + r.w - 32.0 * s, row_y - 4.0 * s, 22.0 * s, 12.0 * s), 3.0 * s, pal.accent);
        c.fill_round(Rect::new(r.x + r.w - 22.0 * s, row_y - 2.0 * s, 8.0 * s, 8.0 * s), 2.0 * s, pal.on_accent);
        let row2 = row_y + 17.0 * s;
        c.fill_round(Rect::new(r.x + 10.0 * s, row2, line_w * 0.42, 5.0 * s), 2.0 * s, pal.text_secondary.alpha(0.40));
        let off = Rect::new(r.x + r.w - 32.0 * s, row2 - 4.0 * s, 22.0 * s, 12.0 * s);
        c.fill_round(off, 3.0 * s, pal.input_bg);
        c.stroke_round(off.inset(0.5), 2.5 * s, pal.border_strong, 1.0);
        c.fill_round(Rect::new(off.x + 2.0 * s, off.y + 2.0 * s, 8.0 * s, 8.0 * s), 2.0 * s, pal.text_secondary);
        // Bottom card block.
        let card_y = row2 + 16.0 * s;
        if card_y + 12.0 * s < r.bottom() {
            c.fill_round(Rect::new(r.x + 10.0 * s, card_y, r.w - 20.0 * s, 12.0 * s), 3.0 * s, pal.surface);
        }
    }

    // ---- Shortcuts -----------------------------------------------------------

    fn draw_shortcuts(&mut self, ui: &mut Ctx, view: Rect, col_x: f32, col_w: f32) {
        let s = ui.s;
        let th = *ui.theme;
        let g = Self::group(col_x, col_w, s);
        let mut y = view.y - self.scroll + 4.0 * s;

        y = self.page_header(ui, col_x, col_w, y, "Shortcuts", "The Windows screenshot keys and global shortcuts.");
        self.caption(ui, &g, y, "Print Screen");

        // Print Screen takeover: title, switch, wrapped description, state.
        let h = 104.0 * s;
        let r = Rect::new(g.rows_x, y, (g.right - g.rows_x).max(200.0 * s), h);
        self.anchors.push(("shortcuts.printscreen", r.y + self.scroll));
        if self.flash == Some("shortcuts.printscreen") {
            ui.c.fill_round(Rect::new(r.x - 10.0 * s, r.y + 1.0 * s, r.w + 20.0 * s, r.h - 2.0 * s), R_LG * s, th.accent_soft);
        }
        let sw = 34.0 * s;
        let sh = 18.0 * s;
        let track = Rect::new(r.right() - 10.0 * s - sw, r.y + 8.0 * s + (24.0 * s - sh) * 0.5, sw, sh);
        let on = self.draft.default_screenshot_tool;
        let hot = r.contains(ui.input.mouse) && ui.input.scroll_drag.is_none();
        let clicked = ui.clicked(r);
        ui.c.text(
            "Use RustSnip for Print Screen",
            Rect::new(r.x, r.y + 8.0 * s, (track.x - r.x - 16.0 * s).max(120.0 * s), 24.0 * s),
            14.0 * s,
            W_MEDIUM,
            th.text,
            TAlign::Left,
            TVAlign::Middle,
            false,
        );
        ui.switch_control(track, on, hot, true);
        let desc = "Windows opens its own screenshot tool on Print Screen and Win+Shift+S. Turn this on and RustSnip takes both keys: each one starts a region capture, and RustSnip starts with Windows.";
        ui.c.paragraph(desc, Rect::new(r.x, r.y + 36.0 * s, r.w - 20.0 * s, 44.0 * s), 12.0 * s, th.text_secondary, 1.4);
        let (state_txt, state_col) = if on {
            ("On · Print Screen and Win+Shift+S open RustSnip.", th.accent)
        } else if print_screen_opens_windows_tool() {
            ("Off · Windows keeps Print Screen.", th.text_secondary)
        } else {
            ("Off · Windows Print Screen capture is disabled.", th.text_secondary)
        };
        ui.c.text(state_txt, Rect::new(r.x, r.y + 82.0 * s, r.w - 20.0 * s, 16.0 * s), 11.5 * s, W_MEDIUM, state_col, TAlign::Left, TVAlign::Middle, false);
        if clicked {
            self.draft.default_screenshot_tool = !on;
            self.dirty = true;
        }
        y += h;

        self.hair_gap(ui, &g, &mut y);
        self.caption(ui, &g, y, "Hotkeys");
        let status = app::hotkey_status();
        let active_txt = if status.hook_installed {
            format!("{} active", status.registered + status.hook_count)
        } else {
            format!("{} active · hook unavailable", status.registered)
        };
        let hint = "Click a shortcut, then press the new keys. Esc cancels.";
        ui.c.text(
            hint,
            Rect::new(g.rows_x, y + 4.0 * s, (g.right - g.rows_x - 180.0 * s).max(120.0 * s), 16.0 * s),
            11.5 * s,
            W_REGULAR,
            th.text_secondary,
            TAlign::Left,
            TVAlign::Middle,
            false,
        );
        ui.c.right_text(&active_txt, Rect::new(g.right - 250.0 * s, y + 4.0 * s, 240.0 * s, 16.0 * s), 11.5 * s, W_REGULAR, th.text_secondary);
        y += 22.0 * s;
        for f in status.failures.iter().take(4) {
            let line = ellipsize(ui.c, &format!("• {f}"), 11.5 * s, W_REGULAR, g.right - g.rows_x);
            ui.c.text(&line, Rect::new(g.rows_x, y, g.right - g.rows_x, 16.0 * s), 11.5 * s, W_REGULAR, th.warning, TAlign::Left, TVAlign::Middle, false);
            y += 18.0 * s;
        }
        if !status.failures.is_empty() {
            y += 4.0 * s;
        }

        let btn_w = 176.0 * s;
        let btn_h = 28.0 * s;
        let entries = self.draft.hotkeys.entries();
        for (key, label, val) in entries {
            let row_h = 40.0 * s;
            let r = Rect::new(g.rows_x, y, g.right - g.rows_x, row_h);
            let label_w = (r.w - btn_w - 30.0 * s).max(100.0 * s);
            self.row_text(ui, &g, r, hotkey_anchor(key), label, "", label_w, false);
            let capturing = self.capturing == Some(key);
            let btn_r = Rect::new(r.right() - 10.0 * s - btn_w, r.y + (row_h - btn_h) * 0.5, btn_w, btn_h);
            let btn_label = if capturing {
                "Press keys…".to_string()
            } else if val.trim().is_empty() {
                "Not set".to_string()
            } else {
                val.clone()
            };
            let kind = if capturing { ButtonKind::Primary } else { ButtonKind::Secondary };
            if ui.button(btn_r, &btn_label, kind, true) {
                if capturing {
                    self.cancel_capture();
                } else {
                    self.start_capture(key);
                }
            }
            let help = Self::hotkey_help(key);
            if !help.is_empty() {
                ui.set_tooltip(Rect::new(r.x, r.y, label_w + 40.0 * s, row_h), help);
            }
            y += row_h;
        }
        y += 6.0 * s;

        // Restore defaults row.
        let r = Rect::new(g.rows_x, y, g.right - g.rows_x, 44.0 * s);
        let bw = 150.0 * s;
        let btn_r = Rect::new(r.right() - 10.0 * s - bw, r.y + (r.h - 30.0 * s) * 0.5, bw, 30.0 * s);
        self.row_text(ui, &g, r, "shortcuts.reset", "Restore defaults", "", (r.w - bw - 30.0 * s).max(100.0 * s), false);
        if ui.button(btn_r, "Reset shortcuts", ButtonKind::Secondary, true) {
            self.cancel_capture();
            self.draft.hotkeys = HotkeysConfig::default();
            self.dirty = true;
            self.status = "Shortcuts reset to defaults.".into();
        }
        y += r.h;
        let _ = y;
    }

    // ---- About ---------------------------------------------------------------

    fn draw_about(&mut self, ui: &mut Ctx, view: Rect, col_x: f32, col_w: f32) {
        let s = ui.s;
        let th = *ui.theme;
        let g = Self::group(col_x, col_w, s);
        let mut y = view.y - self.scroll + 4.0 * s;

        y = self.page_header(ui, col_x, col_w, y, "About", "Version, support and data folders.");
        y = self.section_heading(ui, col_x, y, col_w, "RustSnip");
        self.caption(ui, &g, y, "RustSnip");

        // Identity: logo, name, version, tagline, licence.
        let h = 76.0 * s;
        let r = Rect::new(g.rows_x, y, (g.right - g.rows_x).max(240.0 * s), h);
        self.anchors.push(("about.identity", r.y + self.scroll));
        if self.flash == Some("about.identity") {
            ui.c.fill_round(Rect::new(r.x - 10.0 * s, r.y + 1.0 * s, r.w + 20.0 * s, r.h - 2.0 * s), R_LG * s, th.accent_soft);
        }
        const LOGO_KEY: u64 = 0x5253_4E49_504C_4F47; // "RSNIPLOG"
        let lsz = 58.0 * s;
        if ui.c.ensure_rgba(LOGO_KEY, &self.logo) {
            ui.c.draw_image(LOGO_KEY, Rect::new(r.x, r.y + 4.0 * s, lsz, lsz), None, 1.0, true);
        }
        let tx = r.x + lsz + 16.0 * s;
        let tw = (r.right() - tx - 10.0 * s).max(80.0 * s);
        ui.c.text("RustSnip", Rect::new(tx, r.y + 5.0 * s, 90.0 * s, 24.0 * s), 18.0 * s, W_SEMIBOLD, th.text, TAlign::Left, TVAlign::Middle, false);
        let ver = format!("v{}", env!("CARGO_PKG_VERSION"));
        let (ver_w, _) = ui.c.measure_text(&ver, T_TINY * s, W_SEMIBOLD);
        ui.badge(Rect::new(tx + 92.0 * s, r.y + 9.0 * s, ver_w + 16.0 * s, 18.0 * s), &ver, th.surface, th.text_secondary);
        let tag = ellipsize(ui.c, "Fast, native screen capture for Windows. Rust, Win32, Direct2D, SQLite.", 12.0 * s, W_REGULAR, tw);
        ui.c.text(&tag, Rect::new(tx, r.y + 31.0 * s, tw, 17.0 * s), 12.0 * s, W_REGULAR, th.text_secondary, TAlign::Left, TVAlign::Middle, false);
        ui.c.text("MIT License · © 2026 Marco Garganigo", Rect::new(tx, r.y + 48.0 * s, tw, 15.0 * s), 11.5 * s, W_REGULAR, th.text_secondary, TAlign::Left, TVAlign::Middle, false);
        y += h;

        self.hair_gap(ui, &g, &mut y);
        self.caption(ui, &g, y, "Support");
        let r = Rect::new(g.rows_x, y, (g.right - g.rows_x).max(240.0 * s), 74.0 * s);
        self.anchors.push(("about.support", r.y + self.scroll));
        let hint = ellipsize(ui.c, "RustSnip is free and open source. If it saves you time, you can buy me a coffee.", 12.0 * s, W_REGULAR, r.w - 20.0 * s);
        ui.c.text(&hint, Rect::new(r.x, r.y + 2.0 * s, r.w - 20.0 * s, 18.0 * s), 12.0 * s, W_REGULAR, th.text_secondary, TAlign::Left, TVAlign::Middle, false);
        const KOFI_URL: &str = "https://ko-fi.com/N4N11JMHWH";
        const REPO_URL: &str = "https://github.com/marcogarganigo/RustSnip";
        if ui.button_icon(Rect::new(r.x, r.y + 28.0 * s, 172.0 * s, H_CTL * s), Icon::Coffee, "Buy me a coffee", ButtonKind::Primary, true) {
            let _ = shell_open_path(KOFI_URL);
        }
        if ui.button_icon(Rect::new(r.x + 180.0 * s, r.y + 28.0 * s, 150.0 * s, H_CTL * s), Icon::GitHub, "GitHub repo", ButtonKind::Secondary, true) {
            let _ = shell_open_path(REPO_URL);
        }
        y += r.h;

        self.hair_gap(ui, &g, &mut y);
        self.caption(ui, &g, y, "Storage");

        // History limit.
        let r = self.row_rect(&g, y, true, s);
        let inp_r = Rect::new(r.right() - 10.0 * s - 80.0 * s, r.y + (r.h - H_CTL * s) * 0.5, 80.0 * s, H_CTL * s);
        self.row_text(ui, &g, r, "about.historylimit", "History limit", "How many captures RustSnip keeps.", (inp_r.x - r.x - 16.0 * s).max(80.0 * s), false);
        self.text_field(ui, inp_r, Focus::HistoryLimit, "500");
        ui.c.text("captures", Rect::new(inp_r.right() + 8.0 * s, r.y, 70.0 * s, r.h), 12.5 * s, W_REGULAR, th.text_secondary, TAlign::Left, TVAlign::Middle, false);
        y += r.h;

        // Folder rows with a chevron: click opens the folder or file.
        let cfg_file = self.paths.config_file.to_string_lossy().to_string();
        let cap_dir = self.paths.effective_save_dir(&self.draft).to_string_lossy().to_string();
        let log_file = self.paths.log_file.to_string_lossy().to_string();
        if self.nav_row(ui, &g, &mut y, "about.config", "Config folder", &cfg_file, true) {
            let _ = reveal_in_explorer(&self.paths.config_file);
        }
        if self.nav_row(ui, &g, &mut y, "about.captures", "Captures folder", &cap_dir, true) {
            let dir = self.paths.effective_save_dir(&self.draft);
            let _ = std::fs::create_dir_all(&dir);
            let _ = shell_open_path(&dir.to_string_lossy());
        }
        let log_ok = self.paths.log_file.exists();
        if self.nav_row(ui, &g, &mut y, "about.log", "Log file", &log_file, log_ok) {
            let _ = shell_open_path(&self.paths.log_file.to_string_lossy());
        }
        let _ = y;
    }

    /// Navigation row: label on the left, current value and a chevron on the
    /// right. The whole row opens the target when clicked.
    fn nav_row(&mut self, ui: &mut Ctx, g: &Group, y: &mut f32, key: &'static str, title: &str, value: &str, enabled: bool) -> bool {
        let s = ui.s;
        let th = *ui.theme;
        let r = self.row_rect(g, *y, false, s);
        let hot = enabled && r.contains(ui.input.mouse) && ui.input.scroll_drag.is_none();
        let arrow = 14.0 * s;
        let val_w = (r.w * 0.42).clamp(120.0 * s, 260.0 * s);
        let label_w = (r.w - val_w - arrow - 38.0 * s).max(90.0 * s);
        self.row_text(ui, g, r, key, title, "", label_w, hot);
        let v = ellipsize(ui.c, value, 12.0 * s, W_REGULAR, val_w);
        let tc = if enabled { th.text_secondary } else { th.text_disabled };
        ui.c.right_text(&v, Rect::new(r.right() - 10.0 * s - arrow - 14.0 * s - val_w, r.y, val_w, r.h), 12.0 * s, W_REGULAR, tc);
        draw_icon(
            ui.c,
            Icon::ChevronRight,
            Rect::new(r.right() - 10.0 * s - arrow, r.y + (r.h - arrow) * 0.5, arrow, arrow),
            if hot { th.text } else { tc },
            1.0,
        );
        if r.contains(ui.input.mouse) {
            ui.input.cursor = if enabled { CursorKind::Hand } else { CursorKind::Arrow };
        }
        let clicked = enabled && ui.clicked(r);
        *y += r.h;
        clicked
    }

}

/// Search anchor key for a main hotkey row (keys come from `HotkeysConfig::entries`).
fn hotkey_anchor(key: &str) -> &'static str {
    match key {
        "region" => "shortcuts.region",
        "window" => "shortcuts.window",
        "fullscreen" => "shortcuts.fullscreen",
        "last_region" => "shortcuts.lastregion",
        "scrolling" => "shortcuts.scrolling",
        "record_mp4" => "shortcuts.recmp4",
        "record_gif" => "shortcuts.recgif",
        "color_picker" => "shortcuts.color",
        "ocr" => "shortcuts.ocr",
        "qr_scan" => "shortcuts.qr",
        "history" => "shortcuts.history",
        _ => "shortcuts.printscreen",
    }
}

fn format_date(ts: i64) -> String {
    crate::util::format_local_datetime(ts)
}

fn kind_icon(kind: &str) -> Icon {
    match kind {
        "video" => Icon::Video,
        "gif" => Icon::Gif,
        _ => Icon::Image,
    }
}

fn file_name_of(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

/// Cut `text` with an ellipsis so that it fits into `max_w` pixels.
fn ellipsize(c: &Canvas, text: &str, size: f32, weight: i32, max_w: f32) -> String {
    let (w, _) = c.measure_text(text, size, weight);
    if w <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 1 {
        n -= 1;
        let mut t: String = chars[..n].iter().collect();
        t.push('…');
        let (tw, _) = c.measure_text(&t, size, weight);
        if tw <= max_w {
            return t;
        }
    }
    "…".to_string()
}

/// Four small capture brackets on the corners of `r` (the RustSnip logo mark).
fn draw_brackets(c: &mut Canvas, r: Rect, color: Color, len: f32, w: f32) {
    let (l, t, rr, b) = (r.x + 1.0, r.y + 1.0, r.right() - 1.0, r.bottom() - 1.0);
    c.line(Point::new(l, t), Point::new(l + len, t), color, w);
    c.line(Point::new(l, t), Point::new(l, t + len), color, w);
    c.line(Point::new(rr - len, t), Point::new(rr, t), color, w);
    c.line(Point::new(rr, t), Point::new(rr, t + len), color, w);
    c.line(Point::new(l, b), Point::new(l + len, b), color, w);
    c.line(Point::new(l, b - len), Point::new(l, b), color, w);
    c.line(Point::new(rr - len, b), Point::new(rr, b), color, w);
    c.line(Point::new(rr, b - len), Point::new(rr, b), color, w);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CompactKind {
    Primary,
    Ghost,
    DangerGhost,
}

fn compact_btn_w(c: &Canvas, s: f32, label: &str) -> f32 {
    let (tw, _) = c.measure_text(label, 12.5 * s, W_MEDIUM);
    10.0 * s + 14.0 * s + 6.0 * s + tw + 10.0 * s
}

/// Small flat button used in the History action bar.
fn compact_btn(ui: &mut Ctx, rect: Rect, icon: Icon, label: &str, kind: CompactKind, enabled: bool) -> bool {
    let th = ui.theme.clone();
    let s = ui.s;
    let hover = enabled && ui.hover(rect);
    let down = hover && ui.input.mouse_down;
    let wash = if th.dark {
        Color::new(1.0, 1.0, 1.0, if down { 0.09 } else { 0.06 })
    } else {
        Color::new(0.0, 0.0, 0.0, if down { 0.07 } else { 0.045 })
    };
    let (bg, fg) = match kind {
        CompactKind::Primary => {
            let b = if down {
                th.accent_pressed
            } else if hover {
                th.accent_hover
            } else {
                th.accent
            };
            let bg = if enabled { b } else { Color { a: 0.4, ..b } };
            (bg, if enabled { th.on_accent } else { th.text_disabled })
        }
        CompactKind::Ghost => {
            let f = if !enabled {
                th.text_disabled
            } else if hover {
                th.text
            } else {
                th.text_secondary
            };
            (if hover { wash } else { Color::new(0.0, 0.0, 0.0, 0.0) }, f)
        }
        CompactKind::DangerGhost => {
            let f = if enabled { th.danger } else { th.text_disabled };
            let bg = if hover { th.danger_soft } else { Color::new(0.0, 0.0, 0.0, 0.0) };
            (bg, f)
        }
    };
    ui.c.fill_round(rect, 4.0 * s, bg);
    let isz = 14.0 * s;
    let ir = Rect::new(rect.x + 10.0 * s, rect.y + (rect.h - isz) * 0.5, isz, isz);
    draw_icon(ui.c, icon, ir, fg, 1.0);
    ui.c.text(
        label,
        Rect::new(ir.right() + 6.0 * s, rect.y, rect.w - 26.0 * s, rect.h),
        12.5 * s,
        W_MEDIUM,
        fg,
        TAlign::Left,
        TVAlign::Middle,
        false,
    );
    enabled && ui.clicked(rect)
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let _ = BeginPaint(hwnd, &mut ps);
    let (cw, ch) = client_size(hwnd);
    if cw > 0 && ch > 0 {
        if let Some(st) = state(hwnd) {
            if std::env::var_os("RUSTSNIP_SNAPSHOT_DIR").is_some() {
                let tabs = [
                    (Tab::History, "history"),
                    (Tab::Capture, "settings-capture"),
                    (Tab::Video, "settings-video"),
                    (Tab::Appearance, "settings-appearance"),
                    (Tab::Shortcuts, "settings-shortcuts"),
                    (Tab::About, "settings-about"),
                ];
                let saved = st.tab;
                st.hist = HistoryStore::default();
                st.hist.reload();
                st.hist_view_list = false;
                if let Some(rec) = st.hist.records.iter().find(|r| r.kind == "image").or(st.hist.records.first()) {
                    st.hist.selected = Some(rec.id);
                }
                for (t, name) in tabs {
                    st.tab = t;
                    st.scroll = 0.0;
                    st.hist_scroll = 0.0;
                    st.goto = None;
                    st.flash = None;
                    st.focus = None;
                    st.search_query.clear();
                    st.search_results.clear();
                    crate::gfx::snapshot_to_env(name, cw as u32, ch as u32, |c| {
                        let _ = draw(c, st);
                    });
                }
                // Search overlay: a query typed in the top search box.
                st.tab = Tab::Capture;
                st.scroll = 0.0;
                st.focus = Some(Focus::Search);
                st.search_query = "theme".into();
                st.refresh_search();
                st.search_panel = Rect::new(0.0, 0.0, 0.0, 0.0);
                crate::gfx::snapshot_to_env("settings-search", cw as u32, ch as u32, |c| {
                    let _ = draw(c, st);
                });
                st.tab = saved;
                st.scroll = 0.0;
                st.hist_scroll = 0.0;
                st.search_query.clear();
                st.search_results.clear();
                st.focus = None;
                st.goto = None;
                st.flash = None;
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                let _ = EndPaint(hwnd, &ps);
                return;
            }
            let mut surf = std::mem::replace(&mut st.surface, Surface::new(hwnd));
            // Widgets are drawn before the click is applied to the state (selection,
            // armed delete, filters...). Schedule one follow-up frame so the result
            // of every click is visible immediately.
            let had_click = st.input.click.is_some() || st.input.dbl_click.is_some() || st.input.right_click.is_some();
            let mut needs_frame = false;
            let res = surf.render(cw as u32, ch as u32, |c| {
                needs_frame = draw(c, st);
            });
            st.surface = surf;
            st.cursor_kind = st.input.cursor;
            st.input.finish_frame();
            if had_click || needs_frame || matches!(res, Err(RenderError::Recreate)) {
                let _ = InvalidateRect(hwnd, None, false);
            }
        }
    }
    let _ = EndPaint(hwnd, &ps);
}

/// Draws one frame. Returns true when the frame changed state that needs a
/// follow-up paint (search jump scroll).
fn draw(c: &mut Canvas, st: &mut SettingsState) -> bool {
    let s = st.s;
    let (cw, ch) = c.size();
    let theme = st.theme.clone();
    c.clear(theme.bg);
    let mut input = std::mem::take(&mut st.input);
    let mut repaint = false;
    st.anchors.clear();

    // ---- overlay click routing: the search panel sees a click before the page
    // below it, so the control under the pointer never reacts by accident. ----
    let mut panel_click: Option<Point> = None;
    if st.focus == Some(Focus::Search) {
        if let Some(p) = input.click {
            let in_search = st.search_rect.contains(p);
            let in_panel = st.search_open() && st.search_panel.contains(p);
            if in_panel {
                panel_click = Some(p);
                input.click = None;
            } else if !in_search {
                // Clicking elsewhere closes the search; the click reaches its target.
                st.focus = None;
                st.search_query.clear();
                st.search_results.clear();
                st.search_sel = 0;
                st.search_panel = Rect::new(0.0, 0.0, 0.0, 0.0);
            }
        }
    }
    // Clicking away from a focused text or number field commits it (the value
    // applies at the end of the frame); the click still reaches its target.
    if input.click.is_some() && !matches!(st.focus, None | Some(Focus::Search) | Some(Focus::HistSearch)) {
        st.commit_focus();
    }
    if input.click.is_some() || panel_click.is_some() {
        st.flash = None;
    }

    let footer_h = FOOTER_H * s;
    let search_w = (560.0 * s).min(cw - 80.0 * s);
    let search_r = Rect::new((cw - search_w) * 0.5, 10.0 * s, search_w, 34.0 * s);

    {
        let mut ui = Ctx { c, input: &mut input, theme: &theme, s };

        // ---- top search box (centred) ----
        let q = st.search_query.clone();
        let out = ui.search_box(search_r, &q, st.focus == Some(Focus::Search), "Search settings…");
        if out.cleared {
            st.search_query.clear();
            st.search_results.clear();
            st.search_sel = 0;
            st.search_panel = Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        if out.clicked && st.focus != Some(Focus::Search) {
            st.set_focus(Focus::Search);
            st.flash = None;
        }

        // ---- tab bar (centred) ----
        let bar_y = search_r.bottom() + 8.0 * s;
        let bar_h = 36.0 * s;
        let mut widths = [0.0_f32; 6];
        let mut total = 6.0 * s;
        for (i, (_, _, label)) in TABS.iter().enumerate() {
            let tw = ui.c.measure_text(label, 12.5 * s, W_MEDIUM).0;
            widths[i] = 15.0 * s + 6.0 * s + tw + 24.0 * s;
            if i > 0 {
                total += 2.0 * s;
            }
            total += widths[i];
        }
        let bar_w = total.min((cw - 32.0 * s).max(120.0 * s));
        let bar_x = ((cw - bar_w) * 0.5).max(16.0 * s);
        let bar_r = Rect::new(bar_x, bar_y, bar_w, bar_h);
        ui.c.fill_round(bar_r, R_MD * s, theme.bg_alt);
        ui.c.stroke_round(bar_r.inset(0.5), (R_MD - 0.5) * s, theme.border, 1.0);
        ui.c.push_clip(Rect::new(bar_x + 3.0 * s, bar_y, (bar_w - 6.0 * s).max(0.0), bar_h));
        let mut tx = bar_x + 3.0 * s;
        for (i, (t, icon, label)) in TABS.iter().enumerate() {
            let w = widths[i];
            if tx + w > bar_x + bar_w - 2.5 * s {
                break;
            }
            let r = Rect::new(tx, bar_y + 3.0 * s, w, bar_h - 6.0 * s);
            if ui.tab(r, *icon, label, st.tab == *t) {
                st.switch_tab(*t);
            }
            tx += w + 2.0 * s;
        }
        ui.c.pop_clip();

        // ---- page area ----
        let page_y = bar_y + bar_h + 12.0 * s;
        let page = Rect::new(22.0 * s, page_y, (cw - 44.0 * s).max(200.0 * s), (ch - footer_h - 6.0 * s - page_y).max(100.0 * s));
        if st.tab == Tab::History {
            // History keeps its file-manager layout under the same page title.
            let hy = page.y + 4.0 * s;
            let subtitle: String = if st.hist.error.is_some() {
                "Capture history".into()
            } else if st.hist.total == 0 {
                "No captures yet".into()
            } else if st.hist.total == 1 {
                "1 capture".into()
            } else {
                format!("{} captures", st.hist.total)
            };
            ui.c.text("History", Rect::new(page.x, hy, page.w - 20.0 * s, 30.0 * s), 23.0 * s, W_SEMIBOLD, theme.text, TAlign::Left, TVAlign::Middle, false);
            ui.c.text(&subtitle, Rect::new(page.x, hy + 30.0 * s, page.w - 20.0 * s, 18.0 * s), 12.5 * s, W_REGULAR, theme.text_secondary, TAlign::Left, TVAlign::Middle, false);
            let body_y = hy + 64.0 * s;
            let body = Rect::new(page.x + 2.0 * s, body_y, (page.w - 4.0 * s).max(100.0 * s), (page.bottom() - body_y).max(80.0 * s));
            st.draw_history(&mut ui, body);
        } else {
            let col_w = (PAGE_COL * s).min((page.w - 16.0 * s).max(300.0 * s));
            let col_x = page.x + (page.w - col_w) * 0.5;
            let content_h = st.tab_height(st.tab, s);
            // Keep clicks outside the page from hitting scrolled-off widgets.
            let saved_click = match ui.input.click {
                Some(p) if !page.contains(p) => ui.input.click.take(),
                _ => None,
            };
            let saved_dbl = match ui.input.dbl_click {
                Some(p) if !page.contains(p) => ui.input.dbl_click.take(),
                _ => None,
            };
            ui.scroll_region(page, &mut st.scroll, content_h);
            ui.c.push_clip(page);
            match st.tab {
                Tab::Capture => st.draw_capture(&mut ui, page, col_x, col_w),
                Tab::Video => st.draw_video(&mut ui, page, col_x, col_w),
                Tab::Appearance => st.draw_appearance(&mut ui, page, col_x, col_w),
                Tab::Shortcuts => st.draw_shortcuts(&mut ui, page, col_x, col_w),
                Tab::About => st.draw_about(&mut ui, page, col_x, col_w),
                Tab::History => {}
            }
            ui.c.pop_clip();
            if let Some(key) = st.goto.take() {
                if let Some((_, ay)) = st.anchors.iter().find(|(k, _)| *k == key) {
                    let max_off = (content_h - page.h).max(0.0);
                    let target = (*ay - page.y - 96.0 * s).clamp(0.0, max_off);
                    if (target - st.scroll).abs() > 0.5 {
                        st.scroll = target;
                        repaint = true;
                    }
                    st.flash = Some(key);
                }
            }
            if let Some(p) = saved_click {
                ui.input.click = Some(p);
            }
            if let Some(p) = saved_dbl {
                ui.input.dbl_click = Some(p);
            }
        }

        // ---- footer: status on the left, actions on the right ----
        let fy = ch - footer_h;
        ui.c.fill_rect(Rect::new(0.0, fy, cw, 1.0), theme.border);
        let btn_h = 30.0 * s;
        let by = fy + (footer_h - btn_h) * 0.5;
        let close_r = Rect::new(cw - 22.0 * s - 84.0 * s, by, 84.0 * s, btn_h);
        let hist_tab = st.tab == Tab::History;
        let err_now = if hist_tab { st.hist.error.as_ref() } else { st.error.as_ref() };
        let status_txt = if let Some(e) = err_now {
            e.clone()
        } else if hist_tab {
            st.hist.status.clone()
        } else {
            st.status.clone()
        };
        if !status_txt.is_empty() {
            let st_col = if err_now.is_some() { theme.danger } else { theme.text_secondary };
            let avail = (close_r.x - 12.0 * s - 22.0 * s).max(80.0 * s);
            let txt = ellipsize(ui.c, &status_txt, 12.0 * s, W_REGULAR, avail);
            ui.c.text(&txt, Rect::new(22.0 * s, by, avail, btn_h), 12.0 * s, W_REGULAR, st_col, TAlign::Left, TVAlign::Middle, false);
        }
        // Text-only Close: the title bar already carries the X glyph.
        if ui.button(close_r, "Close", ButtonKind::Ghost, true) {
            unsafe {
                let _ = PostMessageW(st.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }

    // Settings apply at once: save and notify the rest of the app at the end of
    // the frame in which a control changed the draft.
    if st.dirty {
        st.apply_now();
    }

    // ---- overlay layers: search results, tooltip ----
    {
        let mut ui = Ctx { c, input: &mut input, theme: &theme, s };
        if st.search_open() {
            if let Some(p) = panel_click {
                ui.input.click = Some(p);
                ui.input.mouse = p;
            }
            st.draw_search_panel(&mut ui);
            ui.input.click = None;
        } else {
            st.search_panel = Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        ui.draw_tooltip();
    }

    st.search_rect = search_r;
    st.cursor_kind = input.cursor;
    input.finish_frame();
    st.input = input;
    repaint
}

unsafe extern "system" fn settings_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            // Let DefWindowProc store the caption so taskbar and Alt+Tab show it.
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_GETMINMAXINFO => {
            // Default maximise behaviour (work area, native frame); only the
            // minimum size is raised so the history toolbar and the action bar
            // never overlap.
            let res = DefWindowProcW(hwnd, msg, wparam, lparam);
            let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
            let s = scale_for_window(hwnd).clamp(1.0, 4.0);
            let dpi = GetDpiForWindow(hwnd).max(96);
            let (mw, mh) = outer_size_for_dpi((980.0 * s).round() as i32, (620.0 * s).round() as i32, dpi);
            mmi.ptMinTrackSize.x = mw;
            mmi.ptMinTrackSize.y = mh;
            res
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_SIZE => {
            if let Some(st) = state(hwnd) {
                st.s = scale_for_window(hwnd).clamp(1.0, 4.0);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(st) = state(hwnd) {
                // Ask for WM_MOUSELEAVE so hover states clear when the pointer leaves the window.
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                });
                st.input.mouse = Point::new((lparam.0 & 0xFFFF) as u16 as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_NCMOUSEMOVE | WM_MOUSELEAVE_MSG => {
            // Pointer is on the caption drag strip or left the window: clear hover.
            if let Some(st) = state(hwnd) {
                st.input.mouse = Point::new(-1000.0, -1000.0);
                st.input.mouse_down = false;
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some(st) = state(hwnd) {
                st.input.mouse = Point::new((lparam.0 & 0xFFFF) as u16 as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
                st.input.mouse_down = true;
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            if let Some(st) = state(hwnd) {
                let p = Point::new((lparam.0 & 0xFFFF) as u16 as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
                st.input.mouse = p;
                st.input.mouse_down = true;
                st.input.dbl_click = Some(p);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(st) = state(hwnd) {
                let p = Point::new((lparam.0 & 0xFFFF) as u16 as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
                st.input.mouse = p;
                st.input.mouse_down = false;
                st.input.click = Some(p);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Some(st) = state(hwnd) {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32 / 120.0;
                st.input.wheel += delta;
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if let Some(st) = state(hwnd) {
                let vk = wparam.0 as u32;
                let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                if st.capturing.is_some() {
                    st.process_capture_key(vk);
                } else if st.focus == Some(Focus::Search) {
                    if vk == VK_ESCAPE.0 as u32 {
                        st.focus = None;
                        st.search_query.clear();
                        st.search_results.clear();
                        st.search_sel = 0;
                        st.search_panel = Rect::new(0.0, 0.0, 0.0, 0.0);
                    } else if vk == VK_RETURN.0 as u32 {
                        if !st.search_results.is_empty() {
                            st.activate_search(st.search_sel);
                        }
                    } else if vk == VK_UP.0 as u32 {
                        st.search_sel = st.search_sel.saturating_sub(1);
                    } else if vk == VK_DOWN.0 as u32 {
                        if st.search_sel + 1 < st.search_results.len() {
                            st.search_sel += 1;
                        }
                    } else if ctrl && vk == b'V' as u32 {
                        st.paste_into_focus();
                    }
                } else if vk == VK_ESCAPE.0 as u32 {
                    if st.focus.is_some() {
                        st.focus = None;
                    } else {
                        let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                } else if ctrl && vk == b'V' as u32 {
                    st.paste_into_focus();
                } else if vk == VK_RETURN.0 as u32 {
                    st.commit_focus();
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(st) = state(hwnd) {
                if let Some(ch) = char::from_u32(wparam.0 as u32) {
                    if ch != '\u{16}' {
                        st.on_char(ch);
                    }
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            if let Some(st) = state(hwnd) {
                if st.capturing.is_some() {
                    st.cancel_capture();
                    st.status = "Shortcut recording canceled.".into();
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if (lparam.0 & 0xFFFF) == 1 {
                if let Some(st) = state(hwnd) {
                    apply_cursor(st.cursor_kind);
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_APP_REFRESH => {
            if let Some(st) = state(hwnd) {
                st.theme = app::theme();
                dark_titlebar(hwnd, st.theme.dark);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_APP_SET_TAB => {
            if let Some(st) = state(hwnd) {
                let t = Tab::from_index(wparam.0);
                if st.tab != t {
                    st.switch_tab(t);
                }
                if t == Tab::History {
                    st.hist.reload();
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_APP_HISTORY_REFRESH => {
            if let Some(st) = state(hwnd) {
                if st.tab == Tab::History {
                    st.hist.reload();
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Some(st) = state(hwnd) {
                // Commit and apply a field still being edited before closing.
                st.commit_focus();
                if st.dirty {
                    st.apply_now();
                }
                st.cancel_capture();
            }
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsState;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if !ptr.is_null() {
                let mut st = Box::from_raw(ptr);
                st.surface.clear_images();
                drop(st);
            }
            crate::app::on_ui_window_destroyed(hwnd.0 as isize);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[allow(dead_code)]
fn _paths_hint(_: Paths) {}
