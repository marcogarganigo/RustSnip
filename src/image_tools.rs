//! Image tools: open an image, preview, resize, rotate/flip, apply effects,
//! choose output format and quality, copy to clipboard or save as a new file.

use crate::app;
use crate::clipboard;
use crate::config::{Config, ImageFormat};
use crate::gfx::{Canvas, RenderError, Surface, TAlign, TVAlign, W_MEDIUM, W_REGULAR, W_SEMIBOLD};
use crate::icons::{draw_icon, Icon};
use crate::imaging::{self, ImageEffect};
use crate::platform::*;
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

pub const CLASS_IMAGE_TOOLS: &str = "RustSnipImageTools";
const KEY_PREVIEW_BASE: u64 = 0x5200_0000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Width,
    Height,
}

enum ImgAction {
    Open,
    Save,
    Copy,
    ApplySize,
    Rotate(bool),
    FlipH,
    FlipV,
    Effect(ImageEffect),
    Reset,
    Format(ImageFormat),
    Quality(u8),
}

struct ImgState {
    hwnd: HWND,
    surface: Surface,
    input: UiInput,
    theme: Theme,
    s: f32,
    cursor_kind: CursorKind,
    path: Option<PathBuf>,
    original: Option<RgbaImage>,
    image: Option<RgbaImage>,
    preview_key: u64,
    drop_key: Option<u64>,
    rev: u64,
    format: ImageFormat,
    quality: u8,
    w_text: String,
    h_text: String,
    aspect_lock: bool,
    focus: Option<Field>,
    replace_on_type: bool,
    status: String,
    error: Option<String>,
}

