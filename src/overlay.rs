//! Fullscreen capture overlay: freeze-frame display, region/window/monitor
//! selection, inline annotation editor, contextual action bar, color picker
//! magnifier and screen ruler.

use crate::annotations::{self, AnnotKind, AnnotTool, Annotation, FilterKind, ShapeKind};
use crate::app;
use crate::capture::{self, CaptureFrame};
use crate::clipboard;
use crate::config::{Config, Tasks};
use crate::gfx::{Canvas, RenderError, Surface, TAlign, TVAlign, W_MEDIUM, W_REGULAR, W_SEMIBOLD};
use crate::icons::{draw_icon, Icon};
use crate::platform::*;
use crate::util::{Color, IntRect, Point, Rect};
use image::RgbaImage;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS_OVERLAY: &str = "RustSnipOverlay";

/// Milliseconds from the start of `show_overlay` to the first painted frame.
pub static LAST_ACTIVATION_MS_BITS: AtomicU64 = AtomicU64::new(0);
static HOTKEYS_SUPPRESSED: AtomicBool = AtomicBool::new(false);
static SNAPSHOT_DONE: AtomicBool = AtomicBool::new(false);

pub fn last_activation_ms() -> Option<f64> {
    let bits = LAST_ACTIVATION_MS_BITS.load(Ordering::Relaxed);
    if bits == 0 {
        None
    } else {
        Some(f64::from_bits(bits))
    }
}

