//! QR code generator window.

use crate::app;
use crate::clipboard;
use crate::gfx::{Canvas, RenderError, Surface, TAlign, TVAlign, W_BOLD, W_MEDIUM, W_REGULAR, W_SEMIBOLD};
use crate::icons::{draw_icon, Icon};
use crate::platform::*;
use crate::qr;
use crate::theme::Theme;
use crate::util::{Color, Point, Rect};
use crate::widgets::{ButtonKind, Ctx, UiInput};
use image::RgbaImage;
use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS_QR_UI: &str = "RustSnipQrUi";
const KEY_PREVIEW_BASE: u64 = 0x5100_0000;

struct QrState {
    hwnd: HWND,
    surface: Surface,
    input: UiInput,
    theme: Theme,
    s: f32,
    cursor_kind: CursorKind,
    text: String,
    focus: bool,
    preview: Option<RgbaImage>,
    preview_key: u64,
    drop_key: Option<u64>,
    rev: u64,
    preview_for: String,
    mods: u32,
    error: Option<String>,
    copied_flash: Option<std::time::Instant>,
    status: String,
}

pub fn register(icon: HICON) {
    unsafe {
        let class_w = crate::util::wide(CLASS_QR_UI);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(qr_proc),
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
    ((920.0 * s).round() as i32, (660.0 * s).round() as i32)
}

pub fn open_qr_generator() {
    unsafe {
        let class_w = crate::util::wide(CLASS_QR_UI);
        if let Ok(existing) = FindWindowW(PCWSTR(class_w.as_ptr()), PCWSTR::null()) {
            if !existing.0.is_null() {
                let _ = ShowWindow(existing, SW_SHOW);
                force_foreground(existing.0 as isize);
                return;
            }
        }
        let (cx, cy) = cursor_pos();
        let s = scale_for_point(cx, cy).clamp(1.0, 4.0);
        let (w, h) = win_size(s);
        let r = center_on_primary_monitor(w, h);
        let theme = app::theme();
        let st = Box::new(QrState {
            hwnd: null_hwnd(),
            surface: Surface::new(null_hwnd()),
            input: UiInput::default(),
            theme: theme.clone(),
            s,
            cursor_kind: CursorKind::Arrow,
            text: String::new(),
            focus: true,
            preview: None,
            preview_key: 0,
            drop_key: None,
            rev: 0,
            preview_for: "\u{0}".to_string(),
            mods: 0,
            error: None,
            copied_flash: None,
            status: String::new(),
        });
        let raw = Box::into_raw(st);
        let title_w = crate::util::wide("RustSnip — QR Code Generator");
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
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
                crate::toast::show("QR generator failed", &format!("{e}"), crate::toast::ToastKind::Error);
                return;
            }
        };
        if let Some(s_ref) = state(hwnd) {
            s_ref.hwnd = hwnd;
            s_ref.surface.set_hwnd(hwnd);
            s_ref.s = scale_for_window(hwnd).clamp(1.0, 4.0);
            dark_titlebar(hwnd, s_ref.theme.dark);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        force_foreground(hwnd.0 as isize);
        let _ = SetFocus(hwnd);
    }
}

fn state(hwnd: HWND) -> Option<&'static mut QrState> {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut QrState;
        if ptr.is_null() {
            None
        } else {
            Some(&mut *ptr)
        }
    }
}

impl QrState {
    fn refresh_preview(&mut self) {
        if self.preview_for == self.text {
            return;
        }
        self.preview_for = self.text.clone();
        self.rev = self.rev.wrapping_add(1);
        self.drop_key = Some(self.preview_key);
        match qr::make_qr(&self.text) {
            Ok(m) => {
                let img = qr::render_qr_png(&m, 8);
                self.mods = m.size.saturating_sub(8) as u32;
                self.preview = Some(img);
                self.preview_key = KEY_PREVIEW_BASE + self.rev;
                self.error = None;
            }
            Err(e) => {
                self.preview = None;
                self.preview_key = 0;
                self.mods = 0;
                self.error = Some(e);
            }
        }
    }

