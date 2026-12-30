//! Application lifetime, tray integration, global hotkeys, workflows and
//! dispatch of background completion messages.

use crate::config::{Config, Paths, Tasks, WorkflowMode};
use crate::hotkeys::{self, HookEntry};
use crate::overlay::{self, AutoRun, StartMode};
use crate::pipeline::{
    self, MediaDone, MediaKind, OcrDone, QrDone, SaveDone, UploadDone, WM_HISTORY_CHANGED, WM_MEDIA_DONE, WM_OCR_DONE, WM_QR_DONE, WM_SAVE_DONE,
    WM_UPLOAD_DONE,
};
use crate::platform::*;
use crate::theme::Theme;
use crate::util::{wide, IntRect};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_TRAY: u32 = WM_APP_BASE + 1;
const WM_APP_SAVE_DONE: u32 = WM_SAVE_DONE;
const WM_APP_UPLOAD_DONE: u32 = WM_UPLOAD_DONE;
const WM_APP_OCR_DONE: u32 = WM_OCR_DONE;
const WM_APP_QR_DONE: u32 = WM_QR_DONE;
const WM_APP_MEDIA_DONE: u32 = WM_MEDIA_DONE;
pub use crate::platform::WM_APP_REFRESH;
pub const WM_APP_SHOW_SETTINGS: u32 = WM_APP_BASE + 18;
pub const WM_APP_COMMAND: u32 = WM_APP_BASE + 19;

const TIMER_CAPTURE_DELAY: usize = 1;
const TRAY_UID: u32 = 1;

pub const CMD_REGION: usize = 101;
pub const CMD_WINDOW: usize = 102;
pub const CMD_MONITOR: usize = 103;
pub const CMD_FULLSCREEN: usize = 104;
pub const CMD_FREEFORM: usize = 105;
pub const CMD_MULTI: usize = 106;
pub const CMD_SCROLL: usize = 107;
pub const CMD_LAST_REGION: usize = 108;
pub const CMD_DELAYED: usize = 109;
pub const CMD_REC_MP4: usize = 110;
pub const CMD_REC_GIF: usize = 111;
pub const CMD_OCR: usize = 112;
pub const CMD_QR_SCAN: usize = 113;
pub const CMD_QR_GEN: usize = 114;
pub const CMD_COLOR: usize = 115;
pub const CMD_RULER: usize = 116;
pub const CMD_IMAGE_TOOLS: usize = 117;
pub const CMD_VIDEO_TOOLS: usize = 118;
pub const CMD_HISTORY: usize = 119;
pub const CMD_SETTINGS: usize = 120;
pub const CMD_OPEN_FOLDER: usize = 121;
pub const CMD_EXIT: usize = 122;
pub const CMD_WORKFLOW_BASE: usize = 500;

#[derive(Clone, Debug)]
struct PendingCapture {
    mode: StartMode,
    auto: Option<AutoRun>,
}

pub struct Shared {
    pub paths: Paths,
    pub cfg: Config,
    pub host: isize,
    pub app_icon: isize,
    pub hook: isize,
    pending: Option<PendingCapture>,
    pub recording_active: bool,
    pub overlay_active: bool,
}

static SHARED: OnceLock<Mutex<Shared>> = OnceLock::new();
static HOST_HWND: AtomicIsize = AtomicIsize::new(0);
static TASK_CTX: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    Region,
    Window,
    Fullscreen,
    LastRegion,
    Scrolling,
    RecordMp4,
    RecordGif,
    ColorPicker,
    Ocr,
    QrScan,
    History,
    Workflow(usize),
}

#[derive(Clone, Debug, Default)]
pub struct HotkeyStatus {
    pub registered: usize,
    pub hook_count: usize,
    pub failures: Vec<String>,
    pub hook_installed: bool,
}

static HOTKEY_ACTIONS: OnceLock<Mutex<HashMap<i32, HotkeyAction>>> = OnceLock::new();
static HOTKEY_STATUS: OnceLock<Mutex<HotkeyStatus>> = OnceLock::new();

fn action_map() -> MutexGuard<'static, HashMap<i32, HotkeyAction>> {
    HOTKEY_ACTIONS.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner())
}

fn status_lock() -> MutexGuard<'static, HotkeyStatus> {
    HOTKEY_STATUS.get_or_init(|| Mutex::new(HotkeyStatus::default())).lock().unwrap_or_else(|e| e.into_inner())
}

pub fn hotkey_status() -> HotkeyStatus {
    status_lock().clone()
}

pub fn shared() -> &'static Mutex<Shared> {
    SHARED.get_or_init(|| {
        Mutex::new(Shared {
            paths: Paths::detect(),
            cfg: Config::default(),
            host: 0,
            app_icon: 0,
            hook: 0,
            pending: None,
            recording_active: false,
            overlay_active: false,
        })
    })
}

pub fn lock_shared() -> MutexGuard<'static, Shared> {
    shared().lock().unwrap_or_else(|e| e.into_inner())
}

pub fn cfg() -> Config {
    lock_shared().cfg.clone()
}

pub fn paths() -> Paths {
    lock_shared().paths.clone()
}

pub fn theme() -> Theme {
    Theme::from_mode(cfg().theme)
}

pub fn host_hwnd() -> isize {
    HOST_HWND.load(Ordering::SeqCst)
}

pub fn init_shared() {
    let paths = Paths::detect();
    paths.ensure_dirs();
    let existed = paths.config_file.exists();
    let (cfg, warn) = Config::load(&paths.config_file);
    if let Some(w) = warn {
        paths.log(&w);
    }
    if !existed {
        let _ = cfg.save(&paths.config_file);
    }
    // The history database opens lazily on first use (history window, saved
    // capture): startup does not pay for SQLite and idle holds no DB pages.
    let mut sh = lock_shared();
    sh.paths = paths;
    sh.cfg = cfg;
}

