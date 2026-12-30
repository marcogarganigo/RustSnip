//! Direct2D + DirectWrite rendering layer. All UI drawing in RustSnip goes
//! through this small immediate-mode canvas; there is no HTML/JS layer.

use crate::util::{premultiplied_bgra_to_rgba, rgba_to_premultiplied_bgra, Color, Point, Rect};
use image::RgbaImage;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::hash::{BuildHasherDefault, Hasher};
use windows::core::{w, Interface, PCWSTR, Result as WinResult};
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

pub const W_REGULAR: i32 = 400;
pub const W_MEDIUM: i32 = 500;
pub const W_SEMIBOLD: i32 = 600;
pub const W_BOLD: i32 = 700;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TVAlign {
    Top,
    Middle,
    Bottom,
}

/// Small non-cryptographic hasher (FxHash-style) for the per-frame lookups of
/// colours, formats and text layouts. The keys are tiny integers/structs, so
/// SipHash is measurable overhead in the immediate-mode paint loop.
#[derive(Default)]
struct FastHasher(u64);

impl FastHasher {
    const K: u64 = 0x517c_c1b7_2722_0a95;

    #[inline]
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(Self::K);
    }
}

impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.add(b as u64);
        }
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add(i as u64);
    }
    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.add(i as u64);
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add(i as u64);
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }
}

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;

#[inline]
fn fast_map<K, V>() -> FastMap<K, V> {
    FastMap::with_hasher(BuildHasherDefault::default())
}

#[inline]
fn fast_map_cap<K, V>(cap: usize) -> FastMap<K, V> {
    FastMap::with_capacity_and_hasher(cap, BuildHasherDefault::default())
}

pub struct Gfx {
    pub factory: ID2D1Factory,
    pub dwrite: IDWriteFactory,
    formats: RefCell<FastMap<TextKey, IDWriteTextFormat>>,
    layouts: RefCell<FastMap<LayoutKey, CachedLayout>>,
    round_style: ID2D1StrokeStyle,
    icon_geos: RefCell<FastMap<u16, IconGeo>>,
    round_clips: RefCell<FastMap<RoundClipKey, ID2D1RoundedRectangleGeometry>>,
}

/// Cached Direct2D geometry for one icon path (built on first use).
struct IconGeo {
    stroke: Option<ID2D1PathGeometry>,
    fill: Option<ID2D1PathGeometry>,
}

// Direct2D single-threaded factory and DirectWrite factory are only used from the
// UI thread. The static wrapper exists so every window shares one factory.
unsafe impl Send for Gfx {}
unsafe impl Sync for Gfx {}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct TextKey {
    size_q: u32,
    weight: u32,
    align: u8,
    valign: u8,
    wrap: bool,
    family: u8,
}

/// Bounded DirectWrite text-layout cache. Shaping text is the most expensive
/// part of the immediate-mode UI, so each distinct (text, format, box) is
/// shaped once and reused on later frames. The cache is flushed when it grows
/// past `MAX_LAYOUTS` entries to keep memory flat.
const MAX_LAYOUTS: usize = 1024;

/// Quantized rounded-rectangle clip key. Clipped thumbnails repeat their exact
/// rect and radius every frame, so the geometry is built once and reused.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct RoundClipKey {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    r: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct LayoutKey {
    fmt: TextKey,
    w_q: u32,
    h_q: u32,
    hash: u64,
    len: u32,
}

struct CachedLayout {
    text: Box<str>,
    layout: IDWriteTextLayout,
}

