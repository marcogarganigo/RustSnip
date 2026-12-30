//! Main RustSnip window: capture history plus five simple pages (Capture,
//! Video, Shortcuts, Advanced and About). It uses a custom drawn frame (own
//! title bar with the app logo, minimise, maximise and close buttons) instead
//! of the native Windows caption.

use crate::app;
use crate::clipboard;
use crate::config::{
    Config, HotkeysConfig, ImageFormat, Paths, Tasks, ThemeMode, UploadDestination, UploadKind, Workflow, WorkflowMode,
};
use crate::gfx::{Canvas, RenderError, Surface, TAlign, TVAlign, W_MEDIUM, W_REGULAR, W_SEMIBOLD};
use crate::history::{Filter, HistoryStore, KEY_THUMB_BASE};
use crate::hotkeys;
use crate::icons::{draw_icon, Icon};
use crate::platform::*;
use crate::theme::Theme;
use crate::util::{Color, Point, Rect};
use crate::widgets::{ButtonKind, Ctx, IconButtonKind, UiInput, H_CTL, R_LG, R_MD, R_SM, T_TINY, T_TITLE};
use std::path::Path;
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWINDOWATTRIBUTE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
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
    Shortcuts,
    Advanced,
    About,
}

const TABS: [(Tab, Icon, &str); 6] = [
    (Tab::History, Icon::History, "History"),
    (Tab::Capture, Icon::Region, "Capture"),
    (Tab::Video, Icon::Record, "Video"),
    (Tab::Shortcuts, Icon::Settings, "Shortcuts"),
    (Tab::Advanced, Icon::More, "Advanced"),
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

#[derive(Clone, PartialEq, Eq)]
enum Focus {
    HistSearch,
    SaveDir,
    FilePattern,
    HistoryLimit,
    Delay,
    RecFps,
    RecGifFps,
    RecGifMax,
    RecCountdown,
    UploadName(usize),
    UploadFolder(usize),
    UploadImgur(usize),
    UploadUrl(usize),
    UploadField(usize),
    UploadHeaders(usize),
    UploadRespPath(usize),
    UploadRespHeader(usize),
    WorkflowName(usize),
    WorkflowDelay(usize),
}

impl Focus {
    fn is_numeric(&self) -> bool {
        matches!(
            self,
            Focus::HistoryLimit | Focus::Delay | Focus::RecFps | Focus::RecGifFps | Focus::RecGifMax | Focus::RecCountdown | Focus::WorkflowDelay(_)
        )
    }
    fn max_len(&self) -> usize {
        match self {
            Focus::SaveDir => 260,
            Focus::FilePattern => 120,
            Focus::UploadUrl(_) => 500,
            Focus::UploadFolder(_) => 400,
            Focus::UploadHeaders(_) => 500,
            _ => 120,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum HotkeySlot {
    Main(&'static str),
    Workflow(usize),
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
    orig: Config,
    paths: Paths,
    focus: Option<Focus>,
    fbuf: String,
    headers_buf: String,
    capturing: Option<HotkeySlot>,
    upload_sel: usize,
    workflow_sel: usize,
    /// Sub-tab of the Advanced page: 0 = Uploads, 1 = Workflows.
    adv_tab: usize,
    scroll: f32,
    hist: HistoryStore,
    hist_scroll: f32,
    /// History layout: false = thumbnail grid (file manager), true = list.
    hist_view_list: bool,
    status: String,
    error: Option<String>,
    /// RustSnip logo shown on the About page (decoded once from the embedded 256 px asset).
    logo: image::RgbaImage,
    /// Last restored window rect (x, y, w, h): target of the restore animation.
    normal_rect: Option<(i32, i32, i32, i32)>,
    zoom_anim: Option<ZoomAnim>,
    /// True while a zoom animation (including the in-place un-maximise step) runs.
    zoom_busy: bool,
}

pub fn register(icon: HICON) {
    unsafe {
        let class_w = crate::util::wide(CLASS_SETTINGS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            // CS_DBLCLKS is needed for WM_LBUTTONDBLCLK (double-click to open).
            // CS_DROPSHADOW keeps a soft shadow around the rounded window region.
            style: CS_DROPSHADOW | CS_DBLCLKS,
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

// ---- custom title bar -------------------------------------------------------

const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const TITLEBAR_H: f32 = 42.0;
const WINBTN_W: f32 = 40.0;
const WINBTN_H: f32 = 28.0;
const WINBTN_TOP: f32 = 7.0;
const WINBTN_RIGHT: f32 = 6.0;
/// Corner radius of the restored window in logical pixels. Outermost step of
/// the shared radius scale (window 8 -> card 6 -> control 4 -> chip 3): every
/// rounded shape inside the window uses the next smaller step.
const WIN_RADIUS: f32 = 8.0;
/// Sidebar width in logical pixels.
const SIDEBAR_W: f32 = 204.0;
/// Footer height in logical pixels.
const FOOTER_H: f32 = 48.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WinBtn {
    Min,
    Max,
    Close,
}

fn titlebar_h(s: f32) -> f32 {
    TITLEBAR_H * s
}

/// Screen-space-free rectangle of a caption button, in client logical pixels.
fn win_btn_rect(b: WinBtn, cw: f32, s: f32) -> Rect {
    let idx = match b {
        WinBtn::Min => 0.0,
        WinBtn::Max => 1.0,
        WinBtn::Close => 2.0,
    };
    let w = WINBTN_W * s;
    let x = cw - WINBTN_RIGHT * s - (3.0 - idx) * w;
    Rect::new(x, WINBTN_TOP * s, w, WINBTN_H * s)
}

/// Caption button under a client-space point, if any.
fn hit_win_button(x: f32, y: f32, cw: f32, s: f32) -> Option<WinBtn> {
    [WinBtn::Close, WinBtn::Max, WinBtn::Min]
        .into_iter()
        .find(|b| win_btn_rect(*b, cw, s).contains(Point::new(x, y)))
}

/// Invisible frame thickness around a maximised window (DPI scaled). The
/// client rect is inset by this amount so a maximised window fills the work
/// area exactly instead of covering the taskbar.
fn frame_padding(hwnd: HWND) -> i32 {
    unsafe {
        let dpi = GetDpiForWindow(hwnd).max(96);
        GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

/// DWM dark hint on every Windows, plus the rounded-corner preference on
/// Windows 11 (rounded radius 8 px = `WIN_RADIUS`). Windows 10 ignores that
/// attribute, so there the corners come from `apply_window_region` instead.
fn apply_custom_frame(hwnd: HWND, dark: bool) {
    unsafe {
        let v = windows::Win32::Foundation::BOOL(dark as i32);
        let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(20), &v as *const _ as *const std::ffi::c_void, 4);
        if crate::platform::is_windows_11() {
            let pref: u32 = 2; // DWMWCP_ROUND
            let _ = DwmSetWindowAttribute(hwnd, DWMWINDOWATTRIBUTE(33), &pref as *const u32 as *const std::ffi::c_void, 4);
        }
    }
}

/// Windows 10 only: clip the window to a rounded rectangle with the same
/// radius DWM uses on Windows 11 (`WIN_RADIUS`). Maximised windows are square
/// and carry no region. Windows 11 returns here untouched: DWM does the work.
fn apply_window_region(hwnd: HWND) {
    unsafe {
        if crate::platform::is_windows_11() {
            return;
        }
        if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            let _ = SetWindowRgn(hwnd, None, true);
            return;
        }
        let mut r = windows::Win32::Foundation::RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return;
        }
        let s = scale_for_window(hwnd).clamp(1.0, 4.0);
        let rad = ((WIN_RADIUS * s).round() as i32).clamp(1, (w.min(h) / 2).max(1));
        // CreateRoundRectRgn includes the right/bottom edge, hence the +1.
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, rad * 2, rad * 2);
        if rgn.0.is_null() {
            return;
        }
        // SetWindowRgn owns the region on success.
        if SetWindowRgn(hwnd, rgn, true) == 0 {
            let _ = DeleteObject(rgn);
        }
    }
}

/// Duration of the custom maximise/restore animation, in milliseconds.
const ZOOM_MS: f32 = 170.0;
const TIMER_ZOOM: usize = 0x5201;

struct ZoomAnim {
    from: (i32, i32, i32, i32),
    to: (i32, i32, i32, i32),
    to_max: bool,
    start: Instant,
}

fn window_rect(hwnd: HWND) -> (i32, i32, i32, i32) {
    unsafe {
        let mut r = windows::Win32::Foundation::RECT::default();
        let _ = GetWindowRect(hwnd, &mut r);
        (r.left, r.top, r.right - r.left, r.bottom - r.top)
    }
}

/// Monitor work area of the window, in screen coordinates.
fn work_area_screen(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(mon, &mut mi).as_bool() {
            let w = &mi.rcWork;
            Some((w.left, w.top, w.right - w.left, w.bottom - w.top))
        } else {
            None
        }
    }
}

/// Remember the restored rect after a user move/resize, unless an animation or
/// the maximised/minimised state is in control of the window.
fn remember_normal_rect(hwnd: HWND) {
    unsafe {
        if let Some(st) = state(hwnd) {
            if st.zoom_anim.is_none() && !st.zoom_busy && !IsZoomed(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
                let r = window_rect(hwnd);
                if r.2 > 0 && r.3 > 0 {
                    st.normal_rect = Some(r);
                }
            }
        }
    }
}

/// Maximise or restore with a smooth custom glide instead of the native DWM
/// zoom, which squeezes the final-size content into the old rectangle and looks
/// laggy. One ease-out cubic curve, driven by a 10 ms timer.
fn start_zoom(hwnd: HWND, to_max: bool) {
    unsafe {
        let Some(st) = state(hwnd) else { return };
        if IsZoomed(hwnd).as_bool() == to_max || IsIconic(hwnd).as_bool() || st.zoom_busy {
            return;
        }
        let animate = system_animations_enabled() && std::env::var_os("RUSTSNIP_SNAPSHOT_DIR").is_none();
        let Some(wa) = work_area_screen(hwnd) else {
            let _ = ShowWindow(hwnd, if to_max { SW_MAXIMIZE } else { SW_RESTORE });
            return;
        };
        let cur = window_rect(hwnd);
        if !animate || cur.2 <= 0 || cur.3 <= 0 {
            let _ = ShowWindow(hwnd, if to_max { SW_MAXIMIZE } else { SW_RESTORE });
            let _ = InvalidateRect(hwnd, None, false);
            return;
        }
        let target = if to_max { wa } else { st.normal_rect.unwrap_or(cur) };
        if cur == target {
            let _ = ShowWindow(hwnd, if to_max { SW_MAXIMIZE } else { SW_RESTORE });
            return;
        }
        st.zoom_busy = true;
        let from = if to_max {
            st.normal_rect = Some(cur);
            cur
        } else {
            // Leave the maximised state in place, at the work-area rect, with no
            // native zoom: point the restore rect at the work area and restore
            // there. The glide then starts from that rect and ends in the saved one.
            let mut wp = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                flags: WINDOWPLACEMENT_FLAGS(0),
                showCmd: 0,
                ptMinPosition: Default::default(),
                ptMaxPosition: Default::default(),
                rcNormalPosition: Default::default(),
            };
            if GetWindowPlacement(hwnd, &mut wp).is_ok() {
                // rcNormalPosition uses workspace coordinates (relative to the primary work area).
                let mut work = windows::Win32::Foundation::RECT::default();
                let _ = SystemParametersInfoW(
                    SPI_GETWORKAREA,
                    0,
                    Some(&mut work as *mut _ as *mut std::ffi::c_void),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                );
                wp.showCmd = SW_SHOWNORMAL.0 as u32;
                wp.flags = WINDOWPLACEMENT_FLAGS(0);
                wp.rcNormalPosition = windows::Win32::Foundation::RECT {
                    left: wa.0 - work.left,
                    top: wa.1 - work.top,
                    right: wa.0 - work.left + wa.2,
                    bottom: wa.1 - work.top + wa.3,
                };
                let _ = SetWindowPlacement(hwnd, &wp);
            } else {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            window_rect(hwnd)
        };
        st.zoom_anim = Some(ZoomAnim { from, to: target, to_max, start: Instant::now() });
        let _ = SetTimer(hwnd, TIMER_ZOOM, 10, None);
        step_zoom(hwnd);
    }
}

/// One frame of the maximise/restore glide. Time based (not frame based) so the
/// duration is the same on fast and slow machines.
fn step_zoom(hwnd: HWND) {
    unsafe {
        let Some(st) = state(hwnd) else { return };
        let Some(anim) = st.zoom_anim.take() else { return };
        let t = (anim.start.elapsed().as_secs_f32() * 1000.0 / ZOOM_MS).clamp(0.0, 1.0);
        let (fx, fy, fw, fh) = anim.from;
        let (tx, ty, tw, th) = anim.to;
        if t >= 1.0 {
            let _ = KillTimer(hwnd, TIMER_ZOOM);
            st.zoom_busy = false;
            if anim.to_max {
                // Finish in the maximised state; the window is already at the
                // work-area rect, so the native step has zero visible travel.
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            } else {
                let _ = SetWindowPos(hwnd, None, tx, ty, tw, th, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            st.normal_rect = Some(if anim.to_max { anim.from } else { (tx, ty, tw, th) });
            let _ = InvalidateRect(hwnd, None, false);
            return;
        }
        // Ease-out cubic: quick start, soft landing.
        let e = 1.0 - (1.0 - t).powi(3);
        let x = (fx as f32 + (tx - fx) as f32 * e).round() as i32;
        let y = (fy as f32 + (ty - fy) as f32 * e).round() as i32;
        let w = (fw as f32 + (tw - fw) as f32 * e).round() as i32;
        let h = (fh as f32 + (th - fh) as f32 * e).round() as i32;
        st.zoom_anim = Some(anim);
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = InvalidateRect(hwnd, None, false);
    }
}

/// True when Windows' "Animate windows when minimizing and maximizing" switch is on.
fn system_animations_enabled() -> bool {
    #[repr(C)]
    struct AnimInfo {
        cb_size: u32,
        min_animate: i32,
    }
    unsafe {
        let mut info = AnimInfo { cb_size: std::mem::size_of::<AnimInfo>() as u32, min_animate: 1 };
        let ok = SystemParametersInfoW(
            SPI_GETANIMATION,
            info.cb_size,
            Some(&mut info as *mut AnimInfo as *mut std::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        ok.is_ok() && info.min_animate != 0
    }
}

/// Show the main window at once. A layered fade (AnimateWindow) made Windows
/// rebuild the Direct2D swap chain on the first repaint afterwards (~200 ms
/// freeze on the first hover or maximise), so the window opens directly.
fn show_main_window(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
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
        let (w, h) = win_size(s);
        let r = center_on_primary_monitor(w, h);
        let cfg = app::cfg();
        let logo = app_icon_image(256);
        let st = Box::new(SettingsState {
            hwnd: null_hwnd(),
            surface: Surface::new(null_hwnd()),
            input: UiInput::default(),
            theme: app::theme(),
            s,
            cursor_kind: CursorKind::Arrow,
            tab,
            draft: cfg.clone(),
            orig: cfg,
            paths: app::paths(),
            focus: None,
            fbuf: String::new(),
            headers_buf: String::new(),
            capturing: None,
            upload_sel: 0,
            workflow_sel: 0,
            adv_tab: 0,
            scroll: 0.0,
            hist: HistoryStore::default(),
            hist_scroll: 0.0,
            hist_view_list: false,
            status: String::new(),
            error: None,
            logo,
            normal_rect: Some((r.x, r.y, w, h)),
            zoom_anim: None,
            zoom_busy: false,
        });
        let raw = Box::into_raw(st);
        let title_w = crate::util::wide("RustSnip");
        // Standard overlapped frame + WM_NCCALCSIZE returning 0 below: the window
        // looks frameless (no native caption, custom title bar) but keeps the
        // native minimise, restore, maximise, snap and fade animations, which a
        // WS_POPUP window does not get. WS_EX_APPWINDOW keeps the taskbar button
        // and the Alt+Tab entry. The window starts hidden and is shown with the
        // fade-in below (RUSTSNIP_SNAPSHOT_DIR skips the animation).
        let hwnd = match CreateWindowExW(
            WS_EX_APPWINDOW,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            r.x,
            r.y,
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
            apply_custom_frame(hwnd, s_ref.theme.dark);
            apply_window_region(hwnd);
            if s_ref.tab == Tab::History {
                s_ref.hist.reload();
            }
        }
        show_main_window(hwnd);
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
            Focus::HistSearch => self.hist.search.clone(),
            Focus::SaveDir => self.draft.save_dir.clone(),
            Focus::FilePattern => self.draft.file_name_pattern.clone(),
            Focus::HistoryLimit => self.fbuf.clone(),
            Focus::Delay => self.fbuf.clone(),
            Focus::RecFps | Focus::RecGifFps | Focus::RecGifMax | Focus::RecCountdown => self.fbuf.clone(),
            Focus::UploadName(i) => self.draft.uploads.get(*i).map(|u| u.name.clone()).unwrap_or_default(),
            Focus::UploadFolder(i) => match self.draft.uploads.get(*i).map(|u| &u.kind) {
                Some(UploadKind::Folder { folder }) => folder.clone(),
                _ => String::new(),
            },
            Focus::UploadImgur(i) => match self.draft.uploads.get(*i).map(|u| &u.kind) {
                Some(UploadKind::Imgur { client_id }) => client_id.clone(),
                _ => String::new(),
            },
            Focus::UploadUrl(i) => match self.draft.uploads.get(*i).map(|u| &u.kind) {
                Some(UploadKind::Http { url, .. }) => url.clone(),
                _ => String::new(),
            },
            Focus::UploadField(i) => match self.draft.uploads.get(*i).map(|u| &u.kind) {
                Some(UploadKind::Http { field, .. }) => field.clone(),
                _ => String::new(),
            },
            Focus::UploadHeaders(_) => self.headers_buf.clone(),
            Focus::UploadRespPath(i) => match self.draft.uploads.get(*i).map(|u| &u.kind) {
                Some(UploadKind::Http { response_path, .. }) => response_path.clone(),
                _ => String::new(),
            },
            Focus::UploadRespHeader(i) => match self.draft.uploads.get(*i).map(|u| &u.kind) {
                Some(UploadKind::Http { response_header, .. }) => response_header.clone(),
                _ => String::new(),
            },
            Focus::WorkflowName(i) => self.draft.workflows.get(*i).map(|w| w.name.clone()).unwrap_or_default(),
            Focus::WorkflowDelay(_) => self.fbuf.clone(),
        }
    }

    fn set_field_text(&mut self, f: &Focus, text: String) {
        match f {
            Focus::HistSearch => self.hist.search = text,
            Focus::SaveDir => self.draft.save_dir = text,
            Focus::FilePattern => self.draft.file_name_pattern = text,
            Focus::UploadName(i) => {
                if let Some(u) = self.draft.uploads.get_mut(*i) {
                    u.name = text;
                }
            }
            Focus::UploadFolder(i) => {
                if let Some(u) = self.draft.uploads.get_mut(*i) {
                    if let UploadKind::Folder { folder } = &mut u.kind {
                        *folder = text;
                    }
                }
            }
            Focus::UploadImgur(i) => {
                if let Some(u) = self.draft.uploads.get_mut(*i) {
                    if let UploadKind::Imgur { client_id } = &mut u.kind {
                        *client_id = text;
                    }
                }
            }
            Focus::UploadUrl(i) => {
                if let Some(u) = self.draft.uploads.get_mut(*i) {
                    if let UploadKind::Http { url, .. } = &mut u.kind {
                        *url = text;
                    }
                }
            }
            Focus::UploadField(i) => {
                if let Some(u) = self.draft.uploads.get_mut(*i) {
                    if let UploadKind::Http { field, .. } = &mut u.kind {
                        *field = text;
                    }
                }
            }
            Focus::UploadHeaders(_) => self.headers_buf = text,
            Focus::UploadRespPath(i) => {
                if let Some(u) = self.draft.uploads.get_mut(*i) {
                    if let UploadKind::Http { response_path, .. } = &mut u.kind {
                        *response_path = text;
                    }
                }
            }
            Focus::UploadRespHeader(i) => {
                if let Some(u) = self.draft.uploads.get_mut(*i) {
                    if let UploadKind::Http { response_header, .. } = &mut u.kind {
                        *response_header = text;
                    }
                }
            }
            Focus::WorkflowName(i) => {
                if let Some(w) = self.draft.workflows.get_mut(*i) {
                    w.name = text;
                }
            }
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
            Focus::WorkflowDelay(i) => self.draft.workflows.get(*i).map(|w| w.delay_ms).unwrap_or(0),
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
            Focus::WorkflowDelay(i) => {
                if let Some(w) = self.draft.workflows.get_mut(*i) {
                    w.delay_ms = v.min(60_000);
                }
            }
            _ => {}
        }
    }

    fn format_headers(headers: &[(String, String)]) -> String {
        headers.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("; ")
    }

    fn parse_headers(text: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for part in text.split(';') {
            if let Some((k, v)) = part.split_once(':') {
                let k = k.trim();
                let v = v.trim();
                if !k.is_empty() {
                    out.push((k.to_string(), v.to_string()));
                }
            }
        }
        out
    }

    fn current_http_headers(&self, idx: usize) -> String {
        match self.draft.uploads.get(idx).map(|u| &u.kind) {
            Some(UploadKind::Http { headers, .. }) => Self::format_headers(headers),
            _ => String::new(),
        }
    }

    fn commit_http_headers(&mut self) {
        if let Some(Focus::UploadHeaders(i)) = self.focus.clone() {
            let parsed = Self::parse_headers(&self.headers_buf);
            if let Some(u) = self.draft.uploads.get_mut(i) {
                if let UploadKind::Http { headers, .. } = &mut u.kind {
                    *headers = parsed;
                }
            }
        }
    }

    fn set_focus(&mut self, f: Focus) {
        self.commit_focus();
        if f.is_numeric() {
            self.fbuf = self.numeric_value(&f).to_string();
        }
        if let Focus::UploadHeaders(i) = f {
            self.headers_buf = self.current_http_headers(i);
        }
        self.focus = Some(f);
    }

    fn commit_focus(&mut self) {
        let Some(f) = self.focus.take() else { return };
        if f.is_numeric() {
            let parsed = self.fbuf.trim().parse::<u32>().ok();
            if let Some(v) = parsed {
                self.numeric_set(&f, v);
            }
        } else if let Focus::UploadHeaders(i) = f {
            let parsed = Self::parse_headers(&self.headers_buf);
            if let Some(u) = self.draft.uploads.get_mut(i) {
                if let UploadKind::Http { headers, .. } = &mut u.kind {
                    *headers = parsed;
                }
            }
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
        } else if let Focus::UploadHeaders(i) = f {
            if focused {
                self.headers_buf.clone()
            } else {
                self.current_http_headers(i)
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
        let Some(f) = self.focus.clone() else { return };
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

    fn start_capture(&mut self, slot: HotkeySlot) {
        self.commit_focus();
        if self.capturing.is_some() {
            return;
        }
        app::suspend_hotkeys_for_capture();
        self.capturing = Some(slot);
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
        let Some(slot) = self.capturing.clone() else { return };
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
                    for (key, label, val) in self.draft.hotkeys.entries() {
                        if let HotkeySlot::Main(sk) = &slot {
                            if *sk == key {
                                continue;
                            }
                        }
                        if let Ok(Some(q)) = hotkeys::parse_hotkey(&val) {
                            if q == p {
                                dup = Some(format!("`{label}`"));
                                break;
                            }
                        }
                    }
                    if dup.is_none() {
                        for (i, w) in self.draft.workflows.iter().enumerate() {
                            if let HotkeySlot::Workflow(wi) = &slot {
                                if *wi == i {
                                    continue;
                                }
                            }
                            if !w.hotkey.trim().is_empty() {
                                if let Ok(Some(q)) = hotkeys::parse_hotkey(&w.hotkey) {
                                    if q == p {
                                        dup = Some(format!("workflow `{}`", w.name));
                                        break;
                                    }
                                }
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
        match slot {
            HotkeySlot::Main(key) => self.draft.hotkeys.set(key, new_hk.clone()),
            HotkeySlot::Workflow(i) => {
                if let Some(w) = self.draft.workflows.get_mut(i) {
                    w.hotkey = new_hk.clone();
                }
            }
        }
        self.cancel_capture();
        self.error = None;
        self.status = if new_hk.is_empty() {
            "Shortcut cleared (save to apply).".into()
        } else {
            format!("Shortcut set to {new_hk} (save to apply).")
        };
    }

    // ---- saving -----------------------------------------------------------

    fn apply(&mut self) {
        self.cancel_capture();
        self.commit_focus();
        self.commit_http_headers();
        // Taking over the Windows Print Screen key only works with the Print Screen
        // region shortcut, so point that shortcut at Print Screen when the switch is on.
        if self.draft.default_screenshot_tool && self.draft.hotkeys.region.trim() != "PrintScreen" {
            self.draft.hotkeys.region = "PrintScreen".into();
        }
        self.draft.sanitize();
        for i in 0..self.draft.uploads.len() {
            if let UploadKind::Http { url, field, .. } = &mut self.draft.uploads[i].kind {
                *url = url.trim().to_string();
                if field.trim().is_empty() {
                    *field = "file".into();
                }
            }
        }
        let old = app::cfg();
        let theme_changed = old.theme != self.draft.theme;
        let hotkeys_changed = old.hotkeys != self.draft.hotkeys
            || old.workflows != self.draft.workflows
            || old.quick_tasks != self.draft.quick_tasks
            || old.default_screenshot_tool != self.draft.default_screenshot_tool;
        // System-level integration: Windows Print Screen switch + start with Windows.
        let mut sys_error: Option<String> = None;
        if old.default_screenshot_tool != self.draft.default_screenshot_tool || self.draft.default_screenshot_tool {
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
                self.orig = self.draft.clone();
                self.theme = app::theme();
                apply_custom_frame(self.hwnd, self.theme.dark);
                if let Some(e) = sys_error {
                    self.status = "Saved".into();
                    self.error = Some(e.clone());
                    crate::toast::show("Saved with a warning", &e, crate::toast::ToastKind::Warning);
                } else {
                    self.status = if self.draft.default_screenshot_tool {
                        "Saved · RustSnip now handles Print Screen".into()
                    } else {
                        "Saved".into()
                    };
                    self.error = None;
                    crate::toast::show("Saved", "Changes applied", crate::toast::ToastKind::Success);
                }
            }
            Err(e) => {
                self.error = Some(format!("Could not save: {e}"));
                crate::toast::show("Not saved", &e, crate::toast::ToastKind::Error);
            }
        }
    }

    /// Apply and persist a theme change immediately (sidebar selector).
    fn set_theme_now(&mut self, mode: ThemeMode) {
        if self.draft.theme == mode {
            return;
        }
        self.draft.theme = mode;
        self.orig.theme = mode;
        let mut saved = app::cfg();
        saved.theme = mode;
        {
            let mut sh = app::lock_shared();
            sh.cfg = saved.clone();
        }
        let _ = app::save_config_file(&saved, &self.paths);
        app::apply_config_change(true, false);
        self.theme = app::theme();
        apply_custom_frame(self.hwnd, self.theme.dark);
    }

    // ---- shared widgets ---------------------------------------------------

    /// Section heading: a small orange tick, the label and a hairline.
    fn section(&self, ui: &mut Ctx, x: f32, y: f32, w: f32, text: &str) {
        let s = ui.s;
        let tc = ui.theme.text_secondary;
        ui.c.fill_rect(Rect::new(x, y + 4.0 * s, 3.0 * s, 10.0 * s), ui.theme.accent);
        ui.c.text(text, Rect::new(x + 10.0 * s, y, w - 10.0 * s, 18.0 * s), 10.5 * s, W_SEMIBOLD, tc, TAlign::Left, TVAlign::Middle, false);
        let b = ui.theme.border;
        ui.c.fill_rect(Rect::new(x, y + 21.0 * s, w, 1.0), b);
    }

    fn hint(&self, ui: &mut Ctx, x: f32, y: f32, w: f32, text: &str) {
        let s = ui.s;
        let tc = ui.theme.text_secondary;
        ui.c.text(text, Rect::new(x, y, w, 16.0 * s), 11.5 * s, W_REGULAR, tc, TAlign::Left, TVAlign::Middle, false);
    }

    fn tab_height(&self, tab: Tab, s: f32) -> f32 {
        match tab {
            Tab::History => 560.0 * s,
            Tab::Capture => 650.0 * s,
            Tab::Video => 460.0 * s,
            Tab::Shortcuts => {
                let fails = app::hotkey_status().failures.len().min(4) as f32;
                (634.0 + fails * 18.0) * s
            }
            Tab::Advanced => {
                let uploads = self.uploads_height();
                let workflows = self.workflows_height();
                (46.0 + uploads.max(workflows)) * s
            }
            Tab::About => 480.0 * s,
        }
    }

    fn uploads_height(&self) -> f32 {
        let list_h = self.draft.uploads.len().max(1) as f32 * 42.0 + 100.0;
        let ed_h = self
            .draft
            .uploads
            .get(self.upload_sel.min(self.draft.uploads.len().saturating_sub(1)))
            .map(|u| if matches!(u.kind, UploadKind::Http { .. }) { 520.0 } else { 330.0 })
            .unwrap_or(330.0);
        list_h.max(ed_h).max(350.0)
    }

    fn workflows_height(&self) -> f32 {
        let list_h = self.draft.workflows.len() as f32 * 46.0 + 130.0;
        list_h.max(440.0)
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
                    let pts = rounded_rect_points(rect.inset(border_w), clip_r);
                    if ui.c.push_polygon_clip(&pts) {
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
            "record_mp4" => "Record a region as MP4 video.",
            "record_gif" => "Record a region as an animated GIF.",
            "color_picker" => "Pick a color from the screen.",
            "ocr" => "Read text from a selected area.",
            "qr_scan" => "Read a QR code from the screen.",
            "history" => "Open the History tab.",
            _ => "",
        }
    }

    // ---- Capture -------------------------------------------------------------

    /// Screenshot page: file, format, after-capture behaviour and overlay.
    fn draw_capture(&mut self, ui: &mut Ctx, view: Rect) {
        let s = ui.s;
        let th = *ui.theme;
        let x = view.x;
        let w = view.w - 8.0 * s;
        let lab_w = 296.0 * s;
        let ctl_x = x + lab_w;
        let ctl_w = (w - lab_w).max(220.0 * s);
        let ctl_h = H_CTL * s;
        let mut y = view.y - self.scroll + 2.0 * s;

        self.section(ui, x, y, w, "FILE");
        y += 28.0 * s;
        self.field_label(ui, x, y + 2.0 * s, lab_w - 16.0 * s, "Format", "");
        let fmts = [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::Webp];
        let fsel = fmts.iter().position(|f| *f == self.draft.image_format).unwrap_or(0);
        if let Some(i) = ui.segmented(Rect::new(ctl_x, y + 2.0 * s, 228.0 * s, ctl_h), &["PNG", "JPEG", "WebP"], fsel) {
            self.draft.image_format = fmts[i];
        }
        y += 42.0 * s;
        if self.draft.image_format != ImageFormat::Png {
            self.field_label(ui, x, y + 2.0 * s, lab_w - 16.0 * s, "Quality", "");
            let mut qv = self.draft.image_quality as f32;
            if ui.slider(Rect::new(ctl_x, y + 2.0 * s, 240.0 * s, ctl_h), &mut qv, 10.0, 100.0, true) {
                self.draft.image_quality = qv.round().clamp(1.0, 100.0) as u8;
            }
            ui.c.label(&format!("{}%", self.draft.image_quality), Rect::new(ctl_x + 250.0 * s, y + 2.0 * s, 60.0 * s, ctl_h), 13.0 * s, th.text_secondary);
            y += 42.0 * s;
        }
        self.field_label(ui, x, y + 2.0 * s, lab_w - 16.0 * s, "Folder", "Where captures are saved.");
        let def_w = 84.0 * s;
        self.text_field(ui, Rect::new(ctl_x, y + 2.0 * s, ctl_w - def_w - 8.0 * s, ctl_h), Focus::SaveDir, "Default captures folder");
        if ui.button(Rect::new(ctl_x + ctl_w - def_w, y + 2.0 * s, def_w, ctl_h), "Default", ButtonKind::Secondary, !self.draft.save_dir.trim().is_empty()) {
            self.draft.save_dir.clear();
            if self.focus == Some(Focus::SaveDir) {
                self.focus = None;
            }
        }
        y += 44.0 * s;
        self.field_label(ui, x, y + 2.0 * s, lab_w - 16.0 * s, "File name", "Tokens: {yyyy} {MM} {dd} {HH} {mm} {ss}");
        self.text_field(ui, Rect::new(ctl_x, y + 2.0 * s, ctl_w.min(420.0 * s), ctl_h), Focus::FilePattern, "RustSnip_{yyyy}-{MM}-{dd}_{HH}-{mm}-{ss}");
        y += 54.0 * s;

        self.section(ui, x, y, w, "AFTER CAPTURE");
        y += 26.0 * s;
        toggle(ui, Rect::new(x - 10.0 * s, y, w + 10.0 * s, 46.0 * s), "Save a file after capture", "Off: Enter copies the image. On: it also saves a file.", &mut self.draft.auto_save_after_copy);
        y += 46.0 * s;
        toggle(ui, Rect::new(x - 10.0 * s, y, w + 10.0 * s, 46.0 * s), "Copy the image after saving", "Also copy the image when you save with Ctrl+S.", &mut self.draft.auto_copy_after_save);
        y += 46.0 * s;
        toggle(ui, Rect::new(x - 10.0 * s, y, w + 10.0 * s, 46.0 * s), "Show notifications", "A small message when a capture finishes.", &mut self.draft.show_notifications);
        y += 58.0 * s;

        self.section(ui, x, y, w, "CAPTURE OVERLAY");
        y += 26.0 * s;
        self.field_label(ui, x, y + 2.0 * s, lab_w - 16.0 * s, "Capture delay", "Milliseconds before a delayed capture. 0 is instant.");
        self.text_field(ui, Rect::new(ctl_x, y + 2.0 * s, 88.0 * s, ctl_h), Focus::Delay, "0");
        ui.c.label("ms", Rect::new(ctl_x + 96.0 * s, y + 2.0 * s, 60.0 * s, ctl_h), 13.0 * s, th.text_secondary);
        y += 44.0 * s;
        self.field_label(ui, x, y + 2.0 * s, lab_w - 16.0 * s, "Dimming", "Darkens the screen behind the selection.");
        let mut dv = self.draft.overlay_dim;
        if ui.slider(Rect::new(ctl_x, y + 2.0 * s, 240.0 * s, ctl_h), &mut dv, 0.0, 0.85, true) {
            self.draft.overlay_dim = dv.clamp(0.0, 0.85);
        }
        ui.c.label(&format!("{:.0}%", self.draft.overlay_dim * 100.0), Rect::new(ctl_x + 250.0 * s, y + 2.0 * s, 60.0 * s, ctl_h), 13.0 * s, th.text_secondary);
        y += 44.0 * s;
        toggle(ui, Rect::new(x - 10.0 * s, y, w + 10.0 * s, 46.0 * s), "Pixel loupe", "Magnifier with a color readout near the cursor.", &mut self.draft.overlay_magnifier);
        y += 46.0 * s;
        toggle(ui, Rect::new(x - 10.0 * s, y, w + 10.0 * s, 46.0 * s), "Shortcut hints", "Show keys and mode hints in the overlay.", &mut self.draft.overlay_hints);
        let _ = y;
    }

    // ---- Video ---------------------------------------------------------------

    /// Recording page: MP4 video and GIF defaults.
    fn draw_video(&mut self, ui: &mut Ctx, view: Rect) {
        let s = ui.s;
        let th = *ui.theme;
        let x = view.x;
        let w = view.w - 8.0 * s;
        let lab_w = 296.0 * s;
        let ctl_x = x + lab_w;
        let ctl_h = H_CTL * s;
        let mut y = view.y - self.scroll + 2.0 * s;

        self.section(ui, x, y, w, "MP4 VIDEO");
        y += 28.0 * s;
        self.field_label(ui, x, y + 2.0 * s, lab_w - 16.0 * s, "Frame rate", "Frames per second, 5 to 60.");
        self.text_field(ui, Rect::new(ctl_x, y + 2.0 * s, 88.0 * s, ctl_h), Focus::RecFps, "30");
        ui.c.label("fps", Rect::new(ctl_x + 96.0 * s, y + 2.0 * s, 60.0 * s, ctl_h), 13.0 * s, th.text_secondary);
        y += 44.0 * s;
        self.field_label(ui, x, y + 2.0 * s, lab_w - 16.0 * s, "Quality", "Higher means better quality and bigger files.");
        let mut qv = self.draft.recording.quality as f32;
        if ui.slider(Rect::new(ctl_x, y + 2.0 * s, 240.0 * s, ctl_h), &mut qv, 10.0, 100.0, true) {
            self.draft.recording.quality = qv.round().clamp(10.0, 100.0) as u8;
        }
        ui.c.label(&format!("{}%", self.draft.recording.quality), Rect::new(ctl_x + 250.0 * s, y + 2.0 * s, 60.0 * s, ctl_h), 13.0 * s, th.text_secondary);
        y += 44.0 * s;
        self.field_label(ui, x, y + 2.0 * s, lab_w - 16.0 * s, "Countdown", "Milliseconds before recording starts.");
        self.text_field(ui, Rect::new(ctl_x, y + 2.0 * s, 88.0 * s, ctl_h), Focus::RecCountdown, "0");
        ui.c.label("ms", Rect::new(ctl_x + 96.0 * s, y + 2.0 * s, 60.0 * s, ctl_h), 13.0 * s, th.text_secondary);
        y += 46.0 * s;
        toggle(ui, Rect::new(x - 10.0 * s, y, w + 10.0 * s, 46.0 * s), "System audio", "Record the sounds playing on this PC.", &mut self.draft.recording.capture_system_audio);
        y += 46.0 * s;
        toggle(ui, Rect::new(x - 10.0 * s, y, w + 10.0 * s, 46.0 * s), "Microphone", "Record from the default microphone.", &mut self.draft.recording.capture_microphone);
        y += 46.0 * s;
        toggle(ui, Rect::new(x - 10.0 * s, y, w + 10.0 * s, 46.0 * s), "Hardware encoder", "Use the GPU when available. Faster, less CPU.", &mut self.draft.recording.prefer_hardware);
        y += 58.0 * s;

        self.section(ui, x, y, w, "GIF");
        y += 28.0 * s;
        self.field_label(ui, x, y + 2.0 * s, lab_w - 16.0 * s, "Frame rate", "Frames per second, 2 to 30.");
        self.text_field(ui, Rect::new(ctl_x, y + 2.0 * s, 88.0 * s, ctl_h), Focus::RecGifFps, "12");
        ui.c.label("fps", Rect::new(ctl_x + 96.0 * s, y + 2.0 * s, 60.0 * s, ctl_h), 13.0 * s, th.text_secondary);
        y += 44.0 * s;
        self.field_label(ui, x, y + 2.0 * s, lab_w - 16.0 * s, "Max duration", "Stop automatically after this time.");
        self.text_field(ui, Rect::new(ctl_x, y + 2.0 * s, 88.0 * s, ctl_h), Focus::RecGifMax, "30");
        ui.c.label("seconds", Rect::new(ctl_x + 96.0 * s, y + 2.0 * s, 90.0 * s, ctl_h), 13.0 * s, th.text_secondary);
        let _ = y;
    }

    // ---- Shortcuts -----------------------------------------------------------

    /// Shortcuts page: the Windows Print Screen switch and the global hotkeys.
    fn draw_shortcuts(&mut self, ui: &mut Ctx, view: Rect) {
        let s = ui.s;
        let th = *ui.theme;
        let x = view.x;
        let w = view.w - 8.0 * s;
        let mut y = view.y - self.scroll + 2.0 * s;

        // ---- Windows Print Screen switch ----
        let card = Rect::new(x, y, w, 114.0 * s);
        ui.card(card, R_LG * s);
        let tx = card.x + 16.0 * s;
        let tw = (card.w - 32.0 * s - 60.0 * s).max(200.0 * s);
        ui.c.text("Use RustSnip for Print Screen", Rect::new(tx, card.y + 11.0 * s, tw, 22.0 * s), 14.0 * s, W_SEMIBOLD, th.text, TAlign::Left, TVAlign::Middle, false);
        let desc = "Windows opens its own screenshot tool on Print Screen and Win+Shift+S. Turn this on and RustSnip takes both keys: each one starts a region capture, and RustSnip starts with Windows.";
        ui.c.paragraph(desc, Rect::new(tx, card.y + 34.0 * s, tw, 50.0 * s), 12.0 * s, th.text_secondary, 1.4);
        let on = self.draft.default_screenshot_tool;
        let (state_txt, state_col) = if on {
            ("On · Print Screen and Win+Shift+S open RustSnip.", th.accent)
        } else if print_screen_opens_windows_tool() {
            ("Off · Windows keeps Print Screen.", th.text_secondary)
        } else {
            ("Off · Windows Print Screen capture is disabled.", th.text_secondary)
        };
        ui.c.text(state_txt, Rect::new(tx, card.y + 89.0 * s, tw, 16.0 * s), 11.5 * s, W_MEDIUM, state_col, TAlign::Left, TVAlign::Middle, false);
        let tg = Rect::new(card.right() - 16.0 * s - 34.0 * s, card.y + 11.0 * s, 34.0 * s, 28.0 * s);
        if ui.toggle(tg, on) {
            self.draft.default_screenshot_tool = !on;
        }
        ui.set_tooltip(Rect::new(card.right() - 60.0 * s, card.y + 4.0 * s, 52.0 * s, 44.0 * s), "Take over Print Screen and Win+Shift+S");
        y += 114.0 * s + 16.0 * s;

        // ---- Hotkeys ----
        let status = app::hotkey_status();
        let active_txt = if status.hook_installed {
            format!("{} active", status.registered + status.hook_count)
        } else {
            format!("{} active · hook unavailable", status.registered)
        };
        self.section(ui, x, y, w, "HOTKEYS");
        ui.c.right_text(&active_txt, Rect::new(x + w - 270.0 * s, y, 270.0 * s, 18.0 * s), 11.5 * s, W_REGULAR, th.text_secondary);
        y += 26.0 * s;
        self.hint(ui, x, y, w, "Click a shortcut, then press the new keys. Esc cancels.");
        y += 22.0 * s;
        for f in status.failures.iter().take(4) {
            let line = ellipsize(ui.c, &format!("• {f}"), 11.5 * s, W_REGULAR, w);
            ui.c.text(&line, Rect::new(x, y, w, 16.0 * s), 11.5 * s, W_REGULAR, th.warning, TAlign::Left, TVAlign::Middle, false);
            y += 18.0 * s;
        }
        if !status.failures.is_empty() {
            y += 4.0 * s;
        }

        let wash = self.row_wash(ui);
        let btn_w = 176.0 * s;
        let btn_h = 28.0 * s;
        let entries = self.draft.hotkeys.entries();
        for (key, label, val) in entries {
            let row_h = 36.0 * s;
            let row = Rect::new(x - 8.0 * s, y, w + 8.0 * s, row_h - 2.0 * s);
            if ui.hover(row) {
                ui.c.fill_round(row, R_MD * s, wash);
            }
            ui.c.text(label, Rect::new(x, y, w - btn_w - 24.0 * s, row_h), 13.5 * s, W_MEDIUM, th.text, TAlign::Left, TVAlign::Middle, false);
            let capturing = self.capturing == Some(HotkeySlot::Main(key));
            let btn_r = Rect::new(x + w - btn_w, y + (row_h - btn_h) * 0.5, btn_w, btn_h);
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
                    self.start_capture(HotkeySlot::Main(key));
                }
            }
            let help = Self::hotkey_help(key);
            if !help.is_empty() {
                ui.set_tooltip(Rect::new(x, y, w - btn_w - 12.0 * s, row_h - 2.0 * s), help);
            }
            y += row_h;
        }
        y += 8.0 * s;
        if ui.button(Rect::new(x, y, 180.0 * s, H_CTL * s), "Reset shortcuts", ButtonKind::Secondary, true) {
            self.cancel_capture();
            self.draft.hotkeys = HotkeysConfig::default();
            self.status = "Shortcuts reset to defaults (save to apply)".into();
        }
        let _ = y;
    }

    // ---- Advanced ------------------------------------------------------------

    /// Advanced page: upload destinations and workflows behind one sub-tab switch.
    fn draw_advanced(&mut self, ui: &mut Ctx, view: Rect) {
        let s = ui.s;
        let x = view.x;
        let y = view.y;
        if let Some(i) = ui.segmented(Rect::new(x, y, 220.0 * s, H_CTL * s), &["Uploads", "Workflows"], self.adv_tab.min(1)) {
            self.commit_focus();
            self.commit_http_headers();
            self.cancel_capture();
            self.adv_tab = i;
            self.scroll = 0.0;
        }
        let body = Rect::new(view.x, view.y + 44.0 * s, view.w, (view.h - 44.0 * s).max(60.0 * s));
        if self.adv_tab == 1 {
            self.draw_workflows(ui, body);
        } else {
            self.draw_uploads(ui, body);
        }
    }

    // ---- Uploads -------------------------------------------------------------

    fn draw_uploads(&mut self, ui: &mut Ctx, view: Rect) {
        let s = ui.s;
        let th = *ui.theme;
        let x = view.x;
        let w = view.w - 8.0 * s;
        let base_y = view.y - self.scroll + 2.0 * s;

        self.draft.sanitize();
        if self.draft.uploads.is_empty() {
            self.draft.uploads.push(UploadDestination::default());
        }
        let sel = self.upload_sel.min(self.draft.uploads.len() - 1);
        self.upload_sel = sel;

        let list_w = 230.0 * s;
        self.section(ui, x, base_y, list_w, "DESTINATIONS");
        let mut ly = base_y + 28.0 * s;
        let mut pending_sel: Option<usize> = None;
        let listing: Vec<(usize, String, &'static str, bool, bool)> = self
            .draft
            .uploads
            .iter()
            .enumerate()
            .map(|(i, u)| {
                let kind = match u.kind {
                    UploadKind::Folder { .. } => "Folder",
                    UploadKind::Imgur { .. } => "Imgur",
                    UploadKind::Http { .. } => "HTTP",
                };
                (i, u.name.clone(), kind, self.draft.default_upload == u.id, u.enabled)
            })
            .collect();
        for (i, name, kind, is_def, enabled) in listing {
            let r = Rect::new(x - 8.0 * s, ly, list_w + 8.0 * s, 42.0 * s);
            let active = i == sel;
            let hover = ui.hover(r);
            if active {
                ui.c.fill_round(r, 4.0 * s, th.surface);
                ui.c.fill_round(Rect::new(r.x, r.y + 9.0 * s, 3.0 * s, r.h - 18.0 * s), 1.5 * s, th.accent);
            } else if hover {
                let wash = self.row_wash(ui);
                ui.c.fill_round(r, 4.0 * s, wash);
            }
            let fg = th.text;
            ui.c.text(
                &crate::util::truncate_chars(&name, 24),
                Rect::new(r.x + 10.0 * s, r.y + 2.0 * s, r.w - 20.0 * s, 19.0 * s),
                13.0 * s,
                W_MEDIUM,
                if enabled { fg } else { th.text_disabled },
                TAlign::Left,
                TVAlign::Middle,
                false,
            );
            let mut meta = kind.to_string();
            if is_def {
                meta.push_str(" · default");
            }
            if !enabled {
                meta.push_str(" · off");
            }
            ui.c.label(&meta, Rect::new(r.x + 10.0 * s, r.y + 21.0 * s, r.w - 20.0 * s, 16.0 * s), 11.0 * s, th.text_secondary);
            if ui.clicked(r) {
                pending_sel = Some(i);
            }
            if ui.right_clicked(r) {
                pending_sel = Some(i);
            }
            ly += 44.0 * s;
        }
        if let Some(i) = pending_sel {
            if i != sel {
                self.commit_focus();
                self.commit_http_headers();
                self.upload_sel = i;
            }
        }
        let btn_y = ly + 6.0 * s;
        if ui.button(Rect::new(x, btn_y, 96.0 * s, 32.0 * s), "Add", ButtonKind::Secondary, true) {
            self.commit_focus();
            self.commit_http_headers();
            let mut n = self.draft.uploads.len() + 1;
            let mut id = format!("dest-{n}");
            while self.draft.uploads.iter().any(|u| u.id == id) {
                n += 1;
                id = format!("dest-{n}");
            }
            self.draft.uploads.push(UploadDestination { id, name: "New destination".into(), enabled: true, kind: UploadKind::Folder { folder: String::new() } });
            self.upload_sel = self.draft.uploads.len() - 1;
        }
        if ui.button(Rect::new(x + 104.0 * s, btn_y, 96.0 * s, 32.0 * s), "Remove", ButtonKind::Ghost, self.draft.uploads.len() > 1) {
            if self.draft.uploads.len() > 1 {
                self.commit_focus();
                self.commit_http_headers();
                let removed = self.draft.uploads.remove(sel);
                if self.draft.default_upload == removed.id {
                    self.draft.default_upload = self.draft.uploads.iter().find(|u| u.enabled).map(|u| u.id.clone()).unwrap_or_else(|| self.draft.uploads[0].id.clone());
                }
                self.upload_sel = sel.min(self.draft.uploads.len() - 1);
            }
        }

        // Flat vertical separator between the list and the editor.
        let sep_x = x + list_w + 18.0 * s;
        ui.c.fill_rect(Rect::new(sep_x, view.y + 2.0 * s, 1.0, (view.h - 8.0 * s).max(0.0)), {
            let b = th.border;
            Color { a: (b.a * 0.7).max(0.05), ..b }
        });

        let ex = sep_x + 20.0 * s;
        let ew = (x + w - ex).max(260.0 * s);
        let sel = self.upload_sel.min(self.draft.uploads.len() - 1);
        self.upload_sel = sel;
        let dest = self.draft.uploads[sel].clone();
        let mut ey = base_y;

        self.form_label(ui, ex, ey, ew, "Name");
        ey += 20.0 * s;
        self.text_field(ui, Rect::new(ex, ey, ew, 34.0 * s), Focus::UploadName(sel), "Destination name");
        ey += 42.0 * s;

        let mut enabled = dest.enabled;
        toggle(ui, Rect::new(ex - 10.0 * s, ey, ew + 10.0 * s, 36.0 * s), "Enabled", "", &mut enabled);
        if enabled != dest.enabled {
            self.draft.uploads[sel].enabled = enabled;
        }
        ey += 44.0 * s;

        self.form_label(ui, ex, ey, ew, "Type");
        ey += 20.0 * s;
        let kind_idx = match dest.kind {
            UploadKind::Folder { .. } => 0,
            UploadKind::Imgur { .. } => 1,
            UploadKind::Http { .. } => 2,
        };
        if let Some(i) = ui.segmented(Rect::new(ex, ey, ew.min(320.0 * s), 34.0 * s), &["Folder", "Imgur", "HTTP"], kind_idx) {
            self.commit_focus();
            self.commit_http_headers();
            let new_kind = match i {
                0 => UploadKind::Folder { folder: String::new() },
                1 => UploadKind::Imgur { client_id: String::new() },
                _ => UploadKind::Http {
                    url: String::new(),
                    method: "POST".into(),
                    field: "file".into(),
                    headers: Vec::new(),
                    response_path: String::new(),
                    response_header: String::new(),
                },
            };
            if let Some(d) = self.draft.uploads.get_mut(sel) {
                d.kind = new_kind;
            }
            return;
        }
        ey += 46.0 * s;

        match &dest.kind {
            UploadKind::Folder { .. } => {
                self.form_label(ui, ex, ey, ew, "Folder path");
                ey += 20.0 * s;
                self.text_field(ui, Rect::new(ex, ey, ew, 34.0 * s), Focus::UploadFolder(sel), "Default uploads folder");
                ey += 42.0 * s;
                let default_up = self.paths.uploads_dir.to_string_lossy().to_string();
                let hint = ellipsize(ui.c, &format!("Default: {default_up}"), 11.5 * s, W_REGULAR, ew);
                self.hint(ui, ex, ey, ew, &hint);
                ey += 28.0 * s;
            }
            UploadKind::Imgur { .. } => {
                self.form_label(ui, ex, ey, ew, "Imgur Client ID");
                ey += 20.0 * s;
                self.text_field(ui, Rect::new(ex, ey, ew, 34.0 * s), Focus::UploadImgur(sel), "Imgur Client ID");
                ey += 42.0 * s;
                self.hint(ui, ex, ey, ew, "Create an anonymous Client ID at api.imgur.com/oauth2/addclient.");
                ey += 28.0 * s;
            }
            UploadKind::Http { url, method, response_path, response_header, .. } => {
                let method_is_put = method.eq_ignore_ascii_case("PUT");
                self.form_label(ui, ex, ey, ew, "Request URL");
                ey += 20.0 * s;
                self.text_field(ui, Rect::new(ex, ey, ew, 34.0 * s), Focus::UploadUrl(sel), "https://example.com/upload");
                ey += 42.0 * s;
                ui.c.text("Method", Rect::new(ex, ey, 120.0 * s, 32.0 * s), 14.0 * s, W_REGULAR, th.text, TAlign::Left, TVAlign::Middle, false);
                if let Some(i) = ui.segmented(Rect::new(ex + 84.0 * s, ey, 140.0 * s, 32.0 * s), &["POST", "PUT"], if method_is_put { 1 } else { 0 }) {
                    if let Some(u) = self.draft.uploads.get_mut(sel) {
                        if let UploadKind::Http { method, .. } = &mut u.kind {
                            *method = if i == 1 { "PUT".into() } else { "POST".into() };
                        }
                    }
                }
                ey += 42.0 * s;
                if !method_is_put {
                    self.form_label(ui, ex, ey, 200.0 * s, "File field");
                    ey += 20.0 * s;
                    self.text_field(ui, Rect::new(ex, ey, 200.0 * s, 34.0 * s), Focus::UploadField(sel), "file");
                    ey += 42.0 * s;
                }
                self.form_label(ui, ex, ey, ew, "Headers");
                ey += 20.0 * s;
                self.text_field(ui, Rect::new(ex, ey, ew, 34.0 * s), Focus::UploadHeaders(sel), "Authorization: Bearer token; X-Api-Key: value");
                ey += 42.0 * s;
                self.form_label(ui, ex, ey, ew / 2.0 - 6.0 * s, "Response JSON path");
                self.form_label(ui, ex + ew / 2.0 + 6.0 * s, ey, ew / 2.0 - 6.0 * s, "Response header");
                ey += 20.0 * s;
                self.text_field(ui, Rect::new(ex, ey, ew / 2.0 - 6.0 * s, 34.0 * s), Focus::UploadRespPath(sel), "data.link");
                self.text_field(ui, Rect::new(ex + ew / 2.0 + 6.0 * s, ey, ew / 2.0 - 6.0 * s, 34.0 * s), Focus::UploadRespHeader(sel), "Location (optional)");
                ey += 40.0 * s;
                self.hint(ui, ex, ey, ew, "POST sends a form file; PUT sends the raw PNG.");
                ey += 24.0 * s;
                let _ = (url, response_path, response_header);
            }
        }

        let is_default = self.draft.default_upload == dest.id;
        if is_default {
            ui.badge(Rect::new(ex, ey + 4.0 * s, 150.0 * s, 24.0 * s), "Default destination", th.surface, th.accent);
        } else if ui.button(Rect::new(ex, ey, 160.0 * s, 32.0 * s), "Make default", ButtonKind::Secondary, dest.enabled) {
            self.commit_focus();
            self.commit_http_headers();
            self.draft.default_upload = dest.id.clone();
        }
        let _ = ey;
    }

    // ---- Workflows -----------------------------------------------------------

    fn draw_workflows(&mut self, ui: &mut Ctx, view: Rect) {
        let s = ui.s;
        let th = *ui.theme;
        let x = view.x;
        let w = view.w - 8.0 * s;
        let base_y = view.y - self.scroll + 2.0 * s;

        let list_w = 230.0 * s;
        self.section(ui, x, base_y, list_w, "WORKFLOWS");
        if self.workflow_sel >= self.draft.workflows.len() && !self.draft.workflows.is_empty() {
            self.workflow_sel = self.draft.workflows.len() - 1;
        }
        let sel = if self.draft.workflows.is_empty() { 0 } else { self.workflow_sel.min(self.draft.workflows.len() - 1) };
        let listing: Vec<(usize, String, &'static str, String)> = self
            .draft
            .workflows
            .iter()
            .enumerate()
            .map(|(i, wf)| (i, wf.name.clone(), wf.mode.label(), wf.hotkey.clone()))
            .collect();
        let mut ly = base_y + 28.0 * s;
        let mut pending: Option<usize> = None;
        for (i, name, mode, hk) in listing {
            let r = Rect::new(x - 8.0 * s, ly, list_w + 8.0 * s, 46.0 * s);
            let active = i == sel && !self.draft.workflows.is_empty();
            if active {
                ui.c.fill_round(r, 4.0 * s, th.surface);
                ui.c.fill_round(Rect::new(r.x, r.y + 10.0 * s, 3.0 * s, r.h - 20.0 * s), 1.5 * s, th.accent);
            } else if ui.hover(r) {
                let wash = self.row_wash(ui);
                ui.c.fill_round(r, 4.0 * s, wash);
            }
            let fg = th.text;
            ui.c.text(
                &crate::util::truncate_chars(&name, 24),
                Rect::new(r.x + 10.0 * s, r.y + 3.0 * s, r.w - 20.0 * s, 19.0 * s),
                13.0 * s,
                W_MEDIUM,
                fg,
                TAlign::Left,
                TVAlign::Middle,
                false,
            );
            let meta = if hk.trim().is_empty() { mode.to_string() } else { format!("{} · {}", mode, hk) };
            ui.c.label(&crate::util::truncate_chars(&meta, 30), Rect::new(r.x + 10.0 * s, r.y + 22.0 * s, r.w - 20.0 * s, 16.0 * s), 11.0 * s, th.text_secondary);
            if ui.clicked(r) {
                pending = Some(i);
            }
            ly += 48.0 * s;
        }
        if self.draft.workflows.is_empty() {
            ui.c.label("No workflows yet.", Rect::new(x, ly + 4.0 * s, list_w, 18.0 * s), 12.0 * s, th.text_secondary);
            ly += 24.0 * s;
        }
        if let Some(i) = pending {
            if i != sel || self.draft.workflows.is_empty() {
                self.commit_focus();
                self.cancel_capture();
                self.workflow_sel = i;
            }
        }
        let btn_y = ly + 6.0 * s;
        if ui.button(Rect::new(x, btn_y, 96.0 * s, 32.0 * s), "Add", ButtonKind::Secondary, true) {
            self.commit_focus();
            self.cancel_capture();
            let mut n = self.draft.workflows.len() + 1;
            let mut id = format!("wf-{n}");
            while self.draft.workflows.iter().any(|w| w.id == id) {
                n += 1;
                id = format!("wf-{n}");
            }
            let mut wf = Workflow::default();
            wf.id = id;
            wf.name = format!("Workflow {n}");
            wf.tasks = Tasks { copy_image: true, save_file: true, upload: false, copy_url: false, pin: false, ocr: false, qr_scan: false, notify: true };
            self.draft.workflows.push(wf);
            self.workflow_sel = self.draft.workflows.len() - 1;
        }
        if ui.button(Rect::new(x + 104.0 * s, btn_y, 96.0 * s, 32.0 * s), "Remove", ButtonKind::Ghost, !self.draft.workflows.is_empty()) {
            if !self.draft.workflows.is_empty() {
                self.commit_focus();
                self.cancel_capture();
                self.draft.workflows.remove(sel);
                self.workflow_sel = if self.draft.workflows.is_empty() { 0 } else { sel.min(self.draft.workflows.len() - 1) };
            }
        }

        // Flat vertical separator between the list and the editor.
        let sep_x = x + list_w + 18.0 * s;
        ui.c.fill_rect(Rect::new(sep_x, view.y + 2.0 * s, 1.0, (view.h - 8.0 * s).max(0.0)), {
            let b = th.border;
            Color { a: (b.a * 0.7).max(0.05), ..b }
        });

        let ex = sep_x + 20.0 * s;
        let ew = (x + w - ex).max(280.0 * s);
        if self.draft.workflows.is_empty() {
            ui.c.center_text("No workflow selected.", Rect::new(ex, base_y + 110.0 * s, ew, 26.0 * s), 13.0 * s, W_MEDIUM, th.text_secondary);
            ui.c.center_text("Use Add to create one.", Rect::new(ex, base_y + 138.0 * s, ew, 22.0 * s), 12.0 * s, W_REGULAR, th.text_secondary);
            return;
        }
        let sel = self.workflow_sel.min(self.draft.workflows.len() - 1);
        let wf = self.draft.workflows[sel].clone();
        let mut ey = base_y;

        self.form_label(ui, ex, ey, ew, "Name");
        ey += 20.0 * s;
        self.text_field(ui, Rect::new(ex, ey, ew.min(440.0 * s), 34.0 * s), Focus::WorkflowName(sel), "Workflow name");
        ey += 44.0 * s;

        let half = (ew - 12.0 * s) / 2.0;
        self.form_label(ui, ex, ey, half, "Capture mode");
        self.form_label(ui, ex + half + 12.0 * s, ey, half, "Delay (ms)");
        ey += 20.0 * s;
        if ui.button(Rect::new(ex, ey, half, 34.0 * s), wf.mode.label(), ButtonKind::Secondary, true) {
            self.commit_focus();
            let all = WorkflowMode::ALL;
            let idx = all.iter().position(|m| *m == wf.mode).unwrap_or(0);
            let next = all[(idx + 1) % all.len()];
            if let Some(wfr) = self.draft.workflows.get_mut(sel) {
                wfr.mode = next;
            }
        }
        self.text_field(ui, Rect::new(ex + half + 12.0 * s, ey, 110.0 * s, 34.0 * s), Focus::WorkflowDelay(sel), "0");
        ey += 44.0 * s;

        self.form_label(ui, ex, ey, ew, "Global hotkey");
        ey += 20.0 * s;
        let capturing = self.capturing == Some(HotkeySlot::Workflow(sel));
        let hk_label = if capturing {
            "Press keys…".to_string()
        } else if wf.hotkey.trim().is_empty() {
            "Not set".to_string()
        } else {
            wf.hotkey.clone()
        };
        let hk_w = ew.min(280.0 * s);
        let hk_btn = Rect::new(ex, ey, hk_w, 34.0 * s);
        if ui.button(hk_btn, &hk_label, if capturing { ButtonKind::Primary } else { ButtonKind::Secondary }, true) {
            if capturing {
                self.cancel_capture();
            } else {
                self.start_capture(HotkeySlot::Workflow(sel));
            }
        }
        ey += 44.0 * s;

        let default_name = self
            .draft
            .uploads
            .iter()
            .find(|u| u.id == self.draft.default_upload)
            .map(|u| u.name.clone())
            .unwrap_or_else(|| "default".into());
        let mut opts: Vec<(String, String)> = vec![(String::new(), format!("Default upload ({default_name})"))];
        for u in self.draft.uploads.iter().filter(|u| u.enabled) {
            opts.push((u.id.clone(), u.name.clone()));
        }
        let cur_idx = opts.iter().position(|(id, _)| *id == wf.upload_destination).unwrap_or(0);
        self.form_label(ui, ex, ey, ew, "Upload to");
        ey += 20.0 * s;
        if ui.button(Rect::new(ex, ey, ew.min(320.0 * s), 34.0 * s), &opts[cur_idx].1, ButtonKind::Secondary, true) {
            let next = (cur_idx + 1) % opts.len();
            if let Some(wfr) = self.draft.workflows.get_mut(sel) {
                wfr.upload_destination = opts[next].0.clone();
            }
        }
        ey += 48.0 * s;

        ui.c.text("TASKS", Rect::new(ex, ey, ew, 16.0 * s), 11.0 * s, W_SEMIBOLD, th.text_secondary, TAlign::Left, TVAlign::Middle, false);
        self.hairline(ui, ex, ew, ey + 19.0 * s);
        ey += 26.0 * s;
        let mut tasks = wf.tasks;
        let col_w = (ew - 16.0 * s) / 2.0;
        let ch = 30.0 * s;
        let items: [(&str, &mut bool); 8] = [
            ("Copy image", &mut tasks.copy_image),
            ("Save file", &mut tasks.save_file),
            ("Upload", &mut tasks.upload),
            ("Copy URL", &mut tasks.copy_url),
            ("Pin to screen", &mut tasks.pin),
            ("Extract text (OCR)", &mut tasks.ocr),
            ("Scan QR code", &mut tasks.qr_scan),
            ("Notification", &mut tasks.notify),
        ];
        for (i, (label, val)) in items.into_iter().enumerate() {
            let col = (i % 2) as f32;
            let row = (i / 2) as f32;
            let r = Rect::new(ex + col * (col_w + 16.0 * s), ey + row * ch, col_w, ch - 2.0 * s);
            if ui.checkbox(r, label, *val, true) {
                *val = !*val;
            }
        }
        ey += 4.0 * ch + 8.0 * s;
        if tasks != self.draft.workflows[sel].tasks {
            if let Some(wfr) = self.draft.workflows.get_mut(sel) {
                wfr.tasks = tasks;
            }
        }
        let _ = ey;
    }

    // ---- About ---------------------------------------------------------------

    fn draw_about(&mut self, ui: &mut Ctx, view: Rect) {
        let s = ui.s;
        let th = *ui.theme;
        let x = view.x;
        let w = view.w - 8.0 * s;
        let mut y = view.y - self.scroll + 4.0 * s;

        // Identity: the RustSnip logo in front of the name, version and tagline.
        const LOGO_KEY: u64 = 0x5253_4E49_504C_4F47; // "RSNIPLOG"
        let lsz = 60.0 * s;
        if ui.c.ensure_rgba(LOGO_KEY, &self.logo) {
            ui.c.draw_image(LOGO_KEY, Rect::new(x, y, lsz, lsz), None, 1.0, true);
        }
        let tx = x + lsz + 16.0 * s;
        let tw = (w - lsz - 16.0 * s).max(80.0 * s);
        ui.c.text("RustSnip", Rect::new(tx, y + 4.0 * s, 90.0 * s, 24.0 * s), 18.0 * s, W_SEMIBOLD, th.text, TAlign::Left, TVAlign::Middle, false);
        let ver = format!("v{}", env!("CARGO_PKG_VERSION"));
        let (ver_w, _) = ui.c.measure_text(&ver, T_TINY * s, W_SEMIBOLD);
        ui.badge(Rect::new(tx + 92.0 * s, y + 8.0 * s, ver_w + 16.0 * s, 18.0 * s), &ver, th.surface, th.text_secondary);
        let tag = ellipsize(ui.c, "Fast, native screen capture for Windows. Rust, Win32, Direct2D, SQLite.", 12.0 * s, W_REGULAR, tw);
        ui.c.text(&tag, Rect::new(tx, y + 30.0 * s, tw, 17.0 * s), 12.0 * s, W_REGULAR, th.text_secondary, TAlign::Left, TVAlign::Middle, false);
        ui.c.text("MIT License · © 2026 Marco Garganigo", Rect::new(tx, y + 47.0 * s, tw, 15.0 * s), 11.5 * s, W_REGULAR, th.text_secondary, TAlign::Left, TVAlign::Middle, false);
        y += lsz + 18.0 * s;

        self.section(ui, x, y, w, "SUPPORT RUSTSNIP");
        y += 28.0 * s;
        self.hint(ui, x, y, w, "RustSnip is free and open source. If it saves you time, you can buy me a coffee.");
        y += 22.0 * s;
        const KOFI_URL: &str = "https://ko-fi.com/N4N11JMHWH";
        const REPO_URL: &str = "https://github.com/marcogarganigo/RustSnip";
        if ui.button_icon(Rect::new(x, y, 168.0 * s, H_CTL * s), Icon::Coffee, "Buy me a coffee", ButtonKind::Primary, true) {
            let _ = shell_open_path(KOFI_URL);
        }
        if ui.button_icon(Rect::new(x + 176.0 * s, y, 146.0 * s, H_CTL * s), Icon::GitHub, "GitHub repo", ButtonKind::Secondary, true) {
            let _ = shell_open_path(REPO_URL);
        }
        y += H_CTL * s + 18.0 * s;

        self.section(ui, x, y, w, "DATA");
        y += 28.0 * s;
        self.field_label(ui, x, y + 2.0 * s, 296.0 * s - 16.0 * s, "History limit", "How many captures RustSnip keeps.");
        self.text_field(ui, Rect::new(x + 296.0 * s, y + 2.0 * s, 88.0 * s, H_CTL * s), Focus::HistoryLimit, "500");
        ui.c.label("captures", Rect::new(x + 296.0 * s + 96.0 * s, y + 2.0 * s, 100.0 * s, H_CTL * s), 13.0 * s, th.text_secondary);
        y += 46.0 * s;
        let rows: Vec<(&str, String)> = vec![
            ("Config", self.paths.config_file.to_string_lossy().to_string()),
            ("History", self.paths.db_file.to_string_lossy().to_string()),
            ("Captures", self.paths.effective_save_dir(&self.draft).to_string_lossy().to_string()),
            ("Log", self.paths.log_file.to_string_lossy().to_string()),
        ];
        for (label, val) in &rows {
            ui.c.label_w(label, Rect::new(x, y, 84.0 * s, 22.0 * s), 12.0 * s, W_MEDIUM, th.text_secondary);
            let txt = ellipsize(ui.c, val, 12.0 * s, W_REGULAR, w - 90.0 * s);
            ui.c.text(&txt, Rect::new(x + 90.0 * s, y, w - 90.0 * s, 22.0 * s), 12.0 * s, W_REGULAR, th.text, TAlign::Left, TVAlign::Middle, false);
            y += 24.0 * s;
        }
        y += 10.0 * s;
        if ui.button_icon(Rect::new(x, y, 140.0 * s, H_CTL * s), Icon::Folder, "Config folder", ButtonKind::Secondary, true) {
            let _ = reveal_in_explorer(&self.paths.config_file);
        }
        if ui.button_icon(Rect::new(x + 148.0 * s, y, 120.0 * s, H_CTL * s), Icon::FolderOpen, "Captures", ButtonKind::Secondary, true) {
            let dir = self.paths.effective_save_dir(&self.draft);
            let _ = std::fs::create_dir_all(&dir);
            let _ = shell_open_path(&dir.to_string_lossy());
        }
        if ui.button_icon(Rect::new(x + 276.0 * s, y, 116.0 * s, H_CTL * s), Icon::FileText, "Log file", ButtonKind::Secondary, self.paths.log_file.exists()) {
            let _ = shell_open_path(&self.paths.log_file.to_string_lossy());
        }
        let _ = y;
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

/// Polygon that approximates a rounded rectangle (used as a geometric clip mask).
fn rounded_rect_points(r: Rect, radius: f32) -> Vec<Point> {
    let rad = radius.min(r.w * 0.5).min(r.h * 0.5).max(0.0);
    if rad <= 0.25 {
        return vec![
            Point::new(r.x, r.y),
            Point::new(r.right(), r.y),
            Point::new(r.right(), r.bottom()),
            Point::new(r.x, r.bottom()),
        ];
    }
    let corners = [
        (r.right() - rad, r.y + rad, -std::f32::consts::FRAC_PI_2),
        (r.right() - rad, r.bottom() - rad, 0.0),
        (r.x + rad, r.bottom() - rad, std::f32::consts::FRAC_PI_2),
        (r.x + rad, r.y + rad, std::f32::consts::PI),
    ];
    let mut pts = Vec::with_capacity(24);
    for (cx, cy, start) in corners {
        for i in 0..=5 {
            let a = start + (i as f32 / 5.0) * std::f32::consts::FRAC_PI_2;
            pts.push(Point::new(cx + rad * a.cos(), cy + rad * a.sin()));
        }
    }
    pts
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

fn toggle(ui: &mut Ctx, rect: Rect, title: &str, desc: &str, value: &mut bool) {
    if ui.toggle_row(rect, title, desc, *value, true) {
        *value = !*value;
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let _ = BeginPaint(hwnd, &mut ps);
    let (cw, ch) = client_size(hwnd);
    if cw > 0 && ch > 0 {
        if let Some(st) = state(hwnd) {
            if std::env::var_os("RUSTSNIP_SNAPSHOT_DIR").is_some() {
                let tabs = [
                    (Tab::History, 0usize, "history"),
                    (Tab::Capture, 0, "settings-capture"),
                    (Tab::Video, 0, "settings-video"),
                    (Tab::Shortcuts, 0, "settings-shortcuts"),
                    (Tab::Advanced, 0, "settings-uploads"),
                    (Tab::Advanced, 1, "settings-workflows"),
                    (Tab::About, 0, "settings-about"),
                ];
                let saved = st.tab;
                let saved_adv = st.adv_tab;
                st.hist = HistoryStore::default();
                st.hist.reload();
                st.hist_view_list = false;
                if let Some(rec) = st.hist.records.iter().find(|r| r.kind == "image").or(st.hist.records.first()) {
                    st.hist.selected = Some(rec.id);
                }
                for (t, adv, name) in tabs {
                    st.tab = t;
                    st.adv_tab = adv;
                    st.scroll = 0.0;
                    st.hist_scroll = 0.0;
                    crate::gfx::snapshot_to_env(name, cw as u32, ch as u32, |c| draw(c, st));
                }
                st.tab = saved;
                st.adv_tab = saved_adv;
                st.scroll = 0.0;
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                let _ = EndPaint(hwnd, &ps);
                return;
            }
            let mut surf = std::mem::replace(&mut st.surface, Surface::new(hwnd));
            // Widgets are drawn before the click is applied to the state (selection,
            // armed delete, filters...). Schedule one follow-up frame so the result
            // of every click is visible immediately.
            let had_click = st.input.click.is_some() || st.input.dbl_click.is_some() || st.input.right_click.is_some();
            let res = surf.render(cw as u32, ch as u32, |c| draw(c, st));
            st.surface = surf;
            st.cursor_kind = st.input.cursor;
            st.input.finish_frame();
            if had_click || matches!(res, Err(RenderError::Recreate)) {
                let _ = InvalidateRect(hwnd, None, false);
            }
        }
    }
    let _ = EndPaint(hwnd, &ps);
}

fn draw(c: &mut Canvas, st: &mut SettingsState) {
    let s = st.s;
    let (cw, ch) = c.size();
    let theme = st.theme.clone();
    c.clear(theme.bg);
    let mut input = std::mem::take(&mut st.input);
    {
        let mut ui = Ctx { c, input: &mut input, theme: &theme, s };

        let tb_h = titlebar_h(s);
        let sb_w = SIDEBAR_W * s;
        let footer_h = FOOTER_H * s;
        let zoomed = unsafe { IsZoomed(st.hwnd).as_bool() };

        // ---- window chrome: one calm frame (title bar + sidebar) around the content ----
        // Title bar and sidebar share the panel tone; a hairline separates them from the page.
        ui.c.fill_rect(Rect::new(0.0, 0.0, cw, tb_h), theme.bg_alt);
        ui.c.fill_rect(Rect::new(0.0, tb_h, sb_w, ch - tb_h), theme.bg_alt);
        ui.c.fill_rect(Rect::new(0.0, tb_h - 1.0, cw, 1.0), theme.border);
        ui.c.fill_rect(Rect::new(sb_w - 1.0, tb_h, 1.0, ch - tb_h), theme.border);

        // ---- title bar: logo + name on the left, window buttons on the right ----
        const LOGO_KEY: u64 = 0x5253_4E49_504C_4F47; // "RSNIPLOG"
        let logo_s = 18.0 * s;
        let logo_r = Rect::new(14.0 * s, (tb_h - logo_s) * 0.5, logo_s, logo_s);
        if ui.c.ensure_rgba(LOGO_KEY, &st.logo) {
            ui.c.draw_image(LOGO_KEY, logo_r, None, 1.0, true);
        }
        ui.c.text("RustSnip", Rect::new(logo_r.right() + 9.0 * s, 0.0, 200.0 * s, tb_h), 13.0 * s, W_SEMIBOLD, theme.text, TAlign::Left, TVAlign::Middle, false);
        let hover_wash = if theme.dark { Color::new(1.0, 1.0, 1.0, 0.08) } else { Color::new(0.0, 0.0, 0.0, 0.06) };
        let press_wash = if theme.dark { Color::new(1.0, 1.0, 1.0, 0.14) } else { Color::new(0.0, 0.0, 0.0, 0.10) };
        let mut win_action: Option<WinBtn> = None;
        for b in [WinBtn::Min, WinBtn::Max, WinBtn::Close] {
            let r = win_btn_rect(b, cw, s);
            let hover = ui.hover(r);
            let pressed = hover && ui.input.mouse_down;
            let fill = if b == WinBtn::Close && (hover || pressed) {
                if pressed {
                    theme.danger.mix(Color::new(0.0, 0.0, 0.0, 1.0), 0.15)
                } else {
                    theme.danger
                }
            } else if pressed {
                press_wash
            } else if hover {
                hover_wash
            } else {
                Color::new(0.0, 0.0, 0.0, 0.0)
            };
            if fill.a > 0.0 {
                ui.c.fill_round(r, R_MD * s, fill);
            }
            let fg = if b == WinBtn::Close && (hover || pressed) {
                Color::new(1.0, 1.0, 1.0, 1.0)
            } else if hover || pressed {
                theme.text
            } else {
                theme.text_secondary
            };
            let cc = r.center();
            let sw = (1.4 * s).max(1.0);
            let g = 5.0 * s;
            match b {
                WinBtn::Min => {
                    ui.c.line(Point::new(cc.x - g, cc.y), Point::new(cc.x + g, cc.y), fg, sw);
                }
                WinBtn::Max => {
                    if zoomed {
                        // Restore glyph: front square plus the top and right edges of the back square.
                        let a = 8.0 * s;
                        ui.c.stroke_rect(Rect::new(cc.x - g, cc.y - g + 2.0 * s, a, a), fg, sw);
                        ui.c.line(Point::new(cc.x - g + 2.0 * s, cc.y - g), Point::new(cc.x + g, cc.y - g), fg, sw);
                        ui.c.line(Point::new(cc.x + g, cc.y - g), Point::new(cc.x + g, cc.y + g - 2.0 * s), fg, sw);
                    } else {
                        ui.c.stroke_rect(Rect::new(cc.x - g, cc.y - g, g * 2.0, g * 2.0), fg, sw);
                    }
                }
                WinBtn::Close => {
                    ui.c.line(Point::new(cc.x - g, cc.y - g), Point::new(cc.x + g, cc.y + g), fg, sw);
                    ui.c.line(Point::new(cc.x - g, cc.y + g), Point::new(cc.x + g, cc.y - g), fg, sw);
                }
            }
            if ui.clicked(r) {
                win_action = Some(b);
            }
        }
        if let Some(b) = win_action {
            unsafe {
                match b {
                    WinBtn::Min => {
                        let _ = ShowWindow(st.hwnd, SW_MINIMIZE);
                    }
                    WinBtn::Max => {
                        start_zoom(st.hwnd, !zoomed);
                    }
                    WinBtn::Close => {
                        st.cancel_capture();
                        let _ = PostMessageW(st.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
        }

        // ---- sidebar: flat navigation + theme selector ----
        let mut ty = tb_h + 12.0 * s;
        for (t, icon, label) in TABS {
            let r = Rect::new(10.0 * s, ty, sb_w - 20.0 * s, 34.0 * s);
            if ui.tab(r, icon, label, st.tab == t) {
                st.commit_focus();
                st.cancel_capture();
                st.tab = t;
                st.scroll = 0.0;
                st.hist_scroll = 0.0;
                if t == Tab::History {
                    st.hist.reload();
                }
            }
            ty += 36.0 * s;
        }
        // Theme switch fixed at the bottom of the sidebar; it applies and saves at once.
        let seg = Rect::new(12.0 * s, ch - 16.0 * s - 28.0 * s, sb_w - 24.0 * s, 28.0 * s);
        ui.c.text("Theme", Rect::new(14.0 * s, seg.y - 22.0 * s, 120.0 * s, 16.0 * s), T_TINY * s, W_SEMIBOLD, theme.text_secondary, TAlign::Left, TVAlign::Middle, false);
        let modes = [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark];
        let shown = if st.draft.theme == ThemeMode::Mocha { 2 } else { modes.iter().position(|m| *m == st.draft.theme).unwrap_or(2) };
        if let Some(i) = ui.segmented(seg, &["Auto", "Light", "Dark"], shown) {
            st.set_theme_now(modes[i]);
        }

        // ---- page header ----
        let cx = sb_w + 24.0 * s;
        let content_w = (cw - cx - 24.0 * s).max(320.0 * s);
        let hy = tb_h + 14.0 * s;
        let title: &str = match st.tab {
            Tab::History => "History",
            Tab::Capture => "Capture",
            Tab::Video => "Video",
            Tab::Shortcuts => "Shortcuts",
            Tab::Advanced => "Advanced",
            Tab::About => "About",
        };
        let subtitle: String = match st.tab {
            Tab::History => {
                if st.hist.error.is_some() {
                    "Capture history".into()
                } else if st.hist.total == 0 {
                    "No captures yet".into()
                } else if st.hist.total == 1 {
                    "1 capture".into()
                } else {
                    format!("{} captures", st.hist.total)
                }
            }
            Tab::Capture => "Screenshots: file, format and overlay.".into(),
            Tab::Video => "MP4 video and GIF defaults.".into(),
            Tab::Shortcuts => "The Windows screenshot keys and global shortcuts.".into(),
            Tab::Advanced => "Upload destinations and automation workflows.".into(),
            Tab::About => "Version, support and data folders.".into(),
        };
        let dirty = st.draft != st.orig;
        ui.c.text(title, Rect::new(cx, hy, content_w, 26.0 * s), T_TITLE * s, W_SEMIBOLD, theme.text, TAlign::Left, TVAlign::Middle, false);
        ui.c.label(&subtitle, Rect::new(cx, hy + 26.0 * s, content_w, 17.0 * s), 12.0 * s, theme.text_secondary);
        if dirty && st.tab != Tab::History {
            let (dw, _) = ui.c.measure_text("UNSAVED", T_TINY * s, W_SEMIBOLD);
            let bw = dw + 16.0 * s;
            ui.badge(Rect::new(cx + content_w - bw, hy + 4.0 * s, bw, 18.0 * s), "UNSAVED", theme.surface, theme.accent);
        }

        let page_y = hy + 54.0 * s;
        let page = Rect::new(cx, page_y, content_w, (ch - footer_h - page_y - 6.0 * s).max(120.0 * s));
        if st.tab == Tab::History {
            st.draw_history(&mut ui, page);
        } else {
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
                Tab::Capture => st.draw_capture(&mut ui, page),
                Tab::Video => st.draw_video(&mut ui, page),
                Tab::Shortcuts => st.draw_shortcuts(&mut ui, page),
                Tab::Advanced => st.draw_advanced(&mut ui, page),
                Tab::About => st.draw_about(&mut ui, page),
                Tab::History => {}
            }
            ui.c.pop_clip();
            if let Some(p) = saved_click {
                ui.input.click = Some(p);
            }
            if let Some(p) = saved_dbl {
                ui.input.dbl_click = Some(p);
            }
        }

        // ---- footer: status on the left, actions on the right (inside the content area) ----
        let fy = ch - footer_h;
        ui.c.fill_rect(Rect::new(sb_w, fy, cw - sb_w, 1.0), theme.border);
        let btn_h = 30.0 * s;
        let by = fy + (footer_h - btn_h) * 0.5;
        let save_r = Rect::new(cw - 24.0 * s - 92.0 * s, by, 92.0 * s, btn_h);
        let close_r = Rect::new(save_r.x - 8.0 * s - 84.0 * s, by, 84.0 * s, btn_h);
        let hist_tab = st.tab == Tab::History;
        let err_now = if hist_tab { st.hist.error.as_ref() } else { st.error.as_ref() };
        let status_txt = if let Some(e) = err_now {
            e.clone()
        } else if hist_tab {
            st.hist.status.clone()
        } else {
            st.status.clone()
        };
        let mut status_right = if hist_tab { save_r.right() } else { close_r.x - 12.0 * s };
        if dirty && !hist_tab {
            ui.c.right_text("Unsaved", Rect::new(status_right - 60.0 * s, by, 60.0 * s, btn_h), 11.5 * s, W_MEDIUM, theme.accent);
            status_right -= 70.0 * s;
        }
        if !status_txt.is_empty() {
            let st_col = if err_now.is_some() { theme.danger } else { theme.text_secondary };
            let avail = (status_right - cx).max(80.0 * s);
            let txt = ellipsize(ui.c, &status_txt, 12.0 * s, W_REGULAR, avail);
            ui.c.label(&txt, Rect::new(cx, by, avail, btn_h), 12.0 * s, st_col);
        }
        // Text-only Close: the title bar already carries the X glyph.
        if ui.button(close_r, "Close", ButtonKind::Ghost, true) {
            unsafe {
                let _ = PostMessageW(st.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if !hist_tab && ui.button_icon(save_r, Icon::Save, "Save", ButtonKind::Primary, dirty) {
            st.apply();
        }
        ui.draw_tooltip();
        // ---- outer window frame: 1 px hairline following the window radius ----
        if !zoomed {
            let full = Rect::new(0.0, 0.0, cw, ch);
            let col = if theme.dark { Color::new(1.0, 1.0, 1.0, 0.10) } else { Color::new(0.0, 0.0, 0.0, 0.12) };
            ui.c.stroke_round(full.inset(0.5), (WIN_RADIUS - 0.5) * s, col, 1.0);
        }
    }
    st.cursor_kind = input.cursor;
    input.finish_frame();
    st.input = input;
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
            // Maximised rect: the monitor work area plus the invisible resize
            // frame on every side. WM_NCCALCSIZE removes that frame again, so
            // the client rect is exactly the work area (never over the taskbar).
            let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
            let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(mon, &mut mi).as_bool() {
                let pad = frame_padding(hwnd);
                let wk = &mi.rcWork;
                let mo = &mi.rcMonitor;
                mmi.ptMaxPosition.x = wk.left - mo.left - pad;
                mmi.ptMaxPosition.y = wk.top - mo.top - pad;
                mmi.ptMaxSize.x = (wk.right - wk.left) + pad * 2;
                mmi.ptMaxSize.y = (wk.bottom - wk.top) + pad * 2;
                mmi.ptMaxTrackSize.x = mmi.ptMaxTrackSize.x.max(mmi.ptMaxSize.x);
                mmi.ptMaxTrackSize.y = mmi.ptMaxTrackSize.y.max(mmi.ptMaxSize.y);
            }
            // Keep the flat layout usable: below this size the history toolbar
            // and the action bar would overlap.
            let s = scale_for_window(hwnd).clamp(1.0, 4.0);
            mmi.ptMinTrackSize.x = (980.0 * s).round() as i32;
            mmi.ptMinTrackSize.y = (620.0 * s).round() as i32;
            LRESULT(0)
        }
        WM_NCCALCSIZE => {
            // Custom frame on a standard window: drop every non-client pixel so
            // the client area is the whole window and no native caption is ever
            // laid out. Keeping the WS_OVERLAPPEDWINDOW style is what makes
            // Windows play its native minimise/restore/maximise animations.
            // While maximised, inset by the invisible resize frame so the window
            // fills the work area exactly instead of covering the taskbar.
            if wparam.0 != 0 && lparam.0 != 0 && IsZoomed(hwnd).as_bool() {
                let pad = frame_padding(hwnd);
                if pad > 0 {
                    let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                    params.rgrc[0].left += pad;
                    params.rgrc[0].top += pad;
                    params.rgrc[0].right -= pad;
                    params.rgrc[0].bottom -= pad;
                }
            }
            LRESULT(0)
        }
        WM_NCACTIVATE => {
            // The custom title bar paints across activation changes; tell the
            // system the non-client area is handled and never draw a caption.
            LRESULT(1)
        }
        WM_NCPAINT => LRESULT(0),
        WM_NCHITTEST => {
            let Some(st) = state(hwnd) else {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            };
            let s = st.s;
            let x = (lparam.0 & 0xFFFF) as u16 as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            let mut pt = windows::Win32::Foundation::POINT { x, y };
            let _ = ScreenToClient(hwnd, &mut pt);
            let (cw, ch) = client_size(hwnd);
            let (cx, cy) = (pt.x as f32, pt.y as f32);
            if IsZoomed(hwnd).as_bool() {
                // No resize grips while maximised; caption drag and buttons still work.
                let hit = if hit_win_button(cx, cy, cw as f32, s).is_some() || cy >= titlebar_h(s) {
                    HTCLIENT
                } else {
                    HTCAPTION
                };
                return LRESULT(hit as isize);
            }
            let grip = (6.0 * s).round() as i32;
            let left = pt.x < grip;
            let right = pt.x >= cw - grip;
            let top = pt.y < grip;
            let bottom = pt.y >= ch - grip;
            let hit = match (left, right, top, bottom) {
                (true, _, true, _) => HTTOPLEFT,
                (_, true, true, _) => HTTOPRIGHT,
                (true, _, _, true) => HTBOTTOMLEFT,
                (_, true, _, true) => HTBOTTOMRIGHT,
                (true, _, _, _) => HTLEFT,
                (_, true, _, _) => HTRIGHT,
                (_, _, true, _) => HTTOP,
                (_, _, _, true) => HTBOTTOM,
                _ => {
                    if hit_win_button(cx, cy, cw as f32, s).is_some() {
                        HTCLIENT
                    } else if cy < titlebar_h(s) {
                        HTCAPTION
                    } else {
                        HTCLIENT
                    }
                }
            };
            LRESULT(hit as isize)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_SIZE => {
            if let Some(st) = state(hwnd) {
                st.s = scale_for_window(hwnd).clamp(1.0, 4.0);
                apply_window_region(hwnd);
                if st.zoom_anim.is_none() && !st.zoom_busy {
                    remember_normal_rect(hwnd);
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_EXITSIZEMOVE => {
            remember_normal_rect(hwnd);
            LRESULT(0)
        }
        WM_SYSCOMMAND => {
            let cmd = (wparam.0 & 0xFFF0) as u32;
            if cmd == SC_MAXIMIZE {
                if !IsZoomed(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
                    start_zoom(hwnd, true);
                    return LRESULT(0);
                }
            } else if cmd == SC_RESTORE {
                if IsZoomed(hwnd).as_bool() {
                    start_zoom(hwnd, false);
                    return LRESULT(0);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_ZOOM {
                if state(hwnd).map(|st| st.zoom_anim.is_some()).unwrap_or(false) {
                    step_zoom(hwnd);
                }
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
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
                if st.capturing.is_some() {
                    st.process_capture_key(vk);
                } else {
                    let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                    if vk == VK_ESCAPE.0 as u32 {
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
                apply_custom_frame(hwnd, st.theme.dark);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_APP_SET_TAB => {
            if let Some(st) = state(hwnd) {
                let t = Tab::from_index(wparam.0);
                if st.tab != t {
                    st.commit_focus();
                    st.cancel_capture();
                    st.tab = t;
                    st.scroll = 0.0;
                    st.hist_scroll = 0.0;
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
                st.cancel_capture();
            }
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let _ = KillTimer(hwnd, TIMER_ZOOM);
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
