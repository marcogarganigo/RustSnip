//! Annotation model shared by the overlay preview and the offscreen compositor.
//! Coordinates are physical pixels relative to the capture rectangle.

use crate::gfx::{render_offscreen_rgba, Canvas, TAlign, TVAlign, W_BOLD, W_SEMIBOLD};
use crate::icons::Icon;
use crate::imaging;
use crate::util::{Color, IntRect, Point, Rect};
use image::RgbaImage;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnnotTool {
    Pointer,
    Rectangle,
    Ellipse,
    Arrow,
    Pen,
    Highlighter,
    Text,
    Step,
    Blur,
    Pixelate,
    Redact,
}

impl AnnotTool {
    pub const DRAW_TOOLS: [AnnotTool; 10] = [
        AnnotTool::Rectangle,
        AnnotTool::Ellipse,
        AnnotTool::Arrow,
        AnnotTool::Pen,
        AnnotTool::Highlighter,
        AnnotTool::Text,
        AnnotTool::Step,
        AnnotTool::Blur,
        AnnotTool::Pixelate,
        AnnotTool::Redact,
    ];

    pub fn icon(&self) -> Icon {
        match self {
            AnnotTool::Pointer => Icon::Pointer,
            AnnotTool::Rectangle => Icon::Rectangle,
            AnnotTool::Ellipse => Icon::Ellipse,
            AnnotTool::Arrow => Icon::Arrow,
            AnnotTool::Pen => Icon::Pen,
            AnnotTool::Highlighter => Icon::Highlighter,
            AnnotTool::Text => Icon::Text,
            AnnotTool::Step => Icon::Step,
            AnnotTool::Blur => Icon::Blur,
            AnnotTool::Pixelate => Icon::Pixelate,
            AnnotTool::Redact => Icon::Redact,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            AnnotTool::Pointer => "Pointer",
            AnnotTool::Rectangle => "Rectangle",
            AnnotTool::Ellipse => "Ellipse",
            AnnotTool::Arrow => "Arrow",
            AnnotTool::Pen => "Pen",
            AnnotTool::Highlighter => "Highlighter",
            AnnotTool::Text => "Text",
            AnnotTool::Step => "Numbered step",
            AnnotTool::Blur => "Blur",
            AnnotTool::Pixelate => "Pixelate",
            AnnotTool::Redact => "Solid redaction",
        }
    }

