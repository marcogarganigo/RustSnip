//! Hotkey parsing, formatting and a low-level Print Screen hook.
//!
//! Ordinary combinations use RegisterHotKey. Print Screen combinations go
//! through a WH_KEYBOARD_LL hook because Windows 10/11 often reserves
//! Print Screen for the built-in Snipping Tool; the hook lets RustSnip take
//! Print Screen reliably and pass unmatched combinations through untouched.

use crate::platform::{hinstance, hwnd_from_isize, WM_APP_BASE};
use std::collections::HashMap;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_HOOK_ACTION: u32 = WM_APP_BASE + 2;

pub const MOD_ALT_B: u32 = 0x0001;
pub const MOD_CONTROL_B: u32 = 0x0002;
pub const MOD_SHIFT_B: u32 = 0x0004;
pub const MOD_WIN_B: u32 = 0x0008;

pub const VK_SNAPSHOT_U: u32 = 0x2C;
/// The S key, used for the Win+Shift+S takeover.
pub const VK_S_U: u32 = 0x53;
/// Reserved hook action for Win+Shift+S. It is not a hotkey id: the host
/// always maps it to a Region capture, even when the Region shortcut is
/// cleared, unbound or fails to register.
pub const WIN_SHIFT_S_ACTION: i32 = 0x5753;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub mods: u32,
    pub vk: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HookEntry {
    pub id: i32,
    pub mods: u32,
    pub vk: u32,
}

struct HookState {
    entries: Vec<HookEntry>,
    suspended: bool,
    /// `Some(id)` while a Print Screen press we own is held; `Some(SUSPENDED_PRESS)`
    /// while the press was forwarded to our own window during hotkey capture.
    down_id: Option<i32>,
    swallowed: bool,
    /// Window that receives the forwarded key-up for a press taken while suspended.
    repost: isize,
    host: isize,
    /// Action fired by Win+Shift+S when RustSnip is the default screenshot tool.
    win_shift_s: Option<i32>,
    /// True while we swallow an S press that belongs to Win+Shift+S.
    s_down: bool,
}

const SUSPENDED_PRESS: i32 = -1;
const PRINTSCREEN_SCAN: u32 = 0x37;
const S_SCAN: u32 = 0x1F;

static HOOK: OnceLock<Mutex<HookState>> = OnceLock::new();
static HOOK_HOST: AtomicIsize = AtomicIsize::new(0);

fn hook_state() -> &'static Mutex<HookState> {
    HOOK.get_or_init(|| Mutex::new(HookState { entries: Vec::new(), suspended: false, down_id: None, swallowed: false, repost: 0, host: 0, win_shift_s: None, s_down: false }))
}

fn lock_hook() -> std::sync::MutexGuard<'static, HookState> {
    hook_state().lock().unwrap_or_else(|e| e.into_inner())
}

