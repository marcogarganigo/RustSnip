//! Win32 platform helpers: DPI, monitors, window discovery, file dialogs,
//! shell integration, cursors and generated application icons.

use crate::util::{wide, IntRect};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentProcess, GetCurrentProcessId, SetProcessWorkingSetSize};
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_BASE: u32 = 0x8000;
pub const WM_APP_REFRESH: u32 = WM_APP_BASE + 20;
/// WM_MOUSELEAVE from Win32::UI::Controls (not exported by WindowsAndMessaging).
pub const WM_MOUSELEAVE: u32 = 0x02A3;

/// Give this process's unused working-set pages back to Windows. The pages
/// stay valid in standby memory and fault back in quickly on the next action.
pub fn trim_working_set() {
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

pub fn hinstance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None).map(|h| HINSTANCE(h.0)).unwrap_or_default() }
}

pub fn hwnd_from_isize(v: isize) -> HWND {
    HWND(v as *mut c_void)
}

pub fn hwnd_to_isize(h: HWND) -> isize {
    h.0 as isize
}

pub fn null_hwnd() -> HWND {
    HWND(std::ptr::null_mut())
}

pub fn set_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CursorKind {
    Arrow,
    Hand,
    IBeam,
    Crosshair,
    SizeNS,
    SizeWE,
    SizeNWSE,
    SizeNESW,
    SizeAll,
}

pub fn apply_cursor(kind: CursorKind) {
    unsafe {
        if kind == CursorKind::Crosshair {
            let custom = crosshair_cursor();
            if !custom.is_null() {
                SetCursor(HCURSOR(custom));
                return;
            }
        }
        let id = match kind {
            CursorKind::Arrow => IDC_ARROW,
            CursorKind::Hand => IDC_HAND,
            CursorKind::IBeam => IDC_IBEAM,
            CursorKind::Crosshair => IDC_CROSS,
            CursorKind::SizeNS => IDC_SIZENS,
            CursorKind::SizeWE => IDC_SIZEWE,
            CursorKind::SizeNWSE => IDC_SIZENWSE,
            CursorKind::SizeNESW => IDC_SIZENESW,
            CursorKind::SizeAll => IDC_SIZEALL,
        };
        if let Ok(c) = LoadCursorW(None, id) {
            SetCursor(c);
        }
    }
}

pub fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

pub fn screen_to_client(hwnd: HWND, x: i32, y: i32) -> (i32, i32) {
    let mut p = POINT { x, y };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut p);
    }
    (p.x, p.y)
}

pub fn client_to_screen(hwnd: HWND, x: i32, y: i32) -> (i32, i32) {
    let mut p = POINT { x, y };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut p);
    }
    (p.x, p.y)
}

pub fn window_rect(hwnd: HWND) -> IntRect {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
    }
    IntRect::from_ltrb(r.left, r.top, r.right, r.bottom)
}

pub fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    ((r.right - r.left).max(0), (r.bottom - r.top).max(0))
}

pub fn dpi_for_window(hwnd: HWND) -> u32 {
    let d = unsafe { GetDpiForWindow(hwnd) };
    if d == 0 {
        96
    } else {
        d
    }
}

pub fn scale_for_window(hwnd: HWND) -> f32 {
    dpi_for_window(hwnd) as f32 / 96.0
}

pub fn dpi_for_point(x: i32, y: i32) -> u32 {
    unsafe {
        let hmon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut dx = 96u32;
        let mut dy = 96u32;
        if GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() && dx > 0 {
            dx
        } else {
            96
        }
    }
}

pub fn scale_for_point(x: i32, y: i32) -> f32 {
    dpi_for_point(x, y) as f32 / 96.0
}

#[derive(Clone, Debug)]
pub struct MonitorInfo {
    pub hmonitor: isize,
    pub rect: IntRect,
    pub work: IntRect,
    pub primary: bool,
    pub dpi: u32,
    pub index: usize,
}

unsafe extern "system" fn enum_monitor_proc(hmon: HMONITOR, _hdc: HDC, _rc: *mut RECT, lparam: LPARAM) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<MonitorInfo>);
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let mut dx = 96u32;
    let mut dy = 96u32;
    let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
    if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        list.push(MonitorInfo {
            hmonitor: hmon.0 as isize,
            rect: IntRect::from_ltrb(mi.rcMonitor.left, mi.rcMonitor.top, mi.rcMonitor.right, mi.rcMonitor.bottom),
            work: IntRect::from_ltrb(mi.rcWork.left, mi.rcWork.top, mi.rcWork.right, mi.rcWork.bottom),
            primary: mi.dwFlags & MONITORINFOF_PRIMARY != 0,
            dpi: if dx == 0 { 96 } else { dx },
            index: 0,
        });
    }
    BOOL(1)
}

