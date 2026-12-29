//! RustSnip colour tokens: warm near-black (dark), clean light and Mocha.
//! The accent is the RustSnip orange taken from the app logo.

use crate::config::ThemeMode;
use crate::util::Color;
use std::ffi::c_void;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub bg: Color,
    pub bg_alt: Color,
    pub surface: Color,
    pub surface_hover: Color,
    pub surface_active: Color,
    pub input_bg: Color,
    pub border: Color,
    pub border_strong: Color,
    pub text: Color,
    pub text_secondary: Color,
    pub text_disabled: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_pressed: Color,
    pub accent_soft: Color,
    pub on_accent: Color,
    pub danger: Color,
    pub danger_hover: Color,
    pub danger_soft: Color,
    pub success: Color,
    pub warning: Color,
    pub tooltip_bg: Color,
    pub tooltip_text: Color,
    pub scrollbar: Color,
    pub scrollbar_hover: Color,
}

fn reg_dword(subkey: windows::core::PCWSTR, value: windows::core::PCWSTR) -> Option<u32> {
    unsafe {
        let mut data: u32 = 0;
        let mut size = 4u32;
        let res = RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            value,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut c_void),
            Some(&mut size),
        );
        if res == ERROR_SUCCESS {
            Some(data)
        } else {
            None
        }
    }
}

pub fn system_prefers_dark() -> bool {
    // AppsUseLightTheme = 0 means dark mode.
    reg_dword(
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
        w!("AppsUseLightTheme"),
    )
    .map(|v| v == 0)
    .unwrap_or(true)
}

fn system_accent_rgb() -> Option<u32> {
    // AccentColor is stored as 0xAABBGGRR.
    reg_dword(w!("Software\\Microsoft\\Windows\\DWM"), w!("AccentColor")).map(|v| {
        let r = v & 0xFF;
        let g = (v >> 8) & 0xFF;
        let b = (v >> 16) & 0xFF;
        (r << 16) | (g << 8) | b
    })
}

