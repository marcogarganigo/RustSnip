//! Small shared value types and helpers. No Win32 dependencies live here so the
//! geometry and image helpers are easy to unit-test.

use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub const fn from_ltrb(l: f32, t: f32, r: f32, b: f32) -> Self {
        Self { x: l, y: t, w: r - l, h: b - t }
    }
    pub fn from_points(a: Point, b: Point) -> Self {
        Self::from_ltrb(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y))
    }
    pub fn from_irect(r: IntRect) -> Self {
        Self { x: r.x as f32, y: r.y as f32, w: r.w as f32, h: r.h as f32 }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center(&self) -> Point {
        Point::new(self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.x + self.w && p.y < self.y + self.h
    }
    pub fn contains_rect(&self, other: &Rect) -> bool {
        other.x >= self.x && other.y >= self.y && other.right() <= self.right() && other.bottom() <= self.bottom()
    }
    pub fn inset(&self, d: f32) -> Self {
        Self { x: self.x + d, y: self.y + d, w: (self.w - 2.0 * d).max(0.0), h: (self.h - 2.0 * d).max(0.0) }
    }
    pub fn offset(&self, dx: f32, dy: f32) -> Self {
        Self { x: self.x + dx, y: self.y + dy, w: self.w, h: self.h }
    }
    pub fn intersect(&self, other: &Rect) -> Self {
        let l = self.x.max(other.x);
        let t = self.y.max(other.y);
        let r = self.right().min(other.right());
        let b = self.bottom().min(other.bottom());
        Self::from_ltrb(l, t, r.max(l), b.max(t))
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }
    pub fn area(&self) -> f32 {
        self.w * self.h
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct IntRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl IntRect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn from_ltrb(l: i32, t: i32, r: i32, b: i32) -> Self {
        Self { x: l, y: t, w: r.saturating_sub(l), h: b.saturating_sub(t) }
    }
    pub fn right(&self) -> i32 {
        self.x.saturating_add(self.w)
    }
    pub fn bottom(&self) -> i32 {
        self.y.saturating_add(self.h)
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
    pub fn intersect(&self, other: &IntRect) -> Self {
        let l = self.x.max(other.x);
        let t = self.y.max(other.y);
        let r = self.right().min(other.right());
        let b = self.bottom().min(other.bottom());
        Self::from_ltrb(l, t, r.max(l), b.max(t))
    }
    pub fn is_valid(&self) -> bool {
        self.w > 0 && self.h > 0
    }
    pub fn inset(&self, d: i32) -> Self {
        Self { x: self.x + d, y: self.y + d, w: (self.w - 2 * d).max(0), h: (self.h - 2 * d).max(0) }
    }
    pub fn from_rect_floor(r: Rect) -> Self {
        let l = r.x.floor() as i32;
        let t = r.y.floor() as i32;
        let rr = r.right().ceil() as i32;
        let bb = r.bottom().ceil() as i32;
        Self::from_ltrb(l, t, rr, bb)
    }
}

/// A colour stored as straight (non-premultiplied) sRGB floats in 0..=1.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
    /// `0xRRGGBB` with an alpha byte.
    pub fn hex(rgb: u32, a: f32) -> Self {
        Self {
            r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
            g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
            b: (rgb & 0xFF) as f32 / 255.0,
            a,
        }
    }
    pub fn from_hex_str(s: &str, fallback: Color) -> Color {
        let t = s.trim().trim_start_matches('#');
        if t.len() == 6 || t.len() == 8 {
            if let Ok(v) = u32::from_str_radix(t, 16) {
                if t.len() == 6 {
                    return Color::hex(v, 1.0);
                } else {
                    let a = (v & 0xFF) as f32 / 255.0;
                    return Color::hex(v >> 8, a);
                }
            }
        }
        fallback
    }
    pub fn to_hex(&self) -> String {
        format!(
            "#{:02X}{:02X}{:02X}",
            (self.r * 255.0).round().clamp(0.0, 255.0) as u8,
            (self.g * 255.0).round().clamp(0.0, 255.0) as u8,
            (self.b * 255.0).round().clamp(0.0, 255.0) as u8
        )
    }
    pub fn to_hex8(&self) -> String {
        format!(
            "{:02X}{:02X}{:02X}",
            (self.r * 255.0).round().clamp(0.0, 255.0) as u8,
            (self.g * 255.0).round().clamp(0.0, 255.0) as u8,
            (self.b * 255.0).round().clamp(0.0, 255.0) as u8
        )
    }
    pub fn alpha(&self, a: f32) -> Color {
        Color { a, ..*self }
    }
    pub fn mix(&self, other: Color, t: f32) -> Color {
        Color {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }
    pub fn with_alpha_mul(&self, m: f32) -> Color {
        Color { a: self.a * m, ..*self }
    }
    pub fn to_bgra8(&self) -> [u8; 4] {
        [
            (self.b * 255.0).round().clamp(0.0, 255.0) as u8,
            (self.g * 255.0).round().clamp(0.0, 255.0) as u8,
            (self.r * 255.0).round().clamp(0.0, 255.0) as u8,
            (self.a * 255.0).round().clamp(0.0, 255.0) as u8,
        ]
    }
}

pub const WHITE: Color = Color::new(1.0, 1.0, 1.0, 1.0);
pub const BLACK: Color = Color::new(0.0, 0.0, 0.0, 1.0);
pub const TRANSPARENT: Color = Color::new(0.0, 0.0, 0.0, 0.0);

/// Convert straight RGBA bytes to premultiplied BGRA bytes (for Direct2D).
pub fn rgba_to_premultiplied_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; rgba.len()];
    for (px, d) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = px[3] as u32;
        d[0] = ((px[2] as u32 * a + 127) / 255) as u8;
        d[1] = ((px[1] as u32 * a + 127) / 255) as u8;
        d[2] = ((px[0] as u32 * a + 127) / 255) as u8;
        d[3] = a as u8;
    }
    out
}