pub fn monitors() -> Vec<MonitorInfo> {
    let mut list: Vec<MonitorInfo> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitor_proc),
            LPARAM(&mut list as *mut Vec<MonitorInfo> as isize),
        );
    }
    list.sort_by_key(|m| (m.rect.x, m.rect.y));
    for (i, m) in list.iter_mut().enumerate() {
        m.index = i;
    }
    if list.is_empty() {
        let w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        list.push(MonitorInfo {
            hmonitor: 0,
            rect: IntRect::new(0, 0, w, h),
            work: IntRect::new(0, 0, w, h),
            primary: true,
            dpi: 96,
            index: 0,
        });
    }
    list
}

pub fn monitor_from_point(x: i32, y: i32) -> Option<MonitorInfo> {
    let hmon = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
    let key = hmon.0 as isize;
    monitors().into_iter().find(|m| m.hmonitor == key)
}

pub fn monitor_from_rect(r: IntRect) -> Option<MonitorInfo> {
    let rc = RECT { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() };
    let hmon = unsafe { MonitorFromRect(&rc, MONITOR_DEFAULTTONEAREST) };
    let key = hmon.0 as isize;
    monitors().into_iter().find(|m| m.hmonitor == key)
}

pub fn primary_monitor() -> MonitorInfo {
    let mut list = monitors();
    match list.iter().position(|m| m.primary) {
        Some(i) => list.remove(i),
        None => list.remove(0),
    }
}

pub fn virtual_screen() -> IntRect {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        IntRect::new(x, y, w, h)
    }
}

#[derive(Clone, Debug)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    pub rect: IntRect,
}

fn window_is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe {
        let hr = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, 4);
        hr.is_ok() && cloaked != 0
    }
}

fn window_frame_bounds(hwnd: HWND) -> IntRect {
    let mut rc = RECT::default();
    unsafe {
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut rc as *mut RECT as *mut c_void, std::mem::size_of::<RECT>() as u32).is_ok() {
            return IntRect::from_ltrb(rc.left, rc.top, rc.right, rc.bottom);
        }
        let _ = GetWindowRect(hwnd, &mut rc);
    }
    IntRect::from_ltrb(rc.left, rc.top, rc.right, rc.bottom)
}

fn window_text(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        String::new()
    }
}

fn window_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..len as usize])
}

struct EnumCtx {
    x: i32,
    y: i32,
    own_pid: u32,
    found: Option<WindowInfo>,
}

unsafe extern "system" fn enum_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut EnumCtx);
    if ctx.found.is_some() {
        return BOOL(1);
    }
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return BOOL(1);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    // The capture overlay itself is never a target. Other RustSnip windows
    // (Settings, History, Image/Video tools) can be captured like any app.
    if pid == ctx.own_pid && window_class_name(hwnd) == "RustSnipOverlay" {
        return BOOL(1);
    }
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    const WS_EX_TOOLWINDOW_U: u32 = 0x0000_0080;
    const WS_EX_NOACTIVATE_U: u32 = 0x0800_0000;
    const WS_EX_TRANSPARENT_U: u32 = 0x0000_0020;
    if ex & (WS_EX_TOOLWINDOW_U | WS_EX_NOACTIVATE_U | WS_EX_TRANSPARENT_U) != 0 {
        return BOOL(1);
    }
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    const WS_DISABLED_U: u32 = 0x0800_0000;
    if style & WS_DISABLED_U != 0 {
        return BOOL(1);
    }
    if window_is_cloaked(hwnd) {
        return BOOL(1);
    }
    let rect = window_frame_bounds(hwnd);
    if rect.w < 8 || rect.h < 8 || !rect.contains(ctx.x, ctx.y) {
        return BOOL(1);
    }
    let title = window_text(hwnd);
    let class_name = window_class_name(hwnd);
    // Skip the desktop and shell surfaces: they are not useful capture targets.
    if matches!(class_name.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Windows.UI.Core.CoreWindow")
        && title.is_empty()
    {
        return BOOL(1);
    }
    ctx.found = Some(WindowInfo { hwnd: hwnd.0 as isize, title, rect });
    BOOL(1)
}

/// Top-most visible, selectable application window under a screen point.
pub fn window_at_point(x: i32, y: i32) -> Option<WindowInfo> {
    let mut ctx = EnumCtx { x, y, own_pid: unsafe { GetCurrentProcessId() }, found: None };
    unsafe {
        let _ = EnumWindows(Some(enum_window_proc), LPARAM(&mut ctx as *mut EnumCtx as isize));
    }
    ctx.found
}