pub fn register(icon: HICON) {
    unsafe {
        let class_w = crate::util::wide(CLASS_IMAGE_TOOLS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(img_proc),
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
    ((1120.0 * s).round() as i32, (740.0 * s).round() as i32)
}

pub fn open_image_tools() {
    unsafe {
        let class_w = crate::util::wide(CLASS_IMAGE_TOOLS);
        if let Ok(existing) = FindWindowW(PCWSTR(class_w.as_ptr()), PCWSTR::null()) {
            if !existing.0.is_null() {
                let _ = ShowWindow(existing, SW_SHOW);
                force_foreground(existing.0 as isize);
                return;
            }
        }
        let s = scale_for_point(cursor_pos().0, cursor_pos().1).clamp(1.0, 4.0);
        let (w, h) = win_size(s);
        let r = center_on_primary_monitor(w, h);
        let cfg = app::cfg();
        let st = Box::new(ImgState {
            hwnd: null_hwnd(),
            surface: Surface::new(null_hwnd()),
            input: UiInput::default(),
            theme: app::theme(),
            s,
            cursor_kind: CursorKind::Arrow,
            path: None,
            original: None,
            image: None,
            preview_key: 0,
            drop_key: None,
            rev: 0,
            format: cfg.image_format,
            quality: cfg.image_quality.clamp(1, 100),
            w_text: String::new(),
            h_text: String::new(),
            aspect_lock: true,
            focus: None,
            replace_on_type: false,
            status: String::new(),
            error: None,
        });
        let raw = Box::into_raw(st);
        let title_w = crate::util::wide("RustSnip — Image Tools");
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
                crate::toast::show("Image tools failed", &format!("{e}"), crate::toast::ToastKind::Error);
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

fn state(hwnd: HWND) -> Option<&'static mut ImgState> {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ImgState;
        if ptr.is_null() {
            None
        } else {
            Some(&mut *ptr)
        }
    }
}

impl ImgState {
    fn set_image(&mut self, img: RgbaImage, keep_original: bool) {
        let (w, h) = (img.width(), img.height());
        self.w_text = w.to_string();
        self.h_text = h.to_string();
        self.image = Some(img);
        if keep_original {
            self.original = self.image.clone();
        } else if self.original.is_none() {
            // First image of the session is also the reset point.
            self.original = self.image.clone();
        }
        self.bump_preview();
    }

    fn bump_preview(&mut self) {
        self.rev = self.rev.wrapping_add(1);
        self.drop_key = Some(self.preview_key);
        self.preview_key = KEY_PREVIEW_BASE + self.rev;
        self.error = None;
    }

    fn sync_dims(&mut self) {
        if let Some(img) = &self.image {
            let (w, h) = (img.width(), img.height());
            self.w_text = w.to_string();
            self.h_text = h.to_string();
        }
    }

    fn apply_action(&mut self, action: ImgAction) {
        match action {
            ImgAction::Open => self.open_dialog(),
            ImgAction::Save => self.save_dialog(),
            ImgAction::Copy => {
                if let Some(img) = &self.image {
                    let img = img.clone();
                    match clipboard::copy_image(&img) {
                        Ok(()) => {
                            self.status = "Copied to clipboard.".into();
                            crate::toast::show("Copied to clipboard", &format!("{} × {} image", img.width(), img.height()), crate::toast::ToastKind::Success);
                        }
                        Err(e) => {
                            self.status = format!("Clipboard error: {e}");
                            crate::toast::show("Clipboard busy", &e, crate::toast::ToastKind::Warning);
                        }
                    }
                }
            }
            ImgAction::ApplySize => self.apply_resize(),
            ImgAction::Rotate(cw) => {
                if let Some(img) = &self.image {
                    let out = imaging::rotate90(img, cw);
                    self.image = Some(out);
                    self.sync_dims();
                    self.bump_preview();
                }
            }
            ImgAction::FlipH => {
                if let Some(img) = &self.image {
                    let out = imaging::flip_horizontal(img);
                    self.image = Some(out);
                    self.bump_preview();
                }
            }
            ImgAction::FlipV => {
                if let Some(img) = &self.image {
                    let out = imaging::flip_vertical(img);
                    self.image = Some(out);
                    self.bump_preview();
                }
            }
            ImgAction::Effect(e) => {
                if let Some(img) = &self.image {
                    let out = imaging::apply_effect(img, e);
                    self.image = Some(out);
                    self.bump_preview();
                    self.status = format!("Applied {} effect.", e.label());
                }
            }
            ImgAction::Reset => {
                if let Some(orig) = &self.original {
                    let out = orig.clone();
                    self.image = Some(out);
                    self.sync_dims();
                    self.bump_preview();
                    self.status = "Reset to original.".into();
                }
            }
            ImgAction::Format(f) => {
                self.format = f;
            }
            ImgAction::Quality(q) => {
                self.quality = q.clamp(1, 100);
            }
        }
    }

    fn apply_resize(&mut self) {
        let Some(img) = &self.image else { return };
        let cur_w = img.width().max(1);
        let cur_h = img.height().max(1);
        let mut nw = crate::widgets::parse_u32_field(&self.w_text, cur_w).clamp(1, 16384);
        let mut nh = crate::widgets::parse_u32_field(&self.h_text, cur_h).clamp(1, 16384);
        if self.aspect_lock {
            if self.focus == Some(Field::Height) && nh != cur_h {
                nw = ((nh as f64) * (cur_w as f64) / (cur_h as f64)).round().clamp(1.0, 16384.0) as u32;
            } else if nw != cur_w || nh == cur_h {
                nh = ((nw as f64) * (cur_h as f64) / (cur_w as f64)).round().clamp(1.0, 16384.0) as u32;
            }
        }
        if nw == cur_w && nh == cur_h {
            self.status = "Image already has that size.".into();
            return;
        }
        let out = imaging::resize_image(img, nw, nh);
        self.image = Some(out);
        self.sync_dims();
        self.bump_preview();
        self.status = format!("Resized to {} × {}.", nw, nh);
    }

    fn open_dialog(&mut self) {
        let dir = app::paths().effective_save_dir(&app::cfg());
        let pairs = [("Images", "*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif;*.tif;*.tiff;*.ico"), ("All files", "*.*")];
        let Some(path) = open_file_dialog(self.hwnd.0 as isize, "Open image", &pairs, Some(&dir)) else { return };
        self.load_path(path);
    }

    fn load_path(&mut self, path: PathBuf) {
        match imaging::decode_file(&path) {
            Ok(img) => {
                self.format = imaging::format_from_extension(&path);
                self.path = Some(path);
                let (w, h) = (img.width(), img.height());
                self.set_image(img, true);
                self.focus = None;
                self.replace_on_type = false;
                self.status = format!("Opened {} × {}.", w, h);
            }
            Err(e) => {
                self.status.clear();
                self.error = Some(e.clone());
                crate::toast::show("Open failed", &e, crate::toast::ToastKind::Error);
            }
        }
    }

    fn save_dialog(&mut self) {
        let Some(img) = self.image.clone() else { return };
        let ext = self.format.ext();
        let stem = self
            .path
            .as_ref()
            .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()))
            .unwrap_or_else(|| "image".to_string());
        let default_name = format!("{stem}-edited.{ext}");
        let pairs = [("PNG image", "*.png"), ("JPEG image", "*.jpg;*.jpeg"), ("WebP image", "*.webp")];
        let dir = app::paths().effective_save_dir(&app::cfg());
        let Some(path) = save_file_dialog(self.hwnd.0 as isize, "Save image as", &pairs, ext, &default_name, Some(&dir)) else { return };
        let out_fmt = imaging::format_from_extension(&path);
        let quality = self.quality;
        match imaging::encode_to_vec(&img, out_fmt, quality).and_then(|bytes| { let n = bytes.len(); std::fs::write(&path, &bytes).map_err(|e| format!("write file: {e}")).map(|_| n) }) {
            Ok(n) => {
                let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "image".into());
                self.status = format!("Saved {} · {}", name, crate::util::format_bytes(n as u64));
                self.error = None;
                crate::toast::show("Image saved", &path.to_string_lossy(), crate::toast::ToastKind::Success);
            }
            Err(e) => {
                self.status.clear();
                self.error = Some(format!("Save failed: {e}"));
                crate::toast::show("Save failed", &e, crate::toast::ToastKind::Error);
            }
        }
    }

    fn on_char(&mut self, ch: char) {
        let Some(field) = self.focus else { return };
        if ch == '\r' || ch == '\n' {
            self.replace_on_type = false;
            self.apply_resize();
            return;
        }
        let replace = self.replace_on_type;
        let target = match field {
            Field::Width => &mut self.w_text,
            Field::Height => &mut self.h_text,
        };
        if ch == '\u{8}' {
            if replace {
                target.clear();
                self.replace_on_type = false;
            } else {
                target.pop();
            }
        } else if ch.is_ascii_digit() {
            if replace {
                target.clear();
                self.replace_on_type = false;
            }
            if target.chars().count() < 5 {
                target.push(ch);
            }
        } else {
            return;
        }
        if self.aspect_lock {
            if let Some(img) = &self.image {
                let (cw, chh) = (img.width().max(1), img.height().max(1));
                match field {
                    Field::Width => {
                        if let Ok(w) = self.w_text.parse::<u32>() {
                            let h = ((w as f64) * (chh as f64) / (cw as f64)).round().clamp(1.0, 16384.0) as u32;
                            self.h_text = h.to_string();
                        }
                    }
                    Field::Height => {
                        if let Ok(h) = self.h_text.parse::<u32>() {
                            let w = ((h as f64) * (cw as f64) / (chh as f64)).round().clamp(1.0, 16384.0) as u32;
                            self.w_text = w.to_string();
                        }
                    }
                }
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
            if crate::gfx::snapshot_to_env("image-tools", cw as u32, ch as u32, |c| {
                let _ = draw(c, st);
            }) {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                let _ = EndPaint(hwnd, &ps);
                return;
            }
            let mut surf = std::mem::replace(&mut st.surface, Surface::new(hwnd));
            let mut acted = false;
            let res = surf.render(cw as u32, ch as u32, |c| {
                acted = draw(c, st);
            });
            st.surface = surf;
            st.cursor_kind = st.input.cursor;
            st.input.finish_frame();
            if matches!(res, Err(RenderError::Recreate)) || acted {
                let _ = InvalidateRect(hwnd, None, false);
            }
        }
    }
    let _ = EndPaint(hwnd, &ps);
}