#[inline]
fn text_hash(text: &str) -> u64 {
    // FNV-1a, no allocation.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[inline]
fn quant(v: f32) -> u32 {
    (v * 4.0).round().clamp(0.0, 4_000_000.0) as u32
}

#[inline]
fn format_key(size: f32, weight: i32, align: TAlign, valign: TVAlign, wrap: bool, family: u8) -> TextKey {
    TextKey {
        size_q: (size * 8.0).round().clamp(1.0, 4000.0) as u32,
        weight: weight as u32,
        align: match align {
            TAlign::Left => 0,
            TAlign::Center => 1,
            TAlign::Right => 2,
        },
        valign: match valign {
            TVAlign::Top => 0,
            TVAlign::Middle => 1,
            TVAlign::Bottom => 2,
        },
        wrap,
        family,
    }
}

impl Gfx {
    fn new() -> WinResult<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 4.0,
                dashStyle: D2D1_DASH_STYLE_SOLID,
                dashOffset: 0.0,
            };
            let round_style = factory.CreateStrokeStyle(&props, None)?;
            Ok(Self {
                factory,
                dwrite,
                formats: RefCell::new(fast_map()),
                // Pre-size the layout cache so the first frames do not rehash.
                layouts: RefCell::new(fast_map_cap(512)),
                round_style,
                icon_geos: RefCell::new(fast_map_cap(80)),
                round_clips: RefCell::new(fast_map_cap(32)),
            })
        }
    }

    /// Build a private text format. Used for paragraphs, which need their own
    /// line spacing and must not touch the shared cached formats.
    #[allow(clippy::too_many_arguments)]
    fn build_format(&self, size: f32, weight: i32, align: TAlign, valign: TVAlign, wrap: bool, family: u8) -> Option<IDWriteTextFormat> {
        unsafe {
            let fam: Vec<u16> = match family {
                1 => "Consolas".encode_utf16().chain(std::iter::once(0)).collect(),
                _ => "Segoe UI".encode_utf16().chain(std::iter::once(0)).collect(),
            };
            let locale = w!("en-us");
            let f = self
                .dwrite
                .CreateTextFormat(
                    PCWSTR(fam.as_ptr()),
                    None,
                    DWRITE_FONT_WEIGHT(weight),
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    locale,
                )
                .ok()?;
            let _ = f.SetTextAlignment(match align {
                TAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                TAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                TAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let _ = f.SetParagraphAlignment(match valign {
                TVAlign::Top => DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                TVAlign::Middle => DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                TVAlign::Bottom => DWRITE_PARAGRAPH_ALIGNMENT_FAR,
            });
            let _ = f.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP });
            Some(f)
        }
    }

    fn format(&self, size: f32, weight: i32, align: TAlign, valign: TVAlign, wrap: bool, family: u8) -> Option<IDWriteTextFormat> {
        let key = format_key(size, weight, align, valign, wrap, family);
        if let Some(f) = self.formats.borrow().get(&key) {
            return Some(f.clone());
        }
        let f = self.build_format(size, weight, align, valign, wrap, family)?;
        self.formats.borrow_mut().insert(key, f.clone());
        Some(f)
    }

    /// Shape `text` once per (text, format, box) and run `f` with the cached
    /// layout. The cache is borrowed only for the call, so the common case does
    /// no COM AddRef/Release and no allocation.
    #[allow(clippy::too_many_arguments)]
    fn with_layout<R>(&self, text: &str, size: f32, weight: i32, align: TAlign, valign: TVAlign, wrap: bool, family: u8, w: f32, h: f32, f: impl FnOnce(&IDWriteTextLayout) -> R) -> Option<R> {
        let fmt_key = format_key(size, weight, align, valign, wrap, family);
        let key = LayoutKey { fmt: fmt_key, w_q: quant(w.max(1.0)), h_q: quant(h.max(1.0)), hash: text_hash(text), len: text.len() as u32 };
        {
            let cache = self.layouts.borrow();
            if let Some(c) = cache.get(&key) {
                if &*c.text == text {
                    return Some(f(&c.layout));
                }
                // 64-bit hash collision with different text: skip the cache.
                return None;
            }
        }
        let fmt = self.format(size, weight, align, valign, wrap, family)?;
        let u: Vec<u16> = text.encode_utf16().collect();
        let layout = unsafe { self.dwrite.CreateTextLayout(&u, &fmt, w.max(1.0), h.max(1.0)).ok()? };
        let mut cache = self.layouts.borrow_mut();
        if cache.len() >= MAX_LAYOUTS {
            cache.clear();
        }
        let entry = cache.entry(key).or_insert_with(|| CachedLayout { text: text.into(), layout });
        Some(f(&entry.layout))
    }

    /// Build a Direct2D geometry from normalized icon path data (absolute
    /// `M x y`, `L x y`, `C x1 y1 x2 y2 x y` and `Z` tokens). Geometry is built
    /// in icon space (24x24) and cached; callers apply the placement transform.
    fn build_icon_geo(&self, data: &str, filled: bool) -> Option<ID2D1PathGeometry> {
        if data.is_empty() {
            return None;
        }
        unsafe {
            let geo = self.factory.CreatePathGeometry().ok()?;
            let sink = geo.Open().ok()?;
            let begin = if filled { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW };
            let mut toks = data.split_ascii_whitespace();
            let mut open = false;
            macro_rules! num {
                () => {
                    match toks.next().and_then(|t| t.parse::<f32>().ok()) {
                        Some(v) => v,
                        None => {
                            if open {
                                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                            }
                            let _ = sink.Close();
                            return None;
                        }
                    }
                };
            }
            while let Some(t) = toks.next() {
                match t {
                    "M" => {
                        let x = num!();
                        let y = num!();
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        sink.BeginFigure(D2D_POINT_2F { x, y }, begin);
                        open = true;
                    }
                    "L" => {
                        let x = num!();
                        let y = num!();
                        sink.AddLine(D2D_POINT_2F { x, y });
                    }
                    "C" => {
                        let x1 = num!();
                        let y1 = num!();
                        let x2 = num!();
                        let y2 = num!();
                        let x = num!();
                        let y = num!();
                        let seg = D2D1_BEZIER_SEGMENT {
                            point1: D2D_POINT_2F { x: x1, y: y1 },
                            point2: D2D_POINT_2F { x: x2, y: y2 },
                            point3: D2D_POINT_2F { x, y },
                        };
                        sink.AddBezier(&seg);
                    }
                    "Z" => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            open = false;
                        }
                    }
                    _ => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        let _ = sink.Close();
                        return None;
                    }
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close().ok()?;
            Some(geo)
        }
    }

    /// Run `f` with the cached stroke/fill geometry of one icon, building it on
    /// first use. The cache is borrowed only for the draw call.
    fn with_icon_geo<R>(&self, key: u16, stroke: &str, fill: &str, f: impl FnOnce(Option<&ID2D1PathGeometry>, Option<&ID2D1PathGeometry>) -> R) -> R {
        if !self.icon_geos.borrow().contains_key(&key) {
            let s = self.build_icon_geo(stroke, false);
            let fl = self.build_icon_geo(fill, true);
            self.icon_geos.borrow_mut().insert(key, IconGeo { stroke: s, fill: fl });
        }
        let cache = self.icon_geos.borrow();
        let g = cache.get(&key);
        f(g.and_then(|g| g.stroke.as_ref()), g.and_then(|g| g.fill.as_ref()))
    }
}