const LIST_MAX_WINDOWS: usize = 64;

struct ListCtx {
    own_pid: u32,
    list: Vec<WindowInfo>,
}

unsafe extern "system" fn enum_list_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut ListCtx);
    if ctx.list.len() >= LIST_MAX_WINDOWS {
        return BOOL(0);
    }
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return BOOL(1);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let class_name = window_class_name(hwnd);
    // The capture overlay itself is never a target. Other RustSnip windows
    // (Settings, History, Image/Video tools) can be recorded like any app.
    if pid == ctx.own_pid && class_name == "RustSnipOverlay" {
        return BOOL(1);
    }
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    const WS_EX_TOOLWINDOW_U: u32 = 0x0000_0080;
    const WS_EX_NOACTIVATE_U: u32 = 0x0800_0000;
    const WS_EX_TRANSPARENT_U: u32 = 0x0000_0020;
    if ex & (WS_EX_TOOLWINDOW_U | WS_EX_NOACTIVATE_U | WS_EX_TRANSPARENT_U) != 0 {
        return BOOL(1);
    }
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    const WS_DISABLED_U: u32 = 0x0800_0000;
    if style & WS_DISABLED_U != 0 {
        return BOOL(1);
    }
    if window_is_cloaked(hwnd) {
        return BOOL(1);
    }
    let rect = window_frame_bounds(hwnd);
    // Small helper popups are noise in a picker list; a record target needs a
    // usable size.
    if rect.w < 120 || rect.h < 80 {
        return BOOL(1);
    }
    let title = window_text(hwnd);
    if title.trim().is_empty() {
        return BOOL(1);
    }
    if matches!(class_name.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Windows.UI.Core.CoreWindow") {
        return BOOL(1);
    }
    ctx.list.push(WindowInfo { hwnd: hwnd.0 as isize, title, rect });
    BOOL(1)
}

/// Visible, named application windows in Z order (top-most first) for the
/// recorder picker. Tool windows (overlay, recorder bar, record outline, the
/// picker itself) are skipped.
pub fn list_windows() -> Vec<WindowInfo> {
    let mut ctx = ListCtx { own_pid: unsafe { GetCurrentProcessId() }, list: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(enum_list_proc), LPARAM(&mut ctx as *mut ListCtx as isize));
    }
    ctx.list
}

/// Live outer bounds of a window for recording and tracking; `None` when the
/// window is gone, hidden, cloaked or minimised.
pub fn window_bounds(hwnd: isize) -> Option<IntRect> {
    if hwnd == 0 {
        return None;
    }
    unsafe {
        let h = hwnd_from_isize(hwnd);
        if !IsWindow(h).as_bool() || !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || window_is_cloaked(h) {
            return None;
        }
        let rect = window_frame_bounds(h);
        if rect.w < 8 || rect.h < 8 {
            return None;
        }
        Some(rect)
    }
}

/// Top-level window under a screen point including tool windows (used to direct
/// synthetic wheel input for scrolling capture).
pub fn input_target_at_point(x: i32, y: i32) -> Option<isize> {
    struct Ctx {
        x: i32,
        y: i32,
        own_pid: u32,
        found: Option<isize>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut Ctx);
        if ctx.found.is_some() || !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == ctx.own_pid || window_is_cloaked(hwnd) {
            return BOOL(1);
        }
        let rect = window_rect(hwnd);
        if rect.contains(ctx.x, ctx.y) {
            let class_name = {
                let mut buf = [0u16; 128];
                let len = GetClassNameW(hwnd, &mut buf);
                String::from_utf16_lossy(&buf[..len as usize])
            };
            if matches!(class_name.as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
                return BOOL(1);
            }
            ctx.found = Some(hwnd.0 as isize);
        }
        BOOL(1)
    }
    let mut ctx = Ctx { x, y, own_pid: unsafe { GetCurrentProcessId() }, found: None };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.found
}

pub fn foreground_window() -> isize {
    unsafe { GetForegroundWindow().0 as isize }
}