/// Settings uses this while it listens for a new hotkey, so the overlay never
/// steals the key that the user is recording.
pub fn set_hotkeys_suppressed(v: bool) {
    HOTKEYS_SUPPRESSED.store(v, Ordering::SeqCst);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartMode {
    Region,
    Freeform,
    Multi,
    Window,
    Monitor,
    Fullscreen,
    Scrolling,
    RecordMp4,
    RecordGif,
    Ocr,
    QrScan,
    ColorPicker,
    Ruler,
    LastRegion,
}

#[derive(Clone, Debug)]
pub struct AutoRun {
    pub tasks: Tasks,
    pub upload_destination: String,
    pub label: String,
    pub notify: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToolMode {
    Region,
    Freeform,
    Multi,
    Window,
    Monitor,
    Fullscreen,
    Scrolling,
    RecordMp4,
    RecordGif,
    Ocr,
    QrScan,
    ColorPicker,
    Ruler,
}

impl ToolMode {
    fn from_start(m: StartMode) -> Self {
        match m {
            StartMode::Region | StartMode::LastRegion => ToolMode::Region,
            StartMode::Freeform => ToolMode::Freeform,
            StartMode::Multi => ToolMode::Multi,
            StartMode::Window => ToolMode::Window,
            StartMode::Monitor => ToolMode::Monitor,
            StartMode::Fullscreen => ToolMode::Fullscreen,
            StartMode::Scrolling => ToolMode::Scrolling,
            StartMode::RecordMp4 => ToolMode::RecordMp4,
            StartMode::RecordGif => ToolMode::RecordGif,
            StartMode::Ocr => ToolMode::Ocr,
            StartMode::QrScan => ToolMode::QrScan,
            StartMode::ColorPicker => ToolMode::ColorPicker,
            StartMode::Ruler => ToolMode::Ruler,
        }
    }

    fn icon(self) -> Icon {
        match self {
            ToolMode::Region => Icon::Region,
            ToolMode::Freeform => Icon::Freeform,
            ToolMode::Multi => Icon::MultiRegion,
            ToolMode::Window => Icon::Window,
            ToolMode::Monitor => Icon::Monitor,
            ToolMode::Fullscreen => Icon::Fullscreen,
            ToolMode::Scrolling => Icon::Scroll,
            ToolMode::RecordMp4 => Icon::Record,
            ToolMode::RecordGif => Icon::Gif,
            ToolMode::Ocr => Icon::Ocr,
            ToolMode::QrScan => Icon::Qr,
            ToolMode::ColorPicker => Icon::ColorPicker,
            ToolMode::Ruler => Icon::Ruler,
        }
    }

    fn allows_annotations(self) -> bool {
        matches!(
            self,
            ToolMode::Region | ToolMode::Freeform | ToolMode::Window | ToolMode::Monitor | ToolMode::Fullscreen
        )
    }

    fn is_utility(self) -> bool {
        matches!(self, ToolMode::ColorPicker | ToolMode::Ruler)
    }

    fn is_record(self) -> bool {
        matches!(self, ToolMode::RecordMp4 | ToolMode::RecordGif)
    }

    /// Cursor shown while picking the target. Window and monitor picking click
    /// on a whole window, so they keep the plain arrow; region-style picks use
    /// the thin capture crosshair.
    fn selecting_cursor(self) -> CursorKind {
        match self {
            ToolMode::Window | ToolMode::Monitor => CursorKind::Arrow,
            _ => CursorKind::Crosshair,
        }
    }

    fn source_label(self) -> &'static str {
        match self {
            ToolMode::Region => "region",
            ToolMode::Freeform => "freeform",
            ToolMode::Multi => "multi-region",
            ToolMode::Window => "window",
            ToolMode::Monitor => "monitor",
            ToolMode::Fullscreen => "fullscreen",
            ToolMode::Scrolling => "scrolling",
            ToolMode::RecordMp4 => "recording",
            ToolMode::RecordGif => "recording",
            ToolMode::Ocr => "ocr",
            ToolMode::QrScan => "qr",
            ToolMode::ColorPicker => "color",
            ToolMode::Ruler => "ruler",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Selecting,
    Selected,
    Utility,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TopAction {
    Mode(ToolMode),
    History,
    Settings,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CtxAction {
    Tool(AnnotTool),
    Undo,
    Redo,
    Copy,
    Save,
    Pin,
    Ocr,
    Qr,
    Upload,
    RunAuto,
    Close,
}

/// Target flavor while the overlay is in a record mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RecordPick {
    Window,
    Screen,
    Region,
}

/// Entries of the Record dropdown menu hung from the top-bar Record button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RecordMenuItem {
    Window,
    Screen,
    Region,
    DefaultRegion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Top(TopAction),
    Ctx(CtxAction),
    Swatch(u8),
    Width(u8),
    RecordItem(RecordMenuItem),
}

#[derive(Clone, Debug)]
struct BarItem {
    rect: Rect,
    hit: Hit,
    sep_after: bool,
}

struct RecordMenuRow {
    rect: Rect,
    item: RecordMenuItem,
    icon: Icon,
    title: &'static str,
    sub: String,
}

struct RecordMenuLayout {
    rect: Rect,
    header: Rect,
    gif: bool,
    rows: Vec<RecordMenuRow>,
}

#[derive(Default)]
struct BarLayout {
    top: Option<Rect>,
    top_items: Vec<BarItem>,
    main: Option<Rect>,
    main_items: Vec<BarItem>,
    options: Option<Rect>,
    option_items: Vec<BarItem>,
    option_label: Option<(Rect, &'static str)>,
    multi_label: Option<(Rect, String)>,
    record_menu: Option<RecordMenuLayout>,
}

#[derive(Clone, Debug)]
enum Drag {
    None,
    RectSelect { start: Point, current: Point },
    Lasso { points: Vec<Point> },
}

#[derive(Clone, Debug)]
enum DrawKind {
    Shape { tool: ShapeKind, a: Point, b: Point },
    Pen { points: Vec<Point>, highlighter: bool },
    Filter { kind: FilterKind, a: Point, b: Point },
}

#[derive(Clone, Debug)]
struct Drawing {
    kind: DrawKind,
    color: Color,
    width: f32,
    level: u8,
    strength: u32,
}

impl Drawing {
    fn to_annotation(&self) -> Option<Annotation> {
        match &self.kind {
            DrawKind::Shape { tool, a, b } => {
                if (b.x - a.x).abs() < 2.0 && (b.y - a.y).abs() < 2.0 {
                    return None;
                }
                Some(Annotation {
                    kind: AnnotKind::Shape { tool: *tool, a: *a, b: *b },
                    color: self.color,
                    width: self.width,
                })
            }
            DrawKind::Pen { points, highlighter } => {
                if points.is_empty() {
                    return None;
                }
                Some(Annotation {
                    kind: AnnotKind::Pen { points: points.clone(), highlighter: *highlighter },
                    color: self.color,
                    width: self.width,
                })
            }
            DrawKind::Filter { kind, a, b } => {
                let rect = Rect::from_points(*a, *b);
                if rect.w < 3.0 || rect.h < 3.0 {
                    return None;
                }
                Some(Annotation {
                    kind: AnnotKind::Filter { kind: *kind, rect, strength: self.strength },
                    color: Color::hex(0x000000, 1.0),
                    width: 0.0,
                })
            }
        }
    }
}

#[derive(Clone, Debug)]
struct TextEdit {
    pos: Point,
    text: String,
    color: Color,
    size: f32,
}

#[derive(Clone, Copy, Debug)]
struct ResizeDrag {
    handle: usize,
    orig: IntRect,
    start: Point,
}

#[derive(Clone, Debug)]
enum AfterClose {
    Recording { target: crate::recording::RecordTarget, gif: bool },
    Scrolling { rect: IntRect, tasks: Option<Tasks>, dest: String },
    History,
    Settings,
}

const HANDLE_NW: usize = 0;
const HANDLE_N: usize = 1;
const HANDLE_NE: usize = 2;
const HANDLE_E: usize = 3;
const HANDLE_SE: usize = 4;
const HANDLE_S: usize = 5;
const HANDLE_SW: usize = 6;
const HANDLE_W: usize = 7;

const FILTER_KEY_BASE: u64 = 0x4000_0000;

struct OverlayState {
    hwnd: HWND,
    surface: Surface,
    frame: CaptureFrame,
    vs: IntRect,
    mode: ToolMode,
    stage: Stage,
    auto: Option<AutoRun>,
    open_scale: f32,
    dim: f32,
    hints: bool,
    magnifier: bool,
    top_mon: IntRect,
    cursor: Point,
    cursor_kind: CursorKind,
    mouse_in: bool,
    selection: Option<IntRect>,
    sel_scale_val: f32,
    freeform: Option<Vec<Point>>,
    multi: Vec<IntRect>,
    drag: Drag,
    tool: AnnotTool,
    color: Color,
    width_level: u8,
    annotations: Vec<Annotation>,
    redo: Vec<Annotation>,
    filters_dirty: bool,
    filter_patches: Vec<(usize, RgbaImage)>,
    filter_rev: u64,
    filter_drawn_keys: Vec<u64>,
    text_edit: Option<TextEdit>,
    drawing: Option<Drawing>,
    resize: Option<ResizeDrag>,
    pressed: Option<Hit>,
    hover_window: Option<WindowInfo>,
    hover_monitor: Option<MonitorInfo>,
    ruler_start: Option<Point>,
    ruler_end: Option<Point>,
    ruler_dragging: bool,
    color_history: Vec<Color>,
    after_close: Option<AfterClose>,
    /// Open Record dropdown: Some(true) for GIF, Some(false) for MP4.
    record_menu: Option<bool>,
    /// Target flavor while in a record mode.
    record_pick: RecordPick,
    /// Last recorded region (virtual-screen coords) for the Default region item.
    record_default: Option<IntRect>,
}

// ---- palette / style -------------------------------------------------------

fn accent() -> Color {
    Color::hex(0xEE8A52, 1.0)
}

fn on_accent() -> Color {
    Color::hex(0x1C0E06, 1.0)
}

fn bar_bg() -> Color {
    Color::hex(0x121216, 0.97)
}

fn icon_fg() -> Color {
    Color::hex(0xFAFAFA, 1.0)
}

fn icon_disabled() -> Color {
    Color::new(1.0, 1.0, 1.0, 0.30)
}

fn hover_fill() -> Color {
    Color::new(1.0, 1.0, 1.0, 0.09)
}

fn press_fill() -> Color {
    Color::new(1.0, 1.0, 1.0, 0.16)
}

fn active_fill() -> Color {
    Color::new(1.0, 1.0, 1.0, 0.13)
}

fn border_soft() -> Color {
    Color::new(1.0, 1.0, 1.0, 0.12)
}

fn panel_bg() -> Color {
    Color::hex(0x15151A, 0.98)
}

fn parse_annot_color(name: &str) -> Color {
    for (n, rgb) in annotations::PALETTE {
        if n.eq_ignore_ascii_case(name) {
            return Color::hex(rgb, 1.0);
        }
    }
    Color::from_hex_str(name, annotations::palette_color("Red"))
}

fn update_config(f: impl FnOnce(&mut Config)) {
    let (cfg, paths) = {
        let mut sh = app::lock_shared();
        f(&mut sh.cfg);
        (sh.cfg.clone(), sh.paths.clone())
    };
    let _ = cfg.save(&paths.config_file);
}

// ---- geometry helpers ------------------------------------------------------

fn view_rect(vs: IntRect) -> IntRect {
    IntRect::new(0, 0, vs.w.max(1), vs.h.max(1))
}

fn points_to_irect(a: Point, b: Point) -> IntRect {
    let l = a.x.min(b.x).round() as i32;
    let t = a.y.min(b.y).round() as i32;
    let r = a.x.max(b.x).round() as i32;
    let bb = a.y.max(b.y).round() as i32;
    IntRect::from_ltrb(l, t, r, bb)
}

fn union_rects(list: &[IntRect]) -> Option<IntRect> {
    let first = list.first()?;
    let mut l = first.x;
    let mut t = first.y;
    let mut r = first.right();
    let mut b = first.bottom();
    for q in &list[1..] {
        l = l.min(q.x);
        t = t.min(q.y);
        r = r.max(q.right());
        b = b.max(q.bottom());
    }
    Some(IntRect::from_ltrb(l, t, r, b))
}

fn handle_points(r: IntRect) -> [Point; 8] {
    let l = r.x as f32;
    let t = r.y as f32;
    let rr = r.right() as f32;
    let b = r.bottom() as f32;
    let cx = (l + rr) * 0.5;
    let cy = (t + b) * 0.5;
    [
        Point::new(l, t),
        Point::new(cx, t),
        Point::new(rr, t),
        Point::new(rr, cy),
        Point::new(rr, b),
        Point::new(cx, b),
        Point::new(l, b),
        Point::new(l, cy),
    ]
}

fn handle_cursor(i: usize) -> CursorKind {
    match i {
        HANDLE_NW | HANDLE_SE => CursorKind::SizeNWSE,
        HANDLE_NE | HANDLE_SW => CursorKind::SizeNESW,
        HANDLE_N | HANDLE_S => CursorKind::SizeNS,
        _ => CursorKind::SizeWE,
    }
}

fn next_step_number(anns: &[Annotation]) -> u32 {
    anns.iter()
        .filter_map(|a| match a.kind {
            AnnotKind::Step { n, .. } => Some(n),
            _ => None,
        })
        .max()
        .unwrap_or(0)
        + 1
}

// ---- public entry ----------------------------------------------------------

pub fn register(icon: HICON) {
    unsafe {
        let class_w = crate::util::wide(CLASS_OVERLAY);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(overlay_proc),
            hInstance: hinstance(),
            hIcon: icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    }
}

pub fn show_overlay(mode: StartMode, auto: Option<AutoRun>) {
    let t0 = std::time::Instant::now();
    // Developer snapshots never touch a live overlay window.
    let snapshot_mode = std::env::var_os("RUSTSNIP_SNAPSHOT_DIR").is_some();
    if !snapshot_mode {
        unsafe {
            let class_w = crate::util::wide(CLASS_OVERLAY);
            if let Ok(existing) = FindWindowW(PCWSTR(class_w.as_ptr()), PCWSTR::null()) {
                if !existing.0.is_null() {
                    force_foreground(existing.0 as isize);
                    return;
                }
            }
        }
    }
    if app::lock_shared().recording_active {
        crate::toast::show(
            "Recording in progress",
            "Stop the current recording before starting another capture.",
            crate::toast::ToastKind::Warning,
        );
        return;
    }
    let frame = if std::env::var_os("RUSTSNIP_SNAPSHOT_DIR").is_some() {
        snapshot_frame(virtual_screen())
    } else {
        match capture::capture_screen() {
            Ok(f) => f,
            Err(e) => {
                crate::toast::show("Capture failed", &e, crate::toast::ToastKind::Error);
                return;
            }
        }
    };
    let vs = frame.rect;
    if vs.w < 2 || vs.h < 2 {
        crate::toast::show("Capture failed", "The virtual screen has no usable area.", crate::toast::ToastKind::Error);
        return;
    }
    let (cx, cy) = cursor_pos();
    let open_scale = scale_for_point(cx, cy).clamp(1.0, 4.0);
    let mon = monitor_from_point(cx, cy).unwrap_or_else(primary_monitor);
    let top_mon = mon.rect;
    let cfg = app::cfg();
    let color = parse_annot_color(&cfg.annot_color);
    let color_history: Vec<Color> = cfg
        .recent_colors
        .iter()
        .filter_map(|s| {
            let s = s.trim();
            if s.starts_with('#') && (s.len() == 7 || s.len() == 9) {
                Some(Color::from_hex_str(s, Color::hex(0, 1.0)))
            } else {
                None
            }
        })
        .take(8)
        .collect();
    let tm = ToolMode::from_start(mode);
    let local_cursor = Point::new(
        ((cx - vs.x) as f32).clamp(0.0, (vs.w - 1) as f32),
        ((cy - vs.y) as f32).clamp(0.0, (vs.h - 1) as f32),
    );
    let stage = if tm.is_utility() { Stage::Utility } else { Stage::Selecting };
    let hover_window = if tm == ToolMode::Window { window_at_point(cx, cy) } else { None };
    let hover_monitor = if tm == ToolMode::Monitor { Some(mon.clone()) } else { None };
    // A record start opens the bar with its Record dropdown already down.
    let record_menu = if tm.is_record() { Some(tm == ToolMode::RecordGif) } else { None };
    let record_default = cfg.last_region.and_then(|r| {
        let r = r.intersect(&vs);
        if r.w >= 16 && r.h >= 16 {
            Some(r)
        } else {
            None
        }
    });
    let mut st = Box::new(OverlayState {
        hwnd: null_hwnd(),
        surface: Surface::new(null_hwnd()),
        frame,
        vs,
        mode: tm,
        stage,
        auto,
        open_scale,
        dim: cfg.overlay_dim.clamp(0.0, 0.9),
        hints: cfg.overlay_hints,
        magnifier: cfg.overlay_magnifier,
        top_mon,
        cursor: local_cursor,
        cursor_kind: if tm.is_utility() { CursorKind::Crosshair } else { tm.selecting_cursor() },
        mouse_in: true,
        selection: None,
        sel_scale_val: open_scale,
        freeform: None,
        multi: Vec::new(),
        drag: Drag::None,
        tool: AnnotTool::Pointer,
        color,
        width_level: cfg.annot_width.min(2),
        annotations: Vec::new(),
        redo: Vec::new(),
        filters_dirty: false,
        filter_patches: Vec::new(),
        filter_rev: 0,
        filter_drawn_keys: Vec::new(),
        text_edit: None,
        drawing: None,
        resize: None,
        pressed: None,
        hover_window,
        hover_monitor,
        ruler_start: None,
        ruler_end: None,
        ruler_dragging: false,
        color_history,
        after_close: None,
        record_menu,
        record_pick: RecordPick::Region,
        record_default,
    });
    if tm == ToolMode::Fullscreen {
        let full = view_rect(vs);
        st.selection = Some(full);
        st.sel_scale_val = open_scale;
        st.stage = Stage::Selected;
        st.drag = Drag::None;
    }
    let raw = Box::into_raw(st);
    let class_w = crate::util::wide(CLASS_OVERLAY);
    let title_w = crate::util::wide("RustSnip");
    let created = unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_POPUP | WS_CLIPCHILDREN,
            vs.x,
            vs.y,
            vs.w,
            vs.h,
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
            crate::toast::show("Overlay failed", &format!("Could not create the capture overlay: {e}"), crate::toast::ToastKind::Error);
            return;
        }
    };
    unsafe {
        if let Some(s) = state(hwnd) {
            s.hwnd = hwnd;
            s.surface.set_hwnd(hwnd);
        }
        if snapshot_mode {
            // Render the states offscreen and close, without showing the overlay.
            app::lock_shared().overlay_active = true;
            if let Some(s) = state(hwnd) {
                if !SNAPSHOT_DONE.swap(true, Ordering::SeqCst) {
                    snapshot_overlay_states(s);
                }
            }
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            return;
        }
        app::lock_shared().overlay_active = true;
        let _ = ShowWindow(hwnd, SW_SHOW);
        // Paint the first frame right away, before the foreground handshake.
        let _ = UpdateWindow(hwnd);
        force_foreground(hwnd.0 as isize);
        let _ = SetFocus(hwnd);
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    LAST_ACTIVATION_MS_BITS.store(ms.to_bits(), Ordering::Relaxed);
}

// ---- state access and window proc -----------------------------------------

fn state(hwnd: HWND) -> Option<&'static mut OverlayState> {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayState;
        if ptr.is_null() {
            None
        } else {
            Some(&mut *ptr)
        }
    }
}

fn lparam_point(lparam: LPARAM) -> Point {
    let x = (lparam.0 & 0xFFFF) as u16 as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as u16 as i16 as f32;
    Point::new(x, y)
}

fn run_after_close(a: AfterClose) {
    match a {
        AfterClose::Recording { target, gif } => crate::recording::start_recording(target, gif),
        AfterClose::Scrolling { rect, tasks, dest } => crate::scrolling::start_scrolling_with(rect, tasks, dest),
        AfterClose::History => crate::history::open_history(),
        AfterClose::Settings => crate::settings::open_settings(),
    }
}

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        return LRESULT(1);
    }
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let vs_size = state(hwnd).map(|s| (s.vs.w.max(1) as u32, s.vs.h.max(1) as u32)).unwrap_or((0, 0));
            if vs_size.0 > 0 && vs_size.1 > 0 {
                if let Some(st) = state(hwnd) {
                    if std::env::var_os("RUSTSNIP_SNAPSHOT_DIR").is_some() {
                        if !SNAPSHOT_DONE.swap(true, Ordering::SeqCst) {
                            snapshot_overlay_states(st);
                        }
                        let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                        let _ = EndPaint(hwnd, &ps);
                        return LRESULT(0);
                    }
                    let (w, h) = vs_size;
                    let mut surf = std::mem::replace(&mut st.surface, Surface::new(hwnd));
                    let res = surf.render(w, h, |c| render(c, st));
                    st.surface = surf;
                    if matches!(res, Err(RenderError::Recreate)) {
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let p = lparam_point(lparam);
            if let Some(st) = state(hwnd) {
                st.on_mouse_move(p);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let _ = SetFocus(hwnd);
            SetCapture(hwnd);
            let p = lparam_point(lparam);
            let mut close = false;
            if let Some(st) = state(hwnd) {
                close = st.on_lbutton_down(p);
            }
            if close {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let _ = SetFocus(hwnd);
            SetCapture(hwnd);
            let p = lparam_point(lparam);
            let mut close = false;
            if let Some(st) = state(hwnd) {
                close = st.on_double_click(p);
            }
            if close {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            let p = lparam_point(lparam);
            let mut close = false;
            if let Some(st) = state(hwnd) {
                close = st.on_lbutton_up(p);
            }
            if close {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_RBUTTONDOWN => {
            SetCapture(hwnd);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let _ = ReleaseCapture();
            let p = lparam_point(lparam);
            let mut close = false;
            if let Some(st) = state(hwnd) {
                close = st.on_rbutton_up(p);
            }
            if close {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => LRESULT(0),
        WM_SETCURSOR => {
            if (lparam.0 & 0xFFFF) == 1 {
                if let Some(st) = state(hwnd) {
                    apply_cursor(st.cursor_kind);
                    return LRESULT(1);
                }
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_KEYDOWN => {
            let mut close = false;
            if let Some(st) = state(hwnd) {
                close = st.on_keydown(wparam.0 as u32);
            }
            if close {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(st) = state(hwnd) {
                st.on_char(wparam.0 as u32);
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayState;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            if !ptr.is_null() {
                let mut st = Box::from_raw(ptr);
                let after = st.after_close.take();
                st.surface.clear_images();
                drop(st);
                {
                    let mut sh = app::lock_shared();
                    sh.overlay_active = false;
                }
                crate::app::on_ui_window_destroyed(hwnd.0 as isize);
                if let Some(a) = after {
                    run_after_close(a);
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ---- input handling --------------------------------------------------------

impl OverlayState {
    fn virtual_point(&self, local: Point) -> Point {
        Point::new(local.x + self.vs.x as f32, local.y + self.vs.y as f32)
    }

    fn virtual_rect(&self, r: IntRect) -> IntRect {
        IntRect::new(r.x + self.vs.x, r.y + self.vs.y, r.w, r.h)
    }

    fn local_rect_from_virtual(&self, r: IntRect) -> IntRect {
        IntRect::new(r.x - self.vs.x, r.y - self.vs.y, r.w, r.h)
    }

    fn clamp_cursor(&self, p: Point) -> Point {
        Point::new(
            p.x.clamp(0.0, (self.vs.w - 1).max(0) as f32),
            p.y.clamp(0.0, (self.vs.h - 1).max(0) as f32),
        )
    }

    fn edge_point(&self, p: Point) -> Point {
        let x = if p.x >= (self.vs.w - 1) as f32 { self.vs.w as f32 } else { p.x.max(0.0) };
        let y = if p.y >= (self.vs.h - 1) as f32 { self.vs.h as f32 } else { p.y.max(0.0) };
        Point::new(x, y)
    }

    fn local_from_screen(&self, sx: i32, sy: i32) -> IntRect {
        IntRect::new(sx - self.vs.x, sy - self.vs.y, 0, 0)
    }

    fn sel_scale(&self) -> f32 {
        self.sel_scale_val
    }

    fn union_multi(&self) -> Option<IntRect> {
        union_rects(&self.multi)
    }

    fn text_limit_reached(&self) -> bool {
        self.text_edit.as_ref().map(|t| t.text.chars().count() >= 240).unwrap_or(false)
    }

    fn picking_window(&self) -> bool {
        self.mode == ToolMode::Window || (self.mode.is_record() && self.record_pick == RecordPick::Window)
    }

    fn picking_monitor(&self) -> bool {
        self.mode == ToolMode::Monitor || (self.mode.is_record() && self.record_pick == RecordPick::Screen)
    }

    fn current_hint(&self) -> &'static str {
        if self.stage == Stage::Selecting && self.record_menu.is_some() {
            return "Choose what to record  ·  Esc";
        }
        if self.stage == Stage::Selecting && self.mode.is_record() {
            return match self.record_pick {
                RecordPick::Window => "Click a window to record  ·  Esc",
                RecordPick::Screen => "Click a screen to record  ·  Esc",
                RecordPick::Region => "Drag to select the area to record  ·  Esc",
            };
        }
        hint_for_mode(self.mode)
    }

    fn refresh_hover(&mut self) {
        if self.stage == Stage::Selecting && self.picking_window() {
            let vp = self.virtual_point(self.cursor);
            self.hover_window = window_at_point(vp.x.round() as i32, vp.y.round() as i32);
        } else if self.stage == Stage::Selecting && self.picking_monitor() {
            let vp = self.virtual_point(self.cursor);
            self.hover_monitor = monitor_from_point(vp.x.round() as i32, vp.y.round() as i32);
        }
    }

    fn refresh_cursor_kind(&mut self) {
        let layout = self.layout();
        if hit_at(&layout, self.cursor).is_some() {
            self.cursor_kind = CursorKind::Arrow;
            return;
        }
        if self.mode.is_utility() {
            self.cursor_kind = CursorKind::Crosshair;
            return;
        }
        if self.stage == Stage::Selecting {
            self.cursor_kind = if self.picking_window() || self.picking_monitor() {
                CursorKind::Arrow
            } else {
                self.mode.selecting_cursor()
            };
            return;
        }
        if self.drawing.is_some() {
            self.cursor_kind = CursorKind::Crosshair;
            return;
        }
        if let Some(rs) = self.resize {
            self.cursor_kind = handle_cursor(rs.handle);
            return;
        }
        if let Some(sel) = self.selection {
            let single = self.multi.is_empty();
            let allow = self.mode.allows_annotations() && single;
            if allow && self.tool == AnnotTool::Pointer && self.freeform.is_none() {
                if let Some(hi) = self.hit_handle(self.cursor, sel) {
                    self.cursor_kind = handle_cursor(hi);
                    return;
                }
            }
            if allow
                && self.tool.is_draw()
                && sel.contains(self.cursor.x.round() as i32, self.cursor.y.round() as i32)
            {
                self.cursor_kind = CursorKind::Crosshair;
                return;
            }
        }
        self.cursor_kind = CursorKind::Arrow;
    }

    fn hit_handle(&self, p: Point, sel: IntRect) -> Option<usize> {
        let s = self.sel_scale();
        let radius = 7.5 * s;
        let pts = handle_points(sel);
        for (i, hp) in pts.iter().enumerate() {
            let dx = p.x - hp.x;
            let dy = p.y - hp.y;
            if dx * dx + dy * dy <= radius * radius {
                return Some(i);
            }
        }
        None
    }

    fn set_cursor_from_event(&mut self, p: Point) {
        self.cursor = self.clamp_cursor(p);
        self.mouse_in = true;
    }

    unsafe fn on_mouse_move(&mut self, p: Point) {
        self.set_cursor_from_event(p);

        if self.mode == ToolMode::ColorPicker && self.stage == Stage::Utility {
            self.cursor_kind = CursorKind::Crosshair;
            let _ = InvalidateRect(self.hwnd, None, false);
            return;
        }
        if self.mode == ToolMode::Ruler && self.stage == Stage::Utility {
            if self.ruler_dragging {
                if let Some(a) = self.ruler_start {
                    let mut b = self.edge_point(self.cursor);
                    let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                    if shift {
                        let dx = (b.x - a.x).abs();
                        let dy = (b.y - a.y).abs();
                        if dx >= dy {
                            b.y = a.y;
                        } else {
                            b.x = a.x;
                        }
                    }
                    self.ruler_end = Some(b);
                }
            }
            self.refresh_cursor_kind();
            let _ = InvalidateRect(self.hwnd, None, false);
            return;
        }
        if self.stage == Stage::Selecting {
            let ep_now = self.edge_point(self.cursor);
            match &mut self.drag {
                Drag::RectSelect { current, .. } => {
                    *current = ep_now;
                }
                Drag::Lasso { points } => {
                    let ep = ep_now;
                    if let Some(last) = points.last() {
                        let dx = ep.x - last.x;
                        let dy = ep.y - last.y;
                        if dx * dx + dy * dy >= 6.25 {
                            points.push(ep);
                        }
                    }
                }
                Drag::None => {}
            }
            self.refresh_hover();
        } else if self.stage == Stage::Selected {
            if self.resize.is_some() {
                self.apply_resize();
            } else if let Some(sel) = self.selection {
                let local = self.clamp_sel_local(self.cursor, sel);
                if let Some(draw) = &mut self.drawing {
                    match &mut draw.kind {
                        DrawKind::Shape { b, .. } => *b = local,
                        DrawKind::Pen { points, .. } => {
                            if let Some(last) = points.last() {
                                let dx = local.x - last.x;
                                let dy = local.y - last.y;
                                if dx * dx + dy * dy >= 6.25 {
                                    points.push(local);
                                }
                            }
                        }
                        DrawKind::Filter { b, .. } => *b = local,
                    }
                }
            }
        }
        self.refresh_cursor_kind();
        let _ = InvalidateRect(self.hwnd, None, false);
    }

    fn clamp_sel_local(&self, p: Point, sel: IntRect) -> Point {
        Point::new(
            (p.x - sel.x as f32).clamp(0.0, sel.w.max(1) as f32),
            (p.y - sel.y as f32).clamp(0.0, sel.h.max(1) as f32),
        )
    }

    fn apply_resize(&mut self) {
        let Some(rs) = self.resize else { return };
        let Some(cur) = self.selection else { return };
        let dx = (self.cursor.x - rs.start.x).round() as i32;
        let dy = (self.cursor.y - rs.start.y).round() as i32;
        let o = rs.orig;
        let vs = view_rect(self.vs);
        let mut l = o.x;
        let mut t = o.y;
        let mut r = o.right();
        let mut b = o.bottom();
        let moving_w = matches!(rs.handle, HANDLE_NW | HANDLE_SW | HANDLE_W);
        let moving_e = matches!(rs.handle, HANDLE_NE | HANDLE_E | HANDLE_SE);
        let moving_n = matches!(rs.handle, HANDLE_NW | HANDLE_N | HANDLE_NE);
        let moving_s = matches!(rs.handle, HANDLE_SW | HANDLE_S | HANDLE_SE);
        if moving_w {
            l = (o.x + dx).clamp(vs.x, vs.right() - 8);
        }
        if moving_e {
            r = (o.right() + dx).clamp(vs.x + 8, vs.right());
        }
        if moving_n {
            t = (o.y + dy).clamp(vs.y, vs.bottom() - 8);
        }
        if moving_s {
            b = (o.bottom() + dy).clamp(vs.y + 8, vs.bottom());
        }
        if r - l < 8 {
            if moving_w {
                l = r - 8;
            } else {
                r = l + 8;
            }
        }
        if b - t < 8 {
            if moving_n {
                t = b - 8;
            } else {
                b = t + 8;
            }
        }
        let new = IntRect::from_ltrb(l, t, r, b);
        let shift_x = cur.x - new.x;
        let shift_y = cur.y - new.y;
        if shift_x != 0 || shift_y != 0 {
            self.shift_annotations(shift_x, shift_y);
        }
        self.selection = Some(new);
        self.filters_dirty = true;
    }

    fn shift_annotations(&mut self, dx: i32, dy: i32) {
        let (fx, fy) = (dx as f32, dy as f32);
        for ann in &mut self.annotations {
            match &mut ann.kind {
                AnnotKind::Shape { a, b, .. } => {
                    a.x += fx;
                    a.y += fy;
                    b.x += fx;
                    b.y += fy;
                }
                AnnotKind::Pen { points, .. } => {
                    for p in points.iter_mut() {
                        p.x += fx;
                        p.y += fy;
                    }
                }
                AnnotKind::Text { pos, .. } => {
                    pos.x += fx;
                    pos.y += fy;
                }
                AnnotKind::Step { center, .. } => {
                    center.x += fx;
                    center.y += fy;
                }
                AnnotKind::Filter { rect, .. } => {
                    rect.x += fx;
                    rect.y += fy;
                }
            }
        }
    }

    /// Double-click in the selecting stage: grab the window under the cursor
    /// (or the monitor when the desktop is hit). Fast path for region capture.
    unsafe fn on_double_click(&mut self, p: Point) -> bool {
        self.set_cursor_from_event(p);
        if self.stage != Stage::Selecting {
            return false;
        }
        if !matches!(self.mode, ToolMode::Region | ToolMode::Freeform | ToolMode::Multi) {
            return false;
        }
        let layout = self.layout();
        if hit_at(&layout, self.cursor).is_some() {
            return false;
        }
        let vp = self.virtual_point(self.cursor);
        let view = view_rect(self.vs);
        let (vx, vy) = (vp.x.round() as i32, vp.y.round() as i32);
        let mut target: Option<IntRect> = None;
        if let Some(w) = window_at_point(vx, vy) {
            let r = self.local_rect_from_virtual(w.rect).intersect(&view);
            if r.w >= 8 && r.h >= 8 {
                target = Some(r);
            }
        }
        if target.is_none() {
            if let Some(m) = monitor_from_point(vx, vy) {
                let r = self.local_rect_from_virtual(m.rect).intersect(&view);
                if r.w >= 8 && r.h >= 8 {
                    target = Some(r);
                }
            }
        }
        let Some(r) = target else { return false };
        self.drag = Drag::None;
        self.pressed = None;
        self.finalize_single_selection(r, None)
    }

    unsafe fn on_lbutton_down(&mut self, p: Point) -> bool {
        self.set_cursor_from_event(p);
        let layout = self.layout();
        if let Some(hit) = hit_at(&layout, self.cursor) {
            self.pressed = Some(hit);
            self.refresh_cursor_kind();
            let _ = InvalidateRect(self.hwnd, None, false);
            return false;
        }
        self.pressed = None;

        if self.stage == Stage::Utility {
            if self.mode == ToolMode::ColorPicker {
                return self.copy_color_now();
            }
            if self.mode == ToolMode::Ruler {
                let a = self.edge_point(self.cursor);
                self.ruler_start = Some(a);
                self.ruler_end = Some(a);
                self.ruler_dragging = true;
                let _ = InvalidateRect(self.hwnd, None, false);
            }
            return false;
        }

        if self.stage == Stage::Selecting {
            if self.record_menu.is_some() {
                // A click outside the dropdown closes it and does nothing else.
                self.record_menu = None;
                self.refresh_cursor_kind();
                let _ = InvalidateRect(self.hwnd, None, false);
                return false;
            }
            if self.mode.is_record() && self.record_pick != RecordPick::Region {
                let gif = self.mode == ToolMode::RecordGif;
                let vp = self.virtual_point(self.cursor);
                let (sx, sy) = (vp.x.round() as i32, vp.y.round() as i32);
                if self.record_pick == RecordPick::Window {
                    if let Some(w) = window_at_point(sx, sy) {
                        if w.rect.w >= 16 && w.rect.h >= 16 {
                            self.after_close = Some(AfterClose::Recording {
                                target: crate::recording::RecordTarget::window(w.hwnd, w.rect),
                                gif,
                            });
                            return true;
                        }
                    }
                } else if let Some(m) = monitor_from_point(sx, sy) {
                    self.after_close = Some(AfterClose::Recording {
                        target: crate::recording::RecordTarget::screen(m.rect),
                        gif,
                    });
                    return true;
                }
                return false;
            }
            match self.mode {
                ToolMode::Window => {
                    let vp = self.virtual_point(self.cursor);
                    if let Some(w) = window_at_point(vp.x.round() as i32, vp.y.round() as i32) {
                        let r = self.local_rect_from_virtual(w.rect);
                        let clipped = r.intersect(&view_rect(self.vs));
                        if clipped.w >= 4 && clipped.h >= 4 {
                            return self.finalize_single_selection(clipped, None);
                        }
                    }
                }
                ToolMode::Monitor => {
                    let vp = self.virtual_point(self.cursor);
                    if let Some(m) = monitor_from_point(vp.x.round() as i32, vp.y.round() as i32) {
                        let r = self.local_rect_from_virtual(m.rect).intersect(&view_rect(self.vs));
                        if r.w >= 4 && r.h >= 4 {
                            return self.finalize_single_selection(r, None);
                        }
                    }
                }
                ToolMode::Freeform => {
                    self.drag = Drag::Lasso { points: vec![self.edge_point(self.cursor)] };
                }
                _ => {
                    let a = self.edge_point(self.cursor);
                    self.drag = Drag::RectSelect { start: a, current: a };
                }
            }
            let _ = InvalidateRect(self.hwnd, None, false);
            return false;
        }

        // Selected stage
        if self.text_edit.is_some() {
            self.commit_text();
            let _ = InvalidateRect(self.hwnd, None, false);
            return false;
        }
        if self.mode == ToolMode::Multi {
            let a = self.edge_point(self.cursor);
            self.drag = Drag::RectSelect { start: a, current: a };
            let _ = InvalidateRect(self.hwnd, None, false);
            return false;
        }
        let Some(sel) = self.selection else { return false };
        let allow = self.mode.allows_annotations();
        if self.tool == AnnotTool::Pointer {
            if allow && self.freeform.is_none() {
                if let Some(hi) = self.hit_handle(self.cursor, sel) {
                    self.resize = Some(ResizeDrag { handle: hi, orig: sel, start: self.cursor });
                    self.refresh_cursor_kind();
                    return false;
                }
            }
            // Do not throw away finished annotations on a stray click outside.
            if !sel.contains(self.cursor.x.round() as i32, self.cursor.y.round() as i32) && self.annotations.is_empty() {
                self.cancel_selection();
                let _ = InvalidateRect(self.hwnd, None, false);
            }
            return false;
        }
        // Drawing tool
        if !allow || !sel.contains(self.cursor.x.round() as i32, self.cursor.y.round() as i32) {
            if self.annotations.is_empty() {
                self.cancel_selection();
                let _ = InvalidateRect(self.hwnd, None, false);
            }
            return false;
        }
        let s = self.sel_scale();
        let local = self.clamp_sel_local(self.cursor, sel);
        self.redo.clear();
        match self.tool {
            AnnotTool::Text => {
                self.text_edit = Some(TextEdit {
                    pos: local,
                    text: String::new(),
                    color: self.color,
                    size: annotations::text_size(self.width_level, s),
                });
            }
            AnnotTool::Step => {
                let n = next_step_number(&self.annotations);
                let radius = annotations::step_radius(self.width_level, s);
                self.annotations.push(Annotation {
                    kind: AnnotKind::Step { center: local, radius, n },
                    color: self.color,
                    width: 0.0,
                });
            }
            AnnotTool::Pen | AnnotTool::Highlighter => {
                let highlighter = self.tool == AnnotTool::Highlighter;
                let width = if highlighter {
                    annotations::highlighter_width(self.width_level, s)
                } else {
                    annotations::stroke_width(self.width_level, s)
                };
                self.drawing = Some(Drawing {
                    kind: DrawKind::Pen { points: vec![local], highlighter },
                    color: self.color,
                    width,
                    level: self.width_level,
                    strength: 0,
                });
            }
            AnnotTool::Blur | AnnotTool::Pixelate | AnnotTool::Redact => {
                let kind = match self.tool {
                    AnnotTool::Blur => FilterKind::Blur,
                    AnnotTool::Pixelate => FilterKind::Pixelate,
                    _ => FilterKind::Redact,
                };
                self.drawing = Some(Drawing {
                    kind: DrawKind::Filter { kind, a: local, b: local },
                    color: Color::hex(0, 1.0),
                    width: 0.0,
                    level: self.width_level,
                    strength: annotations::filter_strength(self.width_level, s),
                });
            }
            AnnotTool::Rectangle | AnnotTool::Ellipse | AnnotTool::Arrow => {
                let sk = match self.tool {
                    AnnotTool::Rectangle => ShapeKind::Rectangle,
                    AnnotTool::Ellipse => ShapeKind::Ellipse,
                    _ => ShapeKind::Arrow,
                };
                self.drawing = Some(Drawing {
                    kind: DrawKind::Shape { tool: sk, a: local, b: local },
                    color: self.color,
                    width: annotations::stroke_width(self.width_level, s),
                    level: self.width_level,
                    strength: 0,
                });
            }
            AnnotTool::Pointer => {}
        }
        self.refresh_cursor_kind();
        let _ = InvalidateRect(self.hwnd, None, false);
        false
    }

    unsafe fn on_lbutton_up(&mut self, p: Point) -> bool {
        self.set_cursor_from_event(p);
        if let Some(pressed) = self.pressed.take() {
            let layout = self.layout();
            let now = hit_at(&layout, self.cursor);
            let mut close = false;
            if now == Some(pressed) {
                close = self.execute_hit(pressed);
            }
            if !close {
                self.refresh_cursor_kind();
                let _ = InvalidateRect(self.hwnd, None, false);
            }
            return close;
        }
        if self.stage == Stage::Utility {
            if self.mode == ToolMode::Ruler {
                self.ruler_dragging = false;
                let _ = InvalidateRect(self.hwnd, None, false);
            }
            return false;
        }
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        match drag {
            Drag::RectSelect { start, .. } => {
                let cur = self.edge_point(self.cursor);
                let r = points_to_irect(start, cur).intersect(&view_rect(self.vs));
                if r.w < 2 || r.h < 2 {
                    return false;
                }
                if self.mode == ToolMode::Multi {
                    self.add_multi_region(r);
                    self.refresh_cursor_kind();
                    let _ = InvalidateRect(self.hwnd, None, false);
                    return false;
                }
                return self.finalize_single_selection(r, None);
            }
            Drag::Lasso { mut points } => {
                if points.len() >= 3 {
                    let mut l = f32::MAX;
                    let mut t = f32::MAX;
                    let mut r = f32::MIN;
                    let mut bb = f32::MIN;
                    for q in &points {
                        l = l.min(q.x);
                        t = t.min(q.y);
                        r = r.max(q.x);
                        bb = bb.max(q.y);
                    }
                    let box_r = IntRect::from_ltrb(
                        l.round() as i32,
                        t.round() as i32,
                        r.round() as i32,
                        bb.round() as i32,
                    )
                    .intersect(&view_rect(self.vs));
                    if box_r.w >= 4 && box_r.h >= 4 {
                        let rel: Vec<Point> = points
                            .drain(..)
                            .map(|q| Point::new(q.x - box_r.x as f32, q.y - box_r.y as f32))
                            .collect();
                        return self.finalize_single_selection(box_r, Some(rel));
                    }
                }
                let _ = InvalidateRect(self.hwnd, None, false);
                return false;
            }
            Drag::None => {}
        }
        if self.resize.take().is_some() {
            if let Some(b) = self.context_bounds() {
                let s = self.scale_for_local_rect(b);
                self.sel_scale_val = s;
            }
            self.refresh_cursor_kind();
            let _ = InvalidateRect(self.hwnd, None, false);
            return false;
        }
        if let Some(draw) = self.drawing.take() {
            if let Some(ann) = draw.to_annotation() {
                if matches!(ann.kind, AnnotKind::Filter { .. }) {
                    self.filters_dirty = true;
                }
                self.annotations.push(ann);
            }
            self.refresh_cursor_kind();
            let _ = InvalidateRect(self.hwnd, None, false);
            return false;
        }
        false
    }

    unsafe fn on_rbutton_up(&mut self, p: Point) -> bool {
        self.set_cursor_from_event(p);
        if self.text_edit.is_some() {
            self.text_edit = None;
            let _ = InvalidateRect(self.hwnd, None, false);
            return false;
        }
        if self.stage == Stage::Utility {
            if self.mode == ToolMode::Ruler {
                if self.ruler_start.is_some() {
                    self.ruler_start = None;
                    self.ruler_end = None;
                    self.ruler_dragging = false;
                    let _ = InvalidateRect(self.hwnd, None, false);
                    return false;
                }
            }
            return true;
        }
        if self.stage == Stage::Selecting {
            return true;
        }
        if self.drawing.take().is_some() {
            let _ = InvalidateRect(self.hwnd, None, false);
            return false;
        }
        if self.mode == ToolMode::Multi && !self.multi.is_empty() {
            self.multi.pop();
            if self.multi.is_empty() {
                self.cancel_selection();
            } else {
                self.selection = self.union_multi();
            }
            let _ = InvalidateRect(self.hwnd, None, false);
            return false;
        }
        self.cancel_selection();
        let _ = InvalidateRect(self.hwnd, None, false);
        false
    }

    unsafe fn on_keydown(&mut self, vk: u32) -> bool {
        if HOTKEYS_SUPPRESSED.load(Ordering::SeqCst) {
            return false;
        }
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;

        if self.text_edit.is_some() {
            match vk {
                v if v == VK_ESCAPE.0 as u32 => {
                    self.text_edit = None;
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
                v if v == VK_RETURN.0 as u32 => {
                    self.commit_text();
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
                v if v == b'V' as u32 && ctrl => {
                    if let Some(t) = clipboard::get_clipboard_text() {
                        let clean: String = t.chars().map(|ch| if ch == '\r' || ch == '\n' { ' ' } else { ch }).collect();
                        if let Some(te) = &mut self.text_edit {
                            let room = 240usize.saturating_sub(te.text.chars().count());
                            if room > 0 {
                                te.text.extend(clean.chars().take(room));
                            }
                        }
                    }
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
                _ => {}
            }
            return false;
        }

        if self.stage == Stage::Utility {
            match self.mode {
                ToolMode::ColorPicker => match vk {
                    v if v == VK_ESCAPE.0 as u32 => return true,
                    v if v == VK_RETURN.0 as u32 || v == VK_SPACE.0 as u32 => return self.copy_color_now(),
                    v if v == VK_LEFT.0 as u32 || v == VK_RIGHT.0 as u32 || v == VK_UP.0 as u32 || v == VK_DOWN.0 as u32 => {
                        let step = if shift { 10.0 } else { 1.0 };
                        let mut d = Point::new(0.0, 0.0);
                        if v == VK_LEFT.0 as u32 {
                            d.x = -step;
                        } else if v == VK_RIGHT.0 as u32 {
                            d.x = step;
                        } else if v == VK_UP.0 as u32 {
                            d.y = -step;
                        } else {
                            d.y = step;
                        }
                        self.cursor = self.clamp_cursor(Point::new(self.cursor.x + d.x, self.cursor.y + d.y));
                        let vp = self.virtual_point(self.cursor);
                        set_cursor_position(vp.x.round() as i32, vp.y.round() as i32);
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                    _ => {}
                },
                ToolMode::Ruler => {
                    if vk == VK_ESCAPE.0 as u32 {
                        return true;
                    }
                    if vk == b'R' as u32 {
                        self.ruler_start = None;
                        self.ruler_end = None;
                        self.ruler_dragging = false;
                        let _ = InvalidateRect(self.hwnd, None, false);
                    }
                }
                _ => {}
            }
            return false;
        }

        if self.stage == Stage::Selected {
            if ctrl {
                match vk {
                    v if v == b'Z' as u32 && shift => {
                        return self.execute_hit(Hit::Ctx(CtxAction::Redo));
                    }
                    v if v == b'Z' as u32 => {
                        return self.execute_hit(Hit::Ctx(CtxAction::Undo));
                    }
                    v if v == b'Y' as u32 => {
                        return self.execute_hit(Hit::Ctx(CtxAction::Redo));
                    }
                    v if v == b'C' as u32 => {
                        return self.execute_hit(Hit::Ctx(CtxAction::Copy));
                    }
                    v if v == b'S' as u32 => {
                        return self.execute_hit(Hit::Ctx(CtxAction::Save));
                    }
                    v if v == b'U' as u32 => {
                        return self.execute_hit(Hit::Ctx(CtxAction::Upload));
                    }
                    _ => {}
                }
                return false;
            }
            if vk == VK_ESCAPE.0 as u32 {
                if self.mode == ToolMode::Fullscreen {
                    return true;
                }
                self.cancel_selection();
                let _ = InvalidateRect(self.hwnd, None, false);
                return false;
            }
            if vk == VK_RETURN.0 as u32 {
                if self.mode == ToolMode::Multi && self.auto.is_some() {
                    return self.finish_auto_multi();
                }
                return self.perform_task("copy");
            }
            if vk == VK_DELETE.0 as u32 || vk == VK_BACK.0 as u32 {
                if self.mode == ToolMode::Multi && !self.multi.is_empty() {
                    self.multi.pop();
                    if self.multi.is_empty() {
                        self.cancel_selection();
                    } else {
                        self.selection = self.union_multi();
                    }
                    let _ = InvalidateRect(self.hwnd, None, false);
                }
                return false;
            }
            if self.mode.allows_annotations() && self.mode != ToolMode::Multi {
                for t in std::iter::once(AnnotTool::Pointer).chain(AnnotTool::DRAW_TOOLS.iter().copied()) {
                    if t.shortcut().as_bytes().first().map(|b| *b as u32) == Some(vk) {
                        self.tool = t;
                        let _ = InvalidateRect(self.hwnd, None, false);
                        return false;
                    }
                }
            }
            return false;
        }

        // Selecting stage
        if vk == VK_ESCAPE.0 as u32 {
            if self.record_menu.is_some() {
                // Esc closes the dropdown first, then a second Esc closes the overlay.
                self.record_menu = None;
                self.refresh_cursor_kind();
                let _ = InvalidateRect(self.hwnd, None, false);
                return false;
            }
            return true;
        }
        if ctrl {
            return false;
        }
        let target = match vk {
            v if v == b'1' as u32 => Some(ToolMode::Region),
            v if v == b'2' as u32 => Some(ToolMode::Freeform),
            v if v == b'3' as u32 => Some(ToolMode::Multi),
            v if v == b'4' as u32 => Some(ToolMode::Window),
            v if v == b'5' as u32 => Some(ToolMode::Monitor),
            v if v == b'6' as u32 => Some(ToolMode::Fullscreen),
            v if v == b'7' as u32 => Some(ToolMode::Scrolling),
            v if v == b'8' as u32 => Some(ToolMode::RecordMp4),
            v if v == b'9' as u32 => Some(ToolMode::RecordGif),
            v if v == b'O' as u32 => Some(ToolMode::Ocr),
            v if v == b'Q' as u32 => Some(ToolMode::QrScan),
            v if v == b'C' as u32 => Some(ToolMode::ColorPicker),
            v if v == b'R' as u32 => Some(ToolMode::Ruler),
            _ => None,
        };
        if let Some(t) = target {
            return self.execute_top(TopAction::Mode(t));
        }
        false
    }

    unsafe fn on_char(&mut self, ch: u32) {
        let Some(te) = &mut self.text_edit else { return };
        match ch {
            0x08 => {
                te.text.pop();
            }
            0x0D | 0x0A => {
                self.commit_text();
            }
            0x1B => {
                self.text_edit = None;
            }
            0x09 => {}
            c if c >= 0x20 && c != 0x7F => {
                if let Some(cc) = char::from_u32(c) {
                    if te.text.chars().count() < 240 {
                        te.text.push(cc);
                    }
                }
            }
            _ => {}
        }
    }

    unsafe fn commit_text(&mut self) {
        let Some(te) = self.text_edit.take() else { return };
        let text = te.text.trim().to_string();
        if text.is_empty() {
            return;
        }
        self.annotations.push(Annotation {
            kind: AnnotKind::Text { pos: te.pos, text, size: te.size },
            color: te.color,
            width: 0.0,
        });
        self.redo.clear();
    }

    // ---- selection lifecycle ----------------------------------------------

    fn context_bounds(&self) -> Option<IntRect> {
        if self.mode == ToolMode::Multi {
            self.union_multi().or(self.selection)
        } else {
            self.selection
        }
    }

    fn scale_for_local_rect(&self, b: IntRect) -> f32 {
        let vx = self.vs.x + b.x + b.w / 2;
        let vy = self.vs.y + b.y + b.h / 2;
        scale_for_point(vx, vy).clamp(1.0, 4.0)
    }

    unsafe fn add_multi_region(&mut self, r: IntRect) {
        self.multi.push(r);
        self.selection = self.union_multi();
        self.stage = Stage::Selected;
        self.freeform = None;
        self.tool = AnnotTool::Pointer;
        self.annotations.clear();
        self.redo.clear();
        self.filters_dirty = true;
        if let Some(b) = self.selection {
            self.sel_scale_val = self.scale_for_local_rect(b);
        }
    }

    unsafe fn finalize_single_selection(&mut self, rect: IntRect, free: Option<Vec<Point>>) -> bool {
        let r = rect.intersect(&view_rect(self.vs));
        if r.w < 2 || r.h < 2 {
            return false;
        }
        // Modes that hand the rectangle to a dedicated subsystem finish here.
        match self.mode {
            ToolMode::Scrolling => {
                let (tasks, dest) = match &self.auto {
                    Some(a) => (Some(a.tasks), a.upload_destination.clone()),
                    None => (None, String::new()),
                };
                self.after_close = Some(AfterClose::Scrolling { rect: self.virtual_rect(r), tasks, dest });
                return true;
            }
            ToolMode::RecordMp4 => {
                let v = self.virtual_rect(r);
                // Remembered as "Default region" for the next recording.
                update_config(|cfg| {
                    cfg.last_region = Some(v);
                });
                self.after_close = Some(AfterClose::Recording {
                    target: crate::recording::RecordTarget::region(v),
                    gif: false,
                });
                return true;
            }
            ToolMode::RecordGif => {
                let v = self.virtual_rect(r);
                update_config(|cfg| {
                    cfg.last_region = Some(v);
                });
                self.after_close = Some(AfterClose::Recording {
                    target: crate::recording::RecordTarget::region(v),
                    gif: true,
                });
                return true;
            }
            ToolMode::Ocr => {
                let vp = self.virtual_rect(r);
                let img: RgbaImage = self.frame.crop_rgba(vp);
                crate::pipeline::ocr_async(img, true);
                return true;
            }
            ToolMode::QrScan => {
                let vp = self.virtual_rect(r);
                let img: RgbaImage = self.frame.crop_rgba(vp);
                crate::pipeline::qr_scan_async(img, true);
                return true;
            }
            _ => {}
        }
        self.selection = Some(r);
        self.sel_scale_val = self.scale_for_local_rect(r);
        self.freeform = free;
        self.multi.clear();
        self.stage = Stage::Selected;
        self.drag = Drag::None;
        self.annotations.clear();
        self.redo.clear();
        self.text_edit = None;
        self.drawing = None;
        self.resize = None;
        self.filter_patches.clear();
        self.filters_dirty = true;
        self.tool = AnnotTool::Pointer;
        if self.auto.is_some() && self.mode != ToolMode::Multi {
            return self.finish_auto_single();
        }
        false
    }

    unsafe fn cancel_selection(&mut self) {
        self.drag = Drag::None;
        self.drawing = None;
        self.resize = None;
        self.text_edit = None;
        self.selection = None;
        self.freeform = None;
        self.multi.clear();
        self.annotations.clear();
        self.redo.clear();
        self.filter_patches.clear();
        self.filters_dirty = true;
        self.tool = AnnotTool::Pointer;
        if !self.mode.is_utility() {
            self.stage = Stage::Selecting;
            if self.mode == ToolMode::Fullscreen {
                // Leaving fullscreen selection returns to a normal full-screen selection.
                let full = view_rect(self.vs);
                self.selection = Some(full);
                self.stage = Stage::Selected;
            }
        }
        self.refresh_hover();
    }

    unsafe fn switch_mode(&mut self, m: ToolMode) -> bool {
        self.record_menu = None;
        self.record_pick = RecordPick::Region;
        self.apply_mode(m)
    }

    unsafe fn apply_mode(&mut self, m: ToolMode) -> bool {
        self.mode = m;
        self.drag = Drag::None;
        self.drawing = None;
        self.resize = None;
        self.text_edit = None;
        self.selection = None;
        self.freeform = None;
        self.multi.clear();
        self.annotations.clear();
        self.redo.clear();
        self.filter_patches.clear();
        self.filters_dirty = true;
        self.tool = AnnotTool::Pointer;
        self.hover_window = None;
        self.hover_monitor = None;
        self.stage = Stage::Selecting;
        if m.is_utility() {
            self.stage = Stage::Utility;
            self.ruler_start = None;
            self.ruler_end = None;
            self.ruler_dragging = false;
        } else if m == ToolMode::Fullscreen {
            let full = view_rect(self.vs);
            self.sel_scale_val = self.open_scale;
            return self.finalize_single_selection(full, None);
        } else {
            let vp = self.virtual_point(self.cursor);
            if m == ToolMode::Window {
                self.hover_window = window_at_point(vp.x.round() as i32, vp.y.round() as i32);
            } else if m == ToolMode::Monitor {
                self.hover_monitor = monitor_from_point(vp.x.round() as i32, vp.y.round() as i32);
            }
        }
        self.refresh_cursor_kind();
        let _ = InvalidateRect(self.hwnd, None, false);
        false
    }

    // ---- action execution --------------------------------------------------

    unsafe fn execute_hit(&mut self, hit: Hit) -> bool {
        match hit {
            Hit::RecordItem(item) => self.execute_record_item(item),
            Hit::Top(a) => self.execute_top(a),
            Hit::Ctx(a) => {
                match a {
                    CtxAction::Undo | CtxAction::Redo => {
                        if self.text_edit.is_some() {
                            let _ = InvalidateRect(self.hwnd, None, false);
                            return false;
                        }
                    }
                    CtxAction::Close => {
                        return true;
                    }
                    _ => {
                        if self.text_edit.is_some() {
                            self.commit_text();
                        }
                    }
                }
                self.execute_ctx(a)
            }
            Hit::Swatch(i) => {
                let idx = (i as usize).min(annotations::PALETTE.len() - 1);
                self.color = annotations::palette_color(annotations::PALETTE[idx].0);
                if let Some(te) = &mut self.text_edit {
                    te.color = self.color;
                }
                let cname = annotations::color_name(self.color).to_string();
                update_config(|cfg| {
                    cfg.annot_color = cname;
                });
                let _ = InvalidateRect(self.hwnd, None, false);
                false
            }
            Hit::Width(lvl) => {
                let lvl = lvl.min(2);
                self.width_level = lvl;
                let ts = annotations::text_size(lvl, self.sel_scale());
                if let Some(te) = &mut self.text_edit {
                    te.size = ts;
                }
                update_config(|cfg| {
                    cfg.annot_width = lvl;
                });
                let _ = InvalidateRect(self.hwnd, None, false);
                false
            }
        }
    }

    unsafe fn execute_top(&mut self, a: TopAction) -> bool {
        match a {
            TopAction::Mode(m) if m.is_record() => self.toggle_record_menu(m),
            TopAction::Mode(m) => self.switch_mode(m),
            TopAction::History => {
                self.after_close = Some(AfterClose::History);
                true
            }
            TopAction::Settings => {
                self.after_close = Some(AfterClose::Settings);
                true
            }
            TopAction::Close => true,
        }
    }

    /// The Record buttons drop down the target menu. Clicking the open button
    /// again closes it. Closing leaves the mode on a region drag of that kind.
    unsafe fn toggle_record_menu(&mut self, m: ToolMode) -> bool {
        let gif = m == ToolMode::RecordGif;
        if self.record_menu == Some(gif) && self.mode == m {
            self.record_menu = None;
        } else {
            if self.mode != m {
                self.record_menu = None;
                self.record_pick = RecordPick::Region;
                if self.apply_mode(m) {
                    return true;
                }
            }
            self.record_menu = Some(gif);
        }
        self.refresh_hover();
        self.refresh_cursor_kind();
        let _ = InvalidateRect(self.hwnd, None, false);
        false
    }

    unsafe fn execute_record_item(&mut self, item: RecordMenuItem) -> bool {
        let gif = self.record_menu.unwrap_or(self.mode == ToolMode::RecordGif);
        self.record_menu = None;
        if item == RecordMenuItem::DefaultRegion {
            let Some(rect) = self.record_default else {
                let _ = InvalidateRect(self.hwnd, None, false);
                return false;
            };
            self.after_close = Some(AfterClose::Recording {
                target: crate::recording::RecordTarget::region(rect),
                gif,
            });
            return true;
        }
        let m = if gif { ToolMode::RecordGif } else { ToolMode::RecordMp4 };
        if self.mode != m {
            self.record_pick = RecordPick::Region;
            if self.apply_mode(m) {
                return true;
            }
        }
        self.record_pick = match item {
            RecordMenuItem::Window => RecordPick::Window,
            RecordMenuItem::Screen => RecordPick::Screen,
            _ => RecordPick::Region,
        };
        self.hover_window = None;
        self.hover_monitor = None;
        self.refresh_hover();
        self.refresh_cursor_kind();
        let _ = InvalidateRect(self.hwnd, None, false);
        false
    }

    unsafe fn execute_ctx(&mut self, a: CtxAction) -> bool {
        match a {
            CtxAction::Tool(t) => {
                self.tool = t;
                self.drawing = None;
                self.refresh_cursor_kind();
                let _ = InvalidateRect(self.hwnd, None, false);
                false
            }
            CtxAction::Undo => {
                if let Some(ann) = self.annotations.pop() {
                    if matches!(ann.kind, AnnotKind::Filter { .. }) {
                        self.filters_dirty = true;
                    }
                    self.redo.push(ann);
                }
                let _ = InvalidateRect(self.hwnd, None, false);
                false
            }
            CtxAction::Redo => {
                if let Some(ann) = self.redo.pop() {
                    if matches!(ann.kind, AnnotKind::Filter { .. }) {
                        self.filters_dirty = true;
                    }
                    self.annotations.push(ann);
                }
                let _ = InvalidateRect(self.hwnd, None, false);
                false
            }
            CtxAction::Copy => self.perform_task("copy"),
            CtxAction::Save => self.perform_task("save"),
            CtxAction::Pin => self.perform_task("pin"),
            CtxAction::Ocr => self.perform_task("ocr"),
            CtxAction::Qr => self.perform_task("qr"),
            CtxAction::Upload => self.perform_task("upload"),
            CtxAction::RunAuto => self.finish_auto_multi(),
            CtxAction::Close => true,
        }
    }

    fn source_label(&self) -> &'static str {
        self.mode.source_label()
    }

    unsafe fn remember_last_region(&self) {
        if self.mode == ToolMode::Multi {
            return;
        }
        let Some(sel) = self.selection else { return };
        let v = self.virtual_rect(sel);
        update_config(|cfg| {
            cfg.last_region = Some(v);
        });
    }

    unsafe fn refresh_filters(&mut self) {
        if !self.filters_dirty {
            return;
        }
        self.filters_dirty = false;
        self.filter_rev = self.filter_rev.wrapping_add(1);
        self.filter_patches.clear();
        if !self.multi.is_empty() {
            return;
        }
        let Some(sel) = self.selection else { return };
        let vp = self.virtual_rect(sel);
        let base = self.frame.crop_rgba(vp);
        for (i, ann) in self.annotations.iter().enumerate() {
            if matches!(ann.kind, AnnotKind::Filter { .. }) {
                if let Some(patch) = annotations::filter_patch(&base, ann) {
                    self.filter_patches.push((i, patch));
                }
            }
        }
    }

    unsafe fn build_single_image(&mut self) -> Result<RgbaImage, String> {
        let sel = self.selection.ok_or_else(|| "No region selected.".to_string())?;
        let vp = self.virtual_rect(sel);
        let base = self.frame.crop_rgba(vp);
        if self.mode.allows_annotations() {
            annotations::flatten_region(&base, &self.annotations, self.freeform.as_deref())
        } else {
            Ok(base)
        }
    }

    unsafe fn build_multi_image(&self) -> Result<RgbaImage, String> {
        if self.multi.is_empty() {
            return Err("Select at least one region.".to_string());
        }
        let mut parts: Vec<RgbaImage> = Vec::with_capacity(self.multi.len());
        for r in &self.multi {
            let vp = self.virtual_rect(*r);
            parts.push(self.frame.crop_rgba(vp));
        }
        let gap = (8.0 * self.sel_scale()).round().max(4.0) as u32;
        Ok(annotations::compose_multi_region(&parts, gap))
    }

    unsafe fn perform_task(&mut self, kind: &str) -> bool {
        let built = if self.mode == ToolMode::Multi {
            self.build_multi_image()
        } else {
            self.build_single_image()
        };
        let img = match built {
            Ok(i) => i,
            Err(e) => {
                crate::toast::show("Capture failed", &e, crate::toast::ToastKind::Error);
                return true;
            }
        };
        if self.mode != ToolMode::Multi {
            self.remember_last_region();
        }
        let cfg = app::cfg();
        let tasks = match kind {
            "copy" => Tasks {
                copy_image: true,
                save_file: cfg.auto_save_after_copy,
                notify: cfg.show_notifications,
                ..Default::default()
            },
            "save" => Tasks {
                copy_image: cfg.auto_copy_after_save,
                save_file: true,
                notify: cfg.show_notifications,
                ..Default::default()
            },
            "pin" => Tasks {
                copy_image: false,
                save_file: false,
                notify: false,
                pin: true,
                ..Default::default()
            },
            "ocr" => Tasks {
                copy_image: false,
                save_file: false,
                notify: false,
                ocr: true,
                ..Default::default()
            },
            "qr" => Tasks {
                copy_image: false,
                save_file: false,
                notify: false,
                qr_scan: true,
                ..Default::default()
            },
            "upload" => Tasks {
                copy_image: false,
                save_file: cfg.auto_save_after_copy,
                upload: true,
                copy_url: true,
                notify: true,
                ..Default::default()
            },
            _ => Tasks {
                copy_image: false,
                save_file: false,
                notify: false,
                ..Default::default()
            },
        };
        let source = self.source_label();
        app::finish_image_tasks(img, &tasks, "", source);
        true
    }

    unsafe fn finish_auto_single(&mut self) -> bool {
        let img = match self.build_single_image() {
            Ok(i) => i,
            Err(e) => {
                crate::toast::show("Capture failed", &e, crate::toast::ToastKind::Error);
                return true;
            }
        };
        self.remember_last_region();
        let Some(auto) = self.auto.clone() else { return true };
        app::finish_image_tasks(img, &auto.tasks, &auto.upload_destination, self.source_label());
        true
    }

    unsafe fn finish_auto_multi(&mut self) -> bool {
        let img = match self.build_multi_image() {
            Ok(i) => i,
            Err(e) => {
                crate::toast::show("Capture failed", &e, crate::toast::ToastKind::Error);
                return true;
            }
        };
        let Some(auto) = self.auto.clone() else { return true };
        app::finish_image_tasks(img, &auto.tasks, &auto.upload_destination, "multi-region");
        true
    }

    // ---- color picker ------------------------------------------------------

    fn pixel_at(&self, x: i32, y: i32) -> Color {
        let w = self.frame.width as i32;
        let h = self.frame.height as i32;
        if w <= 0 || h <= 0 || self.frame.bgra.len() < (w * h * 4) as usize {
            return Color::hex(0, 1.0);
        }
        let lx = x.clamp(0, w - 1);
        let ly = y.clamp(0, h - 1);
        let idx = ((ly * w + lx) * 4) as usize;
        let b = self.frame.bgra[idx] as f32 / 255.0;
        let g = self.frame.bgra[idx + 1] as f32 / 255.0;
        let r = self.frame.bgra[idx + 2] as f32 / 255.0;
        Color::new(r, g, b, 1.0)
    }

    fn sampled_color(&self) -> Color {
        self.pixel_at(self.cursor.x.round() as i32, self.cursor.y.round() as i32)
    }

    fn push_recent_color(&mut self, hex: &str) {
        self.color_history.retain(|c| !c.to_hex().eq_ignore_ascii_case(hex));
        let col = Color::from_hex_str(hex, Color::hex(0, 1.0));
        self.color_history.insert(0, col);
        self.color_history.truncate(8);
        let list: Vec<String> = self.color_history.iter().take(12).map(|c| c.to_hex()).collect();
        update_config(move |cfg| {
            cfg.recent_colors = list;
        });
    }

    fn copy_color_now(&mut self) -> bool {
        let col = self.sampled_color();
        let hex = col.to_hex();
        match clipboard::copy_text(&hex) {
            Ok(()) => {
                self.push_recent_color(&hex);
                crate::toast::show("Color copied", &format!("{hex} is on the clipboard."), crate::toast::ToastKind::Success);
            }
            Err(e) => {
                crate::toast::show("Clipboard busy", &e, crate::toast::ToastKind::Warning);
            }
        }
        true
    }

    // ---- layout ------------------------------------------------------------

    fn layout(&self) -> BarLayout {
        let mut out = BarLayout::default();
        if self.stage == Stage::Selecting || self.stage == Stage::Utility {
            self.build_top_layout(&mut out);
        }
        if self.stage == Stage::Selected && (self.auto.is_none() || self.mode == ToolMode::Multi) {
            self.build_context_layout(&mut out);
        }
        out
    }

    fn build_top_layout(&self, out: &mut BarLayout) {
        let s = self.open_scale;
        let defs = top_defs();
        let btn = 36.0 * s;
        let sep = 9.0 * s;
        let pad = 5.0 * s;
        let h = 44.0 * s;
        let mut w = pad * 2.0;
        for d in defs {
            w += btn;
            if top_sep_after(d.0) {
                w += sep;
            }
        }
        let vs_w = self.vs.w as f32;
        let vs_h = self.vs.h as f32;
        let mon_x = (self.top_mon.x - self.vs.x) as f32;
        let mon_y = (self.top_mon.y - self.vs.y) as f32;
        let mon_w = self.top_mon.w as f32;
        let x = (mon_x + (mon_w - w) * 0.5).clamp(4.0, (vs_w - w - 4.0).max(4.0));
        let y = (mon_y + 10.0 * s).clamp(4.0, (vs_h - h - 4.0).max(4.0));
        let bar = Rect::new(x, y, w, h);
        let mut cx = x + pad;
        let cy = y + (h - btn) * 0.5;
        for (action, _, _, _) in defs {
            let r = Rect::new(cx, cy, btn, btn);
            let sp = top_sep_after(*action);
            out.top_items.push(BarItem { rect: r, hit: Hit::Top(*action), sep_after: sp });
            cx += btn;
            if sp {
                cx += sep;
            }
        }
        out.top = Some(bar);
        if let Some(gif) = self.record_menu {
            let kind = TopAction::Mode(if gif { ToolMode::RecordGif } else { ToolMode::RecordMp4 });
            if let Some(btn) = out.top_items.iter().find(|it| it.hit == Hit::Top(kind)) {
                out.record_menu = Some(build_record_menu(btn.rect, gif, self.record_default, s, vs_w, vs_h));
            }
        }
    }

    fn build_context_layout(&self, out: &mut BarLayout) {
        let Some(bounds) = self.context_bounds() else { return };
        let s = self.sel_scale();
        let multi = self.mode == ToolMode::Multi;
        let allow_annot = self.mode.allows_annotations() && !multi;
        let pad = 4.0 * s;
        let btn = 34.0 * s;
        let gap = 9.0 * s;
        let bar_h = 42.0 * s;

        struct Def {
            hit: Hit,
            sep: bool,
        }
        let mut defs: Vec<Def> = Vec::new();
        let mut label_w = 0.0f32;
        if multi {
            label_w = 86.0 * s;
            if self.auto.is_some() {
                defs.push(Def { hit: Hit::Ctx(CtxAction::RunAuto), sep: false });
                defs.push(Def { hit: Hit::Ctx(CtxAction::Close), sep: false });
            } else {
                defs.push(Def { hit: Hit::Ctx(CtxAction::Copy), sep: false });
                defs.push(Def { hit: Hit::Ctx(CtxAction::Save), sep: false });
                defs.push(Def { hit: Hit::Ctx(CtxAction::Pin), sep: false });
                defs.push(Def { hit: Hit::Ctx(CtxAction::Ocr), sep: false });
                defs.push(Def { hit: Hit::Ctx(CtxAction::Qr), sep: false });
                defs.push(Def { hit: Hit::Ctx(CtxAction::Upload), sep: true });
                defs.push(Def { hit: Hit::Ctx(CtxAction::Close), sep: false });
            }
        } else if allow_annot {
            defs.push(Def { hit: Hit::Ctx(CtxAction::Tool(AnnotTool::Pointer)), sep: false });
            let shape_tools = [
                AnnotTool::Rectangle,
                AnnotTool::Ellipse,
                AnnotTool::Arrow,
                AnnotTool::Pen,
                AnnotTool::Highlighter,
                AnnotTool::Text,
                AnnotTool::Step,
            ];
            for (i, t) in shape_tools.iter().enumerate() {
                defs.push(Def {
                    hit: Hit::Ctx(CtxAction::Tool(*t)),
                    sep: i == shape_tools.len() - 1,
                });
            }
            for (i, t) in [AnnotTool::Blur, AnnotTool::Pixelate, AnnotTool::Redact].iter().enumerate() {
                defs.push(Def { hit: Hit::Ctx(CtxAction::Tool(*t)), sep: i == 2 });
            }
            defs.push(Def { hit: Hit::Ctx(CtxAction::Undo), sep: false });
            defs.push(Def { hit: Hit::Ctx(CtxAction::Redo), sep: true });
            defs.push(Def { hit: Hit::Ctx(CtxAction::Copy), sep: false });
            defs.push(Def { hit: Hit::Ctx(CtxAction::Save), sep: false });
            defs.push(Def { hit: Hit::Ctx(CtxAction::Pin), sep: false });
            defs.push(Def { hit: Hit::Ctx(CtxAction::Ocr), sep: false });
            defs.push(Def { hit: Hit::Ctx(CtxAction::Qr), sep: false });
            defs.push(Def { hit: Hit::Ctx(CtxAction::Upload), sep: true });
            defs.push(Def { hit: Hit::Ctx(CtxAction::Close), sep: false });
        }
        if defs.is_empty() {
            return;
        }
        let mut main_w = pad * 2.0 + label_w;
        for d in &defs {
            main_w += btn;
            if d.sep {
                main_w += gap;
            }
        }

        let has_opts = allow_annot && self.tool.is_draw();
        let opt_h = 36.0 * s;
        let opt_gap = 4.0 * s;
        let filter = self.tool.is_filter();
        let mut opt_w = pad * 2.0;
        if has_opts {
            if filter {
                opt_w += 58.0 * s + 3.0 * 32.0 * s;
            } else {
                opt_w += 8.0 * 26.0 * s + 8.0 * s + 3.0 * 32.0 * s;
            }
        }
        let total_h = bar_h + if has_opts { opt_gap + opt_h } else { 0.0 };
        let vs_w = self.vs.w as f32;
        let vs_h = self.vs.h as f32;
        let sel_r = Rect::from_irect(bounds);
        let below = sel_r.bottom() + 10.0 * s;
        let above = sel_r.y - 10.0 * s - total_h;
        // Below the selection first, then above it. When neither fits (a
        // fullscreen or edge-to-edge selection) the toolbar docks at the TOP
        // of the screen, so it always stays visible and never sinks under the
        // taskbar or off the bottom edge.
        let y0 = if below + total_h <= vs_h - 4.0 * s {
            below
        } else if above >= 4.0 * s {
            above
        } else {
            10.0 * s
        };
        let my = y0.clamp(4.0 * s, (vs_h - total_h - 4.0 * s).max(4.0 * s));
        let mx = (sel_r.center().x - main_w * 0.5).clamp(4.0 * s, (vs_w - main_w - 4.0 * s).max(4.0 * s));
        let bar = Rect::new(mx, my, main_w, bar_h);
        let mut cx = mx + pad;
        if multi {
            out.multi_label = Some((
                Rect::new(cx, my, label_w, bar_h),
                format!("{} region{}", self.multi.len().max(1), if self.multi.len() > 1 { "s" } else { "" }),
            ));
            cx += label_w;
        }
        let cy = my + (bar_h - btn) * 0.5;
        for d in &defs {
            out.main_items.push(BarItem { rect: Rect::new(cx, cy, btn, btn), hit: d.hit, sep_after: d.sep });
            cx += btn;
            if d.sep {
                cx += gap;
            }
        }
        out.main = Some(bar);
        if has_opts {
            let oy = my + bar_h + opt_gap;
            let ox = (mx + (main_w - opt_w) * 0.5).clamp(4.0 * s, (vs_w - opt_w - 4.0 * s).max(4.0 * s));
            out.options = Some(Rect::new(ox, oy, opt_w, opt_h));
            let mut oxc = ox + pad;
            if filter {
                out.option_label = Some((Rect::new(oxc, oy, 58.0 * s, opt_h), "Strength"));
                oxc += 58.0 * s;
                for lvl in 0..3u8 {
                    out.option_items.push(BarItem {
                        rect: Rect::new(oxc, oy, 32.0 * s, opt_h),
                        hit: Hit::Width(lvl),
                        sep_after: false,
                    });
                    oxc += 32.0 * s;
                }
            } else {
                for i in 0..8u8 {
                    out.option_items.push(BarItem {
                        rect: Rect::new(oxc, oy, 26.0 * s, opt_h),
                        hit: Hit::Swatch(i),
                        sep_after: false,
                    });
                    oxc += 26.0 * s;
                }
                oxc += 8.0 * s;
                for lvl in 0..3u8 {
                    out.option_items.push(BarItem {
                        rect: Rect::new(oxc, oy, 32.0 * s, opt_h),
                        hit: Hit::Width(lvl),
                        sep_after: false,
                    });
                    oxc += 32.0 * s;
                }
            }
        }
    }

    fn hit_enabled(&self, hit: Hit) -> bool {
        match hit {
            Hit::Ctx(CtxAction::Undo) => !self.annotations.is_empty() && self.text_edit.is_none(),
            Hit::Ctx(CtxAction::Redo) => !self.redo.is_empty(),
            _ => true,
        }
    }

    fn tooltip_for(&self, hit: Hit) -> Option<(String, Rect)> {
        let layout = self.layout();
        let mut rect = None;
        for it in layout
            .top_items
            .iter()
            .chain(layout.main_items.iter())
            .chain(layout.option_items.iter())
        {
            if it.hit == hit {
                rect = Some(it.rect);
                break;
            }
        }
        let anchor = rect?;
        let text = match hit {
            Hit::RecordItem(_) => return None,
            Hit::Top(a) => {
                let def = top_defs().iter().find(|(act, _, _, _)| *act == a)?;
                if def.3.is_empty() {
                    def.2.to_string()
                } else {
                    format!("{}  ({})", def.2, def.3)
                }
            }
            Hit::Ctx(a) => match a {
                CtxAction::Tool(t) => format!("{}  ({})", t.label(), t.shortcut()),
                CtxAction::Undo => "Undo  (Ctrl+Z)".to_string(),
                CtxAction::Redo => "Redo  (Ctrl+Y)".to_string(),
                CtxAction::Copy => {
                    if self.mode == ToolMode::Multi {
                        "Copy combined image  (Enter)".to_string()
                    } else {
                        "Copy image  (Ctrl+C)".to_string()
                    }
                }
                CtxAction::Save => "Save image  (Ctrl+S)".to_string(),
                CtxAction::Pin => "Pin to screen".to_string(),
                CtxAction::Ocr => "Extract text (OCR)".to_string(),
                CtxAction::Qr => "Scan QR code".to_string(),
                CtxAction::Upload => "Upload  (Ctrl+U)".to_string(),
                CtxAction::RunAuto => {
                    let name = self.auto.as_ref().map(|a| a.label.clone()).unwrap_or_else(|| "workflow".to_string());
                    format!("Run {name}  (Enter)")
                }
                CtxAction::Close => {
                    if self.mode == ToolMode::Multi {
                        "Close  (Esc)".to_string()
                    } else {
                        "Close  (Esc)".to_string()
                    }
                }
            },
            Hit::Swatch(i) => {
                let idx = (i as usize).min(annotations::PALETTE.len() - 1);
                annotations::PALETTE[idx].0.to_string()
            }
            Hit::Width(l) => match l {
                0 => "Thin / small".to_string(),
                1 => "Medium".to_string(),
                _ => "Bold / large".to_string(),
            },
        };
        Some((text, anchor))
    }
}

fn top_sep_after(a: TopAction) -> bool {
    matches!(
        a,
        TopAction::Mode(ToolMode::Fullscreen)
            | TopAction::Mode(ToolMode::Ruler)
            | TopAction::Settings
    )
}

fn top_defs() -> &'static [(TopAction, Icon, &'static str, &'static str)] {
    use TopAction::Mode;
    &[
        (Mode(ToolMode::Region), Icon::Region, "Region", "1"),
        (Mode(ToolMode::Freeform), Icon::Freeform, "Freeform", "2"),
        (Mode(ToolMode::Multi), Icon::MultiRegion, "Multi-region", "3"),
        (Mode(ToolMode::Window), Icon::Window, "Window", "4"),
        (Mode(ToolMode::Monitor), Icon::Monitor, "Monitor", "5"),
        (Mode(ToolMode::Fullscreen), Icon::Fullscreen, "Fullscreen", "6"),
        (Mode(ToolMode::Scrolling), Icon::Scroll, "Scrolling capture", "7"),
        (Mode(ToolMode::RecordMp4), Icon::Record, "Record MP4", "8"),
        (Mode(ToolMode::RecordGif), Icon::Gif, "Record GIF", "9"),
        (Mode(ToolMode::Ocr), Icon::Ocr, "OCR region", "O"),
        (Mode(ToolMode::QrScan), Icon::Qr, "Scan QR code", "Q"),
        (Mode(ToolMode::ColorPicker), Icon::ColorPicker, "Color picker", "C"),
        (Mode(ToolMode::Ruler), Icon::Ruler, "Screen ruler", "R"),
        (TopAction::History, Icon::History, "History", ""),
        (TopAction::Settings, Icon::Settings, "Settings", ""),
        (TopAction::Close, Icon::Close, "Close", "Esc"),
    ]
}

fn hit_icon(hit: Hit) -> Icon {
    match hit {
        Hit::Top(TopAction::Mode(m)) => m.icon(),
        Hit::Top(TopAction::History) => Icon::History,
        Hit::Top(TopAction::Settings) => Icon::Settings,
        Hit::Top(TopAction::Close) => Icon::Close,
        Hit::Ctx(CtxAction::Tool(t)) => t.icon(),
        Hit::Ctx(CtxAction::Undo) => Icon::Undo,
        Hit::Ctx(CtxAction::Redo) => Icon::Redo,
        Hit::Ctx(CtxAction::Copy) => Icon::Copy,
        Hit::Ctx(CtxAction::Save) => Icon::Save,
        Hit::Ctx(CtxAction::Pin) => Icon::Pin,
        Hit::Ctx(CtxAction::Ocr) => Icon::Ocr,
        Hit::Ctx(CtxAction::Qr) => Icon::Qr,
        Hit::Ctx(CtxAction::Upload) => Icon::Upload,
        Hit::Ctx(CtxAction::RunAuto) => Icon::Check,
        Hit::Ctx(CtxAction::Close) => Icon::Close,
        _ => Icon::Pointer,
    }
}

fn hit_at(layout: &BarLayout, p: Point) -> Option<Hit> {
    for it in layout
        .top_items
        .iter()
        .chain(layout.main_items.iter())
        .chain(layout.option_items.iter())
    {
        if it.rect.contains(p) {
            return Some(it.hit);
        }
    }
    if let Some(m) = &layout.record_menu {
        for row in &m.rows {
            if row.rect.contains(p) {
                return Some(Hit::RecordItem(row.item));
            }
        }
    }
    None
}

// ---- Record dropdown menu ---------------------------------------------------

const RM_W: f32 = 268.0;
const RM_PAD: f32 = 6.0;
const RM_HEADER_H: f32 = 30.0;
const RM_ROW_H: f32 = 44.0;
const RM_ROW_GAP: f32 = 3.0;

/// Layout of the Record dropdown hung under its top-bar button. Rows list the
/// recording targets: Window, Full screen, Region and, when a last region is
/// remembered, Default region.
fn build_record_menu(anchor: Rect, gif: bool, default_region: Option<IntRect>, s: f32, vs_w: f32, vs_h: f32) -> RecordMenuLayout {
    let defs: [(RecordMenuItem, Icon, &'static str, &'static str); 3] = [
        (RecordMenuItem::Window, Icon::Window, "Window", "Record a window"),
        (RecordMenuItem::Screen, Icon::Monitor, "Full screen", "Record the whole screen"),
        (RecordMenuItem::Region, Icon::Region, "Region", "Drag the area to record"),
    ];
    let pad = RM_PAD * s;
    let w = RM_W * s;
    let header_h = RM_HEADER_H * s;
    let row_h = RM_ROW_H * s;
    let gap = RM_ROW_GAP * s;
    let n = if default_region.is_some() { 4.0 } else { 3.0 };
    let rows_h = n * row_h + (n - 1.0) * gap;
    let h = pad + header_h + 6.0 * s + rows_h + pad;
    // Hang under the Record button, kept fully on screen.
    let x = (anchor.center().x - w * 0.5).clamp(4.0 * s, (vs_w - w - 4.0 * s).max(4.0 * s));
    let y = (anchor.bottom() + 8.0 * s).clamp(4.0 * s, (vs_h - h - 4.0 * s).max(4.0 * s));
    let rect = Rect::new(x, y, w, h);
    let header = Rect::new(x + pad + 4.0 * s, y + pad, w - pad * 2.0 - 8.0 * s, header_h);
    let row_w = w - pad * 2.0;
    let mut cy = y + pad + header_h + 6.0 * s;
    let mut rows = Vec::with_capacity(4);
    for (item, icon, title, sub) in defs {
        rows.push(RecordMenuRow { rect: Rect::new(x + pad, cy, row_w, row_h), item, icon, title, sub: sub.to_string() });
        cy += row_h + gap;
    }
    if let Some(r) = default_region {
        rows.push(RecordMenuRow {
            rect: Rect::new(x + pad, cy, row_w, row_h),
            item: RecordMenuItem::DefaultRegion,
            icon: Icon::Region,
            title: "Default region",
            sub: format!("{} × {}  ·  last selected area", r.w, r.h),
        });
    }
    RecordMenuLayout { rect, header, gif, rows }
}

fn paint_record_menu(c: &mut Canvas, menu: &RecordMenuLayout, hovered: Option<RecordMenuItem>, s: f32) {
    paint_record_menu_at(c, menu, hovered, s, Point::new(0.0, 0.0));
}

/// Paint the menu with the layout origin moved to `origin`. On screen the origin
/// is (0, 0); offscreen renders pass the menu's own top-left corner.
fn paint_record_menu_at(c: &mut Canvas, menu: &RecordMenuLayout, hovered: Option<RecordMenuItem>, s: f32, origin: Point) {
    let off = |r: Rect| r.offset(-origin.x, -origin.y);
    let r = off(menu.rect);
    c.drop_shadow(r, 8.0 * s, 10.0 * s, 0.45);
    c.fill_round(r, 8.0 * s, panel_bg());
    c.stroke_round(r.inset(0.5), 7.5 * s, border_soft(), 1.0);
    let h = off(menu.header);
    draw_icon(c, if menu.gif { Icon::Gif } else { Icon::Record }, Rect::new(h.x, h.center().y - 9.0 * s, 18.0 * s, 18.0 * s), accent(), 1.1);
    c.text(if menu.gif { "Record GIF" } else { "Record video" }, Rect::new(h.x + 24.0 * s, h.y, h.w - 24.0 * s, h.h), 12.5 * s, W_SEMIBOLD, icon_fg(), TAlign::Left, TVAlign::Middle, false);
    c.fill_rect(Rect::new(r.x + RM_PAD * s, h.bottom() + 2.0 * s, r.w - RM_PAD * 2.0 * s, 1.0), border_soft());
    for row in &menu.rows {
        let rr = off(row.rect);
        let is_hover = hovered == Some(row.item);
        if is_hover {
            c.fill_round(rr, 6.0 * s, hover_fill());
            c.stroke_round(rr.inset(0.5), 5.5 * s, accent().alpha(0.55), 1.0);
        }
        let iw = 28.0 * s;
        let tile = Rect::new(rr.x + 6.0 * s, rr.center().y - iw * 0.5, iw, iw);
        c.fill_round(tile, 6.0 * s, active_fill());
        let icon_col = if is_hover { accent() } else { Color::new(1.0, 1.0, 1.0, 0.72) };
        draw_icon(c, row.icon, tile.inset(6.5 * s), icon_col, 1.05);
        let tx = tile.right() + 9.0 * s;
        let tw = (rr.right() - 8.0 * s - tx).max(20.0);
        c.text(row.title, Rect::new(tx, rr.y + 5.0 * s, tw, 17.0 * s), 12.0 * s, W_SEMIBOLD, icon_fg(), TAlign::Left, TVAlign::Top, false);
        c.text(&row.sub, Rect::new(tx, rr.y + 22.0 * s, tw, 15.0 * s), 10.5 * s, W_REGULAR, Color::new(1.0, 1.0, 1.0, 0.62), TAlign::Left, TVAlign::Top, false);
    }
}

fn render_record_menu(c: &mut Canvas, st: &OverlayState, layout: &BarLayout) {
    let Some(menu) = &layout.record_menu else { return };
    let hovered = if st.mouse_in {
        match hit_at(layout, st.cursor) {
            Some(Hit::RecordItem(item)) => Some(item),
            _ => None,
        }
    } else {
        None
    };
    paint_record_menu(c, menu, hovered, st.open_scale);
}

// ---- painting --------------------------------------------------------------

fn render_bar_bg(c: &mut Canvas, rect: Rect, s: f32, vs_w: f32, vs_h: f32) {
    let y = rect.y.clamp(0.0, (vs_h - rect.h - 2.0).max(0.0));
    let x = rect.x.clamp(0.0, (vs_w - rect.w - 2.0).max(0.0));
    let r = Rect::new(x, y, rect.w, rect.h);
    c.drop_shadow(r, 6.0 * s, 8.0 * s, 0.34);
    c.fill_round(r, 6.0 * s, bar_bg());
    c.stroke_round(r.inset(0.5), 5.5 * s, border_soft(), 1.0);
}

fn draw_bar_button(
    c: &mut Canvas,
    rect: Rect,
    icon: Icon,
    s: f32,
    hovered: bool,
    pressed: bool,
    active: bool,
    accent_btn: bool,
    close_hover: bool,
    enabled: bool,
    top: bool,
) {
    let radius = 4.0 * s;
    let inset = if top { 8.5 * s } else { 8.0 * s };
    if accent_btn {
        let fill = if pressed {
            Color::hex(0xD8733B, 1.0)
        } else if hovered {
            Color::hex(0xF59B66, 1.0)
        } else {
            accent()
        };
        c.fill_round(rect.inset(1.0 * s), radius, fill);
        draw_icon(c, icon, rect.inset(inset - 0.5 * s), on_accent(), 1.1);
        return;
    }
    if !enabled {
        draw_icon(c, icon, rect.inset(inset), icon_disabled(), 0.95);
        return;
    }
    if pressed && !close_hover {
        c.fill_round(rect.inset(1.0 * s), radius, press_fill());
    } else if hovered && close_hover {
        c.fill_round(rect.inset(1.0 * s), radius, Color::hex(0xDC2626, 0.96));
    } else if hovered {
        c.fill_round(rect.inset(1.0 * s), radius, hover_fill());
    } else if active {
        c.fill_round(rect.inset(1.0 * s), radius, active_fill());
    }
    let col = if hovered && close_hover {
        Color::new(1.0, 1.0, 1.0, 1.0)
    } else if active {
        accent()
    } else {
        icon_fg()
    };
    draw_icon(c, icon, rect.inset(inset), col, if active { 1.15 } else { 1.0 });
}

fn draw_corners(c: &mut Canvas, r: Rect, color: Color, len: f32, width: f32) {
    let l = r.x;
    let t = r.y;
    let rr = r.right();
    let b = r.bottom();
    let l = l + 0.75;
    let t = t + 0.75;
    let rr = rr - 0.75;
    let b = b - 0.75;
    c.line(Point::new(l, t), Point::new(l + len, t), color, width);
    c.line(Point::new(l, t), Point::new(l, t + len), color, width);
    c.line(Point::new(rr - len, t), Point::new(rr, t), color, width);
    c.line(Point::new(rr, t), Point::new(rr, t + len), color, width);
    c.line(Point::new(l, b), Point::new(l + len, b), color, width);
    c.line(Point::new(l, b - len), Point::new(l, b), color, width);
    c.line(Point::new(rr - len, b), Point::new(rr, b), color, width);
    c.line(Point::new(rr, b - len), Point::new(rr, b), color, width);
}

fn draw_size_badge(c: &mut Canvas, r: IntRect, s: f32, vs_w: f32, _vs_h: f32) {
    let text = format!("{} × {}", r.w, r.h);
    let (tw, _) = c.measure_text(&text, 11.5 * s, W_SEMIBOLD);
    let w = tw + 16.0 * s;
    let h = 24.0 * s;
    let mut x = r.x as f32;
    let mut y = r.y as f32 - h - 6.0 * s;
    if y < 4.0 * s {
        y = r.y as f32 + 6.0 * s;
    }
    x = x.clamp(4.0 * s, (vs_w - w - 4.0 * s).max(4.0 * s));
    let rect = Rect::new(x, y, w, h);
    c.drop_shadow(rect, 4.0 * s, 5.0 * s, 0.28);
    c.fill_round(rect, 4.0 * s, panel_bg());
    c.stroke_round(rect.inset(0.5), 3.5 * s, Color::new(1.0, 1.0, 1.0, 0.16), 1.0);
    c.text(&text, rect, 11.5 * s, W_SEMIBOLD, Color::new(1.0, 1.0, 1.0, 0.96), TAlign::Center, TVAlign::Middle, false);
}

fn draw_hint(c: &mut Canvas, text: &str, s: f32, vs_w: f32, vs_h: f32) {
    let (tw, _) = c.measure_text(text, 12.5 * s, W_MEDIUM);
    let w = (tw + 30.0 * s).min(vs_w - 16.0 * s);
    let h = 32.0 * s;
    let x = ((vs_w - w) * 0.5).max(4.0 * s);
    let y = (vs_h - h - 18.0 * s).max(4.0 * s);
    let r = Rect::new(x, y, w, h);
    c.drop_shadow(r, 6.0 * s, 6.0 * s, 0.28);
    c.fill_round(r, 6.0 * s, Color::hex(0x121216, 0.90));
    c.stroke_round(r.inset(0.5), 5.5 * s, Color::new(1.0, 1.0, 1.0, 0.12), 1.0);
    c.text(text, r, 12.5 * s, W_MEDIUM, Color::new(1.0, 1.0, 1.0, 0.92), TAlign::Center, TVAlign::Middle, false);
}

/// Pixel loupe that follows the cursor while selecting. It magnifies a 15×15
/// pixel patch of the frozen frame and shows the live selection size.
fn draw_magnifier(c: &mut Canvas, st: &OverlayState, vs_w: f32, vs_h: f32, s: f32) {
    let half = 7i32;
    let cells = (half * 2 + 1) as f32;
    let cell = 6.0 * s;
    let grid = cells * cell;
    let pad = 4.0 * s;
    let info_h = 26.0 * s;
    let outer_w = grid + 2.0 * pad;
    let outer_h = grid + 2.0 * pad + info_h;
    let p = st.cursor;
    let mut lx = p.x + 26.0 * s;
    if lx + outer_w > vs_w - 8.0 * s {
        lx = p.x - 26.0 * s - outer_w;
    }
    lx = lx.clamp(8.0 * s, (vs_w - outer_w - 8.0 * s).max(8.0 * s));
    let mut ly = p.y + 26.0 * s;
    if ly + outer_h > vs_h - 8.0 * s {
        ly = p.y - 26.0 * s - outer_h;
    }
    ly = ly.clamp(8.0 * s, (vs_h - outer_h - 8.0 * s).max(8.0 * s));
    let outer = Rect::new(lx, ly, outer_w, outer_h);
    c.drop_shadow(outer, 10.0 * s, 8.0 * s, 0.40);
    c.fill_round(outer, 6.0 * s, panel_bg());
    c.stroke_round(outer.inset(0.5), 5.5 * s, border_soft(), 1.0);
    let gx = lx + pad;
    let gy = ly + pad;
    let px = p.x.round() as i32;
    let py = p.y.round() as i32;
    for dy in -half..=half {
        for dx in -half..=half {
            let col = st.pixel_at(px + dx, py + dy);
            let x = gx + (dx + half) as f32 * cell;
            let y = gy + (dy + half) as f32 * cell;
            c.fill_rect(Rect::new(x, y, cell + 0.5, cell + 0.5), col);
        }
    }
    let ccx = gx + half as f32 * cell;
    let ccy = gy + half as f32 * cell;
    c.stroke_rect(Rect::new(ccx - 0.5, ccy - 0.5, cell + 1.0, cell + 1.0), Color::new(1.0, 1.0, 1.0, 0.95), 1.2);
    c.stroke_rect(Rect::new(gx, gy, grid, grid), Color::new(1.0, 1.0, 1.0, 0.16), 1.0);
    let info_text = match &st.drag {
        Drag::RectSelect { start, current } => {
            let r = points_to_irect(*start, *current);
            format!("{} × {}", r.w.abs(), r.h.abs())
        }
        _ => format!("{}, {}  ·  {}", px, py, st.pixel_at(px, py).to_hex()),
    };
    let info = Rect::new(lx + pad, gy + grid + pad * 0.5, grid, info_h - pad * 0.5);
    c.text(&info_text, info, 11.0 * s, W_SEMIBOLD, Color::new(1.0, 1.0, 1.0, 0.94), TAlign::Center, TVAlign::Middle, false);
}

fn draw_handles(c: &mut Canvas, sel: IntRect, s: f32) {
    let pts = handle_points(sel);
    let size = 8.5 * s;
    for p in pts {
        let r = Rect::new(p.x - size * 0.5, p.y - size * 0.5, size, size);
        c.fill_round(r, 2.5 * s, Color::new(1.0, 1.0, 1.0, 0.98));
        c.stroke_round(r, 2.5 * s, Color::new(0.0, 0.0, 0.0, 0.55), 1.2 * s);
    }
}

fn hint_for_mode(mode: ToolMode) -> &'static str {
    match mode {
        ToolMode::Region => "Drag to select  ·  Double-click a window  ·  Esc",
        ToolMode::Freeform => "Draw around an area  ·  Esc",
        ToolMode::Multi => "Drag to add regions  ·  Click outside to finish",
        ToolMode::Window => "Click a window  ·  Esc",
        ToolMode::Monitor => "Click a monitor  ·  Esc",
        ToolMode::Fullscreen => "Full screen  ·  Esc",
        ToolMode::Scrolling => "Select the area to scroll  ·  Esc",
        ToolMode::RecordMp4 => "Select the area to record  ·  Esc",
        ToolMode::RecordGif => "Select the area to record  ·  Esc",
        ToolMode::Ocr => "Select a region to read  ·  Esc",
        ToolMode::QrScan => "Select a QR code  ·  Esc",
        ToolMode::ColorPicker => "",
        ToolMode::Ruler => "",
    }
}

/// One-line hint shown at the bottom of the Selected stage. It makes the
/// default behaviour explicit: Enter copies to the clipboard, Ctrl+S saves a
/// file, and nothing is written to disk unless the user asks for it.
fn selected_hint(st: &OverlayState) -> &'static str {
    if st.text_edit.is_some() {
        return "Enter adds text  ·  Esc cancels";
    }
    if st.mode == ToolMode::Multi && st.auto.is_some() {
        return "Enter runs the workflow  ·  Ctrl+S saves  ·  Esc cancels";
    }
    if st.mode == ToolMode::Fullscreen {
        "Enter copies  ·  Ctrl+S saves  ·  Esc closes"
    } else {
        "Enter copies  ·  Ctrl+S saves  ·  Esc back"
    }
}

fn render(c: &mut Canvas, st: &mut OverlayState) {
    let vs_w = st.vs.w as f32;
    let vs_h = st.vs.h as f32;
    let full = Rect::new(0.0, 0.0, vs_w, vs_h);
    c.clear(Color::new(0.03, 0.03, 0.04, 1.0));
    let base_ok = st.frame.width == st.vs.w as u32
        && st.frame.height == st.vs.h as u32
        && c.ensure_bgra_opaque(1, st.frame.width, st.frame.height, &st.frame.bgra);
    let layout = st.layout();
    let s_top = st.open_scale;

    // Paint the frozen desktop first. Without this the area outside the
    // selection stayed pure black instead of showing the dimmed screen.
    if base_ok {
        c.draw_image(1, full, None, 1.0, false);
    }

    if st.stage == Stage::Utility {
        match st.mode {
            ToolMode::ColorPicker => render_color_picker(c, st, vs_w, vs_h),
            ToolMode::Ruler => render_ruler(c, st, vs_w, vs_h),
            _ => {}
        }
        render_top(c, st, &layout, vs_w, vs_h);
        render_tooltip(c, st, &layout, vs_w, vs_h);
        return;
    }

    let dim = Color::new(0.0, 0.0, 0.0, st.dim);

    if st.stage == Stage::Selecting {
        c.fill_rect(full, dim);
        if !st.picking_window() && !st.picking_monitor() {
            let p = st.cursor;
            c.fill_rect(Rect::new(p.x.round(), 0.0, 1.0, vs_h), Color::new(1.0, 1.0, 1.0, 0.20));
            c.fill_rect(Rect::new(0.0, p.y.round(), vs_w, 1.0), Color::new(1.0, 1.0, 1.0, 0.20));
        }
        let mut show_drag = true;
        match &st.drag {
            Drag::RectSelect { start, current } => {
                let r = points_to_irect(*start, *current).intersect(&view_rect(st.vs));
                if r.w >= 1 && r.h >= 1 {
                    let rr = Rect::from_irect(r);
                    if base_ok {
                        c.draw_image(1, rr, Some(rr), 1.0, false);
                    }
                    c.stroke_rect(rr.inset(0.75), accent(), 1.5);
                    draw_corners(c, rr, accent(), 3.5 * s_top, 2.0);
                    draw_size_badge(c, r, s_top, vs_w, vs_h);
                }
            }
            Drag::Lasso { points } => {
                if points.len() >= 2 {
                    let mut pts: Vec<Point> = points.clone();
                    pts.push(st.cursor);
                    c.polyline(&pts, accent().alpha(0.90), 1.6, false, false);
                    let mut l = f32::MAX;
                    let mut t = f32::MAX;
                    let mut r = f32::MIN;
                    let mut b = f32::MIN;
                    for q in &pts {
                        l = l.min(q.x);
                        t = t.min(q.y);
                        r = r.max(q.x);
                        b = b.max(q.y);
                    }
                    let box_r = IntRect::from_ltrb(l.round() as i32, t.round() as i32, r.round() as i32, b.round() as i32);
                    if box_r.w >= 2 && box_r.h >= 2 {
                        draw_size_badge(c, box_r, s_top, vs_w, vs_h);
                    }
                }
            }
            Drag::None => {
                show_drag = false;
            }
        }
        if !show_drag {
            if st.picking_window() {
                if let Some(w) = st.hover_window.clone() {
                    let local = st.local_rect_from_virtual(w.rect);
                    let title = if w.title.trim().is_empty() { "Window".to_string() } else { crate::util::truncate_chars(&w.title, 46) };
                    let label = if st.mode.is_record() {
                        format!("Record  ·  {}  ·  {} × {}", title, w.rect.w, w.rect.h)
                    } else {
                        format!("{}  ·  {} × {}", title, w.rect.w, w.rect.h)
                    };
                    draw_hover_region(c, local, &label, vs_w, vs_h, s_top, base_ok);
                }
            } else if st.picking_monitor() {
                if let Some(m) = st.hover_monitor.clone() {
                    let local = st.local_rect_from_virtual(m.rect);
                    let label = if st.mode.is_record() {
                        format!("Record  ·  Display {}  ·  {} × {}", m.index + 1, m.rect.w, m.rect.h)
                    } else {
                        format!("Display {}  ·  {} × {}", m.index + 1, m.rect.w, m.rect.h)
                    };
                    draw_hover_region(c, local, &label, vs_w, vs_h, s_top, base_ok);
                }
            }
        }
        if st.magnifier
            && !st.picking_window()
            && !st.picking_monitor()
            && !matches!(st.drag, Drag::Lasso { .. })
            && hit_at(&layout, st.cursor).is_none()
        {
            draw_magnifier(c, st, vs_w, vs_h, s_top);
        }
        if st.hints {
            let hint = st.current_hint();
            if !hint.is_empty() {
                draw_hint(c, hint, s_top, vs_w, vs_h);
            }
        }
        render_top(c, st, &layout, vs_w, vs_h);
        render_record_menu(c, st, &layout);
        render_tooltip(c, st, &layout, vs_w, vs_h);
        return;
    }

    // Selected stage
    let s_sel = st.sel_scale();
    if st.mode == ToolMode::Multi && !st.multi.is_empty() {
        c.fill_rect(full, dim);
        for r in &st.multi {
            let rr = Rect::from_irect(*r);
            if base_ok {
                c.draw_image(1, rr, Some(rr), 1.0, false);
            }
            c.stroke_rect(rr.inset(0.75), accent(), 1.5);
        }
        if let Drag::RectSelect { start, current } = &st.drag {
            let r = points_to_irect(*start, *current).intersect(&view_rect(st.vs));
            if r.w >= 1 && r.h >= 1 {
                let rr = Rect::from_irect(r);
                if base_ok {
                    c.draw_image(1, rr, Some(rr), 1.0, false);
                }
                c.stroke_rect(rr.inset(0.75), accent(), 1.5);
                draw_size_badge(c, r, s_sel, vs_w, vs_h);
            }
        }
    } else if let Some(sel) = st.selection {
        let sel_r = Rect::from_irect(sel);
        c.fill_rect(full, dim);
        if let Some(poly) = st.freeform.clone() {
            let origin = Point::new(sel.x as f32, sel.y as f32);
            let pts: Vec<Point> = poly.iter().map(|p| Point::new(p.x + origin.x, p.y + origin.y)).collect();
            let pushed = c.push_polygon_clip(&pts);
            if base_ok {
                c.draw_image(1, full, None, 1.0, false);
            }
            draw_selection_content(c, st, sel, origin);
            if pushed {
                c.pop_polygon_clip();
            }
            if pts.len() >= 2 {
                let mut outline = pts.clone();
                outline.push(pts[0]);
                c.polyline(&outline, accent(), 2.0, false, false);
            }
            draw_size_badge(c, sel, s_sel, vs_w, vs_h);
        } else {
            if base_ok {
                c.draw_image(1, sel_r, Some(sel_r), 1.0, false);
            }
            c.push_clip(sel_r);
            draw_selection_content(c, st, sel, Point::new(sel.x as f32, sel.y as f32));
            c.pop_clip();
            c.stroke_rect(sel_r.inset(0.75), accent(), 1.5);
            if st.mode.allows_annotations() && st.tool == AnnotTool::Pointer {
                draw_handles(c, sel, s_sel);
            }
            draw_size_badge(c, sel, s_sel, vs_w, vs_h);
        }
    }
    if st.hints {
        let hint = selected_hint(st);
        if !hint.is_empty() {
            draw_hint(c, hint, s_top, vs_w, vs_h);
        }
    }
    render_main(c, st, &layout, vs_w, vs_h);
    render_options(c, st, &layout, vs_w, vs_h);
    render_tooltip(c, st, &layout, vs_w, vs_h);
}

fn draw_hover_region(c: &mut Canvas, local: IntRect, label: &str, vs_w: f32, vs_h: f32, s: f32, base_ok: bool) {
    let clipped = local.intersect(&IntRect::new(0, 0, vs_w as i32, vs_h as i32));
    if clipped.w < 2 || clipped.h < 2 {
        return;
    }
    let rr = Rect::from_irect(clipped);
    if base_ok {
        c.draw_image(1, rr, Some(rr), 1.0, false);
    }
    c.fill_rect(rr, accent().alpha(0.08));
    c.stroke_rect(rr.inset(0.75), accent(), 2.0);
    draw_corners(c, rr, accent(), 4.0 * s, 2.0);
    let (tw, _) = c.measure_text(label, 12.0 * s, W_SEMIBOLD);
    let w = (tw + 22.0 * s).min((vs_w - 16.0 * s).max(80.0 * s));
    let h = 28.0 * s;
    let x = rr.x.clamp(4.0 * s, (vs_w - w - 4.0 * s).max(4.0 * s));
    let mut y = rr.y - h - 6.0 * s;
    if y < 4.0 * s {
        y = rr.y + 6.0 * s;
    }
    let lr = Rect::new(x, y, w, h);
    c.drop_shadow(lr, 4.0 * s, 5.0 * s, 0.28);
    c.fill_round(lr, 4.0 * s, panel_bg());
    c.stroke_round(lr.inset(0.5), 3.5 * s, border_soft(), 1.0);
    c.text(label, lr, 12.0 * s, W_SEMIBOLD, Color::new(1.0, 1.0, 1.0, 0.96), TAlign::Center, TVAlign::Middle, false);
}

fn filter_label(kind: FilterKind) -> &'static str {
    match kind {
        FilterKind::Blur => "Blur",
        FilterKind::Pixelate => "Pixelate",
        FilterKind::Redact => "Redact",
    }
}

fn draw_selection_content(c: &mut Canvas, st: &mut OverlayState, sel: IntRect, origin: Point) {
    if st.filters_dirty {
        let old = std::mem::take(&mut st.filter_drawn_keys);
        for k in old {
            c.drop_image(k);
        }
    }
    unsafe { st.refresh_filters(); }

    let patches = std::mem::take(&mut st.filter_patches);
    let rev = st.filter_rev;
    for (idx, patch) in &patches {
        let Some(ann) = st.annotations.get(*idx) else { continue };
        let AnnotKind::Filter { rect, .. } = &ann.kind else { continue };
        let r = annotations::local_rect_to_int(*rect);
        let l = r.x.max(0);
        let t = r.y.max(0);
        let rr = r.right().min(sel.w);
        let bb = r.bottom().min(sel.h);
        if rr <= l || bb <= t {
            continue;
        }
        let key = FILTER_KEY_BASE + (rev << 8) + *idx as u64;
        if c.ensure_rgba(key, patch) {
            c.draw_image(
                key,
                Rect::new((sel.x + l) as f32, (sel.y + t) as f32, (rr - l) as f32, (bb - t) as f32),
                None,
                1.0,
                false,
            );
            if !st.filter_drawn_keys.contains(&key) {
                st.filter_drawn_keys.push(key);
            }
        }
    }
    st.filter_patches = patches;

    for ann in &st.annotations {
        if !matches!(ann.kind, AnnotKind::Filter { .. }) {
            annotations::draw_annotation(c, ann, origin);
        }
    }
    if let Some(draw) = &st.drawing {
        match &draw.kind {
            DrawKind::Filter { kind, a, b } => {
                let rr = Rect::from_points(
                    Point::new(a.x + origin.x, a.y + origin.y),
                    Point::new(b.x + origin.x, b.y + origin.y),
                );
                c.fill_rect(rr, accent().alpha(0.10));
                c.stroke_rect(rr, accent(), 1.5);
                let label = filter_label(*kind);
                let s = st.sel_scale();
                let (tw, _) = c.measure_text(label, 11.5 * s, W_SEMIBOLD);
                let w = tw + 16.0 * s;
                let h = 24.0 * s;
                let cx = rr.center().x - w * 0.5;
                let cy = rr.center().y - h * 0.5;
                let lr = Rect::new(cx, cy, w, h);
                c.fill_round(lr, 4.0 * s, panel_bg());
                c.stroke_round(lr.inset(0.5), 3.5 * s, Color::new(1.0, 1.0, 1.0, 0.16), 1.0);
                c.text(label, lr, 11.5 * s, W_SEMIBOLD, Color::new(1.0, 1.0, 1.0, 0.95), TAlign::Center, TVAlign::Middle, false);
            }
            _ => {
                if let Some(ann) = draw.to_annotation() {
                    annotations::draw_annotation(c, &ann, origin);
                }
            }
        }
    }
    if let Some(te) = &st.text_edit {
        let p = Point::new(origin.x + te.pos.x, origin.y + te.pos.y);
        let (tw, _) = c.measure_text(&te.text, te.size, W_SEMIBOLD);
        let w = tw.max(te.size * 0.9);
        let bb = Rect::new(p.x - 6.0, p.y - 6.0, w + 12.0, te.size * 1.55 + 8.0);
        c.fill_round(bb, 4.0, Color::new(0.0, 0.0, 0.0, 0.40));
        c.stroke_round(bb, 4.0, accent().alpha(0.90), 1.2);
        let r = Rect::new(p.x, p.y - te.size * 0.15, 4000.0, te.size * 1.55);
        c.text(&te.text, r, te.size, W_SEMIBOLD, te.color, TAlign::Left, TVAlign::Top, false);
        c.fill_rect(Rect::new(p.x + tw + 1.5, p.y + te.size * 0.04, 2.0, te.size * 1.0), accent());
    }
}

fn render_top(c: &mut Canvas, st: &OverlayState, layout: &BarLayout, vs_w: f32, vs_h: f32) {
    let Some(bar) = layout.top else { return };
    let s = st.open_scale;
    render_bar_bg(c, bar, s, vs_w, vs_h);
    let hovered = if st.mouse_in {
        hit_at(layout, st.cursor).filter(|h| st.hit_enabled(*h))
    } else {
        None
    };
    for it in &layout.top_items {
        let Hit::Top(a) = it.hit else { continue };
        let is_hovered = hovered == Some(it.hit);
        let active = matches!(a, TopAction::Mode(m) if m == st.mode);
        let is_close = matches!(a, TopAction::Close);
        draw_bar_button(
            c,
            it.rect,
            hit_icon(it.hit),
            s,
            is_hovered,
            st.pressed == Some(it.hit) && is_hovered,
            active,
            false,
            is_close && is_hovered,
            true,
            true,
        );
        if it.sep_after {
            let sx = it.rect.right() + 4.0 * s;
            c.fill_rect(Rect::new(sx, bar.y + 12.0 * s, 1.0, bar.h - 24.0 * s), Color::new(1.0, 1.0, 1.0, 0.13));
        }
    }
}

fn render_main(c: &mut Canvas, st: &OverlayState, layout: &BarLayout, vs_w: f32, vs_h: f32) {
    let Some(bar) = layout.main else { return };
    let s = st.sel_scale();
    render_bar_bg(c, bar, s, vs_w, vs_h);
    if let Some((r, label)) = &layout.multi_label {
        c.text(label, *r, 12.5 * s, W_MEDIUM, Color::new(1.0, 1.0, 1.0, 0.84), TAlign::Left, TVAlign::Middle, false);
    }
    let hovered = if st.mouse_in {
        hit_at(layout, st.cursor).filter(|h| st.hit_enabled(*h))
    } else {
        None
    };
    for it in &layout.main_items {
        let Hit::Ctx(a) = it.hit else { continue };
        let enabled = st.hit_enabled(it.hit);
        let is_hovered = enabled && hovered == Some(it.hit);
        let active = matches!(a, CtxAction::Tool(t) if t == st.tool) && enabled;
        let accent_btn = matches!(a, CtxAction::Copy | CtxAction::RunAuto);
        let is_close = matches!(a, CtxAction::Close);
        draw_bar_button(
            c,
            it.rect,
            hit_icon(it.hit),
            s,
            is_hovered,
            st.pressed == Some(it.hit) && is_hovered,
            active && !accent_btn,
            accent_btn,
            is_close && is_hovered,
            enabled,
            false,
        );
        if it.sep_after {
            let sx = it.rect.right() + 4.5 * s;
            c.fill_rect(Rect::new(sx, bar.y + 12.0 * s, 1.0, bar.h - 24.0 * s), Color::new(1.0, 1.0, 1.0, 0.13));
        }
    }
}

fn render_options(c: &mut Canvas, st: &OverlayState, layout: &BarLayout, vs_w: f32, vs_h: f32) {
    let Some(bar) = layout.options else { return };
    let s = st.sel_scale();
    render_bar_bg(c, bar, s, vs_w, vs_h);
    if let Some((lr, label)) = layout.option_label {
        c.text(label, lr, 11.5 * s, W_MEDIUM, Color::new(1.0, 1.0, 1.0, 0.72), TAlign::Left, TVAlign::Middle, false);
    }
    let hovered = if st.mouse_in { hit_at(layout, st.cursor) } else { None };
    for it in &layout.option_items {
        match it.hit {
            Hit::Swatch(i) => {
                let idx = (i as usize).min(annotations::PALETTE.len() - 1);
                let name = annotations::PALETTE[idx].0;
                let col = annotations::palette_color(name);
                let ctr = it.rect.center();
                let selected = annotations::color_name(st.color) == name;
                if hovered == Some(it.hit) {
                    c.fill_circle(ctr, 11.5 * s, hover_fill());
                }
                let radius = if selected { 7.5 * s } else { 7.0 * s };
                c.fill_circle(ctr, radius, col);
                c.stroke_circle(ctr, radius, Color::new(0.0, 0.0, 0.0, 0.35), 1.0);
                if selected {
                    c.stroke_circle(ctr, 11.0 * s, accent(), 1.8 * s);
                }
            }
            Hit::Width(lvl) => {
                let ctr = it.rect.center();
                let active = st.width_level == lvl;
                if hovered == Some(it.hit) {
                    c.fill_round(it.rect.inset(2.0 * s), 4.0 * s, hover_fill());
                } else if active {
                    c.fill_round(it.rect.inset(2.0 * s), 4.0 * s, active_fill());
                }
                let col = if st.tool.is_filter() { icon_fg() } else { st.color };
                let th = (2.0 + lvl as f32 * 2.0) * s;
                let len = 14.0 * s;
                c.fill_round(Rect::new(ctr.x - len * 0.5, ctr.y - th * 0.5, len, th), th * 0.5, col);
            }
            _ => {}
        }
    }
}

fn render_tooltip(c: &mut Canvas, st: &OverlayState, layout: &BarLayout, vs_w: f32, vs_h: f32) {
    if !st.mouse_in {
        return;
    }
    let Some(hit) = hit_at(layout, st.cursor).filter(|h| st.hit_enabled(*h)) else { return };
    let Some((text, anchor)) = st.tooltip_for(hit) else { return };
    let s = if matches!(hit, Hit::Top(_)) { st.open_scale } else { st.sel_scale() };
    let bar = match hit {
        Hit::Top(_) => layout.top.unwrap_or(anchor),
        _ => layout.main.unwrap_or(anchor),
    };
    let (tw, _) = c.measure_text(&text, 12.0 * s, W_MEDIUM);
    let w = (tw + 20.0 * s).min(vs_w - 8.0 * s);
    let h = 28.0 * s;
    let x = (anchor.center().x - w * 0.5).clamp(4.0 * s, (vs_w - w - 4.0 * s).max(4.0 * s));
    let total_bottom = match layout.options {
        Some(o) if hit_at(layout, st.cursor).map(|h| !matches!(h, Hit::Top(_))).unwrap_or(false) => o.bottom().max(bar.bottom()),
        _ => bar.bottom(),
    };
    let below = total_bottom + 8.0 * s;
    let y = if below + h <= vs_h - 4.0 * s {
        below
    } else {
        (bar.y - h - 8.0 * s).max(4.0 * s)
    };
    let r = Rect::new(x, y, w, h);
    c.drop_shadow(r, 4.0 * s, 6.0 * s, 0.32);
    c.fill_round(r, 4.0 * s, panel_bg());
    c.stroke_round(r.inset(0.5), 3.5 * s, Color::new(1.0, 1.0, 1.0, 0.14), 1.0);
    c.text(&text, r, 12.0 * s, W_MEDIUM, Color::new(1.0, 1.0, 1.0, 0.96), TAlign::Center, TVAlign::Middle, false);
}

fn render_color_picker(c: &mut Canvas, st: &OverlayState, vs_w: f32, vs_h: f32) {
    let s = st.open_scale;
    let p = st.cursor;
    let col = st.sampled_color();
    // Crosshair
    c.fill_rect(Rect::new(p.x.round(), 0.0, 1.0, vs_h), Color::new(1.0, 1.0, 1.0, 0.38));
    c.fill_rect(Rect::new(0.0, p.y.round(), vs_w, 1.0), Color::new(1.0, 1.0, 1.0, 0.38));

    let half = 6i32;
    let cells = (half * 2 + 1) as f32;
    let cell = 12.0 * s;
    let grid = cells * cell;
    let pad = 6.0 * s;
    let outer_w = grid + 2.0 * pad;
    let outer_h = grid + 2.0 * pad;
    let panel_h = 108.0 * s;
    let gap = 6.0 * s;
    // The info panel needs room for the hex value, RGB row and coordinates.
    let panel_w = outer_w.max(238.0 * s);
    let total_h = outer_h + gap + panel_h;
    let mut lx = p.x + 20.0 * s;
    if lx + panel_w > vs_w - 6.0 * s {
        lx = p.x - 20.0 * s - panel_w;
    }
    lx = lx.clamp(4.0 * s, (vs_w - panel_w - 4.0 * s).max(4.0 * s));
    let mut ly = p.y + 20.0 * s;
    if ly + total_h > vs_h - 6.0 * s {
        ly = p.y - 20.0 * s - total_h;
    }
    ly = ly.clamp(4.0 * s, (vs_h - total_h - 4.0 * s).max(4.0 * s));

    let outer = Rect::new(lx, ly, panel_w, outer_h);
    c.drop_shadow(outer, 10.0 * s, 10.0 * s, 0.38);
    c.fill_round(outer, 10.0 * s, bar_bg());
    c.stroke_round(outer.inset(0.5), 9.5 * s, border_soft(), 1.0);
    let gx = lx + (panel_w - grid) * 0.5;
    let gy = ly + pad;
    let px = p.x.round() as i32;
    let py = p.y.round() as i32;
    for dy in -half..=half {
        for dx in -half..=half {
            let pc = st.pixel_at(px + dx, py + dy);
            let x = gx + (dx + half) as f32 * cell;
            let y = gy + (dy + half) as f32 * cell;
            c.fill_rect(Rect::new(x, y, cell + 0.5, cell + 0.5), pc);
        }
    }
    let ccx = gx + (half as f32 + 0.5) * cell;
    let ccy = gy + (half as f32 + 0.5) * cell;
    let cr = Rect::new(ccx - cell * 0.5 - 0.5, ccy - cell * 0.5 - 0.5, cell + 1.0, cell + 1.0);
    c.stroke_rect(cr.inset(-1.5), Color::new(0.0, 0.0, 0.0, 0.85), 3.0);
    c.stroke_rect(cr.inset(-0.5), Color::new(1.0, 1.0, 1.0, 0.96), 1.5);

    let panel = Rect::new(lx, ly + outer_h + gap, panel_w, panel_h);
    c.drop_shadow(panel, 10.0 * s, 8.0 * s, 0.32);
    c.fill_round(panel, 6.0 * s, bar_bg());
    c.stroke_round(panel.inset(0.5), 5.5 * s, border_soft(), 1.0);
    let pp = 10.0 * s;
    let sw = Rect::new(panel.x + pp, panel.y + pp, 40.0 * s, 40.0 * s);
    c.fill_round(sw, 3.0 * s, col);
    c.stroke_round(sw.inset(0.5), 2.5 * s, Color::new(1.0, 1.0, 1.0, 0.28), 1.0);
    let ri = (col.r * 255.0).round().clamp(0.0, 255.0) as u8;
    let gi = (col.g * 255.0).round().clamp(0.0, 255.0) as u8;
    let bi = (col.b * 255.0).round().clamp(0.0, 255.0) as u8;
    let hex = format!("#{:02X}{:02X}{:02X}", ri, gi, bi);
    let tx = sw.right() + 10.0 * s;
    let tw = (panel.right() - 10.0 * s - tx).max(20.0);
    c.text(&hex, Rect::new(tx, panel.y + 8.0 * s, tw, 22.0 * s), 17.0 * s, W_SEMIBOLD, Color::new(1.0, 1.0, 1.0, 0.96), TAlign::Left, TVAlign::Middle, false);
    c.text(
        &format!("R {}  G {}  B {}", ri, gi, bi),
        Rect::new(tx, panel.y + 30.0 * s, tw, 16.0 * s),
        11.5 * s,
        W_MEDIUM,
        Color::new(1.0, 1.0, 1.0, 0.74),
        TAlign::Left,
        TVAlign::Middle,
        false,
    );
    let vp = st.virtual_point(p);
    c.text(
        &format!("x {}  y {}  ·  Enter copies", vp.x.round() as i32, vp.y.round() as i32),
        Rect::new(panel.x + pp, panel.y + 56.0 * s, panel.w - 20.0 * s, 16.0 * s),
        11.0 * s,
        W_REGULAR,
        Color::new(1.0, 1.0, 1.0, 0.58),
        TAlign::Left,
        TVAlign::Middle,
        false,
    );
    if !st.color_history.is_empty() {
        let label_w = 50.0 * s;
        c.text("Recent", Rect::new(panel.x + pp, panel.y + 79.0 * s, label_w, 18.0 * s), 10.5 * s, W_MEDIUM, Color::new(1.0, 1.0, 1.0, 0.52), TAlign::Left, TVAlign::Middle, false);
        let mut x = panel.x + pp + label_w;
        for rc in st.color_history.iter().take(8) {
            if x + 12.0 * s > panel.right() - 8.0 * s {
                break;
            }
            let ctr = Point::new(x + 7.0 * s, panel.y + 88.0 * s);
            c.fill_circle(ctr, 6.5 * s, *rc);
            c.stroke_circle(ctr, 6.5 * s, Color::new(1.0, 1.0, 1.0, 0.32), 1.0);
            x += 20.0 * s;
        }
    }
}

fn render_ruler(c: &mut Canvas, st: &OverlayState, vs_w: f32, vs_h: f32) {
    let s = st.open_scale;
    let vp = st.virtual_point(st.cursor);
    let mon = monitor_from_point(vp.x.round() as i32, vp.y.round() as i32).unwrap_or_else(primary_monitor);
    let mr = st.local_rect_from_virtual(mon.rect);
    let ml = mr.x as f32;
    let mt = mr.y as f32;
    let mright = mr.right() as f32;
    let mbottom = mr.bottom() as f32;
    let tick_col = Color::new(1.0, 1.0, 1.0, 0.38);
    let tick_major = Color::new(1.0, 1.0, 1.0, 0.62);
    let step = (100.0 * s).round().max(50.0);

    // Top edge ticks
    let mut x = ml;
    let mut n = 0i32;
    while x <= mright {
        let major = n % 5 == 0;
        let len = if major { 14.0 * s } else { 7.0 * s };
        c.fill_rect(Rect::new(x.round(), mt, 1.0, len), if major { tick_major } else { tick_col });
        if n % 2 == 0 {
            c.text(
                &format!("{}", (x - ml).round() as i32),
                Rect::new(x + 3.0 * s, mt + 1.0 * s, 46.0 * s, 13.0 * s),
                9.5 * s,
                W_MEDIUM,
                Color::new(1.0, 1.0, 1.0, 0.62),
                TAlign::Left,
                TVAlign::Top,
                false,
            );
        }
        x += step;
        n += 1;
    }
    // Left edge ticks
    let mut y = mt;
    let mut m = 0i32;
    while y <= mbottom {
        let major = m % 5 == 0;
        let len = if major { 14.0 * s } else { 7.0 * s };
        c.fill_rect(Rect::new(ml, y.round(), len, 1.0), if major { tick_major } else { tick_col });
        if m % 2 == 0 {
            c.text(
                &format!("{}", (y - mt).round() as i32),
                Rect::new(ml + 2.0 * s, y + 2.0 * s, 46.0 * s, 12.0 * s),
                9.5 * s,
                W_MEDIUM,
                Color::new(1.0, 1.0, 1.0, 0.62),
                TAlign::Left,
                TVAlign::Top,
                false,
            );
        }
        y += step;
        m += 1;
    }

    let green = Color::hex(0x4CD964, 1.0);
    if let (Some(a), Some(b)) = (st.ruler_start, st.ruler_end) {
        let rect = Rect::from_points(a, b);
        c.fill_rect(rect, green.alpha(0.10));
        c.stroke_rect(rect.inset(0.75), green, 1.6);
        c.line(a, b, green.alpha(0.72), 1.2);
        c.stroke_circle(a, 4.5 * s, Color::new(0.0, 0.0, 0.0, 0.6), 2.5 * s);
        c.fill_circle(a, 4.5 * s, green);
        c.stroke_circle(b, 4.5 * s, Color::new(0.0, 0.0, 0.0, 0.6), 2.5 * s);
        c.fill_circle(b, 4.5 * s, green);

        let w = (b.x - a.x).abs().round() as i32;
        let h = (b.y - a.y).abs().round() as i32;
        let diag = ((w as f64).powi(2) + (h as f64).powi(2)).sqrt();
        let angle = (h as f64).atan2(w as f64).to_degrees();
        let text = format!("{} × {} px   ·   {:.1} px   ·   {:.1}°", w, h, diag, angle);
        let (tw, _) = c.measure_text(&text, 12.5 * s, W_SEMIBOLD);
        let pill_w = tw + 24.0 * s;
        let pill_h = 30.0 * s;
        let cx = (rect.center().x - pill_w * 0.5).clamp(4.0 * s, (vs_w - pill_w - 4.0 * s).max(4.0 * s));
        let cy = (a.y.min(b.y) - pill_h - 8.0 * s).max(4.0 * s);
        let pr = Rect::new(cx, cy, pill_w, pill_h);
        c.drop_shadow(pr, 4.0 * s, 6.0 * s, 0.30);
        c.fill_round(pr, 4.0 * s, panel_bg());
        c.stroke_round(pr.inset(0.5), 3.5 * s, green.alpha(0.55), 1.0);
        c.text(&text, pr, 12.5 * s, W_SEMIBOLD, Color::new(1.0, 1.0, 1.0, 0.96), TAlign::Center, TVAlign::Middle, false);

        // Width / height edge labels
        let wl = format!("W {}", w);
        let hl = format!("H {}", h);
        let (ww, _) = c.measure_text(&wl, 11.0 * s, W_SEMIBOLD);
        let (hw, _) = c.measure_text(&hl, 11.0 * s, W_SEMIBOLD);
        let wr = Rect::new((rect.center().x - (ww + 16.0 * s) * 0.5).clamp(4.0 * s, (vs_w - ww - 20.0 * s).max(4.0 * s)), (rect.bottom() + 8.0 * s).min(vs_h - 26.0 * s), ww + 16.0 * s, 22.0 * s);
        c.pill(wr, panel_bg().alpha(0.92), green.alpha(0.45), Some(3.0 * s));
        c.text(&wl, wr, 11.0 * s, W_SEMIBOLD, green, TAlign::Center, TVAlign::Middle, false);
        let hr = Rect::new((rect.right() + 8.0 * s).min((vs_w - hw - 24.0 * s).max(4.0 * s)), (rect.center().y - 11.0 * s).clamp(4.0 * s, vs_h - 26.0 * s), hw + 16.0 * s, 22.0 * s);
        c.pill(hr, panel_bg().alpha(0.92), green.alpha(0.45), Some(3.0 * s));
        c.text(&hl, hr, 11.0 * s, W_SEMIBOLD, green, TAlign::Center, TVAlign::Middle, false);
    }
    draw_hint(c, "Drag to measure  ·  Shift snaps  ·  Right-click resets  ·  Esc", s, vs_w, vs_h);
}

// ---- developer snapshots (RUSTSNIP_SNAPSHOT_DIR) ---------------------------------

/// Synthetic desktop used only when `RUSTSNIP_SNAPSHOT_DIR` is set, so overlay
/// screenshots can be rendered offscreen even when the session is locked.
fn snapshot_frame(vs: IntRect) -> CaptureFrame {
    let (w, h) = (vs.w.max(1) as u32, vs.h.max(1) as u32);
    let (fw, fh) = (w as f32, h as f32);
    let rendered = crate::gfx::render_offscreen_rgba(w, h, |c| {
        for i in 0..24 {
            let t = i as f32 / 24.0;
            let col = Color::hex(0x312E81, 1.0).mix(Color::hex(0x0F172A, 1.0), t);
            c.fill_rect(Rect::new(0.0, fh * t, fw, fh / 24.0 + 1.0), col);
        }
        c.fill_circle(Point::new(fw * 0.80, fh * 0.22), fh * 0.24, Color::hex(0x6366F1, 0.24));
        c.fill_circle(Point::new(fw * 0.16, fh * 0.84), fh * 0.28, Color::hex(0x0EA5E9, 0.20));
        let win = Rect::new(fw * 0.15, fh * 0.11, fw * 0.70, fh * 0.74);
        c.drop_shadow(win, 16.0, 28.0, 0.55);
        c.fill_round(win, 16.0, Color::hex(0xF8FAFC, 1.0));
        c.fill_round(Rect::new(win.x, win.y, win.w, 48.0), 16.0, Color::hex(0xE2E8F0, 1.0));
        c.fill_rect(Rect::new(win.x, win.y + 30.0, win.w, 18.0), Color::hex(0xE2E8F0, 1.0));
        for (i, col) in [0xF87171u32, 0xFBBF24, 0x34D399].iter().enumerate() {
            c.fill_circle(Point::new(win.x + 26.0 + i as f32 * 22.0, win.y + 24.0), 6.0, Color::hex(*col, 1.0));
        }
        c.text(
            "RustSnip — Project workspace",
            Rect::new(win.x + 96.0, win.y, win.w - 160.0, 48.0),
            15.0,
            W_SEMIBOLD,
            Color::hex(0x0F172A, 1.0),
            TAlign::Left,
            TVAlign::Middle,
            false,
        );
        // Sidebar
        c.fill_round(Rect::new(win.x + 16.0, win.y + 64.0, 210.0, win.h - 80.0), 12.0, Color::hex(0xEEF2F7, 1.0));
        c.text("Workspace", Rect::new(win.x + 34.0, win.y + 82.0, 170.0, 22.0), 12.0, W_SEMIBOLD, Color::hex(0x64748B, 1.0), TAlign::Left, TVAlign::Middle, false);
        for (i, label) in ["Overview", "Screenshots", "Recordings", "Uploads", "Workflows", "Settings"].iter().enumerate() {
            let y = win.y + 116.0 + i as f32 * 40.0;
            if i == 1 {
                c.fill_round(Rect::new(win.x + 26.0, y - 4.0, 190.0, 34.0), 8.0, Color::hex(0xFFFFFF, 1.0));
            }
            c.text(label, Rect::new(win.x + 44.0, y, 160.0, 26.0), 13.5, if i == 1 { W_SEMIBOLD } else { W_REGULAR }, Color::hex(if i == 1 { 0x0F172A } else { 0x475569 }, 1.0), TAlign::Left, TVAlign::Middle, false);
        }
        // Cards + content
        let cx = win.x + 250.0;
        let cw = win.w - 282.0;
        c.text("Recent captures", Rect::new(cx, win.y + 74.0, cw, 26.0), 17.0, W_SEMIBOLD, Color::hex(0x0F172A, 1.0), TAlign::Left, TVAlign::Middle, false);
        let tiles = [(0x4F46E5u32, "Editor"), (0x0EA5E9, "Browser"), (0x10B981, "Terminal"), (0xF59E0B, "Notes")];
        for (i, (col, _label)) in tiles.iter().enumerate() {
            let tw = (cw - 3.0 * 16.0) / 4.0;
            let tile = Rect::new(cx + i as f32 * (tw + 16.0), win.y + 112.0, tw, 132.0);
            c.fill_round(tile, 12.0, Color::hex(*col, 1.0));
            c.fill_circle(Point::new(tile.x + 28.0, tile.y + 30.0), 10.0, Color::hex(0xFFFFFF, 0.85));
            c.fill_round(Rect::new(tile.x + 16.0, tile.y + 92.0, tw - 32.0, 8.0), 4.0, Color::hex(0xFFFFFF, 0.75));
            c.fill_round(Rect::new(tile.x + 16.0, tile.y + 108.0, tw * 0.55, 8.0), 4.0, Color::hex(0xFFFFFF, 0.5));
        }
        let rows = [("Landing page hero", "1920 × 1080  ·  PNG"), ("Checkout flow bug", "1440 × 900  ·  PNG"), ("Release demo", "1280 × 720  ·  MP4")];
        for (i, (title, meta)) in rows.iter().enumerate() {
            let row = Rect::new(cx, win.y + 268.0 + i as f32 * 58.0, cw, 48.0);
            c.fill_round(row, 10.0, Color::hex(0xF1F5F9, 1.0));
            c.fill_round(Rect::new(row.x + 10.0, row.y + 8.0, 44.0, 32.0), 6.0, Color::hex([0x4F46E5, 0x0EA5E9, 0x10B981][i], 1.0));
            c.text(title, Rect::new(row.x + 68.0, row.y + 4.0, row.w - 90.0, 22.0), 13.5, W_SEMIBOLD, Color::hex(0x0F172A, 1.0), TAlign::Left, TVAlign::Middle, false);
            c.text(meta, Rect::new(row.x + 68.0, row.y + 23.0, row.w - 90.0, 20.0), 11.5, W_REGULAR, Color::hex(0x64748B, 1.0), TAlign::Left, TVAlign::Middle, false);
        }
    });
    let rgba = match rendered {
        Ok((_, img)) => img,
        Err(_) => RgbaImage::new(w, h),
    };
    let mut bgra = Vec::with_capacity((w as usize) * (h as usize) * 4);
    for p in rgba.as_raw().chunks_exact(4) {
        bgra.extend_from_slice(&[p[2], p[1], p[0], 255]);
    }
    CaptureFrame::from_bgra(vs, bgra, "snapshot", 0.0)
}

fn snapshot_overlay_states(st: &mut OverlayState) {
    let (w, h) = (st.vs.w.max(1) as u32, st.vs.h.max(1) as u32);
    let (fw, fh) = (w as f32, h as f32);
    let red = annotations::palette_color("Red");
    let sw = annotations::stroke_width(1, 1.0);

    // 1. Selecting a region: dimmed desktop, drag rectangle, size pill, loupe.
    st.stage = Stage::Selecting;
    st.mode = ToolMode::Region;
    st.selection = None;
    st.annotations.clear();
    let a = Point::new(fw * 0.30, fh * 0.27);
    let b = Point::new(fw * 0.65, fh * 0.66);
    st.cursor = b;
    st.drag = Drag::RectSelect { start: a, current: b };
    crate::gfx::snapshot_to_env("overlay-select", w, h, |c| render(c, st));
    st.drag = Drag::None;

    // 2. Selected: annotated capture with contextual toolbar, hover + tooltip.
    st.stage = Stage::Selected;
    st.mode = ToolMode::Region;
    let sel = IntRect::new((fw * 0.24) as i32, (fh * 0.20) as i32, (fw * 0.52) as i32, (fh * 0.44) as i32);
    st.selection = Some(sel);
    st.sel_scale_val = st.open_scale;
    st.tool = AnnotTool::Pen;
    st.color = red;
    st.width_level = 1;
    st.annotations = vec![
        Annotation {
            kind: AnnotKind::Shape { tool: ShapeKind::Rectangle, a: Point::new(60.0, 78.0), b: Point::new(420.0, 220.0) },
            color: red,
            width: sw,
        },
        Annotation {
            kind: AnnotKind::Shape { tool: ShapeKind::Arrow, a: Point::new(470.0, 310.0), b: Point::new(640.0, 170.0) },
            color: red,
            width: sw,
        },
        Annotation {
            kind: AnnotKind::Step { center: Point::new(690.0, 92.0), radius: 18.0, n: 1 },
            color: red,
            width: 0.0,
        },
    ];
    st.filters_dirty = true;
    let layout = st.layout();
    if let Some(it) = layout.main_items.iter().find(|it| it.hit == Hit::Ctx(CtxAction::Copy)) {
        st.cursor = it.rect.center();
    }
    st.mouse_in = true;
    crate::gfx::snapshot_to_env("overlay-edit", w, h, |c| render(c, st));

    // 3. Color picker with loupe grid and recent colours.
    st.stage = Stage::Utility;
    st.mode = ToolMode::ColorPicker;
    st.cursor = Point::new(fw * 0.52, fh * 0.46);
    crate::gfx::snapshot_to_env("overlay-color", w, h, |c| render(c, st));

    // 4. Screen ruler with a measured rectangle.
    st.mode = ToolMode::Ruler;
    st.ruler_start = Some(Point::new(fw * 0.30, fh * 0.32));
    st.ruler_end = Some(Point::new(fw * 0.62, fh * 0.58));
    st.cursor = Point::new(fw * 0.62, fh * 0.58);
    crate::gfx::snapshot_to_env("overlay-ruler", w, h, |c| render(c, st));

    // 5. Fullscreen capture: the toolbar docks at the TOP of the screen and
    // stays visible instead of dropping under the taskbar.
    st.stage = Stage::Selected;
    st.mode = ToolMode::Fullscreen;
    st.selection = Some(view_rect(st.vs));
    st.sel_scale_val = st.open_scale;
    st.tool = AnnotTool::Pointer;
    st.annotations.clear();
    st.text_edit = None;
    st.mouse_in = false;
    let layout = st.layout();
    if let Some(it) = layout.main_items.iter().find(|it| it.hit == Hit::Ctx(CtxAction::Copy)) {
        st.cursor = it.rect.center();
        st.mouse_in = true;
    }
    crate::gfx::snapshot_to_env("overlay-fullscreen", w, h, |c| render(c, st));
    st.mouse_in = false;

    // 6. Record start: the top bar with its Record dropdown open, one row hovered.
    st.stage = Stage::Selecting;
    st.mode = ToolMode::RecordMp4;
    st.selection = None;
    st.drag = Drag::None;
    st.annotations.clear();
    st.record_menu = Some(false);
    st.record_pick = RecordPick::Region;
    st.record_default = Some(IntRect::new((fw * 0.30) as i32, (fh * 0.30) as i32, 800, 500));
    let layout = st.layout();
    if let Some(m) = &layout.record_menu {
        if let Some(row) = m.rows.get(1) {
            st.cursor = row.rect.center();
            st.mouse_in = true;
        }
    }
    crate::gfx::snapshot_to_env("overlay-record-menu", w, h, |c| render(c, st));
    st.record_menu = None;
    st.record_default = None;
    st.mouse_in = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_menu_layout_fits_and_grows_with_default_region() {
        let (vs_w, vs_h, s) = (1920.0, 1080.0, 1.0);
        let anchor = Rect::new(600.0, 10.0, 36.0, 36.0);
        let m3 = build_record_menu(anchor, false, None, s, vs_w, vs_h);
        let m4 = build_record_menu(anchor, true, Some(IntRect { x: 100, y: 100, w: 800, h: 500 }), s, vs_w, vs_h);
        assert_eq!(m3.rows.len(), 3);
        assert_eq!(m4.rows.len(), 4);
        assert_eq!(m4.rect.h - m3.rect.h, RM_ROW_H + RM_ROW_GAP);
        assert!(m4.rows.last().unwrap().sub.contains("800 × 500"));
        assert_eq!(m3.rows[0].item, RecordMenuItem::Window);
        assert_eq!(m3.rows[1].item, RecordMenuItem::Screen);
        assert_eq!(m3.rows[2].item, RecordMenuItem::Region);
        assert_eq!(m4.rows[3].item, RecordMenuItem::DefaultRegion);
        for m in [&m3, &m4] {
            assert!(m.rect.x >= 0.0 && m.rect.right() <= vs_w && m.rect.y >= 0.0 && m.rect.bottom() <= vs_h);
            assert!(m.rect.y >= anchor.bottom(), "the menu hangs under the Record button");
            assert!(m.header.bottom() <= m.rows[0].rect.y, "the header sits above the rows");
            for row in &m.rows {
                assert!(row.rect.x >= m.rect.x && row.rect.right() <= m.rect.right() && row.rect.bottom() <= m.rect.bottom());
            }
        }
        // A button at the right edge keeps the menu on screen.
        let edge = build_record_menu(Rect::new(1890.0, 10.0, 36.0, 36.0), false, None, s, vs_w, vs_h);
        assert!(edge.rect.right() <= vs_w && edge.rect.x >= 0.0);
    }

    #[test]
    fn record_menu_renders_offscreen() {
        let _gfx = crate::gfx::test_gfx_lock();
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let m = build_record_menu(
            Rect::new(600.0, 10.0, 36.0, 36.0),
            false,
            Some(IntRect { x: 100, y: 100, w: 800, h: 500 }),
            1.0,
            1920.0,
            1080.0,
        );
        let (w, h) = (m.rect.w as u32, m.rect.h as u32);
        let origin = Point::new(m.rect.x, m.rect.y);
        let (_, img) = crate::gfx::render_offscreen_rgba(w, h, |c| paint_record_menu_at(c, &m, Some(RecordMenuItem::Window), 1.0, origin))
            .expect("record menu render");
        assert_eq!(img.dimensions(), (w, h));
        if let Some(dir) = std::env::var_os("RS_DUMP_UI") {
            let _ = img.save(std::path::Path::new(&dir).join("record_menu.png"));
        }
        // Sample just inside each row's left edge at mid height (left of the icon tile).
        let row_x = (m.rows[0].rect.x - m.rect.x) as u32 + 3;
        let row_y = |i: usize| (m.rows[i].rect.y - m.rect.y + m.rows[i].rect.h * 0.5) as u32;
        let hovered = img.get_pixel(row_x, row_y(0));
        let idle = img.get_pixel(row_x, row_y(2));
        assert_ne!(hovered, idle, "hover marks only the first row");
        assert!(hovered[0] > 25 || hovered[1] > 25 || hovered[2] > 25, "hovered row fill missing: {hovered:?}");
        // Panel body, far from any row or header text.
        let body = img.get_pixel(w / 2, 2);
        assert!(body[3] > 200 && body == idle, "panel body missing: {body:?}");
        if let Some(dir) = std::env::var_os("RS_DUMP_UI") {
            let _ = img.save(std::path::Path::new(&dir).join("record_menu.png"));
        }
    }
}