/// Convert premultiplied BGRA bytes to straight RGBA bytes.
pub fn premultiplied_bgra_to_rgba(bgra: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; bgra.len()];
    for (px, d) in bgra.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = px[3];
        if a == 255 {
            d[0] = px[2];
            d[1] = px[1];
            d[2] = px[0];
            d[3] = 255;
        } else if a != 0 {
            let a32 = a as u32;
            d[0] = ((px[2] as u32 * 255 + a32 / 2) / a32).min(255) as u8;
            d[1] = ((px[1] as u32 * 255 + a32 / 2) / a32).min(255) as u8;
            d[2] = ((px[0] as u32 * 255 + a32 / 2) / a32).min(255) as u8;
            d[3] = a;
        }
    }
    out
}

/// Opaque BGRA (X ignored) to straight RGBA, one 32-bit word per pixel.
pub fn bgra_to_rgba(bgra: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; bgra.len()];
    let n = bgra.len() / 4;
    let src = bgra.as_ptr();
    let dst = out.as_mut_ptr();
    for i in 0..n {
        // BGRA bytes as a little-endian word = A<<24 | R<<16 | G<<8 | B;
        // swap R and B, then force alpha to 255.
        let p = unsafe { (src.add(i * 4) as *const u32).read_unaligned() };
        let q = (p & 0xFF00_FF00) | ((p & 0xFF) << 16) | ((p >> 16) & 0xFF) | 0xFF00_0000;
        unsafe { (dst.add(i * 4) as *mut u32).write_unaligned(q) };
    }
    out
}

/// Clock ticks in milliseconds (monotonic).
pub fn now_ms() -> u64 {
    use std::sync::OnceLock;
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

pub fn high_res_now() -> std::time::Instant {
    std::time::Instant::now()
}

pub fn unix_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Local wall-clock time from `GetLocalTime` (no timezone database needed).
#[derive(Clone, Copy, Debug)]
pub struct LocalTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
    pub millis: u16,
}

impl LocalTime {
    pub fn now() -> Self {
        let st = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        Self {
            year: st.wYear,
            month: st.wMonth,
            day: st.wDay,
            hour: st.wHour,
            minute: st.wMinute,
            second: st.wSecond,
            millis: st.wMilliseconds,
        }
    }
}