pub fn force_foreground(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        let h = hwnd_from_isize(hwnd);
        if SetForegroundWindow(h).as_bool() {
            return;
        }
        // Attach to the foreground thread briefly; this is the standard fallback
        // for an application started in the background.
        let fg = GetForegroundWindow();
        let fg_tid = GetWindowThreadProcessId(fg, None);
        let cur_tid = windows::Win32::System::Threading::GetCurrentThreadId();
        if fg_tid != 0 && fg_tid != cur_tid {
            let _ = AttachThreadInput(cur_tid, fg_tid, true);
            let _ = SetForegroundWindow(h);
            let _ = BringWindowToTop(h);
            let _ = AttachThreadInput(cur_tid, fg_tid, false);
        }
    }
}

pub fn center_on_primary_monitor(width: i32, height: i32) -> IntRect {
    let pm = primary_monitor();
    let x = pm.work.x + (pm.work.w - width).max(0) / 2;
    let y = pm.work.y + (pm.work.h - height).max(0) / 2;
    IntRect::new(x, y, width, height)
}

pub fn bottom_right_on_cursor_monitor(width: i32, height: i32, margin: i32) -> IntRect {
    let (cx, cy) = cursor_pos();
    let m = monitor_from_point(cx, cy).unwrap_or_else(primary_monitor);
    IntRect::new(m.work.right() - width - margin, m.work.bottom() - height - margin, width, height)
}

pub fn dark_titlebar(hwnd: HWND, dark: bool) {
    unsafe {
        let v: BOOL = BOOL(dark as i32);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &v as *const BOOL as *const c_void, 4);
    }
}

pub fn hide_from_capture(hwnd: HWND) {
    unsafe {
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
    }
}

pub fn round_window_region(hwnd: HWND, w: i32, h: i32, radius: i32) {
    unsafe {
        let rgn = CreateRoundRectRgn(0, 0, w + 1, h + 1, radius * 2, radius * 2);
        if !rgn.is_invalid() {
            // On success the system owns the region; on failure we must free it.
            if SetWindowRgn(hwnd, rgn, true) == 0 {
                let _ = DeleteObject(HGDIOBJ(rgn.0));
            }
        }
    }
}

// ---- Windows integration: default screenshot key + autostart ----------------

const PS_KEY: &str = "Control Panel\\Keyboard";
const PS_VALUE: &str = "PrintScreenKeyForSnippingEnabled";
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "RustSnip";

/// True on Windows 11 (build 22000 and up), where DWM rounds top-level window
/// corners itself. Windows 10 has no such API and uses a clipped region.
pub fn is_windows_11() -> bool {
    use std::sync::OnceLock;
    static IS_11: OnceLock<bool> = OnceLock::new();
    *IS_11.get_or_init(|| {
        let key = wide("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
        let val = wide("CurrentBuildNumber");
        let mut buf = [0u16; 32];
        let mut size = (buf.len() * 2) as u32;
        let st = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(key.as_ptr()),
                PCWSTR(val.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr() as *mut c_void),
                Some(&mut size),
            )
        };
        if st != ERROR_SUCCESS {
            return false;
        }
        let n = (size as usize / 2).saturating_sub(1).min(buf.len());
        String::from_utf16_lossy(&buf[..n]).trim().parse::<u32>().map(|b| b >= 22000).unwrap_or(false)
    })
}

/// True when Windows opens its own screen-capture tool on the Print Screen key
/// (the "Use the Print screen key to open screen capture" switch in Windows
/// Settings). When the value is missing Windows uses its default, which is on.
pub fn print_screen_opens_windows_tool() -> bool {
    unsafe {
        let key = wide(PS_KEY);
        let val = wide(PS_VALUE);
        let mut ty = REG_VALUE_TYPE::default();
        let mut data: u32 = 0;
        let mut size = 4u32;
        let st = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(val.as_ptr()),
            RRF_RT_REG_DWORD,
            Some(&mut ty),
            Some(&mut data as *mut u32 as *mut c_void),
            Some(&mut size),
        );
        if st == ERROR_SUCCESS {
            return data != 0;
        }
        // Older Windows 10 builds store the same switch as a string ("0" / "1").
        let mut buf = [0u16; 16];
        let mut size = (buf.len() * 2) as u32;
        let st = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(val.as_ptr()),
            RRF_RT_REG_SZ,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut c_void),
            Some(&mut size),
        );
        if st == ERROR_SUCCESS {
            let n = (size as usize / 2).saturating_sub(1);
            return String::from_utf16_lossy(&buf[..n]).trim() != "0";
        }
        true
    }
}