pub fn vk_from_name(name: &str) -> Option<u32> {
    let up = name.trim().to_ascii_uppercase();
    if up.is_empty() {
        return None;
    }
    if up.chars().count() == 1 {
        let c = up.chars().next().unwrap();
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            return Some(c as u32);
        }
    }
    if let Some(rest) = up.strip_prefix('F') {
        if let Ok(n) = rest.parse::<u32>() {
            if (1..=24).contains(&n) {
                return Some(0x70 + n - 1);
            }
        }
    }
    let vk = match up.as_str() {
        "PRINTSCREEN" | "PRTSC" | "PRTSCN" | "PRINT" | "SNAPSHOT" => VK_SNAPSHOT_U,
        "INSERT" | "INS" => 0x2D,
        "DELETE" | "DEL" => 0x2E,
        "HOME" => 0x24,
        "END" => 0x23,
        "PAGEUP" | "PGUP" => 0x21,
        "PAGEDOWN" | "PGDN" => 0x22,
        "TAB" => 0x09,
        "SPACE" => 0x20,
        "ENTER" | "RETURN" => 0x0D,
        "BACKSPACE" | "BACK" => 0x08,
        "ESC" | "ESCAPE" => 0x1B,
        "UP" => 0x26,
        "DOWN" => 0x28,
        "LEFT" => 0x25,
        "RIGHT" => 0x27,
        "PAUSE" => 0x13,
        "SCROLLLOCK" | "SCROLL" => 0x91,
        "NUMPAD0" => 0x60,
        "NUMPAD1" => 0x61,
        "NUMPAD2" => 0x62,
        "NUMPAD3" => 0x63,
        "NUMPAD4" => 0x64,
        "NUMPAD5" => 0x65,
        "NUMPAD6" => 0x66,
        "NUMPAD7" => 0x67,
        "NUMPAD8" => 0x68,
        "NUMPAD9" => 0x69,
        "MULTIPLY" => 0x6A,
        "ADD" => 0x6B,
        "SUBTRACT" => 0x6D,
        "DECIMAL" => 0x6E,
        "DIVIDE" => 0x6F,
        "SEMICOLON" => 0xBA,
        "PLUS" => 0xBB,
        "COMMA" => 0xBC,
        "MINUS" => 0xBD,
        "PERIOD" => 0xBE,
        "SLASH" => 0xBF,
        "TILDE" => 0xC0,
        "LBRACKET" => 0xDB,
        "BACKSLASH" => 0xDC,
        "RBRACKET" => 0xDD,
        "QUOTE" => 0xDE,
        _ => return None,
    };
    Some(vk)
}

pub fn vk_name(vk: u32) -> String {
    if (0x41..=0x5A).contains(&vk) {
        return ((vk as u8) as char).to_string();
    }
    if (0x30..=0x39).contains(&vk) {
        return ((vk as u8) as char).to_string();
    }
    if (0x70..=0x87).contains(&vk) {
        return format!("F{}", vk - 0x70 + 1);
    }
    match vk {
        0x2C => "PrintScreen".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x09 => "Tab".into(),
        0x20 => "Space".into(),
        0x0D => "Enter".into(),
        0x08 => "Backspace".into(),
        0x1B => "Esc".into(),
        0x26 => "Up".into(),
        0x28 => "Down".into(),
        0x25 => "Left".into(),
        0x27 => "Right".into(),
        0x13 => "Pause".into(),
        0x91 => "ScrollLock".into(),
        0xBA => "Semicolon".into(),
        0xBB => "Plus".into(),
        0xBC => "Comma".into(),
        0xBD => "Minus".into(),
        0xBE => "Period".into(),
        0xBF => "Slash".into(),
        0xC0 => "Tilde".into(),
        0xDB => "LBracket".into(),
        0xDC => "Backslash".into(),
        0xDD => "RBracket".into(),
        0xDE => "Quote".into(),
        0x60..=0x69 => format!("Numpad{}", vk - 0x60),
        _ => format!("VK{vk:02X}"),
    }
}

pub fn format_hotkey(mods: u32, vk: u32) -> String {
    let mut parts: Vec<String> = Vec::new();
    if mods & MOD_CONTROL_B != 0 {
        parts.push("Ctrl".into());
    }
    if mods & MOD_ALT_B != 0 {
        parts.push("Alt".into());
    }
    if mods & MOD_SHIFT_B != 0 {
        parts.push("Shift".into());
    }
    if mods & MOD_WIN_B != 0 {
        parts.push("Win".into());
    }
    parts.push(vk_name(vk));
    parts.join("+")
}