/// Convert a Unix timestamp (seconds) to a local `YYYY-MM-DD HH:MM` label.
pub fn format_local_datetime(ts: i64) -> String {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    use windows::Win32::System::Time::FileTimeToSystemTime;
    if ts <= 0 {
        return String::new();
    }
    // 100 ns ticks between 1601-01-01 and 1970-01-01.
    let ticks = (ts as u64 + 11_644_473_600) * 10_000_000;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut local = FILETIME::default();
    let mut st = SYSTEMTIME::default();
    unsafe {
        if FileTimeToLocalFileTime(&ft, &mut local).is_ok() && FileTimeToSystemTime(&local, &mut st).is_ok() {
            format!("{:04}-{:02}-{:02} {:02}:{:02}", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute)
        } else {
            String::new()
        }
    }
}

/// Truncate a string for display, adding an ellipsis when too long.
pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars - 1).collect();
        out.push('…');
        out
    }
}

/// Simple lossy UTF-16 helper for Win32.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn wide_no_null(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Parse a dotted path like `data.link` or `0.url` in a JSON value.
pub fn json_path<'a>(value: &'a serde_json::Value, path: &str) -> Option<&'a serde_json::Value> {
    if path.trim().is_empty() {
        return Some(value);
    }
    let mut cur = value;
    for part in path.split('.') {
        match cur {
            serde_json::Value::Object(map) => {
                cur = map.get(part)?;
            }
            serde_json::Value::Array(arr) => {
                let idx: usize = part.parse().ok()?;
                cur = arr.get(idx)?;
            }
            _ => return None,
        }
    }
    Some(cur)
}

pub fn format_bytes(n: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let f = n as f64;
    if f >= GB {
        format!("{:.2} GB", f / GB)
    } else if f >= MB {
        format!("{:.1} MB", f / MB)
    } else if f >= KB {
        format!("{:.1} KB", f / KB)
    } else {
        format!("{n} B")
    }
}