/// Enable or disable the Windows Print Screen capture switch (current user).
pub fn set_print_screen_opens_windows_tool(enabled: bool) -> Result<(), String> {
    unsafe {
        let key = wide(PS_KEY);
        let mut hkey = HKEY::default();
        let st = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        );
        if st != ERROR_SUCCESS {
            return Err(format!("Windows registry write failed (error {})", st.0));
        }
        let val = wide(PS_VALUE);
        let data: u32 = u32::from(enabled);
        let bytes = std::slice::from_raw_parts(&data as *const u32 as *const u8, 4);
        let res = RegSetValueExW(hkey, PCWSTR(val.as_ptr()), 0, REG_DWORD, Some(bytes));
        let _ = RegCloseKey(hkey);
        if res != ERROR_SUCCESS {
            return Err(format!("Windows registry write failed (error {})", res.0));
        }
        Ok(())
    }
}

fn current_exe_command() -> String {
    std::env::current_exe().map(|p| format!("\"{}\"", p.display())).unwrap_or_default()
}

/// True when RustSnip is registered to start with Windows (current user).
pub fn autostart_enabled() -> bool {
    unsafe {
        let key = wide(RUN_KEY);
        let val = wide(RUN_VALUE);
        let st = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            PCWSTR(val.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            None,
        );
        st == ERROR_SUCCESS
    }
}

/// Add or remove the per-user "start with Windows" entry for RustSnip.
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    unsafe {
        let key = wide(RUN_KEY);
        let mut hkey = HKEY::default();
        let st = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key.as_ptr()),
            0,
            PWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        );
        if st != ERROR_SUCCESS {
            return Err(format!("Windows registry write failed (error {})", st.0));
        }
        let val = wide(RUN_VALUE);
        let res = if enabled {
            let cmd = wide(&current_exe_command());
            let bytes = std::slice::from_raw_parts(cmd.as_ptr() as *const u8, cmd.len() * 2);
            RegSetValueExW(hkey, PCWSTR(val.as_ptr()), 0, REG_SZ, Some(bytes))
        } else {
            let r = RegDeleteValueW(hkey, PCWSTR(val.as_ptr()));
            if r == ERROR_FILE_NOT_FOUND {
                ERROR_SUCCESS
            } else {
                r
            }
        };
        let _ = RegCloseKey(hkey);
        if res != ERROR_SUCCESS {
            return Err(format!("Windows registry write failed (error {})", res.0));
        }
        Ok(())
    }
}

pub fn shell_open_path(target: &str) -> bool {
    let op = wide("open");
    let file = wide(target);
    unsafe {
        let res = ShellExecuteW(null_hwnd(), PCWSTR(op.as_ptr()), PCWSTR(file.as_ptr()), None, None, SW_SHOWNORMAL);
        (res.0 as isize) > 32
    }
}

pub fn reveal_in_explorer(path: &Path) -> bool {
    let exe = wide("explorer.exe");
    let params = wide(&format!("/select,\"{}\"", path.display()));
    unsafe {
        let res = ShellExecuteW(null_hwnd(), PCWSTR(exe.as_ptr()), PCWSTR(exe.as_ptr()), PCWSTR(params.as_ptr()), None, SW_SHOWNORMAL);
        (res.0 as isize) > 32
    }
}

fn build_filter(pairs: &[(&str, &str)]) -> Vec<u16> {
    let mut f: Vec<u16> = Vec::new();
    for (label, patterns) in pairs {
        f.extend(label.encode_utf16());
        f.push(0);
        f.extend(patterns.encode_utf16());
        f.push(0);
    }
    f.push(0);
    f
}

fn dialog_owner(owner: isize) -> HWND {
    hwnd_from_isize(owner)
}

pub fn open_file_dialog(owner: isize, title: &str, pairs: &[(&str, &str)], initial_dir: Option<&Path>) -> Option<PathBuf> {
    let mut buf = vec![0u16; 2048];
    let filter = build_filter(pairs);
    let title_w = wide(title);
    let dir_w = initial_dir.map(|p| wide(&p.to_string_lossy()));
    let mut ofn = OPENFILENAMEW::default();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = dialog_owner(owner);
    ofn.lpstrFilter = PCWSTR(filter.as_ptr());
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = PWSTR(buf.as_mut_ptr());
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrTitle = PCWSTR(title_w.as_ptr());
    if let Some(d) = &dir_w {
        ofn.lpstrInitialDir = PCWSTR(d.as_ptr());
    }
    ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    let ok = unsafe { GetOpenFileNameW(&mut ofn).as_bool() };
    if !ok {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(0);
    if end == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..end])))
}

