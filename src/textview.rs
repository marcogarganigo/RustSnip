//! Reusable result viewer used for OCR output and scanned QR content.

use crate::clipboard;
use crate::gfx::{Canvas, Surface, W_SEMIBOLD};
use crate::platform::*;
use crate::theme::Theme;
use crate::util::Rect;
use crate::widgets::{ButtonKind, Ctx, UiInput};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS_TEXT: &str = "RustSnipText";

struct TextViewState {
    hwnd: HWND,
    surface: Surface,
    input: UiInput,
    theme: Theme,
    title: String,
    subtitle: String,
    text: String,
    link: Option<String>,
    scroll: f32,
    copied_at: Option<std::time::Instant>,
    scale: f32,
}

struct TextInit {
    title: String,
    subtitle: String,
    text: String,
    link: Option<String>,
}

pub fn register(icon: HICON) {
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(text_proc),
            hInstance: hinstance(),
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: windows::core::w!("RustSnipText"),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
}

pub fn open_result(title: &str, subtitle: &str, text: &str, link: Option<String>) {
    unsafe {
        let class_w = crate::util::wide(CLASS_TEXT);
        let title_w = crate::util::wide("");
        if let Ok(hwnd) = FindWindowW(windows::core::PCWSTR(class_w.as_ptr()), windows::core::PCWSTR(title_w.as_ptr())) {
            if let Some(st) = state(hwnd) {
                st.title = title.to_string();
                st.subtitle = subtitle.to_string();
                st.text = text.to_string();
                st.link = link;
                st.scroll = 0.0;
                st.copied_at = None;
                st.theme = crate::app::theme();
                st.scale = scale_for_window(hwnd);
                let _ = DwmSetWindowAttribute(hwnd, windows::Win32::Graphics::Dwm::DWMWA_USE_IMMERSIVE_DARK_MODE, &BOOL(st.theme.dark as i32) as *const BOOL as *const std::ffi::c_void, 4);
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                } else {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                }
                let _ = SetForegroundWindow(hwnd);
                let _ = InvalidateRect(hwnd, None, false);
                return;
            }
        }
        let scale = { let (cx, cy) = cursor_pos(); scale_for_point(cx, cy) };
        let w = (640.0 * scale) as i32;
        let h = (480.0 * scale) as i32;
        let rc = center_on_primary_monitor(w, h);
        let init = Box::into_raw(Box::new(TextInit { title: title.to_string(), subtitle: subtitle.to_string(), text: text.to_string(), link }));
        let class_w = crate::util::wide(CLASS_TEXT);
        let title_h = crate::util::wide(title);
        let hinst = hinstance();
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            windows::core::PCWSTR(class_w.as_ptr()),
            windows::core::PCWSTR(title_h.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            rc.x,
            rc.y,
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
        if let Some(st) = state(hwnd) {
            dark_titlebar(hwnd, st.theme.dark);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn state(hwnd: HWND) -> Option<&'static mut TextViewState> {
    unsafe {
        let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TextViewState;
        if p.is_null() {
            None
        } else {
            Some(&mut *p)
        }
    }
}

fn client_to_ui(hwnd: HWND, lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    let _ = hwnd;
    (x, y)
}

unsafe extern "system" fn text_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            let init = Box::from_raw(cs.lpCreateParams as *mut TextInit);
            let scale = scale_for_window(hwnd);
            let st = Box::new(TextViewState {
                hwnd,
                surface: Surface::new(hwnd),
                input: UiInput::default(),
                theme: crate::app::theme(),
                title: init.title,
                subtitle: init.subtitle,
                text: init.text,
                link: init.link,
                scroll: 0.0,
                copied_at: None,
                scale,
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(st) as isize);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            if let Some(st) = state(hwnd) {
                st.scale = scale_for_window(hwnd);
            }
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
            let s = scale_for_window(hwnd);
            mmi.ptMinTrackSize = POINT { x: (460.0 * s) as i32, y: (340.0 * s) as i32 };
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if let Some(st) = state(hwnd) {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                });
                let (x, y) = client_to_ui(hwnd, lparam);
                st.input.mouse = crate::util::Point::new(x as f32, y as f32);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some(st) = state(hwnd) {
                st.input.mouse = crate::util::Point::new(-1000.0, -1000.0);
                st.input.mouse_down = false;
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some(st) = state(hwnd) {
                let (x, y) = client_to_ui(hwnd, lparam);
                st.input.mouse = crate::util::Point::new(x as f32, y as f32);
                st.input.mouse_down = true;
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(st) = state(hwnd) {
                let (x, y) = client_to_ui(hwnd, lparam);
                st.input.mouse = crate::util::Point::new(x as f32, y as f32);
                st.input.mouse_down = false;
                st.input.click = Some(st.input.mouse);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if let Some(st) = state(hwnd) {
                st.input.wheel += ((wparam.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u32;
            if vk == 0x1B {
                let _ = DestroyWindow(hwnd);
            } else if vk == 'C' as u32 && key_down(0x11) {
                if let Some(st) = state(hwnd) {
                    let _ = clipboard::copy_text(&st.text);
                    st.copied_at = Some(std::time::Instant::now());
                    let _ = SetTimer(hwnd, 55, 1400, None);
                    let _ = InvalidateRect(hwnd, None, false);
                }
            } else if let Some(st) = state(hwnd) {
                // Keyboard scrolling: arrows, Page Up/Down, Home/End.
                let step = 72.0 * st.scale;
                let page = (client_size(hwnd).1 as f32 - 180.0 * st.scale).max(step);
                let new_scroll = match vk {
                    0x26 => Some((st.scroll - step).max(0.0)),
                    0x28 => Some(st.scroll + step),
                    0x21 => Some((st.scroll - page).max(0.0)),
                    0x22 => Some(st.scroll + page),
                    0x24 => Some(0.0),
                    0x23 => Some(f32::MAX / 4.0),
                    _ => None,
                };
                if let Some(v) = new_scroll {
                    st.scroll = v;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == 55 {
                let _ = KillTimer(hwnd, 55);
                if let Some(st) = state(hwnd) {
                    st.copied_at = None;
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if let Some(st) = state(hwnd) {
                apply_cursor(st.input.cursor);
                return LRESULT(1);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let Some(st) = state(hwnd) else { return LRESULT(0) };
            let (w, h) = client_size(hwnd);
            let theme = st.theme;
            let s = st.scale;
            let mut surf = std::mem::replace(&mut st.surface, Surface::new(hwnd));
            let res = surf.render(w as u32, h as u32, |c| render(c, st, &theme, s));
            st.surface = surf;
            if let Ok(Some(actions)) = res {
                for a in actions {
                    match a {
                        Action::Copy => {
                            let _ = clipboard::copy_text(&st.text);
                            st.copied_at = Some(std::time::Instant::now());
                            let _ = SetTimer(hwnd, 55, 1400, None);
                            let _ = InvalidateRect(hwnd, None, false);
                        }
                        Action::OpenLink => {
                            if let Some(url) = st.link.clone() {
                                if !shell_open_path(&url) {
                                    let _ = clipboard::copy_text(&url);
                                }
                            }
                        }
                        Action::Close => {
                            let _ = DestroyWindow(hwnd);
                        }
                    }
                }
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let suggested = &*(lparam.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, suggested.left, suggested.top, suggested.right - suggested.left, suggested.bottom - suggested.top, SWP_NOZORDER | SWP_NOACTIVATE);
            if let Some(st) = state(hwnd) {
                st.scale = scale_for_window(hwnd);
            }
            let _ = InvalidateRect(hwnd, None, false);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let p = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut TextViewState;
            if !p.is_null() {
                drop(Box::from_raw(p));
            }
            crate::app::on_ui_window_destroyed(hwnd.0 as isize);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn key_down(vk: i32) -> bool {
    unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk) < 0 }
}

enum Action {
    Copy,
    OpenLink,
    Close,
}

fn render(c: &mut Canvas, st: &mut TextViewState, theme: &Theme, s: f32) -> Vec<Action> {
    let (cw, ch) = c.size();
    c.clear(theme.bg);
    let mut actions = Vec::new();
    let pad = 24.0 * s;
    // flat header: title and subtitle share one line, then a hairline divider
    let head_y = 11.0 * s;
    let head_h = 24.0 * s;
    c.label_w(&st.title, Rect::new(pad, head_y, cw - pad * 2.0, head_h), 13.5 * s, W_SEMIBOLD, theme.text);
    let (title_w, _) = c.measure_text(&st.title, 13.5 * s, W_SEMIBOLD);
    let sub_x = pad + title_w + 12.0 * s;
    let sub_w = cw - pad - sub_x;
    if sub_w > 80.0 * s {
        c.right_text(&st.subtitle, Rect::new(sub_x, head_y, sub_w, head_h), 11.5 * s, 400, theme.text_secondary);
    }
    c.fill_rect(Rect::new(0.0, 44.0 * s, cw, 1.0), theme.border);

    // body sits directly on the background (no nested card)
    let footer_h = 56.0 * s;
    let top = 56.0 * s;
    let view = Rect::new(pad, top, cw - pad * 2.0, (ch - top - footer_h).max(60.0 * s));
    let fs = 14.5 * s;
    let leading = 1.45;
    // Leave room for the scrollbar track on the right so wrapped text never runs under it.
    let wrap_w = (view.w - 16.0 * s).max(80.0 * s);
    let content_h = c.measure_paragraph(&st.text, wrap_w, fs, leading) + 4.0 * s;
    let mut ctx = Ctx { c, input: &mut st.input, theme, s };
    // background click is consumed so leftover clicks do nothing
    ctx.scroll_region(view, &mut st.scroll, content_h);
    ctx.c.push_clip(view);
    ctx.c.paragraph(&st.text, Rect::new(view.x, view.y - st.scroll, wrap_w, content_h + 8.0 * s), fs, theme.text, leading);
    ctx.c.pop_clip();

    // footer: ghost Close / [Open link] and a primary Copy on the right, hint on the left
    let by = ch - 44.0 * s;
    let bw = 112.0 * s;
    let bh = 32.0 * s;
    let mut bx = cw - pad - bw;
    if ctx.button(Rect::new(bx, by, bw, bh), "Close", ButtonKind::Ghost, true) {
        actions.push(Action::Close);
    }
    bx -= bw + 6.0 * s;
    if st.link.is_some() {
        if ctx.button(Rect::new(bx, by, 104.0 * s, bh), "Open link", ButtonKind::Ghost, true) {
            actions.push(Action::OpenLink);
        }
        bx -= 110.0 * s;
    }
    let copy_label = if st.copied_at.is_some() { "Copied" } else { "Copy text" };
    if ctx.button(Rect::new(bx, by, bw, bh), copy_label, ButtonKind::Primary, true) {
        actions.push(Action::Copy);
    }
    if let Some(t) = st.copied_at {
        if t.elapsed().as_millis() > 1400 {
            st.copied_at = None;
        }
    }
    // Hint sits left of the leftmost button and disappears when space runs out.
    let hint_w = bx - 12.0 * s - pad;
    if hint_w > 90.0 * s {
        ctx.c.label("Ctrl+C copy  ·  Esc close", Rect::new(pad, by, hint_w, bh), 11.5 * s, theme.text_secondary);
    }
    ctx.input.finish_frame();
    actions
}
