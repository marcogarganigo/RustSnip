//! Scrolling capture: drives the window under the selection with mouse-wheel
//! input, grabs frames with GDI, detects content shifts and stitches a tall
//! screenshot.

use crate::app;
use crate::capture::{self, GdiCapturer};
use crate::config::Tasks;
use crate::gfx::{Canvas, RenderError, Surface, TAlign, TVAlign, W_MEDIUM, W_SEMIBOLD};
use crate::icons::{draw_icon, Icon};
use crate::imaging;
use crate::platform::*;
use crate::theme::Theme;
use crate::util::{Color, IntRect, Point, Rect};
use image::RgbaImage;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS_SCROLLING: &str = "RustSnipScrolling";
const WM_APP_SCROLL_DONE: u32 = WM_APP_BASE + 0x35;
const TIMER_STATUS: usize = 1;

static ACTIVE: AtomicBool = AtomicBool::new(false);

struct ScrollState {
    hwnd: HWND,
    surface: Surface,
    theme: Theme,
    s: f32,
    rect: IntRect,
    cancel: Arc<AtomicBool>,
    frames: Arc<AtomicU32>,
    stop_rect: Rect,
    orig_cursor: (i32, i32),
    finish: Option<Result<RgbaImage, String>>,
    mouse: Point,
    auto_tasks: Option<Tasks>,
    auto_dest: String,
}

pub fn register(icon: HICON) {
    unsafe {
        let class_w = crate::util::wide(CLASS_SCROLLING);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(scroll_proc),
            hInstance: hinstance(),
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
}

fn bar_size(s: f32) -> (i32, i32) {
    ((350.0 * s).round() as i32, (52.0 * s).round() as i32)
}

pub fn start_scrolling(rect: IntRect) {
    start_scrolling_with(rect, None, String::new());
}

pub fn start_scrolling_with(rect: IntRect, tasks: Option<Tasks>, dest: String) {
    if rect.w < 32 || rect.h < 32 {
        crate::toast::show("Scrolling capture", "The selected area is too small to scroll-capture.", crate::toast::ToastKind::Warning);
        return;
    }
    if ACTIVE.swap(true, Ordering::SeqCst) {
        crate::toast::show("Scrolling capture", "A scrolling capture is already running.", crate::toast::ToastKind::Warning);
        return;
    }
    // Pick the window under the selection and give it focus and the cursor so
    // that injected wheel input scrolls it.
    let cx = rect.x + rect.w / 2;
    let cy = rect.y + rect.h / 2;
    let target = window_at_point(cx, cy).map(|w| w.hwnd).unwrap_or_else(foreground_window);
    let orig_cursor = cursor_pos();
    if target != 0 {
        force_foreground(target);
    }
    set_cursor_position(cx, cy);

    let mon = monitor_from_point(cx, cy).unwrap_or_else(primary_monitor);
    let s = (mon.dpi as f32 / 96.0).clamp(1.0, 4.0);
    let (w, h) = bar_size(s);
    let x = mon.work.right() - w - 16;
    let y = mon.work.bottom() - h - 16;
    let cancel = Arc::new(AtomicBool::new(false));
    let frames = Arc::new(AtomicU32::new(0));
    let st = Box::new(ScrollState {
        hwnd: null_hwnd(),
        surface: Surface::new(null_hwnd()),
        theme: Theme::from_mode(app::cfg().theme),
        s,
        rect,
        cancel: cancel.clone(),
        frames: frames.clone(),
        stop_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
        orig_cursor,
        finish: None,
        mouse: Point::new(-1000.0, -1000.0),
        auto_tasks: tasks,
        auto_dest: dest,
    });
    let raw = Box::into_raw(st);
    let class_w = crate::util::wide(CLASS_SCROLLING);
    let title_w = crate::util::wide("Scrolling capture");
    let created = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            hinstance(),
            Some(raw as *const std::ffi::c_void),
        )
    };
    let hwnd = match created {
        Ok(h) => h,
        Err(e) => {
            unsafe {
                drop(Box::from_raw(raw));
            }
            ACTIVE.store(false, Ordering::SeqCst);
            set_cursor_position(orig_cursor.0, orig_cursor.1);
            crate::toast::show("Scrolling capture failed", &format!("Could not open the capture bar: {e}"), crate::toast::ToastKind::Error);
            return;
        }
    };
    unsafe {
        if let Some(s_ref) = state(hwnd) {
            s_ref.hwnd = hwnd;
            s_ref.surface.set_hwnd(hwnd);
        }
        let _ = hide_from_capture(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let _ = SetTimer(hwnd, TIMER_STATUS, 200, None);
    }
    let hwnd_isize = hwnd_to_isize(hwnd);
    std::thread::spawn(move || {
        let result = run_scroll_capture(rect, cancel.clone(), frames.clone());
        let raw = Box::into_raw(Box::new(result)) as isize;
        let _ = post_raw(hwnd_isize, WM_APP_SCROLL_DONE, raw);
    });
}