pub fn save_file_dialog(
    owner: isize,
    title: &str,
    pairs: &[(&str, &str)],
    default_ext: &str,
    default_name: &str,
    initial_dir: Option<&Path>,
) -> Option<PathBuf> {
    let mut buf = vec![0u16; 2048];
    for (i, c) in default_name.encode_utf16().take(buf.len() - 1).enumerate() {
        buf[i] = c;
    }
    let filter = build_filter(pairs);
    let title_w = wide(title);
    let ext_w = wide(default_ext);
    let dir_w = initial_dir.map(|p| wide(&p.to_string_lossy()));
    let mut ofn = OPENFILENAMEW::default();
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = dialog_owner(owner);
    ofn.lpstrFilter = PCWSTR(filter.as_ptr());
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = PWSTR(buf.as_mut_ptr());
    ofn.nMaxFile = buf.len() as u32;
    ofn.lpstrTitle = PCWSTR(title_w.as_ptr());
    if let Some(d) = &dir_w {
        ofn.lpstrInitialDir = PCWSTR(d.as_ptr());
    }
    ofn.lpstrDefExt = PCWSTR(ext_w.as_ptr());
    ofn.Flags = OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    let ok = unsafe { GetSaveFileNameW(&mut ofn).as_bool() };
    if !ok {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(0);
    if end == 0 {
        return None;
    }
    let mut p = PathBuf::from(String::from_utf16_lossy(&buf[..end]));
    if p.extension().is_none() && !default_ext.is_empty() {
        p.set_extension(default_ext);
    }
    Some(p)
}

/// Add the mouse-wheel delta at the current cursor location through SendInput.
pub fn send_mouse_wheel(delta: i32) {
    let inp = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: delta as u32,
                dwFlags: MOUSEEVENTF_WHEEL,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        SendInput(&[inp], std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn set_cursor_position(x: i32, y: i32) {
    unsafe {
        let _ = SetCursorPos(x, y);
    }
}

/// RustSnip application icon assets, rendered from the vector master in
/// `assets/logo.svg`. One PNG per size keeps the mark pixel-perfect at every DPI.
const ICON_PNGS: &[(u32, &[u8])] = &[
    (16, include_bytes!("../assets/icon-16.png")),
    (20, include_bytes!("../assets/icon-20.png")),
    (24, include_bytes!("../assets/icon-24.png")),
    (32, include_bytes!("../assets/icon-32.png")),
    (40, include_bytes!("../assets/icon-40.png")),
    (48, include_bytes!("../assets/icon-48.png")),
    (64, include_bytes!("../assets/icon-64.png")),
    (128, include_bytes!("../assets/icon-128.png")),
    (256, include_bytes!("../assets/icon-256.png")),
];

/// Decode the RustSnip icon as a `size` x `size` RGBA image (straight alpha,
/// top-down). Exact-size assets are used when available; other sizes are
/// Lanczos-resampled from the 256 px master.
pub fn app_icon_image(size: u32) -> image::RgbaImage {
    if size == 0 {
        return image::RgbaImage::new(0, 0);
    }
    let bytes = ICON_PNGS
        .iter()
        .find(|(s, _)| *s == size)
        .or_else(|| ICON_PNGS.last())
        .map(|(_, b)| *b)
        .unwrap_or(&[]);
    let Ok(img) = image::load_from_memory(bytes) else {
        return image::RgbaImage::new(size, size);
    };
    let rgba = img.to_rgba8();
    if rgba.width() == size && rgba.height() == size {
        return rgba;
    }
    image::imageops::resize(&rgba, size, size, image::imageops::FilterType::Lanczos3)
}

/// Straight RGBA pixels of the application icon, top-down, `size * size * 4` bytes.
fn app_icon_rgba(size: u32) -> Vec<u8> {
    app_icon_image(size).into_raw()
}

/// Build an HICON or HCURSOR from straight-alpha RGBA pixels (top-down rows).
/// A cursor gets `is_icon = false` and its hotspot; an icon gets (0, 0).
fn icon_from_rgba(rgba: &[u8], size: u32, is_icon: bool, hx: u32, hy: u32) -> HICON {
    if size == 0 || rgba.len() < (size * size * 4) as usize {
        return HICON::default();
    }
    unsafe {
        let w = size as i32;
        let h = size as i32;
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let color = match CreateDIBSection(HDC::default(), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) => b,
            Err(_) => return HICON::default(),
        };
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(color.0));
            return HICON::default();
        }
        let px = std::slice::from_raw_parts_mut(bits as *mut u8, rgba.len());
        // DIB rows are bottom-up; the rasteriser returns top-down rows.
        for y in 0..size as usize {
            let src = &rgba[y * size as usize * 4..(y + 1) * size as usize * 4];
            let dst_row = size as usize - 1 - y;
            let dst = &mut px[dst_row * size as usize * 4..(dst_row + 1) * size as usize * 4];
            for (s, d) in src.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
                d[0] = s[2]; // B
                d[1] = s[1]; // G
                d[2] = s[0]; // R
                d[3] = s[3]; // A
            }
        }
        // Zeroed monochrome mask: the 32-bit alpha channel drives blending.
        let mask_stride = ((w + 15) / 16 * 2) as usize;
        let mask_bits = vec![0u8; mask_stride * size as usize];
        let mask = CreateBitmap(w, h, 1, 1, Some(mask_bits.as_ptr() as *const c_void));
        let ii = ICONINFO {
            fIcon: BOOL(is_icon as i32),
            xHotspot: hx,
            yHotspot: hy,
            hbmMask: mask,
            hbmColor: color,
        };
        let icon = CreateIconIndirect(&ii).unwrap_or_default();
        let _ = DeleteObject(HGDIOBJ(mask.0));
        let _ = DeleteObject(HGDIOBJ(color.0));
        icon
    }
}