    pub fn shortcut(&self) -> &'static str {
        match self {
            AnnotTool::Pointer => "V",
            AnnotTool::Rectangle => "R",
            AnnotTool::Ellipse => "E",
            AnnotTool::Arrow => "A",
            AnnotTool::Pen => "P",
            AnnotTool::Highlighter => "H",
            AnnotTool::Text => "X",
            AnnotTool::Step => "N",
            AnnotTool::Blur => "B",
            AnnotTool::Pixelate => "M",
            AnnotTool::Redact => "D",
        }
    }

    pub fn is_draw(&self) -> bool {
        !matches!(self, AnnotTool::Pointer)
    }

    pub fn is_filter(&self) -> bool {
        matches!(self, AnnotTool::Blur | AnnotTool::Pixelate | AnnotTool::Redact)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeKind {
    Rectangle,
    Ellipse,
    Arrow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    Blur,
    Pixelate,
    Redact,
}

#[derive(Clone, Debug)]
pub enum AnnotKind {
    Shape { tool: ShapeKind, a: Point, b: Point },
    Pen { points: Vec<Point>, highlighter: bool },
    Text { pos: Point, text: String, size: f32 },
    Step { center: Point, radius: f32, n: u32 },
    Filter { kind: FilterKind, rect: Rect, strength: u32 },
}

#[derive(Clone, Debug)]
pub struct Annotation {
    pub kind: AnnotKind,
    pub color: Color,
    pub width: f32,
}

/// Width presets in logical pixels (scaled by the monitor DPI scale when used).
pub fn stroke_width(level: u8, scale: f32) -> f32 {
    match level {
        0 => 3.0 * scale,
        1 => 5.5 * scale,
        _ => 9.0 * scale,
    }
}

pub fn text_size(level: u8, scale: f32) -> f32 {
    match level {
        0 => 18.0 * scale,
        1 => 26.0 * scale,
        _ => 38.0 * scale,
    }
}

pub fn step_radius(level: u8, scale: f32) -> f32 {
    match level {
        0 => 13.0 * scale,
        1 => 18.0 * scale,
        _ => 25.0 * scale,
    }
}

pub fn highlighter_width(level: u8, scale: f32) -> f32 {
    match level {
        0 => 14.0 * scale,
        1 => 22.0 * scale,
        _ => 32.0 * scale,
    }
}

pub fn filter_strength(level: u8, scale: f32) -> u32 {
    let v = match level {
        0 => 12.0,
        1 => 18.0,
        _ => 28.0,
    };
    (v * scale).round().max(4.0) as u32
}

pub const PALETTE: [(&str, u32); 8] = [
    ("Red", 0xFF5252),
    ("Orange", 0xFF9F1C),
    ("Yellow", 0xFFD60A),
    ("Green", 0x4CD964),
    ("Blue", 0x3DA9FC),
    ("Purple", 0xB18CFF),
    ("White", 0xFFFFFF),
    ("Black", 0x111111),
];

pub const DEFAULT_COLOR: &str = "#FF5252";

pub fn palette_color(name: &str) -> Color {
    for (n, rgb) in PALETTE {
        if n.eq_ignore_ascii_case(name) {
            return Color::hex(rgb, 1.0);
        }
    }
    Color::from_hex_str(DEFAULT_COLOR, Color::hex(0xFF5252, 1.0))
}

pub fn color_name(c: Color) -> &'static str {
    let mut best = "Red";
    let mut best_d = f32::MAX;
    for (n, rgb) in PALETTE {
        let p = Color::hex(rgb, 1.0);
        let d = (p.r - c.r).powi(2) + (p.g - c.g).powi(2) + (p.b - c.b).powi(2);
        if d < best_d {
            best_d = d;
            best = n;
        }
    }
    best
}

pub fn is_light(c: Color) -> bool {
    0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b > 0.6
}

pub fn local_rect_to_int(r: Rect) -> IntRect {
    // Sanitise in f64 and clamp to a sane pixel range first: float-to-int casts
    // saturate, and extreme or NaN coordinates would otherwise overflow
    // `right - left` inside IntRect::from_ltrb (panic in debug builds).
    const LIM: f64 = 1_000_000.0;
    let coord = |v: f64| -> i32 {
        if v.is_finite() {
            v.clamp(-LIM, LIM) as i32
        } else {
            0
        }
    };
    let x = r.x as f64;
    let y = r.y as f64;
    let w = r.w as f64;
    let h = r.h as f64;
    let l = coord(x.floor());
    let t = coord(y.floor());
    let rr = coord((x + w).ceil());
    let bb = coord((y + h).ceil());
    IntRect::from_ltrb(l, t, rr, bb)
}

/// Path arrow geometry: shaft end, wings and tip in the same coordinate space.
pub fn arrow_points(a: Point, b: Point, width: f32) -> Option<(Point, Point, Point, Point)> {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 2.0 {
        return None;
    }
    let ux = dx / len;
    let uy = dy / len;
    let head_len = (width * 4.2).max(13.0).min(len * 0.55);
    let half_w = head_len * 0.52;
    let base = Point::new(b.x - ux * head_len, b.y - uy * head_len);
    let nx = -uy;
    let ny = ux;
    let w1 = Point::new(base.x + nx * half_w, base.y + ny * half_w);
    let w2 = Point::new(base.x - nx * half_w, base.y - ny * half_w);
    Some((base, b, w1, w2))
}

