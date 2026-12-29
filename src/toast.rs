//! Lightweight own-drawn toast notification (bottom-right, no activation,
//! excluded from captures so it never leaks into a recording or screenshot).

use crate::gfx::{Canvas, Surface, TAlign, TVAlign, W_SEMIBOLD};
use crate::icons::{draw_icon, Icon};
use crate::platform::*;
use crate::theme::Theme;
use crate::util::{Color, Rect};
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS_TOAST: &str = "RustSnipToast";
const TIMER_DISMISS: usize = 1;
const TOAST_W: i32 = 376;
const TOAST_H: i32 = 84;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

struct ToastState {
    hwnd: HWND,
    surface: Surface,
    title: String,
    body: String,
    kind: ToastKind,
    scale: f32,
}

pub fn register(icon: HICON) {
    unsafe {
        let class = windows::core::w!("RustSnipToast");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(toast_proc),
            hInstance: hinstance(),
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
}

pub fn show(title: &str, body: &str, kind: ToastKind) {
    unsafe {
        let class_w = crate::util::wide(CLASS_TOAST);
        let title_w = crate::util::wide("");
        let existing = FindWindowW(PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr())).ok();
        if let Some(hwnd) = existing {
            if let Some(st) = state(hwnd) {
                st.title = title.to_string();
                st.body = body.to_string();
                st.kind = kind;
                st.scale = scale_for_point(cursor_pos().0, cursor_pos().1);
                let (w, h) = toast_size(st.scale);
                let (cx, cy) = cursor_pos();
                let m = monitor_from_point(cx, cy).unwrap_or_else(primary_monitor);
                let x = m.work.right() - w - (16.0 * st.scale) as i32;
                let y = m.work.bottom() - h - (16.0 * st.scale) as i32;
                SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW).ok();
                round_window_region(hwnd, w, h, (12.0 * st.scale) as i32);
                let _ = SetTimer(hwnd, TIMER_DISMISS, 4800, None);
                let _ = InvalidateRect(hwnd, None, false);
                return;
            }
        }
        let (cx, cy) = cursor_pos();
        let scale = scale_for_point(cx, cy);
        let (w, h) = toast_size(scale);
        let m = monitor_from_point(cx, cy).unwrap_or_else(primary_monitor);
        let x = m.work.right() - w - (16.0 * scale) as i32;
        let y = m.work.bottom() - h - (16.0 * scale) as i32;
        // State is set in WM_NCCREATE through lpCreateParams.
        let payload = Box::new(ToastInit { title: title.to_string(), body: body.to_string(), kind, scale });
        let init_ptr = Box::into_raw(payload);
        let hinstance = hinstance();
        let class_w = crate::util::wide(CLASS_TOAST);
        let empty = crate::util::wide("");
        let hwnd = match CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(empty.as_ptr()),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            hinstance,
            Some(init_ptr as *const std::ffi::c_void),
        ) {
            Ok(h) => h,
            Err(_) => {
                drop(Box::from_raw(init_ptr));
                return;
            }
        };
        round_window_region(hwnd, w, h, (12.0 * scale) as i32);
        hide_from_capture(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
        let _ = InvalidateRect(hwnd, None, false);
        let _ = SetTimer(hwnd, TIMER_DISMISS, 4800, None);
        let _ = UpdateWindow(hwnd);
    }
}

fn toast_size(scale: f32) -> (i32, i32) {
    ((TOAST_W as f32 * scale) as i32, (TOAST_H as f32 * scale) as i32)
}

struct ToastInit {
    title: String,
    body: String,
    kind: ToastKind,
    scale: f32,
}

fn state(hwnd: HWND) -> Option<&'static mut ToastState> {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ToastState;
        if ptr.is_null() {
            None
        } else {
            Some(&mut *ptr)
        }
    }
}

unsafe extern "system" fn toast_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            let init = Box::from_raw(cs.lpCreateParams as *mut ToastInit);
            let st = Box::new(ToastState {
                hwnd,
                surface: Surface::new(hwnd),
                title: init.title,
                body: init.body,
                kind: init.kind,
                scale: init.scale,
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(st) as isize);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            // EndPaint must receive the same PAINTSTRUCT that BeginPaint filled.
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let Some(st) = state(hwnd) else {
                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            };
            let (w, h) = client_size(hwnd);
            let theme = Theme::new(true, None);
            let s = st.scale;
            let kind = st.kind;
            let mut surf = std::mem::replace(&mut st.surface, Surface::new(hwnd));
            let _ = surf.render(w as u32, h as u32, |c| {
                paint_toast(c, &theme, s, &st.title, &st.body, kind);
            });
            st.surface = surf;
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_DISMISS {
                let _ = KillTimer(hwnd, TIMER_DISMISS);
                let _ = ShowWindow(hwnd, SW_HIDE);
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut ToastState;
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn paint_toast(c: &mut Canvas, theme: &Theme, s: f32, title: &str, body: &str, kind: ToastKind) {
    let (w, h) = c.size();
    let full = Rect::new(0.0, 0.0, w, h);
    // Dark neutral card, inset a little so a soft shadow rim still shows inside the rounded window region.
    let card = full.inset(2.0 * s);
    c.drop_shadow(card.inset(1.0 * s), 11.0 * s, 2.0 * s, 0.6);
    c.fill_round(card, 12.0 * s, Color::hex(0x17171A, 0.985));
    c.stroke_round(card.inset(0.5), 11.5 * s, Color::new(1.0, 1.0, 1.0, 0.09), 1.0);
    // soft tinted icon badge
    let (icon, col) = match kind {
        ToastKind::Info => (Icon::Info, theme.accent),
        ToastKind::Success => (Icon::Check, Color::hex(0xFAFAFA, 1.0)),
        ToastKind::Warning => (Icon::Warning, Color::hex(0xF87171, 1.0)),
        ToastKind::Error => (Icon::Warning, Color::hex(0xF87171, 1.0)),
    };
    let badge = 28.0 * s;
    let bx = card.x + 15.0 * s;
    let irect = Rect::new(bx, card.center().y - badge * 0.5, badge, badge);
    c.fill_circle(irect.center(), 15.0 * s, col.alpha(0.14));
    draw_icon(c, icon, irect.inset(5.5 * s), col, 1.0);
    let tx = bx + badge + 11.0 * s;
    let tw = (card.right() - tx - 12.0 * s).max(40.0 * s);
    c.text(title, Rect::new(tx, card.y + 12.0 * s, tw, 20.0 * s), 13.0 * s, W_SEMIBOLD, theme.text, TAlign::Left, TVAlign::Middle, false);
    c.text(body, Rect::new(tx, card.y + 32.0 * s, tw, 36.0 * s), 12.0 * s, 400, theme.text_secondary, TAlign::Left, TVAlign::Top, true);
}