impl Theme {
    pub fn from_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::System => Self::new(system_prefers_dark(), system_accent_rgb()),
            ThemeMode::Dark => Self::new(true, None),
            ThemeMode::Light => Self::new(false, None),
            ThemeMode::Mocha => Self::mocha(),
        }
    }

    /// RustSnip palette: a neutral graphite canvas with a slightly darker
    /// panel tone for the title bar and sidebar (dark), or a clean off-white
    /// canvas with a soft grey panel tone (light). Hairline borders, calm
    /// contrasts and the logo orange kept for primary actions and focus only.
    /// The Windows accent colour is ignored on purpose so every window keeps
    /// the same look regardless of the wallpaper.
    pub fn new(dark: bool, _accent_rgb: Option<u32>) -> Self {
        if dark {
            Self {
                dark,
                bg: Color::hex(0x151518, 1.0),
                bg_alt: Color::hex(0x0F0F12, 1.0),
                surface: Color::hex(0x1D1D22, 1.0),
                surface_hover: Color::hex(0x26262C, 1.0),
                surface_active: Color::hex(0x31313A, 1.0),
                input_bg: Color::hex(0x101013, 1.0),
                border: Color::new(1.0, 1.0, 1.0, 0.07),
                border_strong: Color::new(1.0, 1.0, 1.0, 0.13),
                text: Color::hex(0xF2F2F4, 1.0),
                text_secondary: Color::hex(0x9C9CA7, 1.0),
                text_disabled: Color::hex(0x5C5C66, 1.0),
                accent: Color::hex(0xEE8A52, 1.0),
                accent_hover: Color::hex(0xF59B66, 1.0),
                accent_pressed: Color::hex(0xD8733B, 1.0),
                accent_soft: Color::new(0.933, 0.541, 0.322, 0.14),
                on_accent: Color::hex(0x1C0E06, 1.0),
                danger: Color::hex(0xF87171, 1.0),
                danger_hover: Color::hex(0xEF4444, 1.0),
                danger_soft: Color::new(0.973, 0.443, 0.443, 0.14),
                success: Color::hex(0xEE8A52, 1.0),
                warning: Color::hex(0xF0A63C, 1.0),
                tooltip_bg: Color::hex(0x1D1D22, 0.98),
                tooltip_text: Color::hex(0xF2F2F4, 1.0),
                scrollbar: Color::new(1.0, 1.0, 1.0, 0.14),
                scrollbar_hover: Color::new(1.0, 1.0, 1.0, 0.28),
            }
        } else {
            Self {
                dark,
                bg: Color::hex(0xF7F7F8, 1.0),
                bg_alt: Color::hex(0xEFEFF2, 1.0),
                surface: Color::hex(0xFFFFFF, 1.0),
                surface_hover: Color::hex(0xE8E8EC, 1.0),
                surface_active: Color::hex(0xDEDEE3, 1.0),
                input_bg: Color::hex(0xFFFFFF, 1.0),
                border: Color::new(0.0, 0.0, 0.0, 0.08),
                border_strong: Color::new(0.0, 0.0, 0.0, 0.17),
                text: Color::hex(0x0A0A0C, 1.0),
                text_secondary: Color::hex(0x6A6A74, 1.0),
                text_disabled: Color::hex(0xA0A0AA, 1.0),
                accent: Color::hex(0xBC4F17, 1.0),
                accent_hover: Color::hex(0xCC5A1E, 1.0),
                accent_pressed: Color::hex(0xA3430F, 1.0),
                accent_soft: Color::new(0.737, 0.31, 0.09, 0.10),
                on_accent: Color::hex(0xFFFFFF, 1.0),
                danger: Color::hex(0xDC2626, 1.0),
                danger_hover: Color::hex(0xEF4444, 1.0),
                danger_soft: Color::new(0.863, 0.149, 0.149, 0.10),
                success: Color::hex(0xBC4F17, 1.0),
                warning: Color::hex(0xB45309, 1.0),
                tooltip_bg: Color::hex(0x18181B, 0.98),
                tooltip_text: Color::hex(0xFAFAFA, 1.0),
                scrollbar: Color::new(0.0, 0.0, 0.0, 0.16),
                scrollbar_hover: Color::new(0.0, 0.0, 0.0, 0.32),
            }
        }
    }

    /// Catppuccin Mocha: deep blue-black crust, mantles and pastel accents
    /// (lavender primary, red danger, green success, yellow warning).
    pub fn mocha() -> Self {
        Self {
            dark: true,
            bg: Color::hex(0x11111B, 1.0),
            bg_alt: Color::hex(0x0E0E16, 1.0),
            surface: Color::hex(0x181825, 1.0),
            surface_hover: Color::hex(0x1E1E2E, 1.0),
            surface_active: Color::hex(0x313244, 1.0),
            input_bg: Color::hex(0x1E1E2E, 1.0),
            border: Color::hex(0x313244, 0.85),
            border_strong: Color::hex(0x45475A, 1.0),
            text: Color::hex(0xCDD6F4, 1.0),
            text_secondary: Color::hex(0xA6ADC8, 1.0),
            text_disabled: Color::hex(0x6C7086, 1.0),
            accent: Color::hex(0xB4BEFE, 1.0),
            accent_hover: Color::hex(0xC6D0F5, 1.0),
            accent_pressed: Color::hex(0x9FA8E8, 1.0),
            accent_soft: Color::new(0.706, 0.745, 0.996, 0.16),
            on_accent: Color::hex(0x11111B, 1.0),
            danger: Color::hex(0xF38BA8, 1.0),
            danger_hover: Color::hex(0xE782A2, 1.0),
            danger_soft: Color::new(0.953, 0.545, 0.659, 0.15),
            success: Color::hex(0xA6E3A1, 1.0),
            warning: Color::hex(0xF9E2AF, 1.0),
            tooltip_bg: Color::hex(0x1E1E2E, 0.98),
            tooltip_text: Color::hex(0xCDD6F4, 1.0),
            scrollbar: Color::hex(0x45475A, 0.6),
            scrollbar_hover: Color::hex(0x6C7086, 0.9),
        }
    }

    pub fn disabled(&self, c: Color) -> Color {
        Color { a: c.a * 0.45, ..c }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lum(c: Color) -> f32 {
        0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b
    }

    #[test]
    fn contrast_is_sane() {
        for dark in [true, false] {
            for accent in [None, Some(0xFFB900), Some(0x8A2BE2), Some(0x107C10), Some(0xE3008C)] {
                let t = Theme::new(dark, accent);
                let lum_a = lum(t.accent);
                let lum_t = lum(t.on_accent);
                assert!((lum_a - lum_t).abs() > 0.35, "accent/on-accent contrast too low: dark={dark} lum_a={lum_a}");
            }
        }
        assert_ne!(Theme::new(true, None).bg, Theme::new(false, None).bg);
    }

    #[test]
    fn mocha_has_readable_accents_and_surfaces() {
        let t = Theme::mocha();
        assert!(t.dark);
        assert!((lum(t.accent) - lum(t.on_accent)).abs() > 0.35);
        assert!((lum(t.text) - lum(t.bg)).abs() > 0.5, "text must stand out from the crust background");
        assert!((lum(t.text_secondary) - lum(t.bg)).abs() > 0.3);
        assert_eq!(Theme::from_mode(ThemeMode::Mocha), t);
        // Distinct from the neutral dark theme.
        assert_ne!(Theme::from_mode(ThemeMode::Dark).bg, t.bg);
    }
}