pub fn format_duration(ms: u64) -> String {
    let secs = ms / 1000;
    let m = secs / 60;
    let s = secs % 60;
    if m >= 60 {
        format!("{}:{:02}:{:02}", m / 60, m % 60, s)
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_math() {
        let a = Rect::new(10.0, 10.0, 100.0, 50.0);
        assert!(a.contains(Point::new(10.0, 10.0)));
        assert!(!a.contains(Point::new(110.0, 10.0)));
        let b = Rect::new(60.0, 30.0, 100.0, 100.0);
        let i = a.intersect(&b);
        assert_eq!((i.x, i.y, i.w, i.h), (60.0, 30.0, 50.0, 30.0));
        assert_eq!(a.inset(5.0), Rect::new(15.0, 15.0, 90.0, 40.0));
    }

    #[test]
    fn premultiply_roundtrip() {
        let rgba = vec![255, 128, 0, 255, 200, 100, 50, 128, 10, 20, 30, 0];
        let pbgra = rgba_to_premultiplied_bgra(&rgba);
        assert_eq!(&pbgra[0..4], &[0, 128, 255, 255]);
        let back = premultiplied_bgra_to_rgba(&pbgra);
        assert_eq!(back[3], 255);
        assert!((back[4] as i32 - 200).abs() <= 2);
        assert_eq!(back[11], 0);
    }

    #[test]
    fn hex_colors() {
        let c = Color::from_hex_str("#FF8800", WHITE);
        assert_eq!(c.to_hex(), "#FF8800");
        assert_eq!(c.to_hex8(), "FF8800");
        let d = Color::from_hex_str("not-a-color", BLACK);
        assert_eq!(d, BLACK);
    }

    #[test]
    fn dotted_json_path() {
        let v: serde_json::Value = serde_json::from_str(r#"{"data":{"link":"https://x"}}"#).unwrap();
        assert_eq!(json_path(&v, "data.link").unwrap().as_str(), Some("https://x"));
        assert!(json_path(&v, "data.missing").is_none());
        let arr: serde_json::Value = serde_json::from_str(r#"{"0":{"url":"u"}}"#).unwrap();
        assert_eq!(json_path(&arr, "0.url").unwrap().as_str(), Some("u"));
        let list: serde_json::Value = serde_json::from_str(r#"{"a":[{"b":1}]}"#).unwrap();
        assert_eq!(json_path(&list, "a.0.b").unwrap().as_i64(), Some(1));
        assert!(json_path(&list, "a.1.b").is_none());
    }

    #[test]
    fn truncation_is_utf8_safe() {
        assert_eq!(truncate_chars("ciao", 10), "ciao");
        assert_eq!(truncate_chars("ciao", 4), "ciao");
        assert_eq!(truncate_chars("ciao mondo", 5), "ciao…");
        assert_eq!(truncate_chars("", 0), "");
        assert_eq!(truncate_chars("ciao", 0), "");
        assert_eq!(truncate_chars("perché è così", 6), "perch…");
        assert_eq!(truncate_chars("àèìòù", 1), "…");
    }

    #[test]
    fn byte_and_duration_formats() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1024 * 1024), "1.0 MB");
        assert_eq!(format_bytes(3 * 1024 * 1024 * 1024 / 2), "1.50 GB");
        assert_eq!(format_bytes(1024 * 1024 * 1024), "1.00 GB");
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(59_999), "0:59");
        assert_eq!(format_duration(61_000), "1:01");
        assert_eq!(format_duration(3_600_000), "1:00:00");
        assert_eq!(format_duration(3_661_000), "1:01:01");
    }

    #[test]
    fn color_edges() {
        let c = Color::from_hex_str("  #112233  ", WHITE);
        assert_eq!(c.to_hex(), "#112233");
        let a = Color::from_hex_str("#11223380", WHITE);
        assert!((a.a - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(a.to_hex(), "#112233");
        assert_eq!(Color::from_hex_str("#12345", WHITE), WHITE);
        assert_eq!(Color::from_hex_str("#GGGGGG", BLACK), BLACK);
        let hot = Color::new(2.0, -1.0, 0.5, 1.0);
        assert_eq!(hot.to_hex8(), "FF0080");
        assert_eq!(hot.to_bgra8(), [128, 0, 255, 255]);
    }

    #[test]
    fn int_rect_edges() {
        let a = IntRect::new(0, 0, 10, 10);
        let b = IntRect::new(5, -5, 10, 10);
        assert_eq!(a.intersect(&b), IntRect::new(5, 0, 5, 5));
        assert!(!a.intersect(&IntRect::new(20, 20, 5, 5)).is_valid());
        let big = IntRect::from_ltrb(-1_000_000, -1_000_000, 1_000_000, 1_000_000);
        assert_eq!((big.w, big.h), (2_000_000, 2_000_000));
        assert_eq!((big.right(), big.bottom()), (1_000_000, 1_000_000));
        assert!(big.contains(0, 0));
        // Extreme values saturate instead of overflowing.
        let ext = IntRect::from_ltrb(i32::MIN, 0, i32::MAX, 10);
        assert_eq!((ext.w, ext.h), (i32::MAX, 10));
        assert_eq!(IntRect::new(i32::MAX, i32::MAX, 5, 5).right(), i32::MAX);
        assert_eq!(IntRect::new(i32::MAX, i32::MAX, 5, 5).bottom(), i32::MAX);
        let pf = IntRect::from_rect_floor(Rect::new(-0.5, 0.5, 2.0, 2.0));
        assert_eq!(pf, IntRect::new(-1, 0, 3, 3));
    }

    #[test]
    fn bgra_conversion_keeps_layout() {
        let bgra = vec![1, 2, 3, 0, 4, 5, 6, 0];
        assert_eq!(bgra_to_rgba(&bgra), vec![3, 2, 1, 255, 6, 5, 4, 255]);
        assert_eq!(premultiplied_bgra_to_rgba(&[10, 20, 255, 255]), vec![255, 20, 10, 255]);
        assert_eq!(premultiplied_bgra_to_rgba(&[10, 20, 30, 0]), vec![0, 0, 0, 0]);
    }
}
