//! Pinned screenshots: borderless topmost image windows that stay above other
//! applications. Drag to move, wheel to zoom, double-click or Esc to close,
//! right-click for a native context menu (Copy, Save as, OCR, Close).
//! Ctrl+C copies, Ctrl+S saves.

use crate::clipboard;
use crate::gfx::{Surface, TAlign, TVAlign, W_SEMIBOLD};
use crate::icons::{draw_icon, Icon};
use crate::imaging;
use crate::platform::*;
use crate::util::{Color, Point, Rect};
use image::RgbaImage;
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS_PIN: &str = "RustSnipPin";
const PIN_BASE_W: i32 = 520;
const PIN_BASE_H: i32 = 380;
const ZOOM_MIN: f32 = 0.3;
const ZOOM_MAX: f32 = 3.0;

struct PinState {
    hwnd: HWND,
    surface: Surface,
    image: RgbaImage,
    bmp_key: u64,
    scale: f32,
    on_top: bool,
    origin: (i32, i32),
    base_w: i32,
    base_h: i32,
    zoom: f32,
    dragging: bool,
    drag_start: (i32, i32),
    win_start: (i32, i32),
    hover: bool,
    copied_flash: Option<std::time::Instant>,
}

pub fn register(icon: HICON) {
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(pin_proc),
            hInstance: hinstance(),
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: windows::core::w!("RustSnipPin"),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
}

fn pin_size(img_w: u32, img_h: u32, scale: f32) -> (i32, i32) {
    let max_w = (PIN_BASE_W as f32 * scale * 1.6).min(1400.0 * scale);
    let max_h = (PIN_BASE_H as f32 * scale * 1.6).min(960.0 * scale);
    let fit = (max_w / img_w.max(1) as f32).min(max_h / img_h.max(1) as f32).min(1.0 * scale);
    ((img_w as f32 * fit).round() as i32, (img_h as f32 * fit).round() as i32)
}

pub fn open_pin(image: RgbaImage) {
    if image.width() == 0 || image.height() == 0 {
        return;
    }
    unsafe {
        let (cx, cy) = cursor_pos();
        let scale = scale_for_point(cx, cy);
        let (w, h) = pin_size(image.width(), image.height(), scale).max_clamped((40.0 * scale) as i32, (40.0 * scale) as i32);
        let m = monitor_from_point(cx, cy).unwrap_or_else(primary_monitor);
        let mut x = cx - w / 2;
        let mut y = cy - h / 2;
        x = x.clamp(m.work.x + 10, (m.work.right() - w - 10).max(m.work.x + 10));
        y = y.clamp(m.work.y + 10, (m.work.bottom() - h - 10).max(m.work.y + 10));
        let init = Box::into_raw(Box::new(PinInit { image, scale, w, h, x, y }));
        let hinst = hinstance();
        let class_w = crate::util::wide(CLASS_PIN);
        let empty = crate::util::wide("");
        let hwnd = match CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(empty.as_ptr()),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            hinst,
            Some(init as *const std::ffi::c_void),
        ) {
            Ok(h) => h,
            Err(_) => {
                drop(Box::from_raw(init));
                return;
            }
        };
        round_window_region(hwnd, w, h, (6.0 * scale) as i32);
        // Activate the pin so Esc, Ctrl+C and Ctrl+S work right away.
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_SHOWWINDOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = InvalidateRect(hwnd, None, false);
        let _ = UpdateWindow(hwnd);
        apply_cursor(CursorKind::Arrow);
    }
}

trait ClampMin {
    fn max_clamped(self, w: i32, h: i32) -> (i32, i32);
}
impl ClampMin for (i32, i32) {
    fn max_clamped(self, w: i32, h: i32) -> (i32, i32) {
        (self.0.max(w), self.1.max(h))
    }
}

struct PinInit {
    image: RgbaImage,
    scale: f32,
    w: i32,
    h: i32,
    x: i32,
    y: i32,
}

fn state(hwnd: HWND) -> Option<&'static mut PinState> {
    unsafe {
        let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PinState;
        if p.is_null() {
            None
        } else {
            Some(&mut *p)
        }
    }
}