/// Post an already-boxed payload to an arbitrary window.
pub fn post_raw(hwnd_isize: isize, msg: u32, raw: isize) -> bool {
    if hwnd_isize == 0 {
        return false;
    }
    unsafe { PostMessageW(hwnd_from_isize(hwnd_isize), msg, WPARAM(0), LPARAM(raw)).is_ok() }
}

fn capture_rgba(cap: &mut GdiCapturer, rect: IntRect, buf: &mut [u8]) -> Result<RgbaImage, String> {
    cap.capture_into(rect.x, rect.y, buf)?;
    let rgba = crate::util::bgra_to_rgba(buf);
    RgbaImage::from_raw(rect.w as u32, rect.h as u32, rgba).ok_or_else(|| "Invalid frame buffer.".to_string())
}

fn sleep_cancel(ms: u64, cancel: &AtomicBool) {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn run_scroll_capture(rect: IntRect, cancel: Arc<AtomicBool>, frame_count: Arc<AtomicU32>) -> Result<RgbaImage, String> {
    // Let the target window settle in the foreground before the first frame.
    sleep_cancel(220, &cancel);
    if cancel.load(Ordering::SeqCst) {
        return Err("Scrolling capture was canceled.".into());
    }
    let mut cap = GdiCapturer::new(rect.w, rect.h)?;
    let mut buf = vec![0u8; (rect.w as usize) * (rect.h as usize) * 4];
    let mut frames: Vec<RgbaImage> = Vec::new();
    let first = capture_rgba(&mut cap, rect, &mut buf)?;
    frames.push(first);
    frame_count.store(1, Ordering::SeqCst);
    let start = Instant::now();
    let mut stagnant = 0u32;
    let max_frames = 48usize;
    while frames.len() < max_frames && start.elapsed() < Duration::from_secs(30) && !cancel.load(Ordering::SeqCst) {
        // Scroll down three notches (negative wheel delta). The cursor sits at
        // the center of the selection so the wheel reaches the target window.
        send_mouse_wheel(-360);
        sleep_cancel(190, &cancel);
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        let curr = capture_rgba(&mut cap, rect, &mut buf)?;
        let shift = imaging::find_scroll_shift(frames.last().unwrap(), &curr);
        match shift {
            Some(0) => break,
            None => {
                stagnant += 1;
                if stagnant >= 2 {
                    break;
                }
            }
            Some(s) => {
                if s == 0 {
                    break;
                }
                frames.push(curr);
                frame_count.store(frames.len() as u32, Ordering::SeqCst);
                stagnant = 0;
            }
        }
    }
    if cancel.load(Ordering::SeqCst) && frames.len() < 2 {
        return Err("Scrolling capture was canceled.".into());
    }
    let frame_h = frames[0].height();
    if frames.len() < 2 {
        return Err("The window under the selection did not scroll. Check that it is focused and has more content below.".into());
    }
    let stitched = imaging::stitch_scrolling(&frames, 20_000)?;
    if stitched.image.height() <= frame_h || stitched.frames_used < 2 {
        return Err("No scrolling content could be stitched. The target window may have reached the end.".into());
    }
    Ok(stitched.image)
}

fn finish_scrolling(outcome: Result<RgbaImage, String>, tasks: Option<Tasks>, dest: &str) {
    match outcome {
        Ok(img) => {
            let cfg = app::cfg();
            let t = tasks.unwrap_or(cfg.quick_tasks);
            app::finish_image_tasks(img, &t, dest, "scrolling");
        }
        Err(e) => {
            crate::toast::show("Scrolling capture", &e, crate::toast::ToastKind::Info);
        }
    }
}

fn state(hwnd: HWND) -> Option<&'static mut ScrollState> {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ScrollState;
        if ptr.is_null() {
            None
        } else {
            Some(&mut *ptr)
        }
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let _ = BeginPaint(hwnd, &mut ps);
    let size = state(hwnd).map(|s| bar_size(s.s)).unwrap_or((0, 0));
    if size.0 > 0 {
        if let Some(st) = state(hwnd) {
            let mut surf = std::mem::replace(&mut st.surface, Surface::new(hwnd));
            let res = surf.render(size.0 as u32, size.1 as u32, |c| draw_bar(c, st));
            st.surface = surf;
            if matches!(res, Err(RenderError::Recreate)) {
                let _ = InvalidateRect(hwnd, None, false);
            }
        }
    }
    let _ = EndPaint(hwnd, &ps);
}