pub fn save_config_file(cfg: &Config, paths: &Paths) -> Result<(), String> {
    cfg.save(&paths.config_file)
}

/// Called by Settings after it changes configuration. Applies tray/hotkey/theme
/// side effects that need to happen immediately.
pub fn apply_config_change(theme_changed: bool, hotkeys_changed: bool) {
    if hotkeys_changed {
        register_all_hotkeys();
    }
    if theme_changed {
        refresh_open_windows();
    }
    update_tray_tip();
}

pub fn refresh_open_windows() {
    unsafe {
        let host = host_hwnd();
        if host == 0 {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd_from_isize(host), Some(&mut pid));
        let _ = EnumWindows(Some(enum_refresh), LPARAM(pid as isize));
    }
}

unsafe extern "system" fn enum_refresh(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == lparam.0 as u32 {
        let _ = PostMessageW(hwnd, WM_APP_REFRESH, WPARAM(0), LPARAM(0));
    }
    BOOL(1)
}

/// Post a boxed payload to the host window. The host handler takes ownership.
pub fn post_boxed<T>(msg: u32, value: Box<T>) -> bool {
    let host = host_hwnd();
    if host == 0 {
        return false;
    }
    let raw = Box::into_raw(value) as isize;
    let ok = unsafe { PostMessageW(hwnd_from_isize(host), msg, WPARAM(0), LPARAM(raw)).is_ok() };
    if !ok {
        unsafe {
            drop(Box::from_raw(raw as *mut T));
        }
    }
    ok
}

pub fn notify_history_changed() {
    let host = host_hwnd();
    if host != 0 {
        unsafe {
            let _ = PostMessageW(hwnd_from_isize(host), WM_HISTORY_CHANGED, WPARAM(0), LPARAM(0));
        }
    }
}

// ---- tray -----------------------------------------------------------------

fn with_tray_data(hwnd: HWND, icon: HICON, tip: &str, flags: u32, callback: bool) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW::default();
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = TRAY_UID;
    data.uFlags = NOTIFY_ICON_DATA_FLAGS(flags);
    if callback {
        data.uCallbackMessage = WM_APP_TRAY;
    }
    if icon.0 != std::ptr::null_mut() {
        data.hIcon = icon;
    }
    let t: Vec<u16> = tip.encode_utf16().take(127).collect();
    for (i, c) in t.iter().enumerate() {
        data.szTip[i] = *c;
    }
    data
}

fn add_tray_icon() {
    let (host, icon) = {
        let sh = lock_shared();
        (sh.host, sh.app_icon)
    };
    if host == 0 {
        return;
    }
    unsafe {
        let data = with_tray_data(
            hwnd_from_isize(host),
            HICON(icon as *mut std::ffi::c_void),
            "RustSnip — click to capture",
            (NIF_MESSAGE | NIF_ICON | NIF_TIP).0,
            true,
        );
        let _ = Shell_NotifyIconW(NIM_ADD, &data);
    }
}

fn remove_tray_icon() {
    let host = host_hwnd();
    if host == 0 {
        return;
    }
    unsafe {
        let data = with_tray_data(hwnd_from_isize(host), HICON::default(), "", 0, false);
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
    }
}