/// Pointer to the lazily built `Gfx` (0 = not built yet). Direct2D and
/// DirectWrite keep device resources alive while their factories exist, so
/// the whole object is dropped when RustSnip goes idle and rebuilt on the
/// next paint.
static GFX: std::sync::Mutex<usize> = std::sync::Mutex::new(0);

pub fn gfx() -> &'static Gfx {
    let mut slot = GFX.lock().unwrap_or_else(|e| e.into_inner());
    if *slot == 0 {
        let g = Box::new(Gfx::new().expect("Direct2D/DirectWrite initialization failed"));
        *slot = Box::into_raw(g) as usize;
    }
    unsafe { &*(*slot as *const Gfx) }
}

/// Drop the Direct2D/DirectWrite factories and their caches. Must only be
/// called on the UI thread while no window is open (or rendering); the next
/// `gfx()` call builds everything again.
pub fn release_idle_gfx() {
    if std::thread::panicking() {
        return;
    }
    let mut slot = GFX.lock().unwrap_or_else(|e| e.into_inner());
    if *slot != 0 {
        let ptr = *slot as *mut Gfx;
        *slot = 0;
        unsafe {
            drop(Box::from_raw(ptr));
        }
    }
}

/// The Direct2D factories are single-threaded. Tests run on parallel threads,
/// so every test that renders takes this lock to avoid racing on the factory.
#[cfg(test)]
pub fn test_gfx_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug)]
pub enum RenderError {
    Recreate,
    Empty,
}

struct CachedImage {
    w: u32,
    h: u32,
    bitmap: ID2D1Bitmap,
}

/// Owns the Direct2D render target and its cached bitmaps for one window.
///
/// Frames are drawn by a Direct2D DC render target (software rasterizer) into a
/// top-down DIB section and copied to the window with one BitBlt. Unlike an
/// HWND render target this never creates a hardware D3D device: the GPU driver
/// is not loaded (no ~50 MB of private driver memory, no ~150 ms device setup)
/// and a window frame costs well under a millisecond of CPU.
pub struct Surface {
    hwnd: HWND,
    width: u32,
    height: u32,
    rt: Option<ID2D1DCRenderTarget>,
    target: Option<ID2D1RenderTarget>,
    mem_dc: HDC,
    dib: Option<HBITMAP>,
    old: HGDIOBJ,
    layer: Option<ID2D1Layer>,
    images: FastMap<u64, CachedImage>,
    brushes: FastMap<u32, ID2D1SolidColorBrush>,
}

impl Surface {
    pub fn new(hwnd: HWND) -> Self {
        // A typical window uses 10-30 distinct colours; pre-size both maps.
        Self {
            hwnd,
            width: 0,
            height: 0,
            rt: None,
            target: None,
            mem_dc: HDC(std::ptr::null_mut()),
            dib: None,
            old: HGDIOBJ(std::ptr::null_mut()),
            layer: None,
            images: fast_map(),
            brushes: fast_map_cap(32),
        }
    }

    pub fn clear_images(&mut self) {
        self.images.clear();
    }

    /// Drop the render target, its DIB and every target-bound cache.
    fn release_target(&mut self) {
        self.rt = None;
        self.target = None;
        self.layer = None;
        self.images.clear();
        self.brushes.clear();
        self.width = 0;
        self.height = 0;
        unsafe {
            if !self.mem_dc.is_invalid() {
                if let Some(b) = self.dib.take() {
                    let _ = SelectObject(self.mem_dc, self.old);
                    let _ = DeleteObject(HGDIOBJ(b.0));
                }
                let _ = DeleteDC(self.mem_dc);
                // GDI batches deletes; flush so a fullscreen DIB is returned
                // to the OS right when the window closes, not seconds later.
                let _ = GdiFlush();
            }
        }
        self.mem_dc = HDC(std::ptr::null_mut());
        self.dib = None;
        self.old = HGDIOBJ(std::ptr::null_mut());
    }

    pub fn set_hwnd(&mut self, hwnd: HWND) {
        self.release_target();
        self.hwnd = hwnd;
    }

    fn props() -> D2D1_RENDER_TARGET_PROPERTIES {
        D2D1_RENDER_TARGET_PROPERTIES {
            // Software rasterizer: no D3D device, no GPU driver load.
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        }
    }