pub fn parse_hotkey(text: &str) -> Result<Option<ParsedHotkey>, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let parts: Vec<&str> = t.split('+').map(|p| p.trim()).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Ok(None);
    }
    let key = parts[parts.len() - 1];
    let mut mods = 0u32;
    for m in &parts[..parts.len() - 1] {
        match m.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => {
                if mods & MOD_CONTROL_B != 0 {
                    return Err(format!("Duplicate modifier in `{text}`."));
                }
                mods |= MOD_CONTROL_B;
            }
            "alt" => {
                if mods & MOD_ALT_B != 0 {
                    return Err(format!("Duplicate modifier in `{text}`."));
                }
                mods |= MOD_ALT_B;
            }
            "shift" => {
                if mods & MOD_SHIFT_B != 0 {
                    return Err(format!("Duplicate modifier in `{text}`."));
                }
                mods |= MOD_SHIFT_B;
            }
            "win" | "windows" | "meta" => {
                if mods & MOD_WIN_B != 0 {
                    return Err(format!("Duplicate modifier in `{text}`."));
                }
                mods |= MOD_WIN_B;
            }
            other => return Err(format!("Unknown modifier `{other}` in `{text}`.")),
        }
    }
    let vk = vk_from_name(key).ok_or_else(|| format!("Unknown key `{key}` in `{text}`."))?;
    if vk == VK_SNAPSHOT_U && mods == 0 {
        // plain PrintScreen is valid
    }
    Ok(Some(ParsedHotkey { mods, vk }))
}

/// Build a hotkey string from a key event, or None for unsupported keys.
pub fn capture_hotkey_string(vk: u32, ctrl: bool, alt: bool, shift: bool, win: bool) -> Option<String> {
    // Reject modifier-only keys.
    if matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5) {
        return None;
    }
    if vk == 0x09 || vk == 0x14 || vk == 0x5D {
        // Tab, CapsLock, Apps are not useful hotkey bindings.
        return None;
    }
    // Only accept keys we can format back reliably.
    let name = vk_name(vk);
    if name.starts_with("VK") {
        return None;
    }
    let mut mods = 0u32;
    if ctrl {
        mods |= MOD_CONTROL_B;
    }
    if alt {
        mods |= MOD_ALT_B;
    }
    if shift {
        mods |= MOD_SHIFT_B;
    }
    if win {
        mods |= MOD_WIN_B;
    }
    // Plain letter/digit keys would steal normal typing globally; require a modifier
    // unless it is a function key or PrintScreen.
    let is_fn = (0x70..=0x87).contains(&vk);
    if mods == 0 && !is_fn && vk != VK_SNAPSHOT_U {
        return None;
    }
    Some(format_hotkey(mods, vk))
}

pub fn current_modifiers() -> (bool, bool, bool, bool) {
    unsafe {
        let down = |vk: VIRTUAL_KEY| GetAsyncKeyState(vk.0 as i32) < 0;
        // Ask for the left and right keys explicitly so neither Shift, Ctrl or
        // Alt is missed, whichever side of the keyboard the user pressed.
        let ctrl = down(VK_LCONTROL) || down(VK_RCONTROL);
        let alt = down(VK_LMENU) || down(VK_RMENU);
        let shift = down(VK_LSHIFT) || down(VK_RSHIFT);
        let win = down(VK_LWIN) || down(VK_RWIN);
        (ctrl, alt, shift, win)
    }
}

pub fn install_keyboard_hook(host: isize) -> isize {
    HOOK_HOST.store(host, Ordering::SeqCst);
    {
        let mut st = lock_hook();
        st.host = host;
    }
    unsafe {
        match SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), hinstance(), 0) {
            Ok(h) => h.0 as isize,
            Err(_) => 0,
        }
    }
}

pub fn uninstall_keyboard_hook(hook: isize) {
    if hook != 0 {
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(hook as *mut std::ffi::c_void));
        }
    }
    HOOK_HOST.store(0, Ordering::SeqCst);
    let mut st = lock_hook();
    st.host = 0;
    st.down_id = None;
    st.swallowed = false;
    st.repost = 0;
    st.s_down = false;
}