/// Draw one annotation on a canvas, offset from capture-local to canvas coords.
pub fn draw_annotation(c: &mut Canvas, ann: &Annotation, origin: Point) {
    let off = |p: Point| Point::new(p.x + origin.x, p.y + origin.y);
    match &ann.kind {
        AnnotKind::Shape { tool, a, b } => {
            let pa = off(*a);
            let pb = off(*b);
            match tool {
                ShapeKind::Rectangle => {
                    let r = Rect::from_points(pa, pb);
                    c.stroke_rect(r, ann.color, ann.width);
                }
                ShapeKind::Ellipse => {
                    let r = Rect::from_points(pa, pb);
                    c.stroke_circle(r.center(), (r.w * 0.5).min(r.h * 0.5), ann.color, ann.width);
                }
                ShapeKind::Arrow => {
                    if let Some((base, tip, w1, w2)) = arrow_points(pa, pb, ann.width) {
                        c.line(pa, base, ann.color, ann.width);
                        c.polyline(&[tip, w1, w2], ann.color, ann.width, true, true);
                    }
                }
            }
        }
        AnnotKind::Pen { points, highlighter } => {
            if points.len() < 2 {
                if let Some(p) = points.first() {
                    let pc = off(*p);
                    if *highlighter {
                        c.fill_circle(pc, ann.width * 0.5, ann.color.alpha(0.36));
                    } else {
                        c.fill_circle(pc, ann.width * 0.5, ann.color);
                    }
                }
                return;
            }
            let pts: Vec<Point> = points.iter().map(|p| off(*p)).collect();
            let col = if *highlighter { ann.color.alpha(0.36) } else { ann.color };
            c.polyline(&pts, col, ann.width, false, false);
        }
        AnnotKind::Text { pos, text, size } => {
            let p = off(*pos);
            let r = Rect::new(p.x, p.y - *size * 0.15, 4000.0, *size * 1.55);
            c.text(text, r, *size, W_SEMIBOLD, ann.color, TAlign::Left, TVAlign::Top, false);
        }
        AnnotKind::Step { center, radius, n } => {
            let pc = off(*center);
            let r = *radius;
            c.fill_circle(Point::new(pc.x + 1.0, pc.y + 2.0), r, Color::new(0.0, 0.0, 0.0, 0.35));
            c.fill_circle(pc, r, ann.color);
            c.stroke_circle(pc, r, Color::new(0.0, 0.0, 0.0, 0.28), 1.2);
            let tc = if is_light(ann.color) { Color::hex(0x111111, 1.0) } else { Color::new(1.0, 1.0, 1.0, 1.0) };
            let box_r = Rect::new(pc.x - r, pc.y - r, r * 2.0, r * 2.0);
            c.center_text(&n.to_string(), box_r, r * 1.12, W_BOLD, tc);
        }
        AnnotKind::Filter { .. } => {}
    }
}

/// Create the pixel patch for a filter annotation from the capture-local base.
pub fn filter_patch(base: &RgbaImage, ann: &Annotation) -> Option<RgbaImage> {
    let AnnotKind::Filter { kind, rect, strength } = &ann.kind else { return None };
    let r = local_rect_to_int(*rect);
    let l = r.x.max(0) as u32;
    let t = r.y.max(0) as u32;
    let rr = r.right().clamp(0, base.width() as i32) as u32;
    let bb = r.bottom().clamp(0, base.height() as i32) as u32;
    if rr <= l || bb <= t {
        return None;
    }
    let patch = match kind {
        FilterKind::Pixelate => imaging::pixelate_patch(base, r, (*strength).clamp(4, 512)),
        FilterKind::Blur => {
            // Cap the radius so a corrupt/absurd strength cannot turn a single
            // patch into a multi-second blur of the whole capture.
            let radius = ((*strength as f32) * 0.75).round().clamp(3.0, 200.0) as u32;
            imaging::blur_patch(base, r, radius)
        }
        FilterKind::Redact => {
            let mut img = RgbaImage::new(rr - l, bb - t);
            for p in img.pixels_mut() {
                *p = image::Rgba([0, 0, 0, 255]);
            }
            img
        }
    };
    Some(patch)
}