    fn ensure_target(&mut self, g: &Gfx, w: u32, h: u32) -> WinResult<()> {
        if w == 0 || h == 0 {
            return Ok(());
        }
        if self.rt.is_some() && self.width == w && self.height == h {
            return Ok(());
        }
        self.release_target();
        unsafe {
            let mem_dc = CreateCompatibleDC(HDC(std::ptr::null_mut()));
            if mem_dc.is_invalid() {
                return Err(windows::Win32::Foundation::E_OUTOFMEMORY.into());
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = std::ptr::null_mut();
            let dib = match CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) if !bits.is_null() => b,
                _ => {
                    let _ = DeleteDC(mem_dc);
                    return Err(windows::Win32::Foundation::E_OUTOFMEMORY.into());
                }
            };
            let old = SelectObject(mem_dc, HGDIOBJ(dib.0));
            let rt: ID2D1DCRenderTarget = match g.factory.CreateDCRenderTarget(&Self::props()) {
                Ok(rt) => rt,
                Err(e) => {
                    let _ = SelectObject(mem_dc, old);
                    let _ = DeleteObject(HGDIOBJ(dib.0));
                    let _ = DeleteDC(mem_dc);
                    return Err(e);
                }
            };
            let rc = windows::Win32::Foundation::RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 };
            if let Err(e) = rt.BindDC(mem_dc, &rc) {
                let _ = SelectObject(mem_dc, old);
                let _ = DeleteObject(HGDIOBJ(dib.0));
                let _ = DeleteDC(mem_dc);
                return Err(e);
            }
            let target: ID2D1RenderTarget = match rt.cast() {
                Ok(t) => t,
                Err(e) => {
                    let _ = SelectObject(mem_dc, old);
                    let _ = DeleteObject(HGDIOBJ(dib.0));
                    let _ = DeleteDC(mem_dc);
                    return Err(e);
                }
            };
            self.mem_dc = mem_dc;
            self.dib = Some(dib);
            self.old = old;
            self.rt = Some(rt);
            self.target = Some(target);
            self.width = w;
            self.height = h;
        }
        Ok(())
    }

    /// Render one frame into the DIB and blit it to the window. The closure gets
    /// a canvas and can mutate any window state that is not owned by `Surface`.
    /// Returns `None` when the client area is empty. On failure the target and
    /// cached bitmaps are dropped; the caller should invalidate so a fresh frame
    /// is drawn.
    pub fn render<R>(&mut self, w: u32, h: u32, f: impl FnOnce(&mut Canvas) -> R) -> Result<Option<R>, RenderError> {
        if w == 0 || h == 0 {
            return Err(RenderError::Empty);
        }
        let g = gfx();
        if self.ensure_target(g, w, h).is_err() {
            self.release_target();
            return Err(RenderError::Recreate);
        }
        let (rt, target) = match (self.rt.as_ref(), self.target.as_ref()) {
            (Some(rt), Some(target)) => (rt, target),
            _ => return Err(RenderError::Recreate),
        };
        unsafe {
            target.BeginDraw();
        }
        let out = {
            let mut canvas = Canvas {
                gfx: g,
                rt: target,
                images: &mut self.images,
                brushes: &mut self.brushes,
                layer: &mut self.layer,
                w: w as f32,
                h: h as f32,
            };
            let out = f(&mut canvas);
            let end = unsafe { target.EndDraw(None, None) };
            if end.is_err() {
                self.release_target();
                return Err(RenderError::Recreate);
            }
            out
        };
        // One BitBlt from the DIB to the window.
        unsafe {
            let dst = GetDC(self.hwnd);
            if !dst.is_invalid() {
                let _ = BitBlt(dst, 0, 0, w as i32, h as i32, self.mem_dc, 0, 0, SRCCOPY);
                let _ = ReleaseDC(self.hwnd, dst);
            }
        }
        let _ = rt;
        Ok(Some(out))
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.release_target();
    }
}

fn d2rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}

fn d2point(p: Point) -> D2D_POINT_2F {
    D2D_POINT_2F { x: p.x, y: p.y }
}

pub struct Canvas<'a> {
    pub gfx: &'a Gfx,
    rt: &'a ID2D1RenderTarget,
    images: &'a mut FastMap<u64, CachedImage>,
    brushes: &'a mut FastMap<u32, ID2D1SolidColorBrush>,
    layer: &'a mut Option<ID2D1Layer>,
    w: f32,
    h: f32,
}

impl<'a> Canvas<'a> {
    /// Logical size in DIPs. Kept beside the target (96 DPI is fixed for every
    /// target we create) so layout code does not call into COM on each use.
    #[inline]
    pub fn size(&self) -> (f32, f32) {
        (self.w, self.h)
    }

    /// One solid brush per colour is created and reused across frames and for
    /// every rectangle, line, circle and text run drawn with that colour. The
    /// brush is returned by reference, so drawing a primitive does no COM
    /// AddRef/Release at all.
    #[inline]
    fn brush_ref(&mut self, color: Color) -> Option<&ID2D1SolidColorBrush> {
        let (r, g, b, a) = (color.r.clamp(0.0, 1.0), color.g.clamp(0.0, 1.0), color.b.clamp(0.0, 1.0), color.a.clamp(0.0, 1.0));
        let key = ((r * 255.0).round() as u32) << 24
            | ((g * 255.0).round() as u32) << 16
            | ((b * 255.0).round() as u32) << 8
            | (a * 255.0).round() as u32;
        let rt = self.rt;
        let cf = D2D1_COLOR_F { r, g, b, a };
        match self.brushes.entry(key) {
            std::collections::hash_map::Entry::Occupied(e) => Some(e.into_mut()),
            std::collections::hash_map::Entry::Vacant(e) => {
                let brush = unsafe { rt.CreateSolidColorBrush(&cf, None).ok()? };
                Some(e.insert(brush))
            }
        }
    }

    pub fn clear(&mut self, color: Color) {
        let cf = D2D1_COLOR_F { r: color.r, g: color.g, b: color.b, a: color.a };
        unsafe {
            self.rt.Clear(Some(&cf));
        }
    }

    pub fn fill_rect(&mut self, rect: Rect, color: Color) {
        let rt = self.rt;
        if let Some(b) = self.brush_ref(color) {
            let r = d2rect(rect);
            unsafe {
                rt.FillRectangle(&r, b);
            }
        }
    }

    pub fn fill_round(&mut self, rect: Rect, radius: f32, color: Color) {
        if radius <= 0.01 {
            self.fill_rect(rect, color);
            return;
        }
        let rt = self.rt;
        if let Some(b) = self.brush_ref(color) {
            let rr = D2D1_ROUNDED_RECT { rect: d2rect(rect), radiusX: radius, radiusY: radius };
            unsafe {
                rt.FillRoundedRectangle(&rr, b);
            }
        }
    }