fn draw(c: &mut Canvas, st: &mut ImgState) -> bool {
    let s = st.s;
    let (cw, ch) = c.size();
    let theme = st.theme.clone();
    c.clear(theme.bg);
    let mut actions: Vec<ImgAction> = Vec::new();

    // Preview bitmap: drop the stale texture and upload the new one once,
    // before any widget processing (never clone the image per frame).
    if let Some(drop) = st.drop_key.take() {
        if drop != 0 {
            c.drop_image(drop);
        }
    }
    let img_ready = match &st.image {
        Some(img) => c.ensure_rgba(st.preview_key, img),
        None => false,
    };
    let click_pt = st.input.click;
    {
        let mut ui = Ctx { c, input: &mut st.input, theme: &theme, s };

        // Header
        ui.c.label_w("Image Tools", Rect::new(28.0 * s, 18.0 * s, 300.0 * s, 30.0 * s), 21.0 * s, W_SEMIBOLD, theme.text);
        let file_label = match &st.path {
            Some(p) => p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Untitled".into()),
            None => String::new(),
        };
        let dims = st.image.as_ref().map(|i| format!("{} × {} px", i.width(), i.height())).unwrap_or_default();
        let meta = if dims.is_empty() { file_label } else { format!("{}  ·  {}", file_label, dims) };
        ui.c.label(&meta, Rect::new(28.0 * s, 50.0 * s, cw - 56.0 * s, 20.0 * s), 12.5 * s, theme.text_secondary);

        // Left column: flat sections on the canvas, no nested cards.
        let top = 86.0 * s;
        let side_x = 28.0 * s;
        let side_w = (300.0 * s).min(cw * 0.36);
        let footer_y = ch - 48.0 * s;
        let has_img = st.image.is_some();
        let x = side_x;
        let w = side_w;
        let mut y = top;
        ui.c.text("RESIZE", Rect::new(x, y, w, 14.0 * s), 11.0 * s, W_SEMIBOLD, theme.text_secondary, TAlign::Left, TVAlign::Middle, false);
        y += 20.0 * s;
        ui.c.label("Width", Rect::new(x, y, 128.0 * s, 14.0 * s), 11.0 * s, theme.text_secondary);
        ui.c.label("Height", Rect::new(x + 140.0 * s, y, 128.0 * s, 14.0 * s), 11.0 * s, theme.text_secondary);
        y += 16.0 * s;
        let fw = Rect::new(x, y, 128.0 * s, 34.0 * s);
        let fh = Rect::new(x + 140.0 * s, y, 128.0 * s, 34.0 * s);
        let w_clicked = ui.text_input(fw, &st.w_text, st.focus == Some(Field::Width), "Width", true);
        if w_clicked {
            if st.focus != Some(Field::Width) {
                st.replace_on_type = true;
            }
            st.focus = Some(Field::Width);
        }
        let h_clicked = ui.text_input(fh, &st.h_text, st.focus == Some(Field::Height), "Height", true);
        if h_clicked {
            if st.focus != Some(Field::Height) {
                st.replace_on_type = true;
            }
            st.focus = Some(Field::Height);
        }
        if click_pt.is_some() && !w_clicked && !h_clicked && st.focus.is_some() {
            // Clicking anywhere else leaves the field.
            let in_field = click_pt.map(|p| fw.contains(p) || fh.contains(p)).unwrap_or(false);
            if !in_field {
                st.focus = None;
                st.replace_on_type = false;
            }
        }
        y += 42.0 * s;
        if ui.checkbox(Rect::new(x, y, 200.0 * s, 26.0 * s), "Lock aspect ratio", st.aspect_lock, has_img) {
            st.aspect_lock = !st.aspect_lock;
        }
        y += 34.0 * s;
        if ui.button(Rect::new(x, y, w, 36.0 * s), "Apply Resize", ButtonKind::Primary, has_img) {
            st.focus = None;
            st.replace_on_type = false;
            actions.push(ImgAction::ApplySize);
        }
        y += 46.0 * s;
        let bw = (w - 3.0 * 6.0 * s) / 4.0;
        if ui.icon_button(Rect::new(x, y, bw, 34.0 * s), Icon::RotateLeft, "Rotate left 90°", false, has_img, crate::widgets::IconButtonKind::Standard) {
            actions.push(ImgAction::Rotate(false));
        }
        if ui.icon_button(Rect::new(x + (bw + 6.0 * s) * 1.0, y, bw, 34.0 * s), Icon::RotateRight, "Rotate right 90°", false, has_img, crate::widgets::IconButtonKind::Standard) {
            actions.push(ImgAction::Rotate(true));
        }
        if ui.icon_button(Rect::new(x + (bw + 6.0 * s) * 2.0, y, bw, 34.0 * s), Icon::FlipH, "Flip horizontally", false, has_img, crate::widgets::IconButtonKind::Standard) {
            actions.push(ImgAction::FlipH);
        }
        if ui.icon_button(Rect::new(x + (bw + 6.0 * s) * 3.0, y, bw, 34.0 * s), Icon::FlipV, "Flip vertically", false, has_img, crate::widgets::IconButtonKind::Standard) {
            actions.push(ImgAction::FlipV);
        }
        y += 46.0 * s;
        ui.divider(x, x + w, y);
        y += 16.0 * s;

        // Effects: flat two-column list of buttons.
        ui.c.text("EFFECTS", Rect::new(x, y, w, 14.0 * s), 11.0 * s, W_SEMIBOLD, theme.text_secondary, TAlign::Left, TVAlign::Middle, false);
        y += 22.0 * s;
        let cols = 2usize;
        let gap = 8.0 * s;
        let ew = (w - gap) / cols as f32;
        let eh = 34.0 * s;
        for (i, e) in ImageEffect::ALL.iter().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let r = Rect::new(x + (ew + gap) * col as f32, y + (eh + gap) * row as f32, ew, eh);
            if ui.button(r, e.label(), ButtonKind::Secondary, has_img) {
                actions.push(ImgAction::Effect(*e));
            }
        }
        y += 3.0 * (eh + gap) - gap + 8.0 * s;
        if ui.button(Rect::new(x, y, w, 34.0 * s), "Reset to Original", ButtonKind::Ghost, has_img && st.original.is_some()) {
            actions.push(ImgAction::Reset);
        }

        // Export: pinned bottom-left above the footer, flat on the canvas.
        let export_h = 162.0 * s;
        let ex = side_x;
        let exw = side_w;
        let ey0 = footer_y - export_h;
        ui.divider(ex, ex + exw, ey0);
        let mut ey = ey0 + 14.0 * s;
        ui.c.text("EXPORT", Rect::new(ex, ey, exw, 14.0 * s), 11.0 * s, W_SEMIBOLD, theme.text_secondary, TAlign::Left, TVAlign::Middle, false);
        ey += 22.0 * s;
        let seg_r = Rect::new(ex, ey, exw, 32.0 * s);
        let sel = match st.format {
            ImageFormat::Png => 0,
            ImageFormat::Jpeg => 1,
            ImageFormat::Webp => 2,
        };
        if let Some(i) = ui.segmented(seg_r, &["PNG", "JPEG", "WebP"], sel) {
            let f = match i {
                0 => ImageFormat::Png,
                1 => ImageFormat::Jpeg,
                _ => ImageFormat::Webp,
            };
            actions.push(ImgAction::Format(f));
        }
        ey += 40.0 * s;
        let q_enabled = has_img && st.format != ImageFormat::Png;
        ui.c.label(&format!("Quality: {}%", st.quality), Rect::new(ex, ey, exw, 16.0 * s), 11.5 * s, if q_enabled { theme.text_secondary } else { theme.text_disabled });
        ey += 18.0 * s;
        let mut qv = st.quality as f32;
        if ui.slider(Rect::new(ex - 6.0 * s, ey, exw + 12.0 * s, 24.0 * s), &mut qv, 10.0, 100.0, q_enabled) {
            actions.push(ImgAction::Quality(qv.round() as u8));
        }
        ey += 30.0 * s;
        let btn_w = (exw - 8.0 * s) / 2.0;
        if ui.button_icon(Rect::new(ex, ey, btn_w, 36.0 * s), Icon::Copy, "Copy", ButtonKind::Secondary, has_img) {
            actions.push(ImgAction::Copy);
        }
        if ui.button_icon(Rect::new(ex + btn_w + 8.0 * s, ey, btn_w, 36.0 * s), Icon::Save, "Save As…", ButtonKind::Primary, has_img) {
            actions.push(ImgAction::Save);
        }

        // Preview: the only surface on the canvas.
        let px = side_x + side_w + 28.0 * s;
        let preview = Rect::new(px, top, (cw - px - 28.0 * s).max(160.0 * s), (footer_y - top - 8.0 * s).max(160.0 * s));
        ui.c.fill_round(preview, 6.0 * s, theme.surface);
        ui.c.stroke_round(preview.inset(0.5), 5.5 * s, theme.border, 1.0);
        let view = preview.inset(18.0 * s);
        if let Some(img) = &st.image {
            if img_ready {
                let key = st.preview_key;
                let (ox, oy, sc) = imaging::fill_box(img, view.w, view.h);
                let dw = img.width() as f32 * sc;
                let dh = img.height() as f32 * sc;
                let dest = Rect::new(view.x + ox, view.y + oy, dw, dh);
                ui.c.fill_rect(dest.offset(3.0 * s, 4.0 * s), Color::new(0.0, 0.0, 0.0, 0.28));
                ui.c.draw_image(key, dest, None, 1.0, true);
                ui.c.stroke_rect(dest.inset(-0.5), theme.border, 1.0);
            }
        } else {
            let cx = preview.center().x;
            let cy = preview.center().y;
            draw_icon(ui.c, Icon::Image, Rect::new(cx - 20.0 * s, cy - 62.0 * s, 40.0 * s, 40.0 * s), theme.text_disabled, 1.0);
            ui.c.center_text("No image open", Rect::new(cx - 150.0 * s, cy - 14.0 * s, 300.0 * s, 26.0 * s), 15.0 * s, W_SEMIBOLD, theme.text_secondary);
            ui.c.center_text("PNG · JPEG · WebP · BMP · GIF · TIFF", Rect::new(cx - 180.0 * s, cy + 16.0 * s, 360.0 * s, 20.0 * s), 12.0 * s, W_REGULAR, theme.text_secondary);
        }

        // Footer: flat status line + open button.
        ui.divider(28.0 * s, cw - 28.0 * s, footer_y);
        let status = if let Some(e) = &st.error { e.clone() } else { st.status.clone() };
        let status_col = if st.error.is_some() { theme.warning } else { theme.text_secondary };
        let status_w = (cw - 28.0 * s - 152.0 * s - 16.0 * s - 28.0 * s).max(80.0 * s);
        ui.c.text(&status, Rect::new(28.0 * s, footer_y + 4.0 * s, status_w, 36.0 * s), 12.5 * s, W_REGULAR, status_col, TAlign::Left, TVAlign::Middle, false);
        if ui.button_icon(Rect::new(cw - 28.0 * s - 152.0 * s, footer_y + 7.0 * s, 152.0 * s, 32.0 * s), Icon::FolderOpen, "Open Image…", ButtonKind::Secondary, true) {
            actions.push(ImgAction::Open);
        }
        let _ = TAlign::Left;
        let _ = TVAlign::Middle;
        let _ = W_MEDIUM;
        let _ = Point::new(0.0, 0.0);
    }
    let acted = !actions.is_empty();
    for a in actions {
        st.apply_action(a);
    }
    acted
}

