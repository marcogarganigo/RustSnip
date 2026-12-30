//! Immediate-mode widgets shared by Settings, History, Text tools and dialogs.
//! Input events are queued by each window's WndProc and consumed during paint.
//!
//! RustSnip look: mostly squared geometry with a small radius scale, the logo
//! orange as the single accent, and one standard control height (`H_CTL`).

use crate::gfx::{Canvas, TAlign, TVAlign, W_MEDIUM, W_REGULAR, W_SEMIBOLD};
use crate::icons::{draw_icon, Icon};
use crate::platform::CursorKind;
use crate::theme::Theme;
use crate::util::{Color, Point, Rect};

/// Standard control height (buttons, inputs, segmented selectors), logical px.
pub const H_CTL: f32 = 32.0;
/// Small control height for dense rows (footer, chips, compact lists).
pub const H_SM: f32 = 28.0;
/// Radius scale in logical px: small (chips, badges), medium (controls),
/// large (cards, panels); the window itself uses `WIN_RADIUS` (8) in settings.
/// One harmonic rule for every rounded shape: each inner level is the outer
/// radius minus the gap between the two shapes (window 8, card 6 at -2,
/// control 4 at -2, chip 3 at -1), so nested corners stay concentric.
pub const R_SM: f32 = 3.0;
pub const R_MD: f32 = 4.0;
pub const R_LG: f32 = 6.0;

/// Standard type scale in logical px.
pub const T_TITLE: f32 = 19.0;
pub const T_BODY: f32 = 13.5;
pub const T_BTN: f32 = 13.0;
pub const T_SMALL: f32 = 11.5;
pub const T_TINY: f32 = 10.5;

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

/// Result of a click on the Settings search box.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchOutcome {
    pub clicked: bool,
    pub cleared: bool,
}

pub struct Ctx<'a, 'b> {
    pub c: &'a mut Canvas<'b>,
    pub input: &'a mut UiInput,
    pub theme: &'a Theme,
    pub s: f32,
}

