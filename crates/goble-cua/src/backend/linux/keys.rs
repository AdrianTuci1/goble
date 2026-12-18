//! Key name and character to X11 keysym mapping plus modifier handling.

use crate::error::{CuaError, CuaResult};

pub const SHIFT_MASK: u16 = 1 << 0;
pub const LOCK_MASK: u16 = 1 << 1;
pub const CONTROL_MASK: u16 = 1 << 2;
pub const MOD1_MASK: u16 = 1 << 3;
pub const MOD4_MASK: u16 = 1 << 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Modifier {
    pub keysym: u32,
    pub mask: u16,
    pub key_name: &'static str,
}

/// Map a DSH-style modifier name (`command`, `control`, `ctrl`, `option`,
/// `alt`, `shift`, `win`, `fn`) to an X11 modifier key and state mask.
pub fn modifier(name: &str) -> CuaResult<Modifier> {
    match name.trim().to_ascii_lowercase().as_str() {
        "shift" => Ok(Modifier {
            keysym: 0xffe1, // Shift_L
            mask: SHIFT_MASK,
            key_name: "Shift_L",
        }),
        "control" | "ctrl" => Ok(Modifier {
            keysym: 0xffe3, // Control_L
            mask: CONTROL_MASK,
            key_name: "Control_L",
        }),
        "option" | "alt" => Ok(Modifier {
            keysym: 0xffe9, // Alt_L
            mask: MOD1_MASK,
            key_name: "Alt_L",
        }),
        "command" | "cmd" | "win" | "super" | "meta" => Ok(Modifier {
            keysym: 0xffeb, // Super_L
            mask: MOD4_MASK,
            key_name: "Super_L",
        }),
        "fn" => Ok(Modifier {
            keysym: 0xffeb, // No dedicated fn key on X11; map to Super so the op is explicit.
            mask: MOD4_MASK,
            key_name: "Super_L",
        }),
        other => Err(CuaError::new(
            "INVALID_PARAMS",
            format!("Unsupported modifier {other:?} on Linux; use shift, control/ctrl, option/alt, command/win or fn"),
        )),
    }
}

/// Resolve a key name (DSH spelling) to an X11 keysym.
pub fn keysym_for_key(key: &str) -> CuaResult<u32> {
    if key.is_empty() {
        return Err(CuaError::new(
            "INVALID_PARAMS",
            "Key name must not be empty",
        ));
    }
    let trimmed = key.trim();
    // A single printable ASCII/Latin-1 character maps directly to its Unicode
    // keysym, matching X11's Latin-1 keysym range.
    let mut chars = trimmed.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        let code = ch as u32;
        if (0x20..=0x7e).contains(&code) || (0xa0..=0xff).contains(&code) {
            return Ok(code);
        }
    }
    let lower = trimmed.to_ascii_lowercase();
    let keysym = match lower.as_str() {
        "return" | "enter" => 0xff0d,
        "tab" => 0xff09,
        "escape" | "esc" => 0xff1b,
        "backspace" | "back_space" => 0xff08,
        "delete" | "del" => 0xffff,
        "space" | "spacebar" => 0x0020,
        "left" | "arrowleft" | "arrow_left" => 0xff51,
        "up" | "arrowup" | "arrow_up" => 0xff52,
        "right" | "arrowright" | "arrow_right" => 0xff53,
        "down" | "arrowdown" | "arrow_down" => 0xff54,
        "home" => 0xff50,
        "end" => 0xff57,
        "pageup" | "page_up" | "prior" => 0xff55,
        "pagedown" | "page_down" | "next" => 0xff56,
        "insert" | "ins" => 0xff63,
        "menu" | "contextmenu" | "context_menu" => 0xff67,
        "printscreen" | "print" => 0xff61,
        "pause" => 0xff13,
        "shift" | "shift_l" => 0xffe1,
        "shift_r" => 0xffe2,
        "control" | "ctrl" | "control_l" => 0xffe3,
        "control_r" => 0xffe4,
        "capslock" | "caps_lock" => 0xffe5,
        "alt" | "option" | "alt_l" => 0xffe9,
        "alt_r" | "option_r" => 0xffea,
        "super" | "super_l" | "command" | "cmd" | "win" | "meta" | "meta_l" => 0xffeb,
        "super_r" | "meta_r" => 0xffec,
        "numlock" | "num_lock" => 0xff7f,
        "scrolllock" | "scroll_lock" => 0xff14,
        "minus" | "hyphen" => 0x002d,
        "equal" | "equals" => 0x003d,
        "comma" => 0x002c,
        "period" | "dot" => 0x002e,
        "slash" => 0x002f,
        "backslash" => 0x005c,
        "semicolon" => 0x003b,
        "apostrophe" | "quote" => 0x0027,
        "grave" | "backtick" => 0x0060,
        "bracketleft" | "left_bracket" => 0x005b,
        "bracketright" | "right_bracket" => 0x005d,
        "plus" => 0x002b,
        "underscore" => 0x005f,
        "kp_0" => 0xffb0,
        "kp_1" => 0xffb1,
        "kp_2" => 0xffb2,
        "kp_3" => 0xffb3,
        "kp_4" => 0xffb4,
        "kp_5" => 0xffb5,
        "kp_6" => 0xffb6,
        "kp_7" => 0xffb7,
        "kp_8" => 0xffb8,
        "kp_9" => 0xffb9,
        "kp_enter" => 0xff8d,
        "kp_add" => 0xffab,
        "kp_subtract" => 0xffad,
        "kp_multiply" => 0xffaa,
        "kp_divide" => 0xffaf,
        "kp_decimal" => 0xffae,
        "f1" => 0xffbe,
        "f2" => 0xffbf,
        "f3" => 0xffc0,
        "f4" => 0xffc1,
        "f5" => 0xffc2,
        "f6" => 0xffc3,
        "f7" => 0xffc4,
        "f8" => 0xffc5,
        "f9" => 0xffc6,
        "f10" => 0xffc7,
        "f11" => 0xffc8,
        "f12" => 0xffc9,
        "f13" => 0xffca,
        "f14" => 0xffcb,
        "f15" => 0xffcc,
        "f16" => 0xffcd,
        "f17" => 0xffce,
        "f18" => 0xffcf,
        "f19" => 0xffd0,
        "f20" => 0xffd1,
        other => {
            return Err(CuaError::new(
                "INVALID_PARAMS",
                format!("Unsupported key name {other:?} on Linux"),
            ))
        }
    };
    Ok(keysym)
}