/// Flatten a capture region (already cropped, capture-local coordinates) with
/// annotations. Uses Direct2D offscreen rendering so output matches preview.
pub fn flatten_region(base: &RgbaImage, ops: &[Annotation], mask_polygon: Option<&[Point]>) -> Result<RgbaImage, String> {
    let w = base.width();
    let h = base.height();
    if w == 0 || h == 0 {
        return Err("empty image".into());
    }
    let filters: Vec<(usize, RgbaImage)> = ops
        .iter()
        .enumerate()
        .filter_map(|(i, a)| filter_patch(base, a).map(|p| (i, p)))
        .collect();

    let (_, img) = render_offscreen_rgba(w, h, |c| {
        c.clear(Color::new(0.0, 0.0, 0.0, 0.0));
        if c.ensure_rgba(1, base) {
            c.draw_image(1, Rect::new(0.0, 0.0, w as f32, h as f32), None, 1.0, true);
        }
        // `filters` holds indices in ascending order, so walk it with a cursor
        // instead of scanning the whole list for every filter annotation.
        let mut fi = 0usize;
        for (i, ann) in ops.iter().enumerate() {
            if matches!(ann.kind, AnnotKind::Filter { .. }) {
                while fi < filters.len() && filters[fi].0 < i {
                    fi += 1;
                }
                if let Some((idx, patch)) = filters.get(fi) {
                    if *idx == i {
                        if let AnnotKind::Filter { rect, .. } = &ann.kind {
                            let r = local_rect_to_int(*rect);
                            let l = r.x.max(0) as f32;
                            let t = r.y.max(0) as f32;
                            if let Some(bmp) = c.transient_rgba(patch) {
                                c.draw_bitmap(&bmp, Rect::new(l, t, patch.width() as f32, patch.height() as f32), None, 1.0, false);
                            }
                        }
                    }
                }
            } else {
                draw_annotation(c, ann, Point::new(0.0, 0.0));
            }
        }
    })?;
    let mut out = img;
    if let Some(poly) = mask_polygon {
        mask_outside_polygon(&mut out, poly);
    }
    Ok(out)
}

/// Pixel interval `[lo, hi)` whose centres `x + 0.5` satisfy `a < x + 0.5 <= b`.
/// Returns `None` when the span is empty, non-finite or completely off-image.
fn span_pixels(a: f32, b: f32, w: usize) -> Option<(usize, usize)> {
    if !a.is_finite() || !b.is_finite() || b <= a {
        return None;
    }
    let lo = ((a as f64 - 0.5).floor() + 1.0).clamp(0.0, w as f64) as usize;
    let hi = ((b as f64 - 0.5).floor() + 1.0).clamp(0.0, w as f64) as usize;
    (hi > lo).then_some((lo, hi))
}

/// Make every pixel outside the polygon fully transparent, using a scanline fill
/// (even-odd rule). Points are in image pixel coordinates.
pub fn mask_outside_polygon(img: &mut RgbaImage, poly: &[Point]) {
    if poly.len() < 3 {
        return;
    }
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w == 0 || h == 0 {
        return;
    }
    // Non-horizontal edges only; a horizontal edge never crosses a scanline.
    let mut edges: Vec<(f32, f32, f32, f32)> = Vec::with_capacity(poly.len());
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        if a.y != b.y && a.y.is_finite() && b.y.is_finite() {
            edges.push((a.y, b.y, a.x, b.x));
        }
    }
    let mut xs: Vec<f32> = Vec::with_capacity(16);
    let raw: &mut [u8] = img.as_mut();
    let stride = w * 4;
    for y in 0..h {
        let sy = y as f32 + 0.5;
        xs.clear();
        for &(y0, y1, x0, x1) in &edges {
            if (y0 <= sy && y1 > sy) || (y1 <= sy && y0 > sy) {
                let t = (sy - y0) / (y1 - y0);
                xs.push(x0 + t * (x1 - x0));
            }
        }
        let row = &mut raw[y * stride..(y + 1) * stride];
        if xs.is_empty() {
            row.fill(0);
            continue;
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        // Even-odd: inside spans are [xs[0], xs[1]], [xs[2], xs[3]], ...
        // Clear only the gaps between them instead of testing every pixel.
        let mut cleared = 0usize;
        let mut k = 0usize;
        while k + 1 < xs.len() {
            let a = xs[k];
            let b = xs[k + 1];
            k += 2;
            let Some((lo, hi)) = span_pixels(a, b, w) else { continue };
            let lo = lo.max(cleared);
            if hi <= lo {
                continue;
            }
            if lo > cleared {
                row[cleared * 4..lo * 4].fill(0);
            }
            cleared = hi;
        }
        if cleared < w {
            row[cleared * 4..w * 4].fill(0);
        }
    }
}