/// Cut `text` with an ellipsis so that it fits into `max_w` pixels.
pub fn ellipsize(c: &Canvas, text: &str, size: f32, weight: i32, max_w: f32) -> String {
    let (w, _) = c.measure_text(text, size, weight);
    if w <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut n = chars.len();
    while n > 1 {
        n -= 1;
        let mut t: String = chars[..n].iter().collect();
        t.push('…');
        let (tw, _) = c.measure_text(&t, size, weight);
        if tw <= max_w {
            return t;
        }
    }
    "…".to_string()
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
        let s = self.s;
        let size = T_SMALL * s;
        let (tw, _) = self.c.measure_text(&text, size, W_MEDIUM);
        let w = tw + 16.0 * s;
        let h = 24.0 * s;
        let (cw, ch) = self.c.size();
        let mut x = anchor.x + (anchor.w - w) * 0.5;
        x = x.clamp(6.0, (cw - w - 6.0).max(6.0));
        let mut y = anchor.bottom() + 6.0 * s;
        if y + h > ch - 6.0 {
            y = anchor.y - h - 6.0 * s;
        }
        let r = Rect::new(x, y, w, h);
        let rad = R_MD * s;
        self.c.fill_round(r.offset(0.0, 1.0 * s), rad, Color::new(0.0, 0.0, 0.0, 0.25));
        self.c.fill_round(r, rad, self.theme.tooltip_bg);
        self.c.stroke_round(r.inset(0.5), (rad - 0.5).max(1.0), self.theme.border_strong, 1.0);
        self.c.center_text(&text, r, size, W_MEDIUM, self.theme.tooltip_text);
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

    /// Squared switch: 34x18 track with a 12 px knob, 4 px radius.
    fn draw_switch(&mut self, track: Rect, on: bool, hover: bool, enabled: bool) {
        let s = self.s;
        let r = 4.0 * s;
        let pad = 3.0 * s;
        let knob = (track.h - pad * 2.0).max(1.0);
        let bg = if !enabled {
            if on {
                Color { a: 0.35, ..self.theme.accent }
            } else {
                self.theme.input_bg
            }
        } else if on {
            if hover {
                self.theme.accent_hover
            } else {
                self.theme.accent
            }
        } else if hover {
            self.theme.surface_active
        } else {
            self.theme.input_bg
        };
        self.c.fill_round(track, r, bg);
        if !on || !enabled {
            let bc = if enabled { self.theme.border_strong } else { self.theme.border };
            self.c.stroke_round(track.inset(0.5), (r - 0.5).max(1.0), bc, 1.0);
        }
        let kx = if on { track.right() - pad - knob } else { track.x + pad };
        let kc = if !enabled {
            self.theme.text_disabled
        } else if on {
            self.theme.on_accent
        } else {
            self.theme.text_secondary
        };
        self.c.fill_round(Rect::new(kx, track.y + pad, knob, knob), R_SM * s, kc);
    }

    pub fn button(&mut self, rect: Rect, label: &str, kind: ButtonKind, enabled: bool) -> bool {
        let s = self.s;
        let hover = enabled && self.hover(rect);
        let down = hover && self.input.mouse_down;
        let (mut bg, fg, border) = match kind {
            ButtonKind::Primary => (self.theme.accent, self.theme.on_accent, Color::new(0.0, 0.0, 0.0, 0.0)),
            ButtonKind::Secondary => (self.theme.surface, self.theme.text, self.theme.border_strong),
            ButtonKind::Subtle => (self.theme.surface_hover, self.theme.text, self.theme.border),
            ButtonKind::Ghost => (Color::new(0.0, 0.0, 0.0, 0.0), self.theme.text, Color::new(0.0, 0.0, 0.0, 0.0)),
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
        let radius = R_MD * s;
        // Disabled buttons turn neutral (input background + hairline) instead of a faded accent.
        let fill = if enabled { bg } else { self.theme.bg_alt };
        let stroke = if enabled { border } else { self.theme.border };
        self.c.fill_round(rect, radius, fill);
        if stroke.a > 0.0 {
            self.c.stroke_round(rect.inset(0.5), (radius - 0.5).max(1.0), stroke, 1.0);
        }
        let fg = if !enabled { self.theme.text_disabled } else { fg };
        self.c.center_text(label, rect, T_BTN * s, W_SEMIBOLD, fg);
        enabled && self.clicked(rect)
    }

    pub fn button_icon(&mut self, rect: Rect, icon: Icon, label: &str, kind: ButtonKind, enabled: bool) -> bool {
        let s = self.s;
        let hover = enabled && self.hover(rect);
        let down = hover && self.input.mouse_down;
        let (mut bg, mut fg, border) = match kind {
            ButtonKind::Primary => (self.theme.accent, self.theme.on_accent, Color::new(0.0, 0.0, 0.0, 0.0)),
            ButtonKind::Secondary => (self.theme.surface, self.theme.text, self.theme.border_strong),
            ButtonKind::Subtle => (self.theme.surface_hover, self.theme.text, self.theme.border),
            ButtonKind::Ghost => (Color::new(0.0, 0.0, 0.0, 0.0), self.theme.text, Color::new(0.0, 0.0, 0.0, 0.0)),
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
                _ => bg.mix(Color::new(0.0, 0.0, 0.0, 1.0), 0.10),
            };
        }
        let radius = R_MD * s;
        // Disabled buttons turn neutral (input background + hairline) instead of a faded accent.
        let fill = if enabled { bg } else { self.theme.bg_alt };
        let stroke = if enabled { border } else { self.theme.border };
        self.c.fill_round(rect, radius, fill);
        if stroke.a > 0.0 {
            self.c.stroke_round(rect.inset(0.5), (radius - 0.5).max(1.0), stroke, 1.0);
        }
        if !enabled {
            fg = self.theme.text_disabled;
        }
        let isz = 16.0 * s;
        let icon_y = rect.y + (rect.h - isz) * 0.5;
        // Centre the icon + label pair as one unit so buttons look balanced at any width.
        let (tw, _) = self.c.measure_text(label, T_BTN * s, W_SEMIBOLD);
        let total = isz + 6.0 * s + tw;
        let start = rect.x + (rect.w - total).max(0.0) * 0.5;
        draw_icon(self.c, icon, Rect::new(start, icon_y, isz, isz), fg, 1.0);
        self.c.text(
            label,
            Rect::new(start + isz + 6.0 * s, rect.y, (tw + 4.0 * s).min(rect.right() - start - isz - 6.0 * s), rect.h),
            T_BTN * s,
            W_SEMIBOLD,
            fg,
            TAlign::Left,
            TVAlign::Middle,
            false,
        );
        enabled && self.clicked(rect)
    }

    pub fn icon_button(&mut self, rect: Rect, icon: Icon, tooltip: &str, active: bool, enabled: bool, kind: IconButtonKind) -> bool {
        let s = self.s;
        let hover = enabled && self.hover(rect);
        let mut bg = if active { self.theme.accent_soft } else { Color::new(0.0, 0.0, 0.0, 0.0) };
        if hover {
            bg = match kind {
                IconButtonKind::Danger => self.theme.danger_soft,
                IconButtonKind::Accent => self.theme.accent_soft,
                IconButtonKind::Standard => {
                    if active {
                        self.theme.accent_soft.mix(self.theme.accent, 0.12)
                    } else {
                        self.theme.surface_hover
                    }
                }
            };
        }
        if hover && self.input.mouse_down {
            bg = bg.mix(Color::new(0.0, 0.0, 0.0, 1.0), 0.08);
        }
        self.c.fill_round(rect, R_MD * s, bg);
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
        let isz = (rect.w.min(rect.h) * 0.5).min(18.0 * s);
        let ir = Rect::new(rect.x + (rect.w - isz) * 0.5, rect.y + (rect.h - isz) * 0.5, isz, isz);
        draw_icon(self.c, icon, ir, fg, 1.0);
        if !tooltip.is_empty() {
            self.set_tooltip(rect, tooltip);
        }
        enabled && self.clicked(rect)
    }

    pub fn toggle(&mut self, rect: Rect, on: bool) -> bool {
        let w = 34.0 * self.s;
        let h = 18.0 * self.s;
        let track = Rect::new(rect.x, rect.y + (rect.h - h) * 0.5, w.min(rect.w), h);
        let hover = self.hover(rect);
        self.draw_switch(track, on, hover, true);
        self.clicked(rect)
    }

    /// A row with a title, optional description and a toggle on the right.
    pub fn toggle_row(&mut self, rect: Rect, title: &str, description: &str, on: bool, enabled: bool) -> bool {
        let s = self.s;
        let hover = enabled && self.hover(rect);
        if hover {
            self.c.fill_round(rect, R_MD * s, self.theme.surface_hover);
        }
        let text_w = rect.w - 68.0 * s;
        let tc = if enabled { self.theme.text } else { self.theme.text_disabled };
        if description.is_empty() {
            self.c.label_w(title, Rect::new(rect.x + 10.0 * s, rect.y, text_w, rect.h), T_BODY * s, W_MEDIUM, tc);
        } else {
            self.c.label_w(title, Rect::new(rect.x + 10.0 * s, rect.y + 6.0 * s, text_w, 20.0 * s), T_BODY * s, W_MEDIUM, tc);
            let desc = ellipsize(self.c, description, T_SMALL * s, W_REGULAR, text_w);
            self.c.label(&desc, Rect::new(rect.x + 10.0 * s, rect.y + 25.0 * s, text_w, 17.0 * s), T_SMALL * s, self.theme.text_secondary);
        }
        let w = 34.0 * s;
        let h = 18.0 * s;
        let track = Rect::new(rect.right() - 10.0 * s - w, rect.y + (rect.h - h) * 0.5, w, h);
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
        let s = self.s;
        let hover = enabled && self.hover(rect);
        let box_r = Rect::new(rect.x, rect.y + (rect.h - 16.0 * s) * 0.5, 16.0 * s, 16.0 * s);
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
        let rad = R_SM * s;
        self.c.fill_round(box_r, rad, bg);
        if !on {
            self.c.stroke_round(box_r.inset(0.5), (rad - 0.5).max(1.0), self.theme.border_strong, 1.0);
        }
        if on {
            let ir = box_r.inset(2.0 * s);
            draw_icon(self.c, Icon::Check, ir, if enabled { self.theme.on_accent } else { self.theme.text_disabled }, 1.1);
        }
        let tc = if enabled { self.theme.text } else { self.theme.text_disabled };
        self.c.label(label, Rect::new(box_r.right() + 8.0 * s, rect.y, rect.w - box_r.w - 8.0 * s, rect.h), T_BODY * s, tc);
        if enabled {
            self.clicked(rect)
        } else {
            false
        }
    }

    /// Segmented selector; returns Some(index) when a different option is clicked.
    pub fn segmented(&mut self, rect: Rect, labels: &[&str], selected: usize) -> Option<usize> {
        let s = self.s;
        let pad = 2.0 * s;
        self.c.fill_round(rect, R_LG * s, self.theme.bg_alt);
        self.c.stroke_round(rect.inset(0.5), (R_LG - 0.5) * s, self.theme.border, 1.0);
        let n = labels.len().max(1);
        let seg_w = rect.w / n as f32;
        let mut result = None;
        for (i, label) in labels.iter().enumerate() {
            let r = Rect::new(rect.x + seg_w * i as f32 + pad, rect.y + pad, seg_w - pad * 2.0, rect.h - pad * 2.0);
            let active = i == selected;
            let hover = self.hover(r);
            let rad = R_MD * s;
            // Calm selector: the active option is a raised neutral chip, not a colour block.
            if active {
                self.c.fill_round(r, rad, self.theme.surface);
                if !self.theme.dark {
                    self.c.stroke_round(r.inset(0.5), (rad - 0.5).max(1.0), self.theme.border_strong, 1.0);
                }
            } else if hover {
                self.c.fill_round(r, rad, self.theme.surface_hover);
            }
            let tc = if active || hover { self.theme.text } else { self.theme.text_secondary };
            self.c.center_text(label, r, (T_BTN - 0.5) * s, if active { W_SEMIBOLD } else { W_MEDIUM }, tc);
            if self.clicked(r) && !active {
                result = Some(i);
            }
        }
        result
    }

    /// Top tab (icon + label). The active tab is a squared chip inside the
    /// tab bar; returns true when clicked.
    pub fn tab(&mut self, rect: Rect, icon: Icon, label: &str, active: bool) -> bool {
        let s = self.s;
        let hover = self.hover(rect);
        let rad = R_MD * s;
        if active {
            self.c.fill_round(rect, rad, self.theme.surface);
            self.c.stroke_round(rect.inset(0.5), (R_MD - 0.5).max(1.0) * s, self.theme.border_strong, 1.0);
        } else if hover {
            self.c.fill_round(rect, rad, self.theme.surface_hover);
        }
        let ic = if active {
            self.theme.accent
        } else if hover {
            self.theme.text
        } else {
            self.theme.text_secondary
        };
        let tc = if active || hover { self.theme.text } else { self.theme.text_secondary };
        let isz = 15.0 * s;
        let tw = self.c.measure_text(label, 12.5 * s, if active { W_SEMIBOLD } else { W_MEDIUM }).0;
        let total = isz + 6.0 * s + tw;
        let start = rect.x + (rect.w - total).max(0.0) * 0.5;
        draw_icon(self.c, icon, Rect::new(start, rect.y + (rect.h - isz) * 0.5, isz, isz), ic, 1.0);
        self.c.text(
            label,
            Rect::new(start + isz + 6.0 * s, rect.y, tw + 2.0 * s, rect.h),
            12.5 * s,
            if active { W_SEMIBOLD } else { W_MEDIUM },
            tc,
            TAlign::Left,
            TVAlign::Middle,
            false,
        );
        if rect.contains(self.input.mouse) {
            self.input.cursor = CursorKind::Hand;
        }
        self.clicked(rect)
    }

    /// Squared switch: 34x18 track with a 12 px knob, 4 px radius (the RustSnip
    /// look from before the redesign). Draws only; the caller owns the hit area
    /// so a whole settings row can be clickable.
    pub fn switch_control(&mut self, track: Rect, on: bool, hover: bool, enabled: bool) {
        self.draw_switch(track, on, hover, enabled);
    }

    /// Standalone squared switch: draws the track centred in `rect` and reports
    /// a click on the whole rect.
    pub fn switch(&mut self, rect: Rect, on: bool, enabled: bool) -> bool {
        let s = self.s;
        let w = 34.0 * s;
        let h = 18.0 * s;
        let track = Rect::new(rect.x + (rect.w - w) * 0.5, rect.y + (rect.h - h) * 0.5, w, h);
        let hover = enabled && self.hover(rect);
        self.switch_control(track, on, hover, enabled);
        enabled && self.clicked(rect)
    }

    /// Search field at the top of the Settings window: magnifier icon, text, a
    /// `/` keycap when empty and unfocused, and an X clear button when it has
    /// text. Returns what happened on this click.
    pub fn search_box(&mut self, rect: Rect, text: &str, focused: bool, placeholder: &str) -> SearchOutcome {
        let s = self.s;
        let hover = self.hover(rect);
        let rad = R_MD * s;
        let border = if focused {
            self.theme.accent
        } else if hover {
            self.theme.border_strong
        } else {
            self.theme.border
        };
        self.c.fill_round(rect, rad, self.theme.input_bg);
        self.c.stroke_round(rect.inset(0.5), (R_MD - 0.5).max(1.0) * s, border, if focused { 1.5 } else { 1.0 });
        let isz = 15.0 * s;
        draw_icon(
            self.c,
            Icon::Search,
            Rect::new(rect.x + 11.0 * s, rect.y + (rect.h - isz) * 0.5, isz, isz),
            if focused { self.theme.accent } else { self.theme.text_secondary },
            1.0,
        );
        let text_x = rect.x + 34.0 * s;
        let acc_w = 26.0 * s;
        let inner = Rect::new(text_x, rect.y, (rect.right() - 6.0 * s - acc_w - text_x).max(20.0 * s), rect.h);
        let fs = T_BODY * s;
        self.c.push_clip(inner);
        if text.is_empty() && !focused {
            self.c.label(placeholder, inner, fs, self.theme.text_disabled);
        } else {
            let (tw, _) = self.c.measure_text(text, fs, W_REGULAR);
            let scroll = if tw > inner.w - 2.0 { tw - (inner.w - 2.0) } else { 0.0 };
            let tr = Rect::new(inner.x - scroll, rect.y, inner.w + scroll + 4.0, rect.h);
            self.c.label(text, tr, fs, self.theme.text);
            if focused {
                let caret_x = (inner.x + tw - scroll + 1.0).clamp(inner.x, inner.right() - 1.0);
                self.c.fill_rect(
                    Rect::new(caret_x, rect.y + 9.0 * s, (1.5 * s).max(1.0), rect.h - 18.0 * s),
                    self.theme.accent,
                );
            }
        }
        self.c.pop_clip();
        let mut out = SearchOutcome::default();
        if !text.is_empty() {
            let cr = Rect::new(rect.right() - 6.0 * s - 24.0 * s, rect.y + (rect.h - 24.0 * s) * 0.5, 24.0 * s, 24.0 * s);
            let chov = cr.contains(self.input.mouse);
            if chov {
                self.c.fill_round(cr, R_MD * s, self.theme.surface_hover);
                self.input.cursor = CursorKind::Hand;
            }
            let xsz = 13.0 * s;
            draw_icon(
                self.c,
                Icon::Close,
                Rect::new(cr.x + (cr.w - xsz) * 0.5, cr.y + (cr.h - xsz) * 0.5, xsz, xsz),
                if chov { self.theme.text } else { self.theme.text_secondary },
                1.0,
            );
            if self.clicked(cr) {
                out.cleared = true;
            }
        } else if !focused {
            let kr = Rect::new(rect.right() - 8.0 * s - 20.0 * s, rect.y + (rect.h - 20.0 * s) * 0.5, 20.0 * s, 20.0 * s);
            self.c.fill_round(kr, R_MD * s, self.theme.surface);
            self.c.stroke_round(kr.inset(0.5), (R_MD - 0.5) * s, self.theme.border_strong, 1.0);
            self.c.center_text("/", kr, T_TINY * s, W_SEMIBOLD, self.theme.text_secondary);
        }
        if rect.contains(self.input.mouse) && !out.cleared {
            self.input.cursor = CursorKind::IBeam;
        }
        if self.clicked(rect) {
            out.clicked = true;
        }
        out
    }

    /// Draw a text input. Returns true if the field was clicked (focus request).
    pub fn text_input(&mut self, rect: Rect, text: &str, focused: bool, placeholder: &str, caret_at_end: bool) -> bool {
        let s = self.s;
        let hover = self.hover(rect);
        let border = if focused {
            self.theme.accent
        } else if hover {
            self.theme.border_strong
        } else {
            self.theme.border_strong.alpha(self.theme.border_strong.a * 0.65)
        };
        let rad = R_MD * s;
        self.c.fill_round(rect, rad, self.theme.input_bg);
        self.c.stroke_round(rect.inset(0.5), (rad - 0.5).max(1.0), border, if focused { 1.5 } else { 1.0 });
        let pad = 10.0 * s;
        let inner = Rect::new(rect.x + pad, rect.y, rect.w - 2.0 * pad, rect.h);
        let fs = T_BODY * s;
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
                let _ = caret_at_end;
                let caret_x = inner.x + tw - scroll + 1.0;
                let cx = caret_x.clamp(inner.x, inner.right() - 1.0);
                self.c.fill_rect(Rect::new(cx, rect.y + 8.0 * s, (1.5 * s).max(1.0), rect.h - 16.0 * s), self.theme.accent);
            }
        }
        self.c.pop_clip();
        self.clicked(rect)
    }

    /// Horizontal slider. Updates `value` while dragging or clicking on the track.
    pub fn slider(&mut self, rect: Rect, value: &mut f32, min: f32, max: f32, enabled: bool) -> bool {
        let s = self.s;
        let hover = enabled && self.hover(rect);
        let track = Rect::new(rect.x + 8.0 * s, rect.y + rect.h * 0.5 - 2.0 * s, rect.w - 16.0 * s, 4.0 * s);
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
        // Squared knob (12 px, 3 px radius) with a small hover halo.
        let ks = 12.0 * s;
        let kr = Rect::new(kx - ks * 0.5, cy - ks * 0.5, ks, ks);
        if enabled {
            if hover {
                let hs = 18.0 * s;
                self.c.fill_round(Rect::new(kx - hs * 0.5, cy - hs * 0.5, hs, hs), R_MD * s, self.ghost_bg(false));
            }
            self.c.fill_round(kr, R_SM * s, if hover { self.theme.accent_hover } else { self.theme.accent });
            self.c.stroke_round(kr.inset(0.5), R_SM * s, self.theme.on_accent.alpha(0.35), 1.0);
        } else {
            self.c.fill_round(kr, R_SM * s, self.theme.text_disabled);
        }
        changed
    }

    /// Vertical scrolling with wheel, track click and thumb drag. Returns true if
    /// `offset` changed. `view` is the visible content region.
    pub fn scroll_region(&mut self, view: Rect, offset: &mut f32, content_h: f32) -> bool {
        let s = self.s;
        let max_off = (content_h - view.h).max(0.0);
        let before = *offset;
        *offset = offset.clamp(0.0, max_off);
        if max_off <= 0.0 {
            return false;
        }
        let in_view = view.contains(self.input.mouse);
        if in_view && self.input.wheel.abs() > 0.001 {
            *offset = (*offset - self.input.wheel * 64.0 * s).clamp(0.0, max_off);
            self.input.wheel = 0.0;
        }
        // 4 px track, squared thumb; an invisible wider hit area keeps it easy to grab.
        let track_w = 4.0 * s;
        let track = Rect::new(view.right() - track_w - 3.0 * s, view.y + 2.0 * s, track_w, view.h - 4.0 * s);
        let hit = Rect::new(track.x - 4.0 * s, track.y, track_w + 8.0 * s, track.h);
        let thumb_h = (track.h * (view.h / content_h)).clamp(28.0 * s, track.h);
        let thumb_y = track.y + (track.h - thumb_h) * (*offset / max_off);
        let thumb_hit = Rect::new(track.x - 1.0 * s, thumb_y, track_w + 2.0 * s, thumb_h);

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
        self.c.fill_round(Rect::new(track.x, ty, track_w, thumb_h), 2.0 * s, col);
        (*offset - before).abs() > 0.001
    }

    pub fn badge(&mut self, rect: Rect, text: &str, bg: Color, fg: Color) {
        let s = self.s;
        self.c.fill_round(rect, R_SM * s, bg);
        self.c.center_text(text, rect, T_TINY * s, W_SEMIBOLD, fg);
    }

    pub fn card(&mut self, rect: Rect, radius: f32) {
        self.c.fill_round(rect, radius, self.theme.surface);
        self.c.stroke_round(rect.inset(0.5), (radius - 0.5).max(0.0), self.theme.border, 1.0);
    }

    /// Small key-cap label used in hints.
    pub fn keycap(&mut self, rect: Rect, label: &str) {
        let s = self.s;
        self.c.fill_round(rect, R_SM * s, self.theme.surface);
        self.c.stroke_round(rect.inset(0.5), (R_SM - 0.5) * s, self.theme.border_strong, 1.0);
        self.c.center_text(label, rect, T_TINY * s, W_SEMIBOLD, self.theme.text_secondary);
    }

    /// Draws a centered modal panel with a dim scrim. Returns the panel rect.
    pub fn modal_panel(&mut self, width: f32, height: f32, title: &str) -> Rect {
        let s = self.s;
        let (cw, ch) = self.c.size();
        self.c.fill_rect(Rect::new(0.0, 0.0, cw, ch), Color::new(0.0, 0.0, 0.0, 0.5));
        let p = Rect::new((cw - width) * 0.5, (ch - height) * 0.5, width, height);
        let rad = R_LG * s;
        self.c.drop_shadow(p, rad, 16.0 * s, 0.5);
        self.c.fill_round(p, rad, self.theme.bg);
        self.c.stroke_round(p.inset(0.5), (rad - 0.5).max(1.0), self.theme.border_strong, 1.0);
        self.c.label_w(title, Rect::new(p.x + 18.0 * s, p.y + 12.0 * s, p.w - 64.0 * s, 26.0 * s), 15.0 * s, W_SEMIBOLD, self.theme.text);
        self.c.fill_rect(Rect::new(p.x + 1.0, p.y + 48.0 * s, p.w - 2.0, 1.0), self.theme.border);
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
