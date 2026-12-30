//! Icon set rendered from the official **Lucide** icon library (ISC licence,
//! https://lucide.dev, v1.97.0). Each variant stores its Lucide SVG geometry,
//! generated once into absolute `M/L/C/Z` path commands on the 24x24 grid
//! (`icons_lucide.rs`). Drawing goes through `Canvas::icon_path`, which
//! keeps a cached Direct2D path geometry per icon and strokes it with round
//! caps and joins, so icons stay crisp at every size and DPI.

use crate::gfx::Canvas;
use crate::util::{Color, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Region,
    Freeform,
    MultiRegion,
    Window,
    Monitor,
    Fullscreen,
    Scroll,
    Record,
    Gif,
    Clock,
    Ocr,
    Qr,
    ColorPicker,
    Ruler,
    Settings,
    Close,
    More,
    Arrow,
    Rectangle,
    Ellipse,
    Pen,
    Highlighter,
    Text,
    Step,
    Blur,
    Pixelate,
    Redact,
    Undo,
    Redo,
    Copy,
    Save,
    Pin,
    Upload,
    Trash,
    Folder,
    Open,
    Check,
    Play,
    Pause,
    Stop,
    Mic,
    Speaker,
    Plus,
    Minus,
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    ChevronUp,
    Search,
    History,
    Image,
    Video,
    Crop,
    RotateLeft,
    RotateRight,
    FlipH,
    FlipV,
    Wand,
    Resize,
    Info,
    Warning,
    Workflow,
    Pointer,
    Coffee,
    Heart,
    ExternalLink,
    Download,
    FolderOpen,
    GitHub,
    LayoutGrid,
    RefreshCw,
    FileText,
}

mod lucide {
    use super::Icon;
    include!("icons_lucide.rs");
}

/// Lucide's nominal stroke is 2 px on the 24 px grid; 1.9 keeps that designed
/// proportion while reading a touch lighter on small UI buttons. `weight` is a
/// multiplier (1.0 = normal).
const STROKE: f32 = 1.9;

pub fn draw_icon(c: &mut Canvas, icon: Icon, rect: Rect, color: Color, weight: f32) {
    let u = rect.w.min(rect.h) / 24.0;
    if u <= 0.0 {
        return;
    }
    let ox = rect.x + (rect.w - 24.0 * u) * 0.5;
    let oy = rect.y + (rect.h - 24.0 * u) * 0.5;
    let sw = (STROKE * u * weight).max(1.0);
    let data = lucide::data(icon);
    c.icon_path(icon as u16, data.stroke, data.fill, ox, oy, u, color, sw);
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Icon; 72] = [
        Icon::Region, Icon::Freeform, Icon::MultiRegion, Icon::Window, Icon::Monitor, Icon::Fullscreen, Icon::Scroll,
        Icon::Record, Icon::Gif, Icon::Clock, Icon::Ocr, Icon::Qr, Icon::ColorPicker, Icon::Ruler, Icon::Settings,
        Icon::Close, Icon::More, Icon::Arrow, Icon::Rectangle, Icon::Ellipse, Icon::Pen, Icon::Highlighter, Icon::Text,
        Icon::Step, Icon::Blur, Icon::Pixelate, Icon::Redact, Icon::Undo, Icon::Redo, Icon::Copy, Icon::Save, Icon::Pin,
        Icon::Upload, Icon::Trash, Icon::Folder, Icon::Open, Icon::Check, Icon::Play, Icon::Pause, Icon::Stop, Icon::Mic,
        Icon::Speaker, Icon::Plus, Icon::Minus, Icon::ChevronLeft, Icon::ChevronRight, Icon::ChevronDown, Icon::ChevronUp,
        Icon::Search, Icon::History, Icon::Image, Icon::Video, Icon::Crop, Icon::RotateLeft, Icon::RotateRight, Icon::FlipH,
        Icon::FlipV, Icon::Wand, Icon::Resize, Icon::Info, Icon::Warning, Icon::Workflow, Icon::Pointer,
        Icon::Coffee, Icon::Heart, Icon::ExternalLink, Icon::Download, Icon::FolderOpen, Icon::GitHub,
        Icon::LayoutGrid, Icon::RefreshCw, Icon::FileText,
    ];

    #[test]
    fn every_icon_draws_into_an_offscreen_bitmap() {
        let _gfx = crate::gfx::test_gfx_lock();
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        // Every variant must be present in the generated table and draw a
        // non-trivial amount of pixels at button size (20 px) and large size.
        for ic in ALL {
            let data = lucide::data(ic);
            assert!(!data.stroke.is_empty() || !data.fill.is_empty(), "icon {ic:?} has no path data");
            let r = crate::gfx::render_offscreen_rgba(20, 20, |c| {
                draw_icon(c, ic, Rect::new(0.0, 0.0, 20.0, 20.0), Color::new(1.0, 1.0, 1.0, 1.0), 1.0);
            });
            let ((), img) = r.unwrap_or_else(|e| panic!("icon {ic:?} failed to render: {e}"));
            let px = img.as_raw().chunks_exact(4).filter(|p| p[3] > 24).count();
            assert!(px >= 8, "icon {ic:?} drew only {px} pixels");
        }
        let ok = crate::gfx::render_offscreen_rgba(64, 64, |c| {
            c.clear(Color::new(0.0, 0.0, 0.0, 0.0));
            draw_icon(c, Icon::Region, Rect::new(4.0, 4.0, 56.0, 56.0), Color::new(1.0, 1.0, 1.0, 1.0), 1.0);
        });
        assert!(ok.is_ok());
    }
}