fn edit_text_field(st: &mut ImgState, ch: Option<char>, key: Option<u32>) {
    if let Some(c) = ch {
        st.on_char(c);
        return;
    }
    if let Some(k) = key {
        if k == 0x1B {
            st.focus = None;
            st.replace_on_type = false;
        }
    }
}

unsafe extern "system" fn img_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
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
                if ctrl && vk == b'O' as u32 {
                    st.open_dialog();
                } else if ctrl && vk == b'S' as u32 {
                    st.save_dialog();
                } else if ctrl && vk == b'C' as u32 {
                    st.apply_action(ImgAction::Copy);
                } else if vk == VK_RETURN.0 as u32 && st.focus.is_some() {
                    st.apply_resize();
                } else if vk == VK_ESCAPE.0 as u32 {
                    if st.focus.is_some() {
                        st.focus = None;
                        st.replace_on_type = false;
                    } else {
                        let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                } else if vk != VK_BACK.0 as u32 {
                    edit_text_field(st, None, Some(vk));
                }
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(st) = state(hwnd) {
                let ch = char::from_u32(wparam.0 as u32);
                if ch != Some('\u{16}') {
                    if let Some(c) = ch {
                        edit_text_field(st, Some(c), None);
                    }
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
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ImgState;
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
fn _cfg_hint(_: &Config) {}