fn draw_bar(c: &mut Canvas, st: &mut ScrollState) {
    let s = st.s;
    let (w, h) = (bar_size(s).0 as f32, bar_size(s).1 as f32);
    let t = &st.theme;
    c.clear(Color::new(0.0, 0.0, 0.0, 0.0));
    let bar = Rect::new(0.0, 0.0, w, h);
    c.fill_round(bar, 6.0 * s, t.surface);
    c.stroke_round(bar.inset(0.5), 5.5 * s, t.border_strong, 1.0);
    let fg = if t.dark { Color::new(1.0, 1.0, 1.0, 0.95) } else { Color::hex(0x1A1A1A, 1.0) };
    let sub = if t.dark { Color::new(1.0, 1.0, 1.0, 0.62) } else { Color::hex(0x555555, 1.0) };
    draw_icon(c, Icon::Scroll, Rect::new(12.0 * s, (h - 22.0 * s) * 0.5, 22.0 * s, 22.0 * s), t.accent, 1.05);
    let n = st.frames.load(Ordering::SeqCst);
    c.text("Scrolling capture", Rect::new(42.0 * s, 6.0 * s, 190.0 * s, 22.0 * s), 13.5 * s, W_SEMIBOLD, fg, TAlign::Left, TVAlign::Middle, false);
    let status = if st.cancel.load(Ordering::SeqCst) {
        "Stopping…".to_string()
    } else if n <= 1 {
        "Waiting for the first scroll…".to_string()
    } else {
        format!("{} frames captured", n)
    };
    c.text(&status, Rect::new(42.0 * s, 25.0 * s, 200.0 * s, 18.0 * s), 11.5 * s, W_MEDIUM, sub, TAlign::Left, TVAlign::Middle, false);
    let stop = Rect::new(w - 86.0 * s, (h - 30.0 * s) * 0.5, 72.0 * s, 30.0 * s);
    st.stop_rect = stop;
    let hover = stop.contains(st.mouse);
    c.fill_round(stop, 4.0 * s, if hover { Color::hex(0xD13438, 0.95) } else { Color::hex(0xD13438, 0.80) });
    c.center_text("Stop", stop, 12.5 * s, W_SEMIBOLD, Color::new(1.0, 1.0, 1.0, 1.0));
}

unsafe extern "system" fn scroll_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_TIMER => {
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(st) = state(hwnd) {
                st.mouse = Point::new((lparam.0 & 0xFFFF) as u16 as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(st) = state(hwnd) {
                let p = Point::new((lparam.0 & 0xFFFF) as u16 as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
                if st.stop_rect.contains(p) || st.stop_rect.w <= 0.0 {
                    st.cancel.store(true, Ordering::SeqCst);
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP | WM_KEYDOWN => {
            if let Some(st) = state(hwnd) {
                st.cancel.store(true, Ordering::SeqCst);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Some(st) = state(hwnd) {
                st.cancel.store(true, Ordering::SeqCst);
            }
            LRESULT(0)
        }
        WM_APP_SCROLL_DONE => {
            if lparam.0 != 0 {
                let res = *Box::from_raw(lparam.0 as *mut Result<RgbaImage, String>);
                if let Some(st) = state(hwnd) {
                    st.finish = Some(res);
                    let _ = KillTimer(hwnd, TIMER_STATUS);
                    let _ = DestroyWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_APP_REFRESH => {
            if let Some(st) = state(hwnd) {
                st.theme = app::theme();
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ScrollState;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if !ptr.is_null() {
                let mut st = Box::from_raw(ptr);
                let finish = st.finish.take();
                let auto_tasks = st.auto_tasks.take();
                let auto_dest = std::mem::take(&mut st.auto_dest);
                set_cursor_position(st.orig_cursor.0, st.orig_cursor.1);
                st.surface.clear_images();
                drop(st);
                ACTIVE.store(false, Ordering::SeqCst);
                crate::app::on_ui_window_destroyed(hwnd.0 as isize);
                if let Some(out) = finish {
                    finish_scrolling(out, auto_tasks, &auto_dest);
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// Keep the capture helper referenced even if unused directly.
#[allow(dead_code)]
fn _capture_region(rect: IntRect) -> Result<RgbaImage, String> {
    capture::capture_region_rgba(rect)
}