/// Stack multiple captured regions vertically with a `gap` and transparent (or
/// filled) background. Used by multi-region capture.
pub fn compose_multi_region(parts: &[RgbaImage], gap: u32) -> RgbaImage {
    if parts.is_empty() {
        return RgbaImage::new(1, 1);
    }
    let max_w = parts.iter().map(|p| p.width()).max().unwrap_or(1).max(1);
    let gap = gap.min(64);
    let total_h: u64 = parts.iter().map(|p| p.height() as u64).sum::<u64>() + gap as u64 * parts.len().saturating_sub(1) as u64;
    let total_h = total_h.min(30000) as u32;
    // subtle neutral backdrop visible only where regions are narrower than the widest
    let mut canvas = RgbaImage::from_pixel(max_w, total_h.max(1), image::Rgba([24, 24, 27, 255]));
    let dst_stride = max_w as usize * 4;
    let mut y = 0u32;
    for part in parts {
        let pw = part.width().min(max_w) as usize * 4;
        let rows = part.height().min(total_h.saturating_sub(y)) as usize;
        if pw > 0 && rows > 0 {
            let src: &[u8] = part.as_raw();
            let dst: &mut [u8] = canvas.as_mut();
            let src_stride = part.width() as usize * 4;
            for row in 0..rows {
                let d0 = (y as usize + row) * dst_stride;
                let s0 = row * src_stride;
                dst[d0..d0 + pw].copy_from_slice(&src[s0..s0 + pw]);
            }
        }
        y = y.saturating_add(part.height()).saturating_add(gap);
    }
    canvas
}

