//! Platform-aware keyboard shortcut labels.
//!
//! Goble uses Command on macOS and Control on Linux/Windows. The bindings
//! themselves accept either modifier at the event layer (see the root view's
//! `has_ctrl_cmd = ctrl || command`), but everything the UI *shows* — shortcut
//! help, the settings list, popup-menu hints, tab/sidebar chips and header
//! menus — has to spell the modifier the way the current platform's keyboard
//! does. The macOS glyph vocabulary (`⌘`, `⇧`, `⌥`, `⌃`, `↵`, `⌫`, `⇥`) is
//! kept as the canonical input; [`ShortcutPlatform`] maps it to the display
//! tokens for either platform.
//!
//! The platform is an explicit parameter rather than only a `cfg!` branch so
//! tests running on Linux can exercise both the macOS and the non-macOS path.

use crate::event::ModifiersState;

/// Which platform's shortcut vocabulary to render.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutPlatform {
    /// macOS: Command uses `⌘`, and the other modifiers use their glyphs.
    MacOs,
    /// Linux/Windows: the primary chord modifier is `Ctrl`, other modifiers
    /// are spelled out as words.
    Other,
}

impl ShortcutPlatform {
    /// The platform this binary was built for.
    pub const CURRENT: Self = if cfg!(target_os = "macos") {
        Self::MacOs
    } else {
        Self::Other
    };

    pub const fn is_mac(self) -> bool {
        matches!(self, Self::MacOs)
    }