    pub fn stroke_rect(&mut self, rect: Rect, color: Color, width: f32) {
        let rt = self.rt;
        if let Some(b) = self.brush_ref(color) {
            let r = d2rect(rect);
            unsafe {
                rt.DrawRectangle(&r, b, width, None);
            }
        }
    }

    pub fn stroke_round(&mut self, rect: Rect, radius: f32, color: Color, width: f32) {
        if radius <= 0.01 {
            self.stroke_rect(rect, color, width);
            return;
        }
        let rt = self.rt;
        if let Some(b) = self.brush_ref(color) {
            let rr = D2D1_ROUNDED_RECT { rect: d2rect(rect), radiusX: radius, radiusY: radius };
            unsafe {
                rt.DrawRoundedRectangle(&rr, b, width, None);
            }
        }
    }

    /// Draw a pill with a thin border.
    pub fn pill(&mut self, rect: Rect, fill: Color, border: Color, radius: Option<f32>) {
        let r = radius.unwrap_or(rect.h * 0.5);
        self.fill_round(rect, r, fill);
        if border.a > 0.0 {
            self.stroke_round(rect.inset(0.5), (r - 0.5).max(0.0), border, 1.0);
        }
    }

    pub fn fill_circle(&mut self, center: Point, radius: f32, color: Color) {
        let rt = self.rt;
        if let Some(b) = self.brush_ref(color) {
            let e = D2D1_ELLIPSE { point: d2point(center), radiusX: radius, radiusY: radius };
            unsafe {
                rt.FillEllipse(&e, b);
            }
        }
    }

    pub fn stroke_circle(&mut self, center: Point, radius: f32, color: Color, width: f32) {
        let rt = self.rt;
        if let Some(b) = self.brush_ref(color) {
            let e = D2D1_ELLIPSE { point: d2point(center), radiusX: radius, radiusY: radius };
            unsafe {
                rt.DrawEllipse(&e, b, width, None);
            }
        }
    }

    pub fn line(&mut self, a: Point, b: Point, color: Color, width: f32) {
        let rt = self.rt;
        let gfx = self.gfx;
        if let Some(br) = self.brush_ref(color) {
            unsafe {
                let _ = rt.DrawLine(d2point(a), d2point(b), br, width, &gfx.round_style);
            }
        }
    }