    fn image(&self) -> Result<&RgbaImage, String> {
        self.preview.as_ref().ok_or_else(|| self.error.clone().unwrap_or_else(|| "Enter text or a URL.".to_string()))
    }

    fn copy_png(&mut self) {
        self.refresh_preview();
        match self.image() {
            Ok(img) => {
                let img = img.clone();
                match clipboard::copy_image(&img) {
                    Ok(()) => {
                        self.copied_flash = Some(std::time::Instant::now());
                        self.status = "Copied PNG to clipboard.".into();
                    }
                    Err(e) => {
                        self.status = format!("Clipboard error: {e}");
                        crate::toast::show("Clipboard busy", &e, crate::toast::ToastKind::Warning);
                    }
                }
            }
            Err(e) => {
                self.status = e;
            }
        }
    }

    fn save_png(&mut self) {
        self.refresh_preview();
        let img = match self.image() {
            Ok(i) => i.clone(),
            Err(e) => {
                self.status = e;
                return;
            }
        };
        let dir = app::paths().effective_save_dir(&app::cfg());
        let name = "qr-code.png";
        let Some(path) = save_file_dialog(self.hwnd.0 as isize, "Save QR code", &[("PNG image", "*.png")], "png", name, Some(&dir)) else {
            return;
        };
        let path: PathBuf = if path.extension().is_none() { path.with_extension("png") } else { path };
        match crate::imaging::encode_to_vec(&img, crate::config::ImageFormat::Png, 100).and_then(|bytes| {
            std::fs::write(&path, bytes).map_err(|e| format!("write file: {e}"))
        }) {
            Ok(()) => {
                self.status = format!("Saved to {}", path.display());
                crate::toast::show("QR code saved", &path.to_string_lossy(), crate::toast::ToastKind::Success);
            }
            Err(e) => {
                self.status = format!("Save failed: {e}");
                crate::toast::show("Save failed", &e, crate::toast::ToastKind::Error);
            }
        }
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let _ = BeginPaint(hwnd, &mut ps);
    let (cw, ch) = client_size(hwnd);
    if cw > 0 && ch > 0 {
        if let Some(st) = state(hwnd) {
            if crate::gfx::snapshot_to_env("qr", cw as u32, ch as u32, |c| draw(c, st)) {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                let _ = EndPaint(hwnd, &ps);
                return;
            }
            let mut surf = std::mem::replace(&mut st.surface, Surface::new(hwnd));
            let res = surf.render(cw as u32, ch as u32, |c| draw(c, st));
            st.surface = surf;
            st.cursor_kind = st.input.cursor;
            st.input.finish_frame();
            if matches!(res, Err(RenderError::Recreate)) {
                let _ = InvalidateRect(hwnd, None, false);
            }
        }
    }
    let _ = EndPaint(hwnd, &ps);
}

fn draw(c: &mut Canvas, st: &mut QrState) {
    st.refresh_preview();
    let s = st.s;
    let (cw, ch) = c.size();
    let theme = st.theme.clone();
    c.clear(theme.bg);
    let mut ui = Ctx { c, input: &mut st.input, theme: &theme, s };
    let mut do_copy = false;
    let mut do_save = false;

    // Header
    ui.c.label_w("QR Code", Rect::new(28.0 * s, 18.0 * s, cw - 56.0 * s, 30.0 * s), 21.0 * s, W_SEMIBOLD, theme.text);
    ui.c.label("Type or paste text, then copy or save the PNG.", Rect::new(28.0 * s, 50.0 * s, cw - 56.0 * s, 18.0 * s), 12.5 * s, theme.text_secondary);

    let top = 86.0 * s;
    let left_w = (430.0 * s).min(cw * 0.46);
    let left_x = 28.0 * s;
    let x = left_x;
    let w = left_w;

    // Text input: flat on the canvas.
    let mut y = top;
    ui.c.text("TEXT OR URL", Rect::new(x, y, w, 14.0 * s), 11.0 * s, W_SEMIBOLD, theme.text_secondary, TAlign::Left, TVAlign::Middle, false);
    y += 20.0 * s;
    let input_rect = Rect::new(x, y, w - 86.0 * s, 38.0 * s);
    if ui.text_input(input_rect, &st.text, st.focus, "https://example.com or any text", true) {
        st.focus = true;
    }
    if ui.button(Rect::new(x + w - 78.0 * s, y, 78.0 * s, 38.0 * s), "Paste", ButtonKind::Secondary, true) {
        if let Some(t) = clipboard::get_clipboard_text() {
            let clean: String = t.chars().filter(|ch| *ch != '\r' && *ch != '\n').collect();
            st.text = clean.chars().take(4000).collect();
            st.focus = true;
        }
    }
    y += 46.0 * s;
    let count = st.text.chars().count();
    ui.c.label(&format!("{count} / 4000  ·  Ctrl+Enter copies"), Rect::new(x, y, w, 16.0 * s), 11.5 * s, theme.text_secondary);
    y += 26.0 * s;
    ui.divider(x, x + w, y);
    y += 16.0 * s;

    // Actions row.
    let can_act = st.preview.is_some();
    if ui.button_icon(Rect::new(x, y, 136.0 * s, 38.0 * s), Icon::Copy, "Copy PNG", ButtonKind::Primary, can_act) {
        do_copy = true;
    }
    if ui.button_icon(Rect::new(x + 146.0 * s, y, 132.0 * s, 38.0 * s), Icon::Save, "Save PNG…", ButtonKind::Secondary, can_act) {
        do_save = true;
    }
    if ui.button_icon(Rect::new(x + 288.0 * s, y, 104.0 * s, 38.0 * s), Icon::Trash, "Clear", ButtonKind::Ghost, !st.text.is_empty()) {
        st.text.clear();
        st.status.clear();
        st.focus = true;
    }
    y += 56.0 * s;
    ui.divider(x, x + w, y);
    y += 16.0 * s;

    // Info: flat text under the actions.
    let info = Rect::new(x, y, w, (ch - y - 28.0 * s).max(60.0 * s));
    if let Some(err) = &st.error {
        if st.text.trim().is_empty() {
            ui.c.label("Type or paste text to make a QR code.", Rect::new(info.x, info.y, info.w, 20.0 * s), 12.5 * s, theme.text_secondary);
        } else {
            ui.c.label_w("Cannot encode", Rect::new(info.x, info.y, info.w, 20.0 * s), 13.0 * s, W_SEMIBOLD, theme.warning);
            ui.c.paragraph(err, Rect::new(info.x, info.y + 24.0 * s, info.w, 50.0 * s), 12.0 * s, theme.text_secondary, 1.45);
        }
    } else if let Some(img) = &st.preview {
        let mods = st.mods;
        ui.c.label_w("QR code ready", Rect::new(info.x, info.y, info.w, 20.0 * s), 13.0 * s, W_SEMIBOLD, theme.text);
        ui.c.label(&format!("{mods} × {mods} modules · {} px", img.width()), Rect::new(info.x, info.y + 24.0 * s, info.w, 18.0 * s), 12.0 * s, theme.text_secondary);
        if !st.status.is_empty() {
            ui.c.label(&st.status, Rect::new(info.x, info.y + 48.0 * s, info.w, 18.0 * s), 12.0 * s, theme.text);
        }
    } else {
        ui.c.label("Type or paste text to make a QR code.", Rect::new(info.x, info.y, info.w, 20.0 * s), 12.5 * s, theme.text_secondary);
    }

    // Preview: the single surface on the right.
    let right_x = left_x + left_w + 24.0 * s;
    let right_w = (cw - right_x - 28.0 * s).max(200.0 * s);
    let prev_card = Rect::new(right_x, top, right_w, (ch - top - 28.0 * s).max(320.0 * s));
    ui.c.fill_round(prev_card, 6.0 * s, theme.surface);
    ui.c.stroke_round(prev_card.inset(0.5), 5.5 * s, theme.border, 1.0);
    let inner_pad = 26.0 * s;
    let avail = (prev_card.w - inner_pad * 2.0).min(prev_card.h - inner_pad * 2.0).max(80.0 * s);
    let box_r = Rect::new(prev_card.x + (prev_card.w - avail) * 0.5, prev_card.y + (prev_card.h - avail) * 0.5, avail, avail);
    let has_preview = st.preview.is_some();
    if has_preview {
        ui.c.fill_round(box_r, 6.0 * s, Color::new(1.0, 1.0, 1.0, 1.0));
    } else {
        ui.c.fill_round(box_r, 6.0 * s, theme.input_bg);
        ui.c.stroke_round(box_r.inset(0.5), 5.5 * s, theme.border, 1.0);
    }
    if let Some(drop) = st.drop_key.take() {
        if drop != 0 {
            ui.c.drop_image(drop);
        }
        st.drop_key = None;
    }
    if let Some(img) = &st.preview {
        let key = st.preview_key;
        if ui.c.ensure_rgba(key, img) {
            let pad = 12.0 * s;
            let qr_side = (box_r.w - pad * 2.0).max(10.0);
            let dest = Rect::new(box_r.x + pad, box_r.y + (box_r.h - qr_side) * 0.5, qr_side, qr_side);
            ui.c.draw_image(key, dest, None, 1.0, false);
        }
    } else {
        let cx = box_r.center().x;
        let cy = box_r.center().y;
        draw_icon(ui.c, Icon::Qr, Rect::new(cx - 18.0 * s, cy - 34.0 * s, 36.0 * s, 36.0 * s), theme.text_disabled, 1.0);
        let msg = if st.text.trim().is_empty() { "Nothing yet" } else { "Cannot encode this text" };
        ui.c.center_text(msg, Rect::new(box_r.x + 20.0 * s, cy + 8.0 * s, box_r.w - 40.0 * s, 24.0 * s), 13.0 * s, W_MEDIUM, theme.text_secondary);
    }

    let _ = ch;
    let _ = W_BOLD;
    let _ = W_REGULAR;
    let _ = TAlign::Left;
    let _ = TVAlign::Middle;
    let _ = Point::new(0.0, 0.0);
    if do_copy {
        st.copy_png();
    }
    if do_save {
        st.save_png();
    }
}

fn edit_key(st: &mut QrState, ch: Option<char>, key: Option<u32>) {
    if !st.focus {
        return;
    }
    if let Some(c) = ch {
        if c == '\u{8}' {
            st.text.pop();
            return;
        }
        if c == '\r' || c == '\n' {
            st.copy_png();
            return;
        }
        if c >= ' ' && c != '\u{7f}' && st.text.chars().count() < 4000 {
            st.text.push(c);
        }
    }
    if let Some(k) = key {
        match k {
            0x08 => {
                st.text.pop();
            }
            0x1B => {
                st.focus = false;
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn qr_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            // Let DefWindowProc store the caption so taskbar and Alt+Tab show it.
            DefWindowProcW(hwnd, msg, wparam, lparam)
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
                st.input.mouse = Point::new((lparam.0 & 0xFFFF) as u16 as i16 as f32, ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32);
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
        WM_KEYDOWN => {
            if let Some(st) = state(hwnd) {
                let vk = wparam.0 as u32;
                let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                if vk == VK_ESCAPE.0 as u32 && !st.focus {
                    let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                } else if vk == VK_RETURN.0 as u32 && ctrl {
                    st.copy_png();
                } else if vk == b'V' as u32 && ctrl {
                    if let Some(t) = clipboard::get_clipboard_text() {
                        let clean: String = t.chars().filter(|ch| *ch != '\r' && *ch != '\n').collect();
                        st.text = clean.chars().take(4000).collect();
                        st.focus = true;
                    }
                } else {
                    edit_key(&mut *st, None, Some(vk));
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(st) = state(hwnd) {
                let ch = char::from_u32(wparam.0 as u32);
                if ch != Some('\u{16}') {
                    edit_key(st, ch, None);
                }
                let _ = InvalidateRect(hwnd, None, false);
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
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut QrState;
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