/// Wrap the RustSnip application icon into an HICON for window classes, the
/// tray icon and the dialogs.
pub fn make_app_icon(size: u32) -> HICON {
    let rgba = app_icon_rgba(size);
    icon_from_rgba(&rgba, size, true, 0, 0)
}

/// Capture crosshair: four short white arms on a soft dark halo, with a small
/// orange dot in the middle. Thin and calm on dark and light desktops alike.
/// The hotspot is the exact centre (16, 16).
pub(crate) fn crosshair_cursor_rgba(size: u32) -> Vec<u8> {
    let n = size as usize;
    let k = size as f32 / 32.0;
    let c = size as f32 * 0.5;
    let inner = 4.4 * k;
    let outer = 11.4 * k;
    let half = 0.72 * k;
    let halo = 1.05 * k;
    let dot_r = 2.05 * k;
    let halo_r = dot_r + 0.95 * k;
    let halo_a = 0.42f32;
    let white_a = 0.97f32;
    let accent = [0xEE as f32 / 255.0, 0x8A as f32 / 255.0, 0x52 as f32 / 255.0];
    let arm = |dx: f32, dy: f32, a: f32, b: f32, t: f32| -> bool {
        let ax = dx.abs();
        let ay = dy.abs();
        (ax >= a && ax <= b && ay <= t) || (ay >= a && ay <= b && ax <= t)
    };
    let ss = 8usize;
    let mut out = vec![0u8; n * n * 4];
    for py in 0..n {
        for px_i in 0..n {
            let mut total = [0f32; 4]; // sum of premultiplied R, G, B, A over the samples
            for sy in 0..ss {
                for sx in 0..ss {
                    let x = px_i as f32 + (sx as f32 + 0.5) / ss as f32;
                    let y = py as f32 + (sy as f32 + 0.5) / ss as f32;
                    let dx = x - c;
                    let dy = y - c;
                    let d2 = dx * dx + dy * dy;
                    let mut s = [0f32; 4]; // one subpixel, premultiplied
                    // Soft dark halo under the whole mark.
                    if arm(dx, dy, inner - halo, outer + halo, half + halo) || d2 <= halo_r * halo_r {
                        s[3] = halo_a;
                    }
                    // White arms.
                    if arm(dx, dy, inner, outer, half) {
                        let inv = 1.0 - white_a;
                        s[0] = white_a + s[0] * inv;
                        s[1] = white_a + s[1] * inv;
                        s[2] = white_a + s[2] * inv;
                        s[3] = white_a + s[3] * inv;
                    }
                    // Orange centre dot.
                    if d2 <= dot_r * dot_r {
                        s[0] = accent[0];
                        s[1] = accent[1];
                        s[2] = accent[2];
                        s[3] = 1.0;
                    }
                    for k in 0..4 {
                        total[k] += s[k];
                    }
                }
            }
            let samples = (ss * ss) as f32;
            let a = total[3] / samples;
            let i = (py * n + px_i) * 4;
            if a > 0.0 {
                out[i] = ((total[0] / samples) / a * 255.0).round().clamp(0.0, 255.0) as u8;
                out[i + 1] = ((total[1] / samples) / a * 255.0).round().clamp(0.0, 255.0) as u8;
                out[i + 2] = ((total[2] / samples) / a * 255.0).round().clamp(0.0, 255.0) as u8;
                out[i + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Process-wide capture crosshair cursor. Returns null when Windows refuses
/// to create it, in which case callers fall back to the stock crosshair.
fn crosshair_cursor() -> *mut c_void {
    use std::sync::OnceLock;
    static CURSOR: OnceLock<isize> = OnceLock::new();
    let h = *CURSOR.get_or_init(|| {
        let rgba = crosshair_cursor_rgba(32);
        let icon = icon_from_rgba(&rgba, 32, false, 16, 16);
        icon.0 as isize
    });
    h as *mut c_void
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(px: &[u8], size: u32, x: f32, y: f32) -> [u8; 4] {
        let n = size as usize;
        let xi = ((x * n as f32) as usize).min(n - 1);
        let yi = ((y * n as f32) as usize).min(n - 1);
        let i = (yi * n + xi) * 4;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    }

    #[test]
    fn app_icon_asset_has_expected_shape_and_colors() {
        for &size in &[16u32, 20, 24, 32, 48, 256] {
            let px = app_icon_rgba(size);
            assert_eq!(px.len(), (size * size * 4) as usize, "icon byte size at {size}");
            // Rounded tile: the four canvas corners are transparent, the centre is opaque.
            for (x, y) in [(0.0, 0.0), (0.999, 0.0), (0.0, 0.999), (0.999, 0.999)] {
                assert!(sample(&px, size, x, y)[3] <= 8, "corner {x},{y} must be transparent at {size}");
            }
            assert_eq!(sample(&px, size, 0.5, 0.5)[3], 255, "centre must be opaque at {size}");
            // The mark has a dark tile, the white R and the orange capture brackets.
            let mut opaque = 0usize;
            let mut dark = 0usize;
            let mut bright = 0usize;
            let mut orange = 0usize;
            for p in px.chunks_exact(4) {
                if p[3] < 200 {
                    continue;
                }
                opaque += 1;
                let (r, g, b) = (p[0], p[1], p[2]);
                if r < 60 && g < 60 && b < 70 {
                    dark += 1;
                }
                if r > 190 && g > 190 && b > 190 {
                    bright += 1;
                }
                if r > 170 && (60..170).contains(&g) && b < 110 && r as i32 - b as i32 > 90 {
                    orange += 1;
                }
            }
            let total = (size * size) as usize;
            assert!(opaque * 10 >= total * 6, "tile covers most of the canvas at {size}");
            assert!(dark > total / 20, "dark tile visible at {size}");
            assert!(bright > total / 12, "white R visible at {size}");
            assert!(orange > total / 20, "orange brackets visible at {size}");
        }
        // Other sizes are resampled from the 256 px master.
        let img = app_icon_image(96);
        assert_eq!((img.width(), img.height()), (96, 96));
    }

    #[test]
    fn crosshair_cursor_is_clean_and_centered() {
        let px = crosshair_cursor_rgba(32);
        assert_eq!(px.len(), 32 * 32 * 4);
        let at = |x: usize, y: usize| {
            let i = (y * 32 + x) * 4;
            [px[i], px[i + 1], px[i + 2], px[i + 3]]
        };
        // The centre is an opaque orange dot.
        let c = at(16, 16);
        assert_eq!(c[3], 255, "centre dot must be opaque");
        assert!(c[0] > 200 && (90..190).contains(&c[1]) && c[2] < 120, "centre dot uses the accent colour: {c:?}");
        // Short white arms about 8 px from the centre, on both axes. The
        // hotspot sits on the pixel corner at (16, 16), so each arm covers two
        // rows (or columns) of pixels with a softer edge.
        for (x, y) in [(24, 15), (24, 16), (8, 15), (8, 16), (15, 24), (16, 24), (15, 8), (16, 8)] {
            let p = at(x, y);
            assert!(p[3] > 190 && p[0] > 205 && p[1] > 205 && p[2] > 205, "white arm at {x},{y}: {p:?}");
        }
        // The shape is tight: corners and the far edges stay transparent.
        for (x, y) in [(0, 0), (31, 0), (0, 31), (31, 31), (16, 1), (1, 16), (30, 16), (16, 30)] {
            assert_eq!(at(x, y)[3], 0, "transparent at {x},{y}");
        }
        // A dark halo sits around the white arm for contrast on light screens.
        let edge = at(24, 14);
        assert!(edge[3] > 0 && edge[3] < 160, "soft halo pixel next to the arm: {edge:?}");
        assert!(!crosshair_cursor().is_null(), "custom crosshair cursor handle");
    }

    #[test]
    fn make_app_icon_returns_valid_handles() {
        for &size in &[16u32, 32] {
            let icon = make_app_icon(size);
            assert!(!icon.is_invalid(), "HICON at {size}");
            unsafe {
                let _ = DestroyIcon(icon);
            }
        }
    }
}