/// Replaces the Print Screen bindings. A press that is still held keeps its
/// swallowed state so its key-up is still eaten after re-registration.
pub fn set_hook_entries(entries: Vec<HookEntry>) {
    lock_hook().entries = entries;
}

/// Sets the action fired by Win+Shift+S while RustSnip is the default
/// screenshot tool. `None` lets the combination reach Windows again.
pub fn set_win_shift_s(action: Option<i32>) {
    let mut st = lock_hook();
    st.win_shift_s = action;
    if action.is_none() {
        st.s_down = false;
    }
}

pub fn set_hook_suspended(suspended: bool) {
    let mut st = lock_hook();
    st.suspended = suspended;
    st.s_down = false;
    if suspended {
        st.down_id = None;
        st.swallowed = false;
        st.repost = 0;
    }
}

pub fn hook_entry_count() -> usize {
    lock_hook().entries.len()
}

/// True for Print Screen. Also accepts a scan-code-only event (extended scan
/// 0x37) for tools and remote sessions that inject keys without a virtual key.
fn is_printscreen(vk: u32, scan: u32, extended: bool) -> bool {
    vk == VK_SNAPSHOT_U || (vk == 0 && scan == PRINTSCREEN_SCAN && extended)
}

/// Virtual key of an S press, also when the event only carries its scan code.
fn is_s_vk(kb: &KBDLLHOOKSTRUCT) -> u32 {
    if kb.vkCode == 0 && kb.scanCode == S_SCAN {
        VK_S_U
    } else {
        kb.vkCode
    }
}

/// True when an S key event with exactly Win+Shift held is the combination we
/// take over from the Windows snipping tool.
fn is_win_shift_s(vk: u32, mods: u32) -> bool {
    vk == VK_S_U && mods == (MOD_WIN_B | MOD_SHIFT_B)
}

/// lParam bits of a synthesised WM_KEYDOWN / WM_KEYUP message.
fn key_lparam(scan: u32, extended: bool, alt_down: bool, up: bool) -> isize {
    let mut lp: u32 = 1;
    lp |= (scan & 0xFF) << 16;
    if extended {
        lp |= 1 << 24;
    }
    if alt_down {
        lp |= 1 << 29;
    }
    if up {
        lp |= 0xC000_0000;
    }
    lp as isize
}

fn modifier_mask() -> u32 {
    let (ctrl, alt, shift, win) = current_modifiers();
    let mut mods = 0u32;
    if ctrl {
        mods |= MOD_CONTROL_B;
    }
    if alt {
        mods |= MOD_ALT_B;
    }
    if shift {
        mods |= MOD_SHIFT_B;
    }
    if win {
        mods |= MOD_WIN_B;
    }
    mods
}