    /// The primary chord modifier as a standalone key cap: `⌘` on macOS,
    /// `Ctrl` elsewhere.
    pub const fn command_key(self) -> &'static str {
        match self {
            Self::MacOs => "⌘",
            Self::Other => "Ctrl",
        }
    }

    /// The primary chord modifier as a hint prefix: `⌘` on macOS, `Ctrl+`
    /// elsewhere.
    pub const fn command_prefix(self) -> &'static str {
        match self {
            Self::MacOs => "⌘",
            Self::Other => "Ctrl+",
        }
    }

    /// The primary chord modifier as a word: `Cmd` on macOS, `Ctrl` elsewhere.
    pub const fn command_word(self) -> &'static str {
        match self {
            Self::MacOs => "Cmd",
            Self::Other => "Ctrl",
        }
    }

    /// The shift modifier as a hint prefix: `⇧` on macOS, `Shift+` elsewhere.
    pub const fn shift_prefix(self) -> &'static str {
        match self {
            Self::MacOs => "⇧",
            Self::Other => "Shift+",
        }
    }

    /// One canonical key token displayed on this platform.
    ///
    /// The canonical tokens are the macOS glyphs and names used across the
    /// bindings (`⌘`, `⇧`, `⌥`, `⌃`, `↵`, `⌫`, `⇥`, letters, digits, `Space`,
    /// `Enter`, `Esc`, `F11`, punctuation). macOS returns them unchanged; the
    /// other platforms map the glyph vocabulary to the words their keyboards
    /// print.
    pub fn key(self, key: &str) -> String {
        if self.is_mac() {
            return key.to_string();
        }
        match key {
            "⌘" | "⌃" => "Ctrl".to_string(),
            "⇧" => "Shift".to_string(),
            "⌥" => "Alt".to_string(),
            "↵" | "⏎" => "Enter".to_string(),
            "⌫" => "Backspace".to_string(),
            "⇥" => "Tab".to_string(),
            other => other.to_string(),
        }
    }

    /// Display keys, one per key cap.
    pub fn keys(self, canonical: &[&str]) -> Vec<String> {
        canonical.iter().map(|key| self.key(key)).collect()
    }

    /// A single-string chord hint, as popup menus and secondary labels draw
    /// it: `⌘ ⇧ D` on macOS, `Ctrl+Shift+D` elsewhere.
    pub fn chord(self, canonical: &[&str]) -> String {
        if self.is_mac() {
            canonical.join(" ")
        } else {
            self.keys(canonical).join("+")
        }
    }

    /// The compact chord a tab / sidebar chip draws while the modifier is
    /// held: `⌘⇧1` on macOS, `Ctrl+Shift+1` elsewhere.
    pub fn compact_chord(self, canonical: &[&str]) -> String {
        if self.is_mac() {
            canonical.concat()
        } else {
            self.keys(canonical).join("+")
        }
    }

    /// The key chips a settings row draws: `⌘ + ⇧ + E` on macOS,
    /// `Ctrl + Shift + E` elsewhere.
    pub fn chips(self, canonical: &[&str]) -> String {
        self.keys(canonical).join(" + ")
    }

    /// The modifier cap list the Settings → Shortcuts recorder stores for a
    /// captured key event, in the platform's own vocabulary.
    pub fn modifier_keys(self, modifiers: &ModifiersState) -> Vec<String> {
        let mut keys = Vec::new();
        if self.is_mac() {
            if modifiers.command {
                keys.push("⌘".to_string());
            }
            if modifiers.ctrl {
                keys.push("⌃".to_string());
            }
            if modifiers.alt {
                keys.push("⌥".to_string());
            }
            if modifiers.shift {
                keys.push("⇧".to_string());
            }
        } else {
            // Both the Super/Windows key and Control are the chord modifier on
            // Linux/Windows; the label of the platform's chord modifier is Ctrl.
            if modifiers.command || modifiers.ctrl {
                keys.push("Ctrl".to_string());
            }
            if modifiers.alt {
                keys.push("Alt".to_string());
            }
            if modifiers.shift {
                keys.push("Shift".to_string());
            }
        }
        keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_glyph_is_command_on_macos_and_ctrl_elsewhere() {
        assert_eq!(ShortcutPlatform::MacOs.command_key(), "⌘");
        assert_eq!(ShortcutPlatform::Other.command_key(), "Ctrl");
        assert_eq!(ShortcutPlatform::MacOs.command_prefix(), "⌘");
        assert_eq!(ShortcutPlatform::Other.command_prefix(), "Ctrl+");
        assert_eq!(ShortcutPlatform::MacOs.command_word(), "Cmd");
        assert_eq!(ShortcutPlatform::Other.command_word(), "Ctrl");
        assert_eq!(ShortcutPlatform::MacOs.shift_prefix(), "⇧");
        assert_eq!(ShortcutPlatform::Other.shift_prefix(), "Shift+");
    }

    #[test]
    fn key_caps_map_the_macos_vocabulary_to_words_off_macos() {
        let canonical = ["⌘", "⇧", "D"];
        assert_eq!(
            ShortcutPlatform::MacOs.keys(&canonical),
            vec!["⌘", "⇧", "D"]
        );
        assert_eq!(
            ShortcutPlatform::Other.keys(&canonical),
            ["Ctrl", "Shift", "D"]
        );
        assert_eq!(ShortcutPlatform::MacOs.keys(&["⌃", "⇥"]), ["⌃", "⇥"]);
        assert_eq!(ShortcutPlatform::Other.keys(&["⌃", "⇥"]), ["Ctrl", "Tab"]);
        assert_eq!(ShortcutPlatform::MacOs.keys(&["↵"]), ["↵"]);
        assert_eq!(ShortcutPlatform::Other.keys(&["↵"]), ["Enter"]);
        assert_eq!(
            ShortcutPlatform::MacOs.keys(&["⌘", "⌥", "↵"]),
            ["⌘", "⌥", "↵"]
        );
        assert_eq!(
            ShortcutPlatform::Other.keys(&["⌘", "⌥", "↵"]),
            ["Ctrl", "Alt", "Enter"]
        );
    }

    #[test]
    fn chords_and_chips_spell_the_modifier_per_platform() {
        assert_eq!(ShortcutPlatform::MacOs.chord(&["⌘", "⇧", "D"]), "⌘ ⇧ D");
        assert_eq!(
            ShortcutPlatform::Other.chord(&["⌘", "⇧", "D"]),
            "Ctrl+Shift+D"
        );
        assert_eq!(ShortcutPlatform::MacOs.chord(&["⌘", "Space"]), "⌘ Space");
        assert_eq!(ShortcutPlatform::Other.chord(&["⌘", "Space"]), "Ctrl+Space");
        assert_eq!(
            ShortcutPlatform::MacOs.compact_chord(&["⌘", "⇧", "1"]),
            "⌘⇧1"
        );
        assert_eq!(
            ShortcutPlatform::Other.compact_chord(&["⌘", "⇧", "1"]),
            "Ctrl+Shift+1"
        );
        assert_eq!(ShortcutPlatform::MacOs.chips(&["⌘", "⇧", "E"]), "⌘ + ⇧ + E");
        assert_eq!(
            ShortcutPlatform::Other.chips(&["⌘", "⇧", "E"]),
            "Ctrl + Shift + E"
        );
    }

    #[test]
    fn recorder_modifier_keys_are_platform_specific() {
        let command_shift = ModifiersState {
            command: true,
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            ShortcutPlatform::MacOs.modifier_keys(&command_shift),
            vec!["⌘", "⇧"]
        );
        assert_eq!(
            ShortcutPlatform::Other.modifier_keys(&command_shift),
            vec!["Ctrl", "Shift"]
        );
        let ctrl_alt = ModifiersState {
            ctrl: true,
            alt: true,
            ..Default::default()
        };
        assert_eq!(ShortcutPlatform::MacOs.modifier_keys(&ctrl_alt), ["⌃", "⌥"]);
        assert_eq!(
            ShortcutPlatform::Other.modifier_keys(&ctrl_alt),
            ["Ctrl", "Alt"]
        );
    }

    #[test]
    fn current_platform_matches_the_build_target() {
        if cfg!(target_os = "macos") {
            assert_eq!(ShortcutPlatform::CURRENT, ShortcutPlatform::MacOs);
        } else {
            assert_eq!(ShortcutPlatform::CURRENT, ShortcutPlatform::Other);
        }
    }
}