/// Convert a tool + width level into an annotation stroke width (physical px).
pub fn pen_points_distance(a: Point, b: Point) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_image() -> RgbaImage {
        let mut img = RgbaImage::new(120, 80);
        for (x, y, p) in img.enumerate_pixels_mut() {
            *p = image::Rgba([(x * 2) as u8, (y * 3) as u8, ((x + y) * 2) as u8, 255]);
        }
        img
    }

    #[test]
    fn flatten_keeps_untouched_pixels_and_applies_filters() {
        let _gfx = crate::gfx::test_gfx_lock();
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let base = base_image();
        let ops = vec![
            Annotation {
                kind: AnnotKind::Filter { kind: FilterKind::Redact, rect: Rect::new(5.0, 5.0, 20.0, 10.0), strength: 12 },
                color: Color::hex(0x111111, 1.0),
                width: 3.0,
            },
            Annotation {
                kind: AnnotKind::Filter { kind: FilterKind::Pixelate, rect: Rect::new(40.0, 5.0, 24.0, 24.0), strength: 12 },
                color: Color::hex(0x111111, 1.0),
                width: 3.0,
            },
            Annotation {
                kind: AnnotKind::Shape { tool: ShapeKind::Rectangle, a: Point::new(70.0, 10.0), b: Point::new(110.0, 60.0) },
                color: Color::hex(0xFF5252, 1.0),
                width: 3.0,
            },
            Annotation {
                kind: AnnotKind::Text { pos: Point::new(70.0, 62.0), text: "Hi".into(), size: 14.0 },
                color: Color::new(1.0, 1.0, 1.0, 1.0),
                width: 3.0,
            },
        ];
        let out = flatten_region(&base, &ops, None).unwrap();
        assert_eq!(out.dimensions(), (120, 80));
        // untouched pixel
        assert_eq!(out.get_pixel(115, 75), base.get_pixel(115, 75));
        // redacted area is black
        let p = out.get_pixel(10, 8);
        assert_eq!((p[0], p[1], p[2], p[3]), (0, 0, 0, 255));
        // pixelated area uniform within first block
        assert_eq!(out.get_pixel(40, 5), out.get_pixel(51, 16));
        // rectangle stroke changed at least one pixel on its edge
        let changed = (70..=110).any(|x| out.get_pixel(x, 10) != base.get_pixel(x, 10));
        assert!(changed);
    }

    #[test]
    fn freeform_mask_makes_outside_transparent() {
        let mut img = RgbaImage::from_pixel(40, 40, image::Rgba([255, 0, 0, 255]));
        let poly = vec![Point::new(10.0, 10.0), Point::new(30.0, 10.0), Point::new(30.0, 30.0), Point::new(10.0, 30.0)];
        mask_outside_polygon(&mut img, &poly);
        assert_eq!(img.get_pixel(20, 20)[3], 255);
        assert_eq!(img.get_pixel(2, 2)[3], 0);
        assert_eq!(img.get_pixel(35, 20)[3], 0);
    }

    #[test]
    fn multi_region_stacks_vertically() {
        let a = RgbaImage::from_pixel(10, 5, image::Rgba([1, 2, 3, 255]));
        let b = RgbaImage::from_pixel(6, 4, image::Rgba([4, 5, 6, 255]));
        let out = compose_multi_region(&[a, b], 2);
        assert_eq!(out.dimensions(), (10, 11));
        assert_eq!(*out.get_pixel(0, 0), image::Rgba([1, 2, 3, 255]));
        assert_eq!(*out.get_pixel(5, 7), image::Rgba([4, 5, 6, 255]));
    }

    #[test]
    fn arrow_geometry_points_to_target() {
        let (base, tip, w1, w2) = arrow_points(Point::new(0.0, 0.0), Point::new(100.0, 0.0), 4.0).unwrap();
        assert_eq!(tip, Point::new(100.0, 0.0));
        assert!(base.x < tip.x);
        assert!((w1.y - w2.y).abs() > 1.0);
    }

    /// Brute-force even-odd scanline reference (per-pixel toggle, like the
    /// original implementation) used to check the span-based mask.
    fn reference_mask(img: &mut RgbaImage, poly: &[Point]) {
        let w = img.width() as usize;
        let h = img.height() as usize;
        let raw: &mut [u8] = img.as_mut();
        for y in 0..h {
            let sy = y as f32 + 0.5;
            let mut xs: Vec<f32> = Vec::new();
            for i in 0..poly.len() {
                let a = poly[i];
                let b = poly[(i + 1) % poly.len()];
                let (y0, y1) = (a.y, b.y);
                if (y0 <= sy && y1 > sy) || (y1 <= sy && y0 > sy) {
                    let t = (sy - y0) / (y1 - y0);
                    xs.push(a.x + t * (b.x - a.x));
                }
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let mut inside = false;
            let mut xi = 0usize;
            for x in 0..w {
                let sx = x as f32 + 0.5;
                while xi < xs.len() && xs[xi] < sx {
                    inside = !inside;
                    xi += 1;
                }
                if !inside {
                    raw[(y * w + x) * 4..(y * w + x) * 4 + 4].fill(0);
                }
            }
        }
    }

    #[test]
    fn freeform_mask_matches_reference_on_concave_and_clipped_polygons() {
        let polys: [Vec<Point>; 3] = [
            // concave L shape with fractional vertices
            vec![
                Point::new(5.3, 4.7),
                Point::new(50.2, 5.1),
                Point::new(49.8, 20.6),
                Point::new(20.4, 19.9),
                Point::new(20.1, 45.2),
                Point::new(5.6, 44.8),
            ],
            // polygon partly outside the image on every side
            vec![
                Point::new(-12.0, -8.0),
                Point::new(55.5, -3.0),
                Point::new(48.0, 30.0),
                Point::new(90.0, 70.0),
                Point::new(-20.0, 50.0),
            ],
            // triangle entirely covering the image
            vec![Point::new(-5.0, -5.0), Point::new(200.0, 20.0), Point::new(10.0, 95.0)],
        ];
        for poly in &polys {
            let src = RgbaImage::from_pixel(60, 50, image::Rgba([9, 8, 7, 255]));
            let mut fast = src.clone();
            let mut reference = src.clone();
            mask_outside_polygon(&mut fast, poly);
            reference_mask(&mut reference, poly);
            assert_eq!(fast.as_raw(), reference.as_raw());
        }
    }

    #[test]
    fn mask_outside_polygon_survives_garbage_input() {
        let mut img = RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255]));
        let poly = vec![
            Point::new(f32::NAN, 1.0),
            Point::new(f32::INFINITY, f32::NEG_INFINITY),
            Point::new(1.0e30, 4.0),
            Point::new(3.0, 3.0),
        ];
        mask_outside_polygon(&mut img, &poly);
        let mut empty: RgbaImage = RgbaImage::new(0, 0);
        mask_outside_polygon(&mut empty, &poly);
    }

    #[test]
    fn extreme_rects_do_not_panic() {
        let rects = [
            Rect::new(-1.0e30, 5.0, 2.0e30, f32::NAN),
            Rect::new(f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, 10.0),
            Rect::new(f32::NAN, f32::NAN, f32::NAN, f32::NAN),
            Rect::new(1.0e20, 1.0e20, 1.0, 1.0),
        ];
        for r in rects {
            let ir = local_rect_to_int(r);
            let _ = (ir.right(), ir.bottom());
            assert!(ir.x >= -1_000_000 && ir.right() <= 1_000_000);
            assert!(ir.y >= -1_000_000 && ir.bottom() <= 1_000_000);
        }
    }

    #[test]
    fn filter_patch_handles_out_of_bounds_and_huge_strength() {
        let base = base_image();
        // Rect starts outside the image to the top-left: the patch must cover
        // only the visible part and be drawn at (0, 0).
        let partial = Annotation {
            kind: AnnotKind::Filter { kind: FilterKind::Redact, rect: Rect::new(-30.0, -10.0, 50.0, 25.0), strength: 12 },
            color: Color::hex(0x111111, 1.0),
            width: 3.0,
        };
        let patch = filter_patch(&base, &partial).unwrap();
        assert_eq!(patch.dimensions(), (20, 15));
        assert_eq!((patch.get_pixel(0, 0)[0], patch.get_pixel(19, 14)[3]), (0, 255));
        // Fully outside the image: no patch, no panic.
        let outside = Annotation {
            kind: AnnotKind::Filter { kind: FilterKind::Blur, rect: Rect::new(-100.0, 0.0, 50.0, 50.0), strength: u32::MAX },
            color: Color::hex(0x111111, 1.0),
            width: 3.0,
        };
        assert!(filter_patch(&base, &outside).is_none());
        // Absurd strengths are clamped instead of overflowing or stalling.
        for kind in [FilterKind::Pixelate, FilterKind::Blur] {
            let huge = Annotation {
                kind: AnnotKind::Filter { kind, rect: Rect::new(10.0, 10.0, 30.0, 30.0), strength: u32::MAX },
                color: Color::hex(0x111111, 1.0),
                width: 3.0,
            };
            let p = filter_patch(&base, &huge).unwrap();
            assert_eq!(p.dimensions(), (30, 30));
        }
    }

    #[test]
    fn flatten_clips_filters_to_image() {
        let _gfx = crate::gfx::test_gfx_lock();
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        let base = base_image();
        let ops = vec![Annotation {
            kind: AnnotKind::Filter { kind: FilterKind::Redact, rect: Rect::new(-10.0, -10.0, 30.0, 30.0), strength: 12 },
            color: Color::hex(0x111111, 1.0),
            width: 3.0,
        }];
        let out = flatten_region(&base, &ops, None).unwrap();
        let p = out.get_pixel(5, 5);
        assert_eq!((p[0], p[1], p[2], p[3]), (0, 0, 0, 255));
        assert_eq!(out.get_pixel(25, 5), base.get_pixel(25, 5));
        assert_eq!(out.get_pixel(5, 25), base.get_pixel(5, 25));
        assert_eq!(out.get_pixel(19, 19)[0], 0);
    }

    #[test]
    fn compose_multi_region_truncates_tall_parts_and_keeps_backdrop() {
        let a = RgbaImage::from_pixel(8, 3, image::Rgba([10, 20, 30, 255]));
        let b = RgbaImage::from_pixel(4, 50000, image::Rgba([40, 50, 60, 255]));
        let out = compose_multi_region(&[a, b], 2);
        assert_eq!(out.dimensions(), (8, 30000));
        assert_eq!(*out.get_pixel(0, 0), image::Rgba([10, 20, 30, 255]));
        assert_eq!(*out.get_pixel(1, 5), image::Rgba([40, 50, 60, 255]));
        // narrower region leaves the neutral backdrop visible on the right
        assert_eq!(*out.get_pixel(7, 5), image::Rgba([24, 24, 27, 255]));
        // last row is filled without panicking
        assert_eq!(*out.get_pixel(3, 29999), image::Rgba([40, 50, 60, 255]));
    }
}