fn key_down(vk: i32) -> bool {
    unsafe { GetAsyncKeyState(vk) < 0 }
}

/// Rect (client coordinates) of the round close button shown while hovered.
fn close_draw_rect(w: f32, s: f32) -> Rect {
    Rect::new((w - 34.0 * s).max(4.0), 6.0 * s, 28.0 * s, 28.0 * s)
}

fn close_hit_rect(w: f32, s: f32) -> Rect {
    let d = close_draw_rect(w, s);
    d.inset(-3.0 * s)
}

fn track_leave(hwnd: HWND) {
    unsafe {
        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        });
    }
}

unsafe extern "system" fn pin_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            let init = Box::from_raw(cs.lpCreateParams as *mut PinInit);
            let st = Box::new(PinState {
                hwnd,
                surface: Surface::new(hwnd),
                image: init.image,
                bmp_key: 1,
                scale: init.scale,
                on_top: true,
                origin: (init.x, init.y),
                base_w: init.w,
                base_h: init.h,
                zoom: 1.0,
                dragging: false,
                drag_start: (0, 0),
                win_start: (0, 0),
                hover: false,
                copied_flash: None,
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(st) as isize);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let Some(st) = state(hwnd) else {
                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            };
            let (w, h) = client_size(hwnd);
            let s = st.scale;
            let key = st.bmp_key;
            let show_close = st.hover || st.copied_flash.is_some();
            let copied = st.copied_flash.is_some();
            let mut surf = std::mem::replace(&mut st.surface, Surface::new(hwnd));
            let _ = surf.render(w as u32, h as u32, |c| {
                c.clear(Color::hex(0x18181A, 1.0));
                if c.ensure_rgba(key, &st.image) {
                    c.draw_image(key, Rect::new(0.0, 0.0, w as f32, h as f32), None, 1.0, true);
                }
                // subtle border
                c.stroke_round(Rect::new(0.5, 0.5, w as f32 - 1.0, h as f32 - 1.0), 5.5 * s, Color::new(1.0, 1.0, 1.0, 0.12), 1.0);
                if show_close {
                    let br = close_draw_rect(w as f32, s);
                    c.fill_circle(br.center(), 13.0 * s, Color::new(0.0, 0.0, 0.0, 0.55));
                    draw_icon(c, Icon::Close, br.inset(7.0 * s), Color::new(1.0, 1.0, 1.0, 0.92), 1.0);
                }
                if copied {
                    let br = Rect::new(8.0 * s, 8.0 * s, 96.0 * s, 28.0 * s);
                    c.pill(br, Color::hex(0x0F0F10, 0.84), Color::new(1.0, 1.0, 1.0, 0.14), None);
                    c.text("Copied", br, 12.0 * s, W_SEMIBOLD, Color::new(1.0, 1.0, 1.0, 0.95), TAlign::Center, TVAlign::Middle, false);
                }
            });
            st.surface = surf;
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let Some(st) = state(hwnd) else { return LRESULT(0) };
            track_leave(hwnd);
            if !st.hover {
                st.hover = true;
                let _ = InvalidateRect(hwnd, None, false);
            }
            if st.dragging {
                let (cx, cy) = cursor_pos();
                let nx = st.win_start.0 + (cx - st.drag_start.0);
                let ny = st.win_start.1 + (cy - st.drag_start.1);
                if nx != st.origin.0 || ny != st.origin.1 {
                    SetWindowPos(hwnd, if st.on_top { HWND_TOPMOST } else { HWND_TOP }, nx, ny, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE).ok();
                    st.origin = (nx, ny);
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(st) = state(hwnd) {
                st.hover = false;
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let Some(st) = state(hwnd) else { return LRESULT(0) };
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let (w, _h) = client_size(hwnd);
            if close_hit_rect(w as f32, st.scale).contains(Point::new(x as f32, y as f32)) {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            let _ = SetCapture(hwnd);
            st.dragging = true;
            st.drag_start = cursor_pos();
            st.win_start = st.origin;
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(st) = state(hwnd) {
                st.dragging = false;
            }
            let _ = ReleaseCapture();
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if let Some(st) = state(hwnd) {
                st.dragging = false;
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if state(hwnd).is_none() {
                return LRESULT(0);
            }
            let (x, y) = cursor_pos();
            show_pin_menu(hwnd, x, y);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let Some(st) = state(hwnd) else { return LRESULT(0) };
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            if delta == 0 {
                return LRESULT(0);
            }
            let factor = 1.12f32.powf(delta as f32 / 120.0);
            let new_zoom = (st.zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
            if (new_zoom - st.zoom).abs() < 0.001 {
                return LRESULT(0);
            }
            st.zoom = new_zoom;
            let min_side = (48.0 * st.scale) as i32;
            let nw = ((st.base_w as f32 * st.zoom).round() as i32).max(min_side);
            let nh = ((st.base_h as f32 * st.zoom).round() as i32).max(min_side);
            let (old_w, old_h) = client_size(hwnd);
            // Keep the window centre fixed while zooming.
            let nx = st.origin.0 + (old_w - nw) / 2;
            let ny = st.origin.1 + (old_h - nh) / 2;
            SetWindowPos(hwnd, HWND_TOPMOST, nx, ny, nw, nh, SWP_NOACTIVATE).ok();
            st.origin = (nx, ny);
            round_window_region(hwnd, nw, nh, (6.0 * st.scale) as i32);
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            let ctrl = key_down(0x11);
            if vk == 0x1B {
                let _ = DestroyWindow(hwnd);
            } else if ctrl && vk == 'C' as u32 {
                let _ = PostMessageW(hwnd, WM_COMMAND, WPARAM(1), LPARAM(0));
            } else if ctrl && vk == 'S' as u32 {
                let _ = PostMessageW(hwnd, WM_COMMAND, WPARAM(2), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            let Some(st) = state(hwnd) else { return LRESULT(0) };
            match cmd {
                1 => {
                    if clipboard::copy_image(&st.image).is_ok() {
                        st.copied_flash = Some(std::time::Instant::now());
                        let _ = SetTimer(hwnd, 77, 1200, None);
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
                2 => {
                    let img = st.image.clone();
                    let hwnd_owner = hwnd.0 as isize;
                    if let Some(path) = save_file_dialog(
                        hwnd_owner,
                        "Save pinned image",
                        &[("PNG image", "*.png"), ("JPEG image", "*.jpg;*.jpeg"), ("WebP image", "*.webp")],
                        "png",
                        "RustSnip.png",
                        None,
                    ) {
                        if let Err(e) = imaging::save_image_auto(&path, &img, 92) {
                            crate::toast::show("Save failed", &e, crate::toast::ToastKind::Error);
                        } else {
                            let p = path.to_string_lossy().to_string();
                            crate::toast::show("Image saved", &p, crate::toast::ToastKind::Success);
                        }
                    }
                }
                3 => {
                    let img = st.image.clone();
                    crate::pipeline::ocr_async(img, true);
                    crate::toast::show("Reading text…", "OCR is running in the background.", crate::toast::ToastKind::Info);
                }
                4 => {
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == 77 {
                let _ = KillTimer(hwnd, 77);
                if let Some(st) = state(hwnd) {
                    st.copied_flash = None;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let p = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut PinState;
            if !p.is_null() {
                drop(Box::from_raw(p));
            }
            crate::app::on_ui_window_destroyed(hwnd.0 as isize);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn show_pin_menu(hwnd: HWND, x: i32, y: i32) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let add = |id: usize, text: &str| {
            let w = crate::util::wide(text);
            let _ = AppendMenuW(menu, MF_STRING, id, PCWSTR(w.as_ptr()));
        };
        add(1, "Copy image\tCtrl+C");
        add(2, "Save as…\tCtrl+S");
        add(3, "Recognize text (OCR)");
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        add(4, "Close\tEsc");
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_TOPALIGN | TPM_LEFTALIGN, x, y, 0, hwnd, None);
        let _ = DestroyMenu(menu);
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let c = cmd.0 as usize;
        if c != 0 {
            let _ = PostMessageW(hwnd, WM_COMMAND, WPARAM(c), LPARAM(0));
        }
    }
}
