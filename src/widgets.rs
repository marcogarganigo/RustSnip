//! Immediate-mode widgets shared by Settings, History, Text tools and dialogs.
//! Input events are queued by each window's WndProc and consumed during paint.

use crate::gfx::{Canvas, TAlign, TVAlign, W_MEDIUM, W_REGULAR, W_SEMIBOLD};
use crate::icons::{draw_icon, Icon};
use crate::platform::CursorKind;
use crate::theme::Theme;
use crate::util::{Color, Point, Rect};

#[derive(Clone, Debug)]
pub struct UiInput {
    pub mouse: Point,
    pub click: Option<Point>,
    pub right_click: Option<Point>,
    pub dbl_click: Option<Point>,
    pub wheel: f32,
    pub mouse_down: bool,
    pub cursor: CursorKind,
    pub tooltip: Option<(Rect, String)>,
    pub scroll_drag: Option<f32>,
}

impl Default for UiInput {
    fn default() -> Self {
        Self {
            mouse: Point::default(),
            click: None,
            right_click: None,
            dbl_click: None,
            wheel: 0.0,
            mouse_down: false,
            cursor: CursorKind::Arrow,
            tooltip: None,
            scroll_drag: None,
        }
    }
}

impl UiInput {
    pub fn finish_frame(&mut self) {
        self.click = None;
        self.right_click = None;
        self.dbl_click = None;
        self.wheel = 0.0;
        self.tooltip = None;
        self.cursor = CursorKind::Arrow;
        if !self.mouse_down {
            self.scroll_drag = None;
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Subtle,
    Ghost,
    Danger,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum IconButtonKind {
    Standard,
    Danger,
    Accent,
}

pub struct Ctx<'a, 'b> {
    pub c: &'a mut Canvas<'b>,
    pub input: &'a mut UiInput,
    pub theme: &'a Theme,
    pub s: f32,
}

impl<'a, 'b> Ctx<'a, 'b> {
    pub fn hover(&self, rect: Rect) -> bool {
        rect.contains(self.input.mouse)
    }

    /// Consume the pending click if its release point is inside `rect`.
    pub fn clicked(&mut self, rect: Rect) -> bool {
        if let Some(p) = self.input.click {
            if rect.contains(p) {
                self.input.click = None;
                return true;
            }
        }
        false
    }

    pub fn right_clicked(&mut self, rect: Rect) -> bool {
        if let Some(p) = self.input.right_click {
            if rect.contains(p) {
                self.input.right_click = None;
                return true;
            }
        }
        false
    }

    pub fn double_clicked(&mut self, rect: Rect) -> bool {
        if let Some(p) = self.input.dbl_click {
            if rect.contains(p) {
                self.input.dbl_click = None;
                return true;
            }
        }
        false
    }

    pub fn set_tooltip(&mut self, rect: Rect, text: &str) {
        if rect.contains(self.input.mouse) {
            self.input.tooltip = Some((rect, text.to_string()));
        }
    }

    pub fn draw_tooltip(&mut self) {
        let Some((anchor, text)) = self.input.tooltip.take() else { return };
        let size = 12.0 * self.s;
        let (tw, _) = self.c.measure_text(&text, size, W_REGULAR);
        let w = tw + 20.0 * self.s;
        let h = 26.0 * self.s;
        let (cw, ch) = self.c.size();
        let mut x = anchor.x + (anchor.w - w) * 0.5;
        x = x.clamp(6.0, (cw - w - 6.0).max(6.0));
        let mut y = anchor.bottom() + 7.0 * self.s;
        if y + h > ch - 6.0 {
            y = anchor.y - h - 7.0 * self.s;
        }
        let r = Rect::new(x, y, w, h);
        self.c.fill_round(r.offset(0.0, 2.0 * self.s), 8.0 * self.s, Color::new(0.0, 0.0, 0.0, 0.22));
        self.c.fill_round(r, 8.0 * self.s, self.theme.tooltip_bg);
        self.c.stroke_round(r.inset(0.5), 7.5 * self.s, self.theme.border_strong, 1.0);
        self.c.center_text(&text, r, size, W_REGULAR, self.theme.tooltip_text);
    }

    pub fn divider(&mut self, x1: f32, x2: f32, y: f32) {
        self.c.fill_rect(Rect::new(x1, y, x2 - x1, 1.0), self.theme.border);
    }

    /// Translucent neutral wash used for ghost hover and soft halos.
    fn ghost_bg(&self, strong: bool) -> Color {
        if self.theme.dark {
            Color::new(1.0, 1.0, 1.0, if strong { 0.09 } else { 0.06 })
        } else {
            Color::new(0.0, 0.0, 0.0, if strong { 0.07 } else { 0.05 })
        }
    }

    /// Switch: 36x20 pill track with a 16 px knob.
    fn draw_switch(&mut self, track: Rect, on: bool, hover: bool, enabled: bool) {
        let r = track.h * 0.5;
        let knob = (r - 2.0 * self.s).max(1.0);
        if !enabled {
            let bg = if on { Color { a: 0.35, ..self.theme.accent } } else { self.theme.input_bg };
            self.c.fill_round(track, r, bg);
            self.c.stroke_round(track.inset(0.5), (r - 0.5).max(1.0), self.theme.border, 1.0);
            let kx = if on { track.right() - r } else { track.x + r };
            self.c.fill_circle(Point::new(kx, track.center().y), knob, self.theme.text_disabled);
            return;
        }
        let bg = if on {
            if hover { self.theme.accent_hover } else { self.theme.accent }
        } else if hover {
            self.theme.surface_active
        } else {
            self.theme.input_bg
        };
        self.c.fill_round(track, r, bg);
        if !on {
            self.c.stroke_round(track.inset(0.5), (r - 0.5).max(1.0), self.theme.border_strong, 1.0);
        }
        let kx = if on { track.right() - r } else { track.x + r };
        let kc = if on { self.theme.on_accent } else { self.theme.text_secondary };
        self.c.fill_circle(Point::new(kx, track.center().y), knob, kc);
    }

    pub fn button(&mut self, rect: Rect, label: &str, kind: ButtonKind, enabled: bool) -> bool {
        let hover = enabled && self.hover(rect);
        let down = hover && self.input.mouse_down;
        let (mut bg, fg, border) = match kind {
            ButtonKind::Primary => (self.theme.accent, self.theme.on_accent, Color::new(0.0, 0.0, 0.0, 0.0)),
            ButtonKind::Secondary => (self.theme.surface, self.theme.text, self.theme.border),
            ButtonKind::Subtle => (self.theme.surface_hover, self.theme.text, self.theme.border),
            ButtonKind::Ghost => (Color::new(0.0, 0.0, 0.0, 0.0), self.theme.accent, Color::new(0.0, 0.0, 0.0, 0.0)),
            ButtonKind::Danger => (self.theme.danger, Color::new(1.0, 1.0, 1.0, 1.0), Color::new(0.0, 0.0, 0.0, 0.0)),
        };
        if hover {
            bg = match kind {
                ButtonKind::Primary => self.theme.accent_hover,
                ButtonKind::Secondary | ButtonKind::Subtle => self.theme.surface_hover,
                ButtonKind::Ghost => self.ghost_bg(false),
                ButtonKind::Danger => self.theme.danger_hover,
            };
        }
        if down {
            bg = match kind {
                ButtonKind::Primary => self.theme.accent_pressed,
                ButtonKind::Ghost => self.ghost_bg(true),
                _ => bg.mix(Color::new(0.0, 0.0, 0.0, 1.0), 0.08),
            };
        }
        let radius = 8.0 * self.s;
        let fill = if !enabled { Color { a: 0.5, ..bg } } else { bg };
        self.c.fill_round(rect, radius, fill);
        if border.a > 0.0 {
            self.c.stroke_round(rect.inset(0.5), radius - 0.5, if enabled { border } else { self.theme.border }, 1.0);
        }
        let fg = if !enabled { self.theme.text_disabled } else { fg };
        self.c.center_text(label, rect, 14.0 * self.s, W_SEMIBOLD, fg);
        enabled && self.clicked(rect)
    }

    pub fn button_icon(&mut self, rect: Rect, icon: Icon, label: &str, kind: ButtonKind, enabled: bool) -> bool {
        let hover = enabled && self.hover(rect);
        let down = hover && self.input.mouse_down;
        let (mut bg, mut fg, border) = match kind {
            ButtonKind::Primary => (self.theme.accent, self.theme.on_accent, Color::new(0.0, 0.0, 0.0, 0.0)),
            ButtonKind::Secondary => (self.theme.surface, self.theme.text, self.theme.border),
            ButtonKind::Subtle => (self.theme.surface_hover, self.theme.text, self.theme.border),
            ButtonKind::Ghost => (Color::new(0.0, 0.0, 0.0, 0.0), self.theme.accent, Color::new(0.0, 0.0, 0.0, 0.0)),
            ButtonKind::Danger => (self.theme.danger, Color::new(1.0, 1.0, 1.0, 1.0), Color::new(0.0, 0.0, 0.0, 0.0)),
        };
        if hover {
            bg = match kind {
                ButtonKind::Primary => self.theme.accent_hover,
                ButtonKind::Secondary | ButtonKind::Subtle => self.theme.surface_hover,
                ButtonKind::Ghost => self.ghost_bg(false),
                ButtonKind::Danger => self.theme.danger_hover,
            };
        }
        if down {
            bg = if matches!(kind, ButtonKind::Ghost) { self.ghost_bg(true) } else { bg.mix(Color::new(0.0, 0.0, 0.0, 1.0), 0.10) };
        }
        let radius = 8.0 * self.s;
        self.c.fill_round(rect, radius, if enabled { bg } else { Color { a: 0.5, ..bg } });
        if border.a > 0.0 {
            self.c.stroke_round(rect.inset(0.5), radius - 0.5, if enabled { border } else { self.theme.border }, 1.0);
        }
        if !enabled {
            fg = self.theme.text_disabled;
        }
        let icon_r = Rect::new(rect.x + 12.0 * self.s, rect.y + (rect.h - 18.0 * self.s) * 0.5, 18.0 * self.s, 18.0 * self.s);
        draw_icon(self.c, icon, icon_r, fg, 1.0);
        let text_rect = Rect::new(icon_r.right() + 7.0 * self.s, rect.y, rect.w - 37.0 * self.s, rect.h);
        self.c.text(label, text_rect, 14.0 * self.s, W_SEMIBOLD, fg, TAlign::Left, TVAlign::Middle, false);
        enabled && self.clicked(rect)
    }

    pub fn icon_button(&mut self, rect: Rect, icon: Icon, tooltip: &str, active: bool, enabled: bool, kind: IconButtonKind) -> bool {
        let hover = enabled && self.hover(rect);
        let mut bg = if active { self.theme.accent_soft } else { Color::new(0.0, 0.0, 0.0, 0.0) };
        if hover {
            bg = match kind {
                IconButtonKind::Danger => self.theme.danger_soft,
                IconButtonKind::Accent => self.theme.accent_soft,
                IconButtonKind::Standard => {
                    if active {
                        self.theme.accent_soft.mix(self.theme.accent, 0.10)
                    } else {
                        self.theme.surface_hover
                    }
                }
            };
        }
        if hover && self.input.mouse_down {
            bg = bg.mix(Color::new(0.0, 0.0, 0.0, 1.0), 0.08);
        }
        self.c.fill_round(rect, 8.0 * self.s, bg);
        let fg = if !enabled {
            self.theme.text_disabled
        } else {
            match kind {
                IconButtonKind::Danger => self.theme.danger,
                IconButtonKind::Accent => self.theme.accent,
                IconButtonKind::Standard => {
                    if active {
                        self.theme.accent
                    } else {
                        self.theme.text
                    }
                }
            }
        };
        let isz = rect.w.min(rect.h) * 0.52;
        let ir = Rect::new(rect.x + (rect.w - isz) * 0.5, rect.y + (rect.h - isz) * 0.5, isz, isz);
        draw_icon(self.c, icon, ir, fg, 1.0);
        if !tooltip.is_empty() {
            self.set_tooltip(rect, tooltip);
        }
        enabled && self.clicked(rect)
    }

    pub fn toggle(&mut self, rect: Rect, on: bool) -> bool {
        let w = 36.0 * self.s;
        let h = 20.0 * self.s;
        let track = Rect::new(rect.x, rect.y + (rect.h - h) * 0.5, w.min(rect.w), h);
        let hover = self.hover(rect);
        self.draw_switch(track, on, hover, true);
        self.clicked(rect)
    }

    /// A row with a title, optional description and a toggle on the right.
    pub fn toggle_row(&mut self, rect: Rect, title: &str, description: &str, on: bool, enabled: bool) -> bool {
        let hover = enabled && self.hover(rect);
        if hover {
            self.c.fill_round(rect, 8.0 * self.s, self.theme.surface_hover);
        }
        let text_w = rect.w - 74.0 * self.s;
        let tc = if enabled { self.theme.text } else { self.theme.text_disabled };
        if description.is_empty() {
            self.c.label_w(title, Rect::new(rect.x + 10.0 * self.s, rect.y, text_w, rect.h), 14.0 * self.s, W_REGULAR, tc);
        } else {
            self.c.label_w(title, Rect::new(rect.x + 10.0 * self.s, rect.y + 7.0 * self.s, text_w, 21.0 * self.s), 14.0 * self.s, W_MEDIUM, tc);
            self.c.label(description, Rect::new(rect.x + 10.0 * self.s, rect.y + 27.0 * self.s, text_w, 19.0 * self.s), 12.0 * self.s, self.theme.text_secondary);
        }
        let w = 36.0 * self.s;
        let h = 20.0 * self.s;
        let track = Rect::new(rect.right() - 10.0 * self.s - w, rect.y + (rect.h - h) * 0.5, w, h);
        if !enabled {
            self.draw_switch(track, on, false, false);
            return false;
        }
        // The whole row is clickable: consume the click first, then draw the
        // switch with the same state so the return value is preserved.
        let clicked = self.clicked(rect);
        self.draw_switch(track, on, hover, true);
        clicked
    }

    pub fn checkbox(&mut self, rect: Rect, label: &str, on: bool, enabled: bool) -> bool {
        let hover = enabled && self.hover(rect);
        let box_r = Rect::new(rect.x, rect.y + (rect.h - 16.0 * self.s) * 0.5, 16.0 * self.s, 16.0 * self.s);
        let bg = if on {
            if !enabled {
                Color { a: 0.4, ..self.theme.accent }
            } else if hover {
                self.theme.accent_hover
            } else {
                self.theme.accent
            }
        } else if hover {
            self.theme.surface_hover
        } else {
            self.theme.input_bg
        };
        self.c.fill_round(box_r, 4.5 * self.s, bg);
        if !on {
            self.c.stroke_round(box_r.inset(0.5), 4.0 * self.s, self.theme.border_strong, 1.0);
        }
        if on {
            let ir = box_r.inset(1.2 * self.s);
            draw_icon(self.c, Icon::Check, ir, if enabled { self.theme.on_accent } else { self.theme.text_disabled }, 1.0);
        }
        let tc = if enabled { self.theme.text } else { self.theme.text_disabled };
        self.c.label(label, Rect::new(box_r.right() + 8.0 * self.s, rect.y, rect.w - box_r.w - 8.0 * self.s, rect.h), 14.0 * self.s, tc);
        if enabled {
            self.clicked(rect)
        } else {
            false
        }
    }

    /// Segmented selector; returns Some(index) when a different option is clicked.
    pub fn segmented(&mut self, rect: Rect, labels: &[&str], selected: usize) -> Option<usize> {
        self.c.fill_round(rect, 9.0 * self.s, self.theme.bg_alt);
        let n = labels.len().max(1);
        let seg_w = rect.w / n as f32;
        let mut result = None;
        for (i, label) in labels.iter().enumerate() {
            let r = Rect::new(rect.x + seg_w * i as f32 + 2.0 * self.s, rect.y + 2.0 * self.s, seg_w - 4.0 * self.s, rect.h - 4.0 * self.s);
            let active = i == selected;
            let hover = self.hover(r);
            if hover && !active {
                self.c.fill_round(r, 7.0 * self.s, self.theme.surface_hover);
            }
            if active {
                self.c.fill_round(r, 7.0 * self.s, self.theme.accent);
            }
            let tc = if active {
                self.theme.on_accent
            } else if hover {
                self.theme.text
            } else {
                self.theme.text_secondary
            };
            self.c.center_text(label, r, 13.0 * self.s, if active { W_SEMIBOLD } else { W_REGULAR }, tc);
            if self.clicked(r) && !active {
                result = Some(i);
            }
        }
        result
    }

    /// Tab strip button used by Settings and tools. Returns true when clicked.
    pub fn tab(&mut self, rect: Rect, icon: Icon, label: &str, active: bool) -> bool {
        let hover = self.hover(rect);
        if active {
            self.c.fill_round(rect, 8.0 * self.s, self.theme.accent_soft);
        } else if hover {
            self.c.fill_round(rect, 8.0 * self.s, self.theme.surface_hover);
        }
        let fg = if active { self.theme.accent } else if hover { self.theme.text } else { self.theme.text_secondary };
        let isz = 18.0 * self.s;
        draw_icon(self.c, icon, Rect::new(rect.x + 11.0 * self.s, rect.y + (rect.h - isz) * 0.5, isz, isz), fg, 1.0);
        self.c.text(label, Rect::new(rect.x + 37.0 * self.s, rect.y, rect.w - 45.0 * self.s, rect.h), 14.0 * self.s, if active { W_SEMIBOLD } else { W_REGULAR }, fg, TAlign::Left, TVAlign::Middle, false);
        self.clicked(rect)
    }

    /// Draw a text input. Returns true if the field was clicked (focus request).
    pub fn text_input(&mut self, rect: Rect, text: &str, focused: bool, placeholder: &str, caret_at_end: bool) -> bool {
        let hover = self.hover(rect);
        let border = if focused {
            self.theme.accent
        } else if hover {
            self.theme.border_strong
        } else {
            self.theme.border
        };
        self.c.fill_round(rect, 8.0 * self.s, self.theme.input_bg);
        self.c.stroke_round(rect.inset(0.5), 7.5 * self.s, border, if focused { 1.5 } else { 1.0 });
        let pad = 11.0 * self.s;
        let inner = Rect::new(rect.x + pad, rect.y, rect.w - 2.0 * pad, rect.h);
        let fs = 14.0 * self.s;
        if rect.contains(self.input.mouse) {
            self.input.cursor = CursorKind::IBeam;
        }
        self.c.push_clip(inner);
        if text.is_empty() && !focused {
            self.c.label(placeholder, inner, fs, self.theme.text_disabled);
        } else {
            let (tw, _) = self.c.measure_text(text, fs, W_REGULAR);
            let scroll = if tw > inner.w - 2.0 { tw - (inner.w - 2.0) } else { 0.0 };
            let tr = Rect::new(inner.x - scroll, rect.y, inner.w + scroll + 4.0, rect.h);
            self.c.label(text, tr, fs, self.theme.text);
            if focused {
                let caret_x = if caret_at_end { inner.x + tw - scroll + 1.0 } else { inner.x + tw - scroll + 1.0 };
                let cx = caret_x.clamp(inner.x, inner.right() - 1.0);
                self.c.fill_round(Rect::new(cx, rect.y + 9.0 * self.s, 1.5 * self.s.max(1.0), rect.h - 18.0 * self.s), 0.75 * self.s.max(0.5), self.theme.accent);
            }
        }
        self.c.pop_clip();
        self.clicked(rect)
    }

    /// Horizontal slider. Updates `value` while dragging or clicking on the track.
    pub fn slider(&mut self, rect: Rect, value: &mut f32, min: f32, max: f32, enabled: bool) -> bool {
        let hover = enabled && self.hover(rect);
        let track = Rect::new(rect.x + 8.0 * self.s, rect.y + rect.h * 0.5 - 2.0 * self.s, rect.w - 16.0 * self.s, 4.0 * self.s);
        let t = ((*value - min) / (max - min).max(0.0001)).clamp(0.0, 1.0);
        let mut changed = false;
        if enabled && (self.clicked(rect) || (self.input.mouse_down && self.input.scroll_drag.is_none() && rect.contains(self.input.mouse))) {
            // Only react to mouse-down within the slider while dragging.
            if self.input.mouse_down || self.input.click.is_none() {
                let nx = ((self.input.mouse.x - track.x) / track.w).clamp(0.0, 1.0);
                let nv = min + nx * (max - min);
                if (nv - *value).abs() > 0.0001 {
                    *value = nv;
                    changed = true;
                }
            }
        }
        let cy = track.y + track.h * 0.5;
        let tc = if !enabled { self.theme.border } else { self.theme.border_strong };
        self.c.fill_round(track, track.h * 0.5, tc);
        let fill_w = track.w * t;
        if fill_w > 0.0 {
            let fc = if enabled { self.theme.accent } else { self.theme.text_disabled };
            self.c.fill_round(Rect::new(track.x, track.y, fill_w.max(track.h), track.h), track.h * 0.5, fc);
        }
        let kx = track.x + track.w * t;
        if enabled {
            if hover {
                self.c.fill_circle(Point::new(kx, cy), 10.0 * self.s, self.ghost_bg(false));
            }
            self.c.fill_circle(Point::new(kx, cy), 7.0 * self.s, if hover { self.theme.accent_hover } else { self.theme.accent });
        } else {
            self.c.fill_circle(Point::new(kx, cy), 7.0 * self.s, self.theme.text_disabled);
        }
        changed
    }

    /// Vertical scrolling with wheel, track click and thumb drag. Returns true if
    /// `offset` changed. `view` is the visible content region.
    pub fn scroll_region(&mut self, view: Rect, offset: &mut f32, content_h: f32) -> bool {
        let max_off = (content_h - view.h).max(0.0);
        let before = *offset;
        *offset = offset.clamp(0.0, max_off);
        if max_off <= 0.0 {
            return false;
        }
        let in_view = view.contains(self.input.mouse);
        if in_view && self.input.wheel.abs() > 0.001 {
            *offset = (*offset - self.input.wheel * 64.0 * self.s).clamp(0.0, max_off);
            self.input.wheel = 0.0;
        }
        // 6 px track, 4 px thumb; an invisible wider hit area keeps it easy to grab.
        let track_w = 6.0 * self.s;
        let track = Rect::new(view.right() - track_w - 3.0 * self.s, view.y + 2.0 * self.s, track_w, view.h - 4.0 * self.s);
        let hit = Rect::new(track.x - 3.0 * self.s, track.y, track_w + 6.0 * self.s, track.h);
        let thumb_h = (track.h * (view.h / content_h)).clamp(28.0 * self.s, track.h);
        let thumb_y = track.y + (track.h - thumb_h) * (*offset / max_off);
        let thumb_hit = Rect::new(track.x - 1.0 * self.s, thumb_y, track_w + 2.0 * self.s, thumb_h);

        if self.input.mouse_down && (thumb_hit.contains(self.input.mouse) || self.input.scroll_drag.is_some()) {
            if let Some(grab) = self.input.scroll_drag {
                let rel = ((self.input.mouse.y - grab - track.y) / (track.h - thumb_h).max(1.0)).clamp(0.0, 1.0);
                *offset = rel * max_off;
            } else if thumb_hit.contains(self.input.mouse) {
                self.input.scroll_drag = Some(self.input.mouse.y - thumb_y);
            }
        } else if self.clicked(hit) {
            let rel = ((self.input.mouse.y - track.y - thumb_h * 0.5) / (track.h - thumb_h).max(1.0)).clamp(0.0, 1.0);
            *offset = rel * max_off;
        }
        let hover = hit.contains(self.input.mouse);
        let col = if hover || self.input.scroll_drag.is_some() { self.theme.scrollbar_hover } else { self.theme.scrollbar };
        let ty = track.y + (track.h - thumb_h) * (*offset / max_off);
        let tw = track.w - 2.0 * self.s;
        self.c.fill_round(Rect::new(track.x + 1.0 * self.s, ty, tw, thumb_h), tw * 0.5, col);
        (*offset - before).abs() > 0.001
    }

    pub fn badge(&mut self, rect: Rect, text: &str, bg: Color, fg: Color) {
        self.c.fill_round(rect, rect.h * 0.5, bg);
        self.c.center_text(text, rect, 11.5 * self.s, W_SEMIBOLD, fg);
    }

    pub fn card(&mut self, rect: Rect, radius: f32) {
        self.c.fill_round(rect, radius, self.theme.surface);
        self.c.stroke_round(rect.inset(0.5), (radius - 0.5).max(0.0), self.theme.border, 1.0);
    }

    /// Small key-cap label used in hints.
    pub fn keycap(&mut self, rect: Rect, label: &str) {
        self.c.fill_round(rect, 4.0 * self.s, self.theme.surface);
        self.c.stroke_round(rect.inset(0.5), 3.5 * self.s, self.theme.border_strong, 1.0);
        self.c.center_text(label, rect, 11.0 * self.s, W_SEMIBOLD, self.theme.text_secondary);
    }

    /// Draws a centered modal panel with a dim scrim. Returns the panel rect.
    pub fn modal_panel(&mut self, width: f32, height: f32, title: &str) -> Rect {
        let (cw, ch) = self.c.size();
        self.c.fill_rect(Rect::new(0.0, 0.0, cw, ch), Color::new(0.0, 0.0, 0.0, 0.45));
        let p = Rect::new((cw - width) * 0.5, (ch - height) * 0.5, width, height);
        self.c.drop_shadow(p, 12.0 * self.s, 18.0 * self.s, 0.5);
        self.c.fill_round(p, 12.0 * self.s, self.theme.bg);
        self.c.stroke_round(p.inset(0.5), 11.5 * self.s, self.theme.border_strong, 1.0);
        self.c.label_w(title, Rect::new(p.x + 20.0 * self.s, p.y + 14.0 * self.s, p.w - 70.0 * self.s, 26.0 * self.s), 16.0 * self.s, W_SEMIBOLD, self.theme.text);
        self.c.fill_rect(Rect::new(p.x + 1.0, p.y + 52.0 * self.s, p.w - 2.0, 1.0), self.theme.border);
        p
    }
}

/// Handle basic editing for a focused text field.
pub fn edit_text(text: &mut String, ch: Option<char>, key: Option<u32>, max_len: usize) {
    const VK_BACK: u32 = 0x08;
    const VK_RETURN: u32 = 0x0D;
    const VK_ESCAPE: u32 = 0x1B;
    const VK_DELETE: u32 = 0x2E;
    if let Some(c) = ch {
        if c >= ' ' && c != '\u{7f}' && text.chars().count() < max_len {
            text.push(c);
        }
    }
    if let Some(k) = key {
        match k {
            VK_BACK => {
                text.pop();
            }
            VK_DELETE => {}
            VK_RETURN | VK_ESCAPE => {}
            _ => {}
        }
    }
}

/// Parse decimal digits typed into a numeric field.
pub fn parse_u32_field(s: &str, fallback: u32) -> u32 {
    s.trim().parse::<u32>().unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_respects_max_len() {
        let mut s = String::new();
        for c in "hello".chars() {
            edit_text(&mut s, Some(c), None, 4);
        }
        assert_eq!(s, "hell");
        edit_text(&mut s, None, Some(0x08), 4);
        assert_eq!(s, "hel");
    }
}