/// Foreground window only when it belongs to this process (our Settings
/// window while the user records a new shortcut).
unsafe fn own_foreground_window() -> Option<isize> {
    let fg = GetForegroundWindow();
    if fg.0.is_null() {
        return None;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(fg, Some(&mut pid));
    if pid == GetCurrentProcessId() {
        Some(fg.0 as isize)
    } else {
        None
    }
}

unsafe fn post_snapshot_key(target: isize, msg: u32, kb: &KBDLLHOOKSTRUCT, up: bool) {
    let lp = key_lparam(kb.scanCode, kb.flags.contains(LLKHF_EXTENDED), kb.flags.contains(LLKHF_ALTDOWN), up);
    let _ = PostMessageW(hwnd_from_isize(target), msg, WPARAM(VK_SNAPSHOT_U as usize), LPARAM(lp));
}

unsafe extern "system" fn ll_keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && lparam.0 != 0 {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
        let msg = wparam.0 as u32;
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        // Win+Shift+S takeover (when RustSnip is the default screenshot tool):
        // Windows reserves this combination, so a low-level hook is the only
        // way to claim it. Swallow the S press, its repeats and its release.
        // A scan-code-only event covers tools and remote sessions that inject
        // the key without a virtual key.
        let is_s = kb.vkCode == VK_S_U || (kb.vkCode == 0 && kb.scanCode == S_SCAN);
        if (is_down || is_up) && is_s {
            let mut st = lock_hook();
            if !st.suspended {
                if is_up {
                    if st.s_down {
                        st.s_down = false;
                        return LRESULT(1);
                    }
                } else if st.s_down {
                    // Auto-repeat while the combination is held: keep it swallowed.
                    return LRESULT(1);
                } else if let Some(id) = st.win_shift_s {
                    if is_win_shift_s(is_s_vk(kb), modifier_mask()) {
                        st.s_down = true;
                        let host = st.host;
                        drop(st);
                        if host != 0 {
                            let _ = PostMessageW(hwnd_from_isize(host), WM_APP_HOOK_ACTION, WPARAM(id as usize), LPARAM(0));
                        }
                        return LRESULT(1);
                    }
                }
            }
        }
        if (is_down || is_up) && is_printscreen(kb.vkCode, kb.scanCode, kb.flags.contains(LLKHF_EXTENDED)) {
            let mut st = lock_hook();
            if is_up {
                if st.swallowed {
                    let repost = std::mem::take(&mut st.repost);
                    st.down_id = None;
                    st.swallowed = false;
                    drop(st);
                    if repost != 0 {
                        post_snapshot_key(repost, WM_KEYUP, kb, true);
                    }
                    return LRESULT(1);
                }
            } else if st.down_id.is_some() {
                // Auto-repeat of a press we already handled: keep it swallowed.
                if st.swallowed {
                    return LRESULT(1);
                }
            } else if st.suspended {
                // Hotkey capture in our own Settings window: Windows 11 would hand
                // Print Screen to Snipping Tool, so swallow it here and forward it
                // to our window as a normal key message.
                if let Some(fg) = own_foreground_window() {
                    st.down_id = Some(SUSPENDED_PRESS);
                    st.swallowed = true;
                    st.repost = fg;
                    drop(st);
                    post_snapshot_key(fg, WM_KEYDOWN, kb, false);
                    return LRESULT(1);
                }
            } else if !st.entries.is_empty() {
                let mods = modifier_mask();
                let found = st.entries.iter().find(|e| e.vk == VK_SNAPSHOT_U && e.mods == mods).map(|e| e.id);
                if let Some(id) = found {
                    st.down_id = Some(id);
                    st.swallowed = true;
                    st.repost = 0;
                    let host = st.host;
                    drop(st);
                    if host != 0 {
                        let _ = PostMessageW(hwnd_from_isize(host), WM_APP_HOOK_ACTION, WPARAM(id as usize), LPARAM(0));
                    }
                    return LRESULT(1);
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// Map of menu/command action ids to actions is owned by the app module.
#[allow(dead_code)]
pub fn dummy_map() -> HashMap<i32, i32> {
    HashMap::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_roundtrip() {
        let cases = [
            ("PrintScreen", 0, VK_SNAPSHOT_U, "PrintScreen"),
            ("Ctrl+PrintScreen", MOD_CONTROL_B, VK_SNAPSHOT_U, "Ctrl+PrintScreen"),
            ("Shift+PrintScreen", MOD_SHIFT_B, VK_SNAPSHOT_U, "Shift+PrintScreen"),
            ("Alt+PrintScreen", MOD_ALT_B, VK_SNAPSHOT_U, "Alt+PrintScreen"),
            ("Ctrl+Shift+R", MOD_CONTROL_B | MOD_SHIFT_B, 'R' as u32, "Ctrl+Shift+R"),
            ("win+ctrl+shift+alt+f12", MOD_WIN_B | MOD_CONTROL_B | MOD_SHIFT_B | MOD_ALT_B, 0x7B, "Ctrl+Alt+Shift+Win+F12"),
        ];
        for (input, mods, vk, out) in cases {
            let p = parse_hotkey(input).unwrap().unwrap();
            assert_eq!((p.mods, p.vk), (mods, vk), "input {input}");
            assert_eq!(format_hotkey(p.mods, p.vk), out);
            let again = parse_hotkey(&format_hotkey(p.mods, p.vk)).unwrap().unwrap();
            assert_eq!(again, p);
        }
        assert_eq!(parse_hotkey("").unwrap(), None);
        assert_eq!(parse_hotkey("   ").unwrap(), None);
    }

    #[test]
    fn invalid_hotkeys_are_rejected() {
        assert!(parse_hotkey("Ctrl+Ctrl+A").is_err());
        assert!(parse_hotkey("Hyper+A").is_err());
        assert!(parse_hotkey("Ctrl+NotAKey").is_err());
        assert!(parse_hotkey("Ctrl+").is_err());
    }

    #[test]
    fn printscreen_detection_and_key_lparam() {
        assert!(is_printscreen(VK_SNAPSHOT_U, 0x37, true));
        assert!(is_printscreen(0, 0x37, true), "scan-code-only injected press");
        assert!(!is_printscreen(0, 0x37, false), "keypad * is not Print Screen");
        assert!(!is_printscreen('A' as u32, 0x1E, false));
        // Key-down: repeat count 1, scan code 0x37, extended bit.
        let down = key_lparam(0x37, true, false, false) as u32;
        assert_eq!(down & 0xFFFF, 1);
        assert_eq!((down >> 16) & 0xFF, 0x37);
        assert_ne!(down & (1 << 24), 0);
        assert_eq!(down & 0xC000_0000, 0);
        // Key-up: previous-state and transition bits set, Alt flag carried.
        let up = key_lparam(0x37, true, true, true) as u32;
        assert_eq!(up & 0xC000_0000, 0xC000_0000);
        assert_ne!(up & (1 << 29), 0);
    }

    #[test]
    fn win_shift_s_takeover_matches_only_the_plain_combination() {
        assert!(is_win_shift_s(VK_S_U, MOD_WIN_B | MOD_SHIFT_B));
        assert!(is_win_shift_s(VK_S_U, MOD_SHIFT_B | MOD_WIN_B), "modifier order does not matter");
        assert!(!is_win_shift_s(VK_S_U, MOD_WIN_B), "Win+S stays with Windows search");
        assert!(!is_win_shift_s(VK_S_U, MOD_SHIFT_B));
        assert!(!is_win_shift_s(VK_S_U, MOD_WIN_B | MOD_SHIFT_B | MOD_CONTROL_B));
        assert!(!is_win_shift_s('A' as u32, MOD_WIN_B | MOD_SHIFT_B));
    }

    #[test]
    fn capture_from_event_requires_modifier_for_letters() {
        assert_eq!(capture_hotkey_string('A' as u32, false, false, false, false), None);
        assert_eq!(capture_hotkey_string('A' as u32, true, false, false, false).as_deref(), Some("Ctrl+A"));
        assert_eq!(capture_hotkey_string(VK_SNAPSHOT_U, false, false, false, false).as_deref(), Some("PrintScreen"));
        assert_eq!(capture_hotkey_string(VK_SNAPSHOT_U, true, true, false, false).as_deref(), Some("Ctrl+Alt+PrintScreen"));
        assert_eq!(capture_hotkey_string(0x7A, false, false, false, false).as_deref(), Some("F11"));
        assert_eq!(capture_hotkey_string(0x11, true, false, false, false), None);
        assert_eq!(capture_hotkey_string(0x09, true, false, false, false), None, "Tab is rejected");
        assert_eq!(capture_hotkey_string(0x2E, true, false, false, false).as_deref(), Some("Ctrl+Delete"));
        assert_eq!(capture_hotkey_string(0x2E, false, false, false, false), None, "plain Delete needs a modifier");
    }
}