fn update_tray_tip() {
    let host = host_hwnd();
    if host == 0 {
        return;
    }
    unsafe {
        let data = with_tray_data(hwnd_from_isize(host), HICON::default(), "RustSnip — click to capture", NIF_TIP.0, false);
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

fn hotkey_hint(text: &str) -> String {
    if text.trim().is_empty() {
        String::new()
    } else {
        format!("\t{}", text.trim())
    }
}

fn menu_add(menu: HMENU, id: usize, label: &str, enabled: bool) {
    let w = wide(label);
    let flags = if enabled { MF_STRING } else { MF_STRING | MF_GRAYED };
    unsafe {
        let _ = AppendMenuW(menu, flags, id, PCWSTR(w.as_ptr()));
    }
}

fn show_tray_menu(hwnd: HWND) {
    let (cfg, (cx, cy)) = {
        let c = cfg();
        let p = cursor_pos();
        (c, p)
    };
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        menu_add(menu, CMD_SETTINGS, "Open RustSnip", true);
        menu_add(menu, CMD_HISTORY, &format!("History{}", hotkey_hint(&cfg.hotkeys.history)), true);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        // Capture submenu: one place for every screenshot mode.
        let Ok(capture) = CreatePopupMenu() else { return };
        menu_add(capture, CMD_REGION, &format!("Region{}", hotkey_hint(&cfg.hotkeys.region)), true);
        menu_add(capture, CMD_WINDOW, &format!("Window{}", hotkey_hint(&cfg.hotkeys.window)), true);
        menu_add(capture, CMD_MONITOR, "Monitor", true);
        menu_add(capture, CMD_FULLSCREEN, &format!("Fullscreen{}", hotkey_hint(&cfg.hotkeys.fullscreen)), true);
        menu_add(capture, CMD_FREEFORM, "Freeform", true);
        menu_add(capture, CMD_MULTI, "Multi-region", true);
        menu_add(capture, CMD_SCROLL, &format!("Scrolling{}", hotkey_hint(&cfg.hotkeys.scrolling)), true);
        menu_add(capture, CMD_LAST_REGION, &format!("Last region{}", hotkey_hint(&cfg.hotkeys.last_region)), cfg.last_region.is_some());
        let delay_s = cfg.capture_delay_ms as f64 / 1000.0;
        menu_add(capture, CMD_DELAYED, &format!("Delayed ({delay_s:.0} s)"), true);
        let capture_w = wide("Capture");
        let _ = AppendMenuW(menu, MF_POPUP, capture.0 as usize, PCWSTR(capture_w.as_ptr()));
        // Record submenu.
        let Ok(record) = CreatePopupMenu() else { return };
        menu_add(record, CMD_REC_MP4, &format!("Record video (MP4){}", hotkey_hint(&cfg.hotkeys.record_mp4)), true);
        menu_add(record, CMD_REC_GIF, &format!("Record animated GIF{}", hotkey_hint(&cfg.hotkeys.record_gif)), true);
        let record_w = wide("Record");
        let _ = AppendMenuW(menu, MF_POPUP, record.0 as usize, PCWSTR(record_w.as_ptr()));
        // Tools submenu
        let Ok(tools) = CreatePopupMenu() else { return };
        menu_add(tools, CMD_OCR, &format!("Extract text (OCR){}", hotkey_hint(&cfg.hotkeys.ocr)), true);
        menu_add(tools, CMD_QR_SCAN, &format!("Scan QR code from screen{}", hotkey_hint(&cfg.hotkeys.qr_scan)), true);
        menu_add(tools, CMD_QR_GEN, "Generate QR code…", true);
        menu_add(tools, CMD_COLOR, &format!("Color picker{}", hotkey_hint(&cfg.hotkeys.color_picker)), true);
        menu_add(tools, CMD_RULER, "Screen ruler", true);
        let _ = AppendMenuW(tools, MF_SEPARATOR, 0, PCWSTR::null());
        menu_add(tools, CMD_IMAGE_TOOLS, "Image tools…", true);
        menu_add(tools, CMD_VIDEO_TOOLS, "Video tools…", true);
        let tools_w = wide("Tools");
        let _ = AppendMenuW(menu, MF_POPUP, tools.0 as usize, PCWSTR(tools_w.as_ptr()));
        if !cfg.workflows.is_empty() {
            let Ok(wf) = CreatePopupMenu() else { return };
            for (i, w) in cfg.workflows.iter().enumerate() {
                menu_add(wf, CMD_WORKFLOW_BASE + i, &format!("{}{}", w.name, hotkey_hint(&w.hotkey)), true);
            }
            let wf_w = wide("Workflows");
            let _ = AppendMenuW(menu, MF_POPUP, wf.0 as usize, PCWSTR(wf_w.as_ptr()));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        menu_add(menu, CMD_OPEN_FOLDER, "Open captures folder", true);
        menu_add(menu, CMD_EXIT, "Exit RustSnip", true);
        let _ = SetMenuDefaultItem(menu, CMD_SETTINGS as u32, 0);
        force_foreground(hwnd.0 as isize);
        let cmd = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_TOPALIGN | TPM_LEFTALIGN, cx, cy, 0, hwnd, None);
        let _ = DestroyMenu(menu);
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let id = cmd.0 as usize;
        if id != 0 {
            handle_menu_command(id);
        }
    }
}

// ---- hotkeys --------------------------------------------------------------

fn hotkey_for_action(action: &HotkeyAction, cfg: &Config) -> String {
    match action {
        HotkeyAction::Region => cfg.hotkeys.region.clone(),
        HotkeyAction::Window => cfg.hotkeys.window.clone(),
        HotkeyAction::Fullscreen => cfg.hotkeys.fullscreen.clone(),
        HotkeyAction::LastRegion => cfg.hotkeys.last_region.clone(),
        HotkeyAction::Scrolling => cfg.hotkeys.scrolling.clone(),
        HotkeyAction::RecordMp4 => cfg.hotkeys.record_mp4.clone(),
        HotkeyAction::RecordGif => cfg.hotkeys.record_gif.clone(),
        HotkeyAction::ColorPicker => cfg.hotkeys.color_picker.clone(),
        HotkeyAction::Ocr => cfg.hotkeys.ocr.clone(),
        HotkeyAction::QrScan => cfg.hotkeys.qr_scan.clone(),
        HotkeyAction::History => cfg.hotkeys.history.clone(),
        HotkeyAction::Workflow(i) => cfg.workflows.get(*i).map(|w| w.hotkey.clone()).unwrap_or_default(),
    }
}

pub fn unregister_all_hotkeys() {
    let host = host_hwnd();
    let mut map = action_map();
    for id in map.keys() {
        if host != 0 {
            unsafe {
                let _ = UnregisterHotKey(hwnd_from_isize(host), *id);
            }
        }
    }
    map.clear();
    hotkeys::set_hook_entries(Vec::new());
}

pub fn register_all_hotkeys() {
    unregister_all_hotkeys();
    let host = host_hwnd();
    if host == 0 {
        return;
    }
    let cfg = cfg();
    if cfg.default_screenshot_tool {
        // Keep the Windows Print Screen switch off. Windows updates and the
        // Settings app can turn it back on while RustSnip is running, and the
        // Win+Shift+S takeover depends on Print Screen staying with RustSnip.
        let _ = crate::platform::set_print_screen_opens_windows_tool(false);
    }
    let mut actions: Vec<HotkeyAction> = vec![
        HotkeyAction::Region,
        HotkeyAction::Window,
        HotkeyAction::Fullscreen,
        HotkeyAction::LastRegion,
        HotkeyAction::Scrolling,
        HotkeyAction::RecordMp4,
        HotkeyAction::RecordGif,
        HotkeyAction::ColorPicker,
        HotkeyAction::Ocr,
        HotkeyAction::QrScan,
        HotkeyAction::History,
    ];
    for (i, w) in cfg.workflows.iter().enumerate() {
        if !w.hotkey.trim().is_empty() {
            actions.push(HotkeyAction::Workflow(i));
        }
    }
    let mut next_id = 1i32;
    let mut map = action_map();
    let mut hook_entries: Vec<HookEntry> = Vec::new();
    let mut seen: HashSet<(u32, u32)> = HashSet::new();
    let mut status = HotkeyStatus::default();
    status.hook_installed = lock_shared().hook != 0;
    for action in actions {
        let text = hotkey_for_action(&action, &cfg);
        if text.trim().is_empty() {
            continue;
        }
        let label = action_label(&action, &cfg);
        let parsed = match hotkeys::parse_hotkey(&text) {
            Ok(Some(p)) => p,
            Ok(None) => continue,
            Err(e) => {
                status.failures.push(format!("{label}: {e}"));
                continue;
            }
        };
        if !seen.insert((parsed.mods, parsed.vk)) {
            status.failures.push(format!("{label}: `{}` is already used by another shortcut.", text.trim()));
            continue;
        }
        let id = next_id;
        next_id += 1;
        if parsed.vk == hotkeys::VK_SNAPSHOT_U {
            hook_entries.push(HookEntry { id, mods: parsed.mods, vk: parsed.vk });
            map.insert(id, action);
            status.hook_count += 1;
        } else {
            let mods = HOT_KEY_MODIFIERS(parsed.mods | 0x4000); // MOD_NOREPEAT
            let res = unsafe { RegisterHotKey(hwnd_from_isize(host), id, mods, parsed.vk) };
            match res {
                Ok(()) => {
                    map.insert(id, action);
                    status.registered += 1;
                }
                Err(e) => {
                    status.failures.push(format!("{label}: `{}` is unavailable ({e}).", text.trim()));
                }
            }
        }
    }
    // Win+Shift+S belongs to Windows. When RustSnip is the default screenshot
    // tool, the keyboard hook takes it over and fires a Region capture. It uses
    // its own action id, so Win+Shift+S keeps working even when the Region
    // shortcut is cleared or cannot be registered.
    hotkeys::set_win_shift_s(if cfg.default_screenshot_tool { Some(hotkeys::WIN_SHIFT_S_ACTION) } else { None });
    hotkeys::set_hook_entries(hook_entries);
    *status_lock() = status;
}

fn action_label(action: &HotkeyAction, cfg: &Config) -> String {
    match action {
        HotkeyAction::Region => "Region capture".into(),
        HotkeyAction::Window => "Window capture".into(),
        HotkeyAction::Fullscreen => "Fullscreen capture".into(),
        HotkeyAction::LastRegion => "Last region capture".into(),
        HotkeyAction::Scrolling => "Scrolling capture".into(),
        HotkeyAction::RecordMp4 => "Record MP4".into(),
        HotkeyAction::RecordGif => "Record GIF".into(),
        HotkeyAction::ColorPicker => "Color picker".into(),
        HotkeyAction::Ocr => "OCR from region".into(),
        HotkeyAction::QrScan => "Scan QR from region".into(),
        HotkeyAction::History => "Capture history".into(),
        HotkeyAction::Workflow(i) => format!("Workflow `{}`", cfg.workflows.get(*i).map(|w| w.name.as_str()).unwrap_or("?")),
    }
}

/// Used by the Settings hotkey editor: unregister everything so the chosen
/// combination reaches the Settings window instead of firing a capture.
pub fn suspend_hotkeys_for_capture() {
    unregister_all_hotkeys();
    hotkeys::set_hook_suspended(true);
    crate::overlay::set_hotkeys_suppressed(true);
}

pub fn resume_hotkeys_after_capture() {
    hotkeys::set_hook_suspended(false);
    crate::overlay::set_hotkeys_suppressed(false);
    register_all_hotkeys();
}

// ---- actions and commands -------------------------------------------------

pub fn handle_menu_command(id: usize) {
    if id >= CMD_WORKFLOW_BASE {
        run_workflow(id - CMD_WORKFLOW_BASE);
        return;
    }
    match id {
        CMD_REGION => schedule_capture(StartMode::Region, None, 0),
        CMD_WINDOW => schedule_capture(StartMode::Window, None, 0),
        CMD_MONITOR => schedule_capture(StartMode::Monitor, None, 0),
        CMD_FULLSCREEN => schedule_capture(StartMode::Fullscreen, None, 0),
        CMD_FREEFORM => schedule_capture(StartMode::Freeform, None, 0),
        CMD_MULTI => schedule_capture(StartMode::Multi, None, 0),
        CMD_SCROLL => schedule_capture(StartMode::Scrolling, None, 0),
        CMD_LAST_REGION => schedule_capture(StartMode::LastRegion, None, 0),
        CMD_DELAYED => {
            let d = cfg().capture_delay_ms.max(500);
            schedule_capture(StartMode::Region, None, d)
        }
        CMD_REC_MP4 => schedule_capture(StartMode::RecordMp4, None, 0),
        CMD_REC_GIF => schedule_capture(StartMode::RecordGif, None, 0),
        CMD_OCR => schedule_capture(StartMode::Ocr, None, 0),
        CMD_QR_SCAN => schedule_capture(StartMode::QrScan, None, 0),
        CMD_QR_GEN => crate::qr_ui::open_qr_generator(),
        CMD_COLOR => schedule_capture(StartMode::ColorPicker, None, 0),
        CMD_RULER => schedule_capture(StartMode::Ruler, None, 0),
        CMD_IMAGE_TOOLS => crate::image_tools::open_image_tools(),
        CMD_VIDEO_TOOLS => crate::video_tools::open_video_tools(),
        CMD_HISTORY => crate::history::open_history(),
        CMD_SETTINGS => crate::settings::open_settings(),
        CMD_OPEN_FOLDER => {
            let c = cfg();
            let p = paths();
            let dir = p.effective_save_dir(&c);
            let _ = std::fs::create_dir_all(&dir);
            shell_open_path(&dir.to_string_lossy());
        }
        CMD_EXIT => exit_app(),
        _ => {}
    }
}

pub fn invoke_hotkey_action(action: HotkeyAction) {
    match action {
        HotkeyAction::Region => schedule_capture(StartMode::Region, None, 0),
        HotkeyAction::Window => schedule_capture(StartMode::Window, None, 0),
        HotkeyAction::Fullscreen => schedule_capture(StartMode::Fullscreen, None, 0),
        HotkeyAction::LastRegion => schedule_capture(StartMode::LastRegion, None, 0),
        HotkeyAction::Scrolling => schedule_capture(StartMode::Scrolling, None, 0),
        HotkeyAction::RecordMp4 => schedule_capture(StartMode::RecordMp4, None, 0),
        HotkeyAction::RecordGif => schedule_capture(StartMode::RecordGif, None, 0),
        HotkeyAction::ColorPicker => schedule_capture(StartMode::ColorPicker, None, 0),
        HotkeyAction::Ocr => schedule_capture(StartMode::Ocr, None, 0),
        HotkeyAction::QrScan => schedule_capture(StartMode::QrScan, None, 0),
        HotkeyAction::History => crate::history::open_history(),
        HotkeyAction::Workflow(i) => run_workflow(i),
    }
}

pub fn quick_auto(label: &str) -> AutoRun {
    let cfg = cfg();
    AutoRun { tasks: cfg.quick_tasks, upload_destination: String::new(), label: label.to_string(), notify: cfg.quick_tasks.notify }
}

pub fn run_workflow(index: usize) {
    let cfg = cfg();
    let Some(w) = cfg.workflows.get(index).cloned() else {
        crate::toast::show("Workflow not found", "The selected workflow no longer exists.", crate::toast::ToastKind::Error);
        return;
    };
    let confirm_url = w.tasks.upload && w.tasks.copy_url;
    let auto = AutoRun {
        tasks: w.tasks,
        upload_destination: w.upload_destination.clone(),
        label: w.name.clone(),
        notify: if confirm_url { w.tasks.notify } else { w.tasks.notify },
    };
    let mode = match w.mode {
        WorkflowMode::Region => StartMode::Region,
        WorkflowMode::Window => StartMode::Window,
        WorkflowMode::Monitor => StartMode::Monitor,
        WorkflowMode::Fullscreen => StartMode::Fullscreen,
        WorkflowMode::Freeform => StartMode::Freeform,
        WorkflowMode::MultiRegion => StartMode::Multi,
        WorkflowMode::Scrolling => StartMode::Scrolling,
        WorkflowMode::LastRegion => StartMode::LastRegion,
    };
    schedule_capture(mode, Some(auto), w.delay_ms);
}

pub fn schedule_capture(mode: StartMode, auto: Option<AutoRun>, delay_ms: u32) {
    let host = host_hwnd();
    if host == 0 {
        return;
    }
    if delay_ms > 0 {
        {
            let mut sh = lock_shared();
            sh.pending = Some(PendingCapture { mode, auto });
        }
        unsafe {
            let _ = KillTimer(hwnd_from_isize(host), TIMER_CAPTURE_DELAY);
            SetTimer(hwnd_from_isize(host), TIMER_CAPTURE_DELAY, delay_ms, None);
        }
        let secs = (delay_ms as f64 / 1000.0).ceil() as u32;
        crate::toast::show("Capture scheduled", &format!("The overlay opens in {secs} second{}.", if secs == 1 { "" } else { "s" }), crate::toast::ToastKind::Info);
        return;
    }
    begin_capture_now(mode, auto);
}

pub fn begin_capture_now(mode: StartMode, auto: Option<AutoRun>) {
    let paths = paths();
    let cfg = cfg();
    // Last region and automated fullscreen/monitor workflows bypass the overlay.
    match mode {
        StartMode::LastRegion => {
            let Some(rect) = cfg.last_region else {
                crate::toast::show("No last region yet", "Capture a region first; RustSnip remembers it for next time.", crate::toast::ToastKind::Info);
                return;
            };
            let mon = monitor_from_rect(rect).unwrap_or_else(primary_monitor);
            let screen = IntRect::new(0, 0, mon.rect.w.max(1), mon.rect.h.max(1));
            let _ = screen;
            match crate::capture::capture_region_rgba(rect) {
                Ok(img) => {
                    let (tasks, dest, _label) = match auto {
                        Some(a) => (a.tasks, a.upload_destination, a.label),
                        None => (cfg.quick_tasks, String::new(), "Quick capture".to_string()),
                    };
                    finish_image_tasks(img, &tasks, &dest, "last-region");
                }
                Err(e) => crate::toast::show("Capture failed", &e, crate::toast::ToastKind::Error),
            }
            return;
        }
        StartMode::Fullscreen if auto.is_some() => {
            let a = auto.unwrap();
            match crate::capture::capture_screen() {
                Ok(frame) => {
                    let img = frame.crop_rgba(frame.rect);
                    finish_image_tasks(img, &a.tasks, &a.upload_destination, "fullscreen");
                }
                Err(e) => crate::toast::show("Capture failed", &e, crate::toast::ToastKind::Error),
            }
            return;
        }
        StartMode::Monitor if auto.is_some() => {
            let a = auto.unwrap();
            let (cx, cy) = cursor_pos();
            let mon = monitor_from_point(cx, cy).unwrap_or_else(primary_monitor);
            match crate::capture::capture_region_rgba(mon.rect) {
                Ok(img) => finish_image_tasks(img, &a.tasks, &a.upload_destination, "monitor"),
                Err(e) => crate::toast::show("Capture failed", &e, crate::toast::ToastKind::Error),
            }
            return;
        }
        _ => {}
    }
    if lock_shared().recording_active {
        crate::toast::show("Recording in progress", "Stop the current recording before starting another capture.", crate::toast::ToastKind::Warning);
        return;
    }
    overlay::show_overlay(mode, auto);
    let _ = paths;
}

/// Apply a set of post-capture tasks on the UI thread. Heavy work (saving,
/// upload, OCR, QR) is dispatched to background threads.
pub fn finish_image_tasks(img: image::RgbaImage, tasks: &Tasks, upload_dest: &str, source: &str) {
    let cfg = cfg();
    let paths = paths();
    let (w, h) = (img.width(), img.height());
    let mut did_copy = false;
    if tasks.copy_image {
        match crate::clipboard::copy_image(&img) {
            Ok(()) => did_copy = true,
            Err(e) => crate::toast::show("Clipboard busy", &e, crate::toast::ToastKind::Warning),
        }
    }
    if tasks.pin {
        crate::pin::open_pin(img.clone());
    }
    if tasks.ocr {
        pipeline::ocr_async(img.clone(), true);
    }
    if tasks.qr_scan {
        pipeline::qr_scan_async(img.clone(), true);
    }
    let mut async_save_or_upload = false;
    if tasks.upload {
        pipeline::upload_async(img.clone(), cfg.clone(), paths.clone(), upload_dest.to_string(), tasks.save_file, tasks.copy_url, tasks.notify, source);
        async_save_or_upload = true;
    } else if tasks.save_file {
        pipeline::save_async(img.clone(), cfg.clone(), paths.clone(), source, !tasks.notify);
        async_save_or_upload = true;
    }
    if did_copy && !async_save_or_upload && tasks.notify && !tasks.ocr && !tasks.qr_scan && !tasks.pin {
        crate::toast::show("Copied to clipboard", &format!("{w} × {h} image is ready to paste."), crate::toast::ToastKind::Success);
    }
    if tasks.notify && !async_save_or_upload && !did_copy && !tasks.ocr && !tasks.qr_scan && !tasks.pin {
        crate::toast::show("Nothing to do", "This workflow has no tasks enabled.", crate::toast::ToastKind::Warning);
    }
}

/// Called from every top-level window when it is destroyed. When no other
/// RustSnip window is still visible, the shared render caches are dropped and
/// the working set is trimmed, so an idle tray process gives memory back.
pub fn on_ui_window_destroyed(closing: isize) {
    struct Ctx {
        own: u32,
        closing: isize,
        others: bool,
    }
    unsafe extern "system" fn scan(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        if hwnd.0 as isize == ctx.closing || !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == ctx.own {
            ctx.others = true;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut ctx = Ctx { own: unsafe { GetCurrentProcessId() }, closing, others: false };
    unsafe {
        let _ = EnumWindows(Some(scan), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    if !ctx.others {
        crate::gfx::release_idle_gfx();
        trim_working_set();
    }
}

pub fn exit_app() {
    if lock_shared().recording_active {
        crate::toast::show("Recording in progress", "Stop the recording before exiting RustSnip.", crate::toast::ToastKind::Warning);
        return;
    }
    let host = host_hwnd();
    if host != 0 {
        unsafe {
            let _ = PostMessageW(hwnd_from_isize(host), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

// ---- host window ----------------------------------------------------------

fn handle_save_done(payload: Box<SaveDone>) {
    match payload.outcome {
        Ok(path) => {
            if !payload.silent {
                crate::toast::show("Saved", &format!("{}", path.display()), crate::toast::ToastKind::Success);
            }
        }
        Err(e) => crate::toast::show("Save failed", &e, crate::toast::ToastKind::Error),
    }
}

fn handle_upload_done(payload: Box<UploadDone>) {
    match payload.outcome {
        Ok(out) => {
            let mut copied = false;
            if payload.copy_url && !out.url.is_empty() {
                copied = crate::clipboard::copy_text(&out.url).is_ok();
            }
            if payload.notify {
                let title = format!("Uploaded to {}", if payload.dest_name.is_empty() { "destination" } else { &payload.dest_name });
                let body = if copied { format!("{} · Copied to clipboard", out.url) } else { out.url.clone() };
                crate::toast::show(&title, &body, crate::toast::ToastKind::Success);
            }
        }
        Err(e) => crate::toast::show("Upload failed", &e, crate::toast::ToastKind::Error),
    }
}

fn url_like(s: &str) -> Option<String> {
    let t = s.trim();
    if t.starts_with("http://") || t.starts_with("https://") {
        Some(t.to_string())
    } else {
        None
    }
}

fn handle_ocr_done(payload: Box<OcrDone>) {
    match payload.outcome {
        Ok(text) => {
            if payload.copy {
                let _ = crate::clipboard::copy_text(&text);
            }
            let link = url_like(&text);
            let subtitle = if payload.copy { "Recognized locally with Windows OCR · copied to clipboard" } else { "Recognized locally with Windows OCR" };
            crate::textview::open_result("Recognized text", subtitle, &text, link);
        }
        Err(e) => crate::toast::show("OCR", &e, crate::toast::ToastKind::Info),
    }
}

fn handle_qr_done(payload: Box<QrDone>) {
    match payload.outcome {
        Ok(text) => {
            if payload.copy {
                let _ = crate::clipboard::copy_text(&text);
            }
            let link = url_like(&text);
            crate::textview::open_result("QR code decoded", "Content copied to clipboard", &text, link);
        }
        Err(e) => crate::toast::show("QR scan", &e, crate::toast::ToastKind::Info),
    }
}

fn handle_media_done(payload: Box<MediaDone>) {
    match payload.outcome {
        Ok(path) => {
            if payload.notify {
                let title = match payload.kind {
                    MediaKind::RecordMp4 => "Recording saved",
                    MediaKind::RecordGif => "GIF saved",
                    MediaKind::Conversion => "Video exported",
                };
                let body = if payload.detail.is_empty() { path.to_string_lossy().to_string() } else { format!("{} · {}", path.display(), payload.detail) };
                crate::toast::show(title, &body, crate::toast::ToastKind::Success);
            }
        }
        Err(e) => {
            let title = match payload.kind {
                MediaKind::RecordMp4 | MediaKind::RecordGif => "Recording failed",
                MediaKind::Conversion => "Export failed",
            };
            crate::toast::show(title, &e, crate::toast::ToastKind::Error);
        }
    }
    let _ = MediaKind::RecordGif;
}

fn handle_host_message(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_APP_TRAY => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            match ev {
                x if x == WM_LBUTTONUP as u32 => handle_menu_command(CMD_REGION),
                x if x == WM_LBUTTONDBLCLK as u32 => handle_menu_command(CMD_REGION),
                x if x == WM_RBUTTONUP as u32 || x == WM_CONTEXTMENU as u32 => show_tray_menu(hwnd),
                _ => {}
            }
            Some(LRESULT(0))
        }
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            if id != 0 {
                handle_menu_command(id);
            }
            Some(LRESULT(0))
        }
        WM_HOTKEY => {
            let id = wparam.0 as i32;
            let action = action_map().get(&id).cloned();
            if let Some(a) = action {
                invoke_hotkey_action(a);
            }
            Some(LRESULT(0))
        }
        hotkeys::WM_APP_HOOK_ACTION => {
            let id = wparam.0 as i32;
            if id == hotkeys::WIN_SHIFT_S_ACTION {
                invoke_hotkey_action(HotkeyAction::Region);
            } else if let Some(a) = action_map().get(&id).cloned() {
                invoke_hotkey_action(a);
            }
            Some(LRESULT(0))
        }
        WM_TIMER => {
            if wparam.0 == TIMER_CAPTURE_DELAY {
                unsafe {
                    let _ = KillTimer(hwnd, TIMER_CAPTURE_DELAY);
                }
                let pending = lock_shared().pending.take();
                if let Some(p) = pending {
                    begin_capture_now(p.mode, p.auto);
                }
            }
            Some(LRESULT(0))
        }
        WM_APP_SAVE_DONE => {
            if lparam.0 != 0 {
                let p = unsafe { Box::from_raw(lparam.0 as *mut SaveDone) };
                handle_save_done(p);
            }
            Some(LRESULT(0))
        }
        WM_APP_UPLOAD_DONE => {
            if lparam.0 != 0 {
                let p = unsafe { Box::from_raw(lparam.0 as *mut UploadDone) };
                handle_upload_done(p);
            }
            Some(LRESULT(0))
        }
        WM_APP_OCR_DONE => {
            if lparam.0 != 0 {
                let p = unsafe { Box::from_raw(lparam.0 as *mut OcrDone) };
                handle_ocr_done(p);
            }
            Some(LRESULT(0))
        }
        WM_APP_QR_DONE => {
            if lparam.0 != 0 {
                let p = unsafe { Box::from_raw(lparam.0 as *mut QrDone) };
                handle_qr_done(p);
            }
            Some(LRESULT(0))
        }
        WM_APP_MEDIA_DONE => {
            if lparam.0 != 0 {
                let p = unsafe { Box::from_raw(lparam.0 as *mut MediaDone) };
                handle_media_done(p);
            }
            Some(LRESULT(0))
        }
        WM_HISTORY_CHANGED => {
            crate::history::notify_changed();
            Some(LRESULT(0))
        }
        WM_APP_SHOW_SETTINGS => {
            crate::settings::open_settings();
            Some(LRESULT(0))
        }
        WM_APP_COMMAND => {
            let id = wparam.0 as usize;
            if id != 0 {
                handle_menu_command(id);
            }
            Some(LRESULT(0))
        }
        _ => None,
    }
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // TaskbarCreated is a registered message; re-add the tray icon if Explorer restarts.
    if msg == taskbar_created_msg() && msg != 0 {
        add_tray_icon();
        return LRESULT(0);
    }
    if let Some(r) = handle_host_message(hwnd, msg, wparam, lparam) {
        return r;
    }
    match msg {
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            remove_tray_icon();
            unregister_all_hotkeys();
            let hook = lock_shared().hook;
            hotkeys::uninstall_keyboard_hook(hook);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn taskbar_created_msg() -> u32 {
    static MSG: OnceLock<u32> = OnceLock::new();
    *MSG.get_or_init(|| unsafe {
        let name = wide("TaskbarCreated");
        RegisterWindowMessageW(PCWSTR(name.as_ptr()))
    })
}

fn register_host_class(icon: HICON) {
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(host_proc),
            hInstance: hinstance(),
            hIcon: icon,
            lpszClassName: windows::core::w!("RustSnipHost"),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
}

/// Entry point after command-line handling. Returns the process exit code.
pub fn run() -> i32 {
    set_dpi_awareness();
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    // Developer snapshots (RUSTSNIP_SNAPSHOT_DIR) run without the single-instance
    // lock, tray icon, hotkeys or registry sync, so they never touch a live
    // RustSnip session.
    let snapshot = std::env::var_os("RUSTSNIP_SNAPSHOT_DIR").is_some();
    let host_mutex = if snapshot {
        None
    } else {
        Some(unsafe { CreateMutexW(None, true, windows::core::w!("Local\\RustSnip.SingleInstance")) })
    };
    let already = matches!(&host_mutex, Some(Ok(_))) && unsafe { GetLastError() == ERROR_ALREADY_EXISTS };
    if already {
        forward_to_running_instance();
        if let Some(Ok(h)) = host_mutex {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
        return 0;
    }
    init_shared();
    let icon = make_app_icon(32);
    {
        let mut sh = lock_shared();
        sh.app_icon = icon.0 as isize;
    }
    register_host_class(icon);
    crate::toast::register(icon);
    crate::overlay::register(icon);
    crate::pin::register(icon);
    crate::textview::register(icon);
    crate::settings::register(icon);
    crate::qr_ui::register(icon);
    crate::image_tools::register(icon);
    crate::video_tools::register(icon);
    crate::recording::register(icon);
    crate::scrolling::register(icon);
    let class_w = wide("RustSnipHost");
    let title_w = wide("RustSnipHost");
    let hwnd = unsafe {
        match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            hinstance(),
            None,
        ) {
            Ok(h) => h,
            Err(e) => {
                paths().log(&format!("failed to create host window: {e}"));
                return 1;
            }
        }
    };
    let host_isize = hwnd.0 as isize;
    HOST_HWND.store(host_isize, Ordering::SeqCst);
    {
        let mut sh = lock_shared();
        sh.host = host_isize;
    }
    // Command-line actions for the first instance (also used for automation).
    // Run the requested window before the tray icon, keyboard hook, hotkeys
    // and registry sync, so a tool window or overlay is on screen as early as
    // possible; the tray comes up right after it.
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if let Some(cmd) = parse_cli_command(&args) {
            handle_menu_command(cmd);
        }
    }
    if !snapshot {
        add_tray_icon();
        // Keep the Windows Print Screen switch and the autostart entry in sync
        // with the saved "default screenshot tool" setting.
        if crate::app::cfg().default_screenshot_tool {
            let _ = crate::platform::set_print_screen_opens_windows_tool(false);
            if !crate::platform::autostart_enabled() {
                let _ = crate::platform::set_autostart(true);
            }
        }
        let hook = hotkeys::install_keyboard_hook(host_isize);
        {
            let mut sh = lock_shared();
            sh.hook = hook;
        }
        if hook == 0 {
            paths().log("PrintScreen low-level hook could not be installed; PrintScreen hotkeys are disabled.");
        }
        register_all_hotkeys();
        let status = hotkey_status();
        if !status.failures.is_empty() {
            paths().log(&format!("Hotkey registration issues: {}", status.failures.join("; ")));
        }
    }

    // Idle in the tray: give the start-up pages back to Windows.
    if !snapshot && !already {
        trim_working_set();
    }

    // Message loop
    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if let Some(Ok(h)) = host_mutex {
            let _ = CloseHandle(h);
        }
    }
    // Best-effort clean shutdown of WinRT/COM on the UI thread.
    msg.wParam.0 as i32
}

/// Map command-line flags to a CMD_* id. Shared by the first instance (local
/// automation) and by forwarding to an already running instance.
fn parse_cli_command(args: &[String]) -> Option<usize> {
    let mut want_workflow = false;
    let mut cmd: Option<usize> = None;
    for a in args {
        let l = a.to_ascii_lowercase();
        if want_workflow {
            if let Ok(n) = l.parse::<usize>() {
                cmd = Some(CMD_WORKFLOW_BASE + n);
            }
            want_workflow = false;
            continue;
        }
        match l.as_str() {
            "--settings" => cmd = Some(CMD_SETTINGS),
            "--history" => cmd = Some(CMD_HISTORY),
            "--capture" | "--region" => cmd = Some(CMD_REGION),
            "--window" => cmd = Some(CMD_WINDOW),
            "--monitor" => cmd = Some(CMD_MONITOR),
            "--fullscreen" => cmd = Some(CMD_FULLSCREEN),
            "--freeform" => cmd = Some(CMD_FREEFORM),
            "--multi" => cmd = Some(CMD_MULTI),
            "--scroll" | "--scrolling" => cmd = Some(CMD_SCROLL),
            "--last-region" => cmd = Some(CMD_LAST_REGION),
            "--delayed" => cmd = Some(CMD_DELAYED),
            "--record-mp4" => cmd = Some(CMD_REC_MP4),
            "--record-gif" => cmd = Some(CMD_REC_GIF),
            "--ocr" => cmd = Some(CMD_OCR),
            "--qr-scan" => cmd = Some(CMD_QR_SCAN),
            "--qr" => cmd = Some(CMD_QR_GEN),
            "--color" => cmd = Some(CMD_COLOR),
            "--ruler" => cmd = Some(CMD_RULER),
            "--image-tools" => cmd = Some(CMD_IMAGE_TOOLS),
            "--video-tools" => cmd = Some(CMD_VIDEO_TOOLS),
            "--open-folder" => cmd = Some(CMD_OPEN_FOLDER),
            "--workflow" => want_workflow = true,
            _ => {}
        }
    }
    cmd
}

fn forward_to_running_instance() {
    unsafe {
        let class_w = wide("RustSnipHost");
        let title_w = wide("RustSnipHost");
        // The first instance may still be creating its host window: wait briefly.
        let mut existing = None;
        for _ in 0..30 {
            if let Ok(h) = FindWindowW(PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr())) {
                existing = Some(h);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let Some(hwnd) = existing else { return };
        let args: Vec<String> = std::env::args().skip(1).collect();
        let cmd = parse_cli_command(&args).unwrap_or(CMD_SETTINGS);
        let _ = PostMessageW(hwnd, WM_APP_COMMAND, WPARAM(cmd), LPARAM(0));
        force_foreground(hwnd.0 as isize);
    }
}