    pub fn polyline(&mut self, pts: &[Point], color: Color, width: f32, closed: bool, fill: bool) {
        if pts.len() < 2 {
            return;
        }
        let rt = self.rt;
        let gfx = self.gfx;
        let Some(b) = self.brush_ref(color) else { return };
        unsafe {
            let Ok(geo) = gfx.factory.CreatePathGeometry() else { return };
            let Ok(sink) = geo.Open() else { return };
            sink.BeginFigure(d2point(pts[0]), if fill { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW });
            for p in &pts[1..] {
                sink.AddLine(d2point(*p));
            }
            sink.EndFigure(if closed { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
            let _ = sink.Close();
            if fill {
                let _ = rt.FillGeometry(&geo, b, None);
            } else {
                let _ = rt.DrawGeometry(&geo, b, width, &gfx.round_style);
            }
        }
    }

    /// Draw an icon from normalized path data (absolute `M/L/C/Z` commands on
    /// a 24x24 grid). `ox`/`oy` place the 24-unit box (DIPs), `u` is the unit
    /// scale and `stroke_width` the final outline width in DIPs. The Direct2D
    /// geometry is built once per `key` and cached in `Gfx`.
    #[allow(clippy::too_many_arguments)]
    pub fn icon_path(&mut self, key: u16, stroke: &str, fill: &str, ox: f32, oy: f32, u: f32, color: Color, stroke_width: f32) {
        if u <= 0.0 || (stroke.is_empty() && fill.is_empty()) {
            return;
        }
        let rt = self.rt;
        let gfx = self.gfx;
        let Some(b) = self.brush_ref(color) else { return };
        let m = Matrix3x2 { M11: u, M12: 0.0, M21: 0.0, M22: u, M31: ox, M32: oy };
        let ident = Matrix3x2::identity();
        gfx.with_icon_geo(key, stroke, fill, |s, f| unsafe {
            rt.SetTransform(&m);
            if let Some(g) = f {
                let _ = rt.FillGeometry(g, b, None);
            }
            if let Some(g) = s {
                // The world transform scales the stroke, so divide it back out
                // to keep the requested width in DIPs.
                let w = (stroke_width / u).max(0.02);
                let _ = rt.DrawGeometry(g, b, w, &gfx.round_style);
            }
            rt.SetTransform(&ident);
        });
    }

    pub fn drop_shadow(&mut self, rect: Rect, radius: f32, spread: f32, alpha: f32) {
        // Five stacked translucent layers fake a soft shadow without a blur
        // effect; the alphas are derived once per layer.
        const LAYERS: f32 = 5.0;
        for i in 0..5 {
            let t = (i + 1) as f32 / LAYERS;
            let grow = spread * t;
            let a = alpha * (1.0 - t * 0.75) / LAYERS * 2.2;
            self.fill_round(rect.inset(-grow).offset(0.0, spread * 0.25 * t), radius + grow, Color::new(0.0, 0.0, 0.0, a));
        }
    }

    pub fn push_clip(&mut self, rect: Rect) {
        let r = d2rect(rect);
        unsafe {
            let _ = self.rt.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    pub fn pop_clip(&mut self) {
        unsafe {
            let _ = self.rt.PopAxisAlignedClip();
        }
    }

    /// Push a clip layer with a geometric mask. One layer object is reused for
    /// the whole window; the mask reference is released right after PushLayer,
    /// which copies the parameters.
    fn push_layer_mask(&mut self, mask: ID2D1Geometry) -> bool {
        let rt = self.rt;
        let (w, h) = (self.w, self.h);
        unsafe {
            if self.layer.is_none() {
                *self.layer = rt.CreateLayer(None).ok();
            }
            let Some(layer) = self.layer.as_ref() else { return false };
            let mut params = D2D1_LAYER_PARAMETERS {
                contentBounds: D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h },
                geometricMask: std::mem::ManuallyDrop::new(Some(mask)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: windows::Foundation::Numerics::Matrix3x2::identity(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS_NONE,
            };
            rt.PushLayer(&params, layer);
            std::mem::ManuallyDrop::drop(&mut params.geometricMask);
            std::mem::ManuallyDrop::drop(&mut params.opacityBrush);
        }
        true
    }

    /// Push a geometric (polygon) clip layer. Returns false when the clip could
    /// not be created; the caller must not call `pop_polygon_clip` in that case.
    pub fn push_polygon_clip(&mut self, pts: &[Point]) -> bool {
        if pts.len() < 3 {
            return false;
        }
        unsafe {
            let Ok(geo) = self.gfx.factory.CreatePathGeometry() else { return false };
            let Ok(sink) = geo.Open() else { return false };
            sink.BeginFigure(d2point(pts[0]), D2D1_FIGURE_BEGIN_FILLED);
            for p in &pts[1..] {
                sink.AddLine(d2point(*p));
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_err() {
                return false;
            }
            let mask: ID2D1Geometry = match geo.cast() {
                Ok(m) => m,
                Err(_) => return false,
            };
            self.push_layer_mask(mask)
        }
    }

    /// Push a rounded-rectangle clip layer. The geometry is built once and
    /// reused for every frame that clips the same rect with the same radius
    /// (history thumbnails), so no path object is allocated per frame.
    pub fn push_round_clip(&mut self, rect: Rect, radius: f32) -> bool {
        if radius <= 0.01 || rect.w <= 0.0 || rect.h <= 0.0 {
            return false;
        }
        let key = RoundClipKey {
            x: quant(rect.x),
            y: quant(rect.y),
            w: quant(rect.w),
            h: quant(rect.h),
            r: quant(radius),
        };
        let gfx = self.gfx;
        if !gfx.round_clips.borrow().contains_key(&key) {
            let rr = D2D1_ROUNDED_RECT { rect: d2rect(rect), radiusX: radius, radiusY: radius };
            if let Ok(geo) = unsafe { gfx.factory.CreateRoundedRectangleGeometry(&rr) } {
                let mut cache = gfx.round_clips.borrow_mut();
                if cache.len() >= 512 {
                    cache.clear();
                }
                cache.insert(key, geo);
            }
        }
        let cache = gfx.round_clips.borrow();
        let Some(geo) = cache.get(&key) else { return false };
        let mask: ID2D1Geometry = match geo.cast() {
            Ok(m) => m,
            Err(_) => return false,
        };
        self.push_layer_mask(mask)
    }

    pub fn pop_polygon_clip(&mut self) {
        unsafe {
            let _ = self.rt.PopLayer();
        }
    }

    // ---- text -------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, text: &str, rect: Rect, size: f32, weight: i32, color: Color, align: TAlign, valign: TVAlign, wrap: bool) {
        if text.is_empty() || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let rt = self.rt;
        let gfx = self.gfx;
        let Some(b) = self.brush_ref(color) else { return };
        let origin = d2point(Point::new(rect.x, rect.y));
        let _ = gfx.with_layout(text, size, weight, align, valign, wrap, 0, rect.w, rect.h, |layout| unsafe {
            let _ = rt.DrawTextLayout(origin, layout, b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text_mono(&mut self, text: &str, rect: Rect, size: f32, color: Color, align: TAlign, valign: TVAlign, wrap: bool) {
        if text.is_empty() || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let rt = self.rt;
        let gfx = self.gfx;
        let Some(b) = self.brush_ref(color) else { return };
        let origin = d2point(Point::new(rect.x, rect.y));
        let _ = gfx.with_layout(text, size, W_REGULAR, align, valign, wrap, 1, rect.w, rect.h, |layout| unsafe {
            let _ = rt.DrawTextLayout(origin, layout, b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        });
    }

    /// Single-line label, left aligned, vertically centred by default.
    pub fn label(&mut self, text: &str, rect: Rect, size: f32, color: Color) {
        self.text(text, rect, size, W_REGULAR, color, TAlign::Left, TVAlign::Middle, false);
    }

    pub fn label_w(&mut self, text: &str, rect: Rect, size: f32, weight: i32, color: Color) {
        self.text(text, rect, size, weight, color, TAlign::Left, TVAlign::Middle, false);
    }

    pub fn center_text(&mut self, text: &str, rect: Rect, size: f32, weight: i32, color: Color) {
        self.text(text, rect, size, weight, color, TAlign::Center, TVAlign::Middle, false);
    }

    pub fn right_text(&mut self, text: &str, rect: Rect, size: f32, weight: i32, color: Color) {
        self.text(text, rect, size, weight, color, TAlign::Right, TVAlign::Middle, false);
    }

    pub fn paragraph(&mut self, text: &str, rect: Rect, size: f32, color: Color, leading: f32) {
        let rt = self.rt;
        let Some(fmt) = self.gfx.build_format(size, W_REGULAR, TAlign::Left, TVAlign::Top, true, 0) else { return };
        unsafe {
            let _ = fmt.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * leading, size * leading * 0.8);
        }
        let Some(b) = self.brush_ref(color) else { return };
        let u: Vec<u16> = text.encode_utf16().collect();
        let r = d2rect(rect);
        unsafe {
            let _ = rt.DrawText(&u, &fmt, &r, b, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    /// Height of wrapped paragraph text at a given width (for scroll views).
    pub fn measure_paragraph(&self, text: &str, width: f32, size: f32, leading: f32) -> f32 {
        if text.is_empty() {
            return size * leading;
        }
        let Some(fmt) = self.gfx.build_format(size, W_REGULAR, TAlign::Left, TVAlign::Top, true, 0) else {
            return size * leading;
        };
        unsafe {
            let _ = fmt.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * leading, size * leading * 0.8);
            let u: Vec<u16> = text.encode_utf16().collect();
            if let Ok(layout) = self.gfx.dwrite.CreateTextLayout(&u, &fmt, width.max(1.0), 100000.0) {
                let mut m = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    return m.height;
                }
            }
        }
        size * leading
    }

    pub fn measure_text(&self, text: &str, size: f32, weight: i32) -> (f32, f32) {
        if text.is_empty() {
            return (0.0, size * 1.3);
        }
        let metrics = self.gfx.with_layout(text, size, weight, TAlign::Left, TVAlign::Top, false, 0, 100000.0, 100000.0, |layout| unsafe {
            let mut m = DWRITE_TEXT_METRICS::default();
            if layout.GetMetrics(&mut m).is_ok() {
                Some((m.widthIncludingTrailingWhitespace, m.height))
            } else {
                None
            }
        });
        metrics.flatten().unwrap_or((0.0, size * 1.3))
    }

    // ---- bitmaps ----------------------------------------------------------

    fn create_bitmap(&self, w: u32, h: u32, pixels: &[u8], alpha_mode: D2D1_ALPHA_MODE) -> Option<ID2D1Bitmap> {
        if pixels.len() < (w as usize) * (h as usize) * 4 {
            return None;
        }
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: alpha_mode },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        unsafe {
            self.rt
                .CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(pixels.as_ptr() as *const c_void), w * 4, &props)
                .ok()
        }
    }

    /// Cache an opaque BGRA (BGRX) image under `key`. No conversion is needed.
    pub fn ensure_bgra_opaque(&mut self, key: u64, w: u32, h: u32, bgra: &[u8]) -> bool {
        if let Some(c) = self.images.get(&key) {
            if c.w == w && c.h == h {
                return true;
            }
        }
        if let Some(bmp) = self.create_bitmap(w, h, bgra, D2D1_ALPHA_MODE_IGNORE) {
            self.images.insert(key, CachedImage { w, h, bitmap: bmp });
            true
        } else {
            false
        }
    }

    /// Cache an RGBA image under `key` (straight alpha converted to premultiplied BGRA).
    pub fn ensure_rgba(&mut self, key: u64, img: &RgbaImage) -> bool {
        let (w, h) = (img.width(), img.height());
        if w == 0 || h == 0 {
            return false;
        }
        if let Some(c) = self.images.get(&key) {
            if c.w == w && c.h == h {
                return true;
            }
        }
        let bgra = rgba_to_premultiplied_bgra(img.as_raw());
        if let Some(bmp) = self.create_bitmap(w, h, &bgra, D2D1_ALPHA_MODE_PREMULTIPLIED) {
            self.images.insert(key, CachedImage { w, h, bitmap: bmp });
            true
        } else {
            false
        }
    }

    pub fn ensure_rgba_raw(&mut self, key: u64, w: u32, h: u32, rgba: &[u8]) -> bool {
        if let Some(c) = self.images.get(&key) {
            if c.w == w && c.h == h {
                return true;
            }
        }
        let bgra = rgba_to_premultiplied_bgra(rgba);
        if let Some(bmp) = self.create_bitmap(w, h, &bgra, D2D1_ALPHA_MODE_PREMULTIPLIED) {
            self.images.insert(key, CachedImage { w, h, bitmap: bmp });
            true
        } else {
            false
        }
    }

    pub fn drop_image(&mut self, key: u64) {
        self.images.remove(&key);
    }

    pub fn draw_image(&mut self, key: u64, dest: Rect, src: Option<Rect>, opacity: f32, smooth: bool) {
        let rt = self.rt;
        if let Some(c) = self.images.get(&key) {
            draw_bitmap_raw(rt, &c.bitmap, dest, src, opacity, smooth);
        }
    }

    pub fn draw_bitmap(&mut self, bmp: &ID2D1Bitmap, dest: Rect, src: Option<Rect>, opacity: f32, smooth: bool) {
        draw_bitmap_raw(self.rt, bmp, dest, src, opacity, smooth);
    }

    /// Create a transient bitmap (not cached) for direct drawing. Used for
    /// composite-time filter patches.
    pub fn transient_rgba(&self, img: &RgbaImage) -> Option<ID2D1Bitmap> {
        let bgra = rgba_to_premultiplied_bgra(img.as_raw());
        self.create_bitmap(img.width(), img.height(), &bgra, D2D1_ALPHA_MODE_PREMULTIPLIED)
    }

    pub fn transient_bgra_opaque(&self, w: u32, h: u32, bgra: &[u8]) -> Option<ID2D1Bitmap> {
        self.create_bitmap(w, h, bgra, D2D1_ALPHA_MODE_IGNORE)
    }
}

fn draw_bitmap_raw(rt: &ID2D1RenderTarget, bmp: &ID2D1Bitmap, dest: Rect, src: Option<Rect>, opacity: f32, smooth: bool) {
    if dest.w <= 0.0 || dest.h <= 0.0 {
        return;
    }
    let dr = d2rect(dest);
    let sr = src.map(d2rect);
    let interp = if smooth { D2D1_BITMAP_INTERPOLATION_MODE_LINEAR } else { D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR };
    unsafe {
        let _ = rt.DrawBitmap(
            bmp,
            Some(&dr),
            opacity,
            interp,
            sr.as_ref().map(|r| r as *const D2D_RECT_F),
        );
    }
}

/// Offscreen Direct2D rendering into a WIC PBGRA bitmap, returned as straight RGBA.
/// Used to flatten annotations, arrows, text and redaction exactly as previewed.
pub fn render_offscreen_rgba<R>(w: u32, h: u32, f: impl FnOnce(&mut Canvas) -> R) -> Result<(R, RgbaImage), String> {
    if w == 0 || h == 0 {
        return Err("empty image".into());
    }
    let g = gfx();
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("WIC factory: {e}"))?;
        let wic_bmp = wic
            .CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnDemand)
            .map_err(|e| format!("WIC bitmap: {e}"))?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let rt = g.factory.CreateWicBitmapRenderTarget(&wic_bmp, &props).map_err(|e| format!("WIC render target: {e}"))?;
        rt.SetDpi(96.0, 96.0);
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        rt.BeginDraw();
        let mut images: FastMap<u64, CachedImage> = fast_map();
        let mut brushes: FastMap<u32, ID2D1SolidColorBrush> = fast_map_cap(32);
        let mut layer: Option<ID2D1Layer> = None;
        let out = {
            let mut canvas = Canvas {
                gfx: g,
                rt: &rt,
                images: &mut images,
                brushes: &mut brushes,
                layer: &mut layer,
                w: w as f32,
                h: h as f32,
            };
            f(&mut canvas)
        };
        rt.EndDraw(None, None).map_err(|e| format!("offscreen EndDraw: {e}"))?;
        drop(images);
        let rect = WICRect { X: 0, Y: 0, Width: w as i32, Height: h as i32 };
        let lock = wic_bmp.Lock(&rect, WICBitmapLockRead.0 as u32).map_err(|e| format!("WIC lock: {e}"))?;
        let stride = lock.GetStride().map_err(|e| format!("WIC stride: {e}"))? as usize;
        let mut buf_size = 0u32;
        let mut data: *mut u8 = std::ptr::null_mut();
        lock.GetDataPointer(&mut buf_size, &mut data).map_err(|e| format!("WIC data: {e}"))?;
        if data.is_null() {
            return Err("WIC returned no pixels".into());
        }
        let row_bytes = (w * 4) as usize;
        let mut bgra = Vec::with_capacity(row_bytes * h as usize);
        if stride == row_bytes {
            // Contiguous WIC bitmap: one copy for the whole image.
            bgra.extend_from_slice(std::slice::from_raw_parts(data, row_bytes * h as usize));
        } else {
            for y in 0..h as usize {
                let row = std::slice::from_raw_parts(data.add(y * stride), row_bytes);
                bgra.extend_from_slice(row);
            }
        }
        let rgba = premultiplied_bgra_to_rgba(&bgra);
        let img = RgbaImage::from_raw(w, h, rgba).ok_or_else(|| "invalid RGBA buffer".to_string())?;
        Ok((out, img))
    }
}

/// Developer aid used for visual checks and documentation: when the
/// `RUSTSNIP_SNAPSHOT_DIR` environment variable is set, render one frame offscreen
/// and write it as `<dir>/<name>.png`. Returns false (and does nothing) when
/// the variable is not set, so normal window painting continues.
pub fn snapshot_to_env(name: &str, w: u32, h: u32, draw: impl FnOnce(&mut Canvas)) -> bool {
    let Some(dir) = std::env::var_os("RUSTSNIP_SNAPSHOT_DIR") else {
        return false;
    };
    let dir = std::path::PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("{name}.png"));
    if let Ok((_, img)) = render_offscreen_rgba(w, h, draw) {
        let _ = img.save(&path);
    }
    true
}

// Keep DXGI_FORMAT_UNKNOWN referenced so the feature stays explicit if Direct2D
// adds format checks later.
#[allow(dead_code)]
const _DXGI_UNKNOWN: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT = DXGI_FORMAT_UNKNOWN;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offscreen_renders_rgba() {
        let _gfx = test_gfx_lock();
        // Direct2D WIC targets work in the test process as long as COM is alive.
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let res = render_offscreen_rgba(64, 48, |c| {
            c.clear(Color::new(0.0, 0.0, 0.0, 0.0));
            c.fill_rect(Rect::new(0.0, 0.0, 32.0, 48.0), Color::new(1.0, 0.0, 0.0, 1.0));
            c.fill_round(Rect::new(32.0, 8.0, 24.0, 24.0), 6.0, Color::new(0.0, 1.0, 0.0, 0.5));
            7
        });
        let (v, img) = res.expect("offscreen render");
        assert_eq!(v, 7);
        assert_eq!(img.dimensions(), (64, 48));
        let p = img.get_pixel(4, 4);
        assert!(p[0] > 240 && p[1] < 15 && p[2] < 15 && p[3] == 255);
        // transparent corner stays transparent
        assert_eq!(img.get_pixel(63, 47)[3], 0);
    }
}
