// input/parser.rs
//! Input parsing traits and default implementations.
//!
//! Provides flexible parsing of string inputs into keys, mouse buttons, and combos.

use std::collections::HashMap;

use super::{Input, InputCombo, Key, ModifierSet, MouseButton, ScrollDirection};

/// Error type for input parsing failures.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ParseError {
    #[error("unknown key: {0}")]
    UnknownKey(String),
    #[error("unknown mouse button: {0}")]
    UnknownMouseButton(String),
    #[error("unknown modifier: {0}")]
    UnknownModifier(String),
    #[error("unknown input: {0}")]
    UnknownInput(String),
    #[error("empty input")]
    EmptyInput,
    #[error("invalid combo format: {0}")]
    InvalidFormat(String),
}

/// Parsed modifier with left/right information.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParsedModifier {
    /// Generic modifier (executor decides left/right, defaults to left)
    Generic(super::Modifier),
    /// Specific modifier key (LCtrl, RShift, etc.)
    Specific(Key),
}

impl ParsedModifier {
    /// Add this modifier to a ModifierSet.
    pub fn add_to(&self, set: &mut ModifierSet) {
        match self {
            ParsedModifier::Generic(m) => set.add(*m),
            ParsedModifier::Specific(k) => set.add_key(*k),
        }
    }
}

/// Trait for parsing string inputs into key/mouse/scroll types.
///
/// Implement this trait to customize how input strings are parsed.
pub trait InputParser: Send + Sync {
    /// Parse a string into a Key.
    fn parse_key(&self, input: &str) -> Result<Key, ParseError>;

    /// Parse a string into a MouseButton.
    fn parse_mouse_button(&self, input: &str) -> Result<MouseButton, ParseError>;

    /// Parse a string into a ScrollDirection.
    fn parse_scroll(&self, input: &str) -> Result<ScrollDirection, ParseError>;

    /// Parse a string into a modifier (with left/right info).
    fn parse_modifier(&self, input: &str) -> Result<ParsedModifier, ParseError>;

    /// Get the separator used between modifiers and the main input.
    fn separator(&self) -> &str {
        "+"
    }

    /// Parse a string into an Input (key, mouse, or scroll).
    /// Default implementation tries each type in order.
    fn parse_input(&self, input: &str) -> Result<Input, ParseError> {
        if let Ok(key) = self.parse_key(input) {
            return Ok(Input::Key(key));
        }
        if let Ok(mouse) = self.parse_mouse_button(input) {
            return Ok(Input::Mouse(mouse));
        }
        if let Ok(scroll) = self.parse_scroll(input) {
            return Ok(Input::Scroll(scroll));
        }
        Err(ParseError::UnknownInput(input.to_string()))
    }

    /// Parse a combo string like "Ctrl+Shift+A" or "LCtrl+RShift+A" into an InputCombo.
    /// Uses the separator from `separator()` method.
    fn parse_combo(&self, input: &str) -> Result<InputCombo, ParseError> {
        let input = input.trim();
        if input.is_empty() {
            return Err(ParseError::EmptyInput);
        }

        let sep = self.separator();
        let parts: Vec<&str> = input.split(sep).map(|s| s.trim()).collect();
        if parts.is_empty() {
            return Err(ParseError::EmptyInput);
        }

        // Special case: single part - try as main input first (allows standalone modifier keys)
        if parts.len() == 1 {
            if let Ok(inp) = self.parse_input(parts[0]) {
                return Ok(InputCombo::new(inp));
            }
            return Err(ParseError::UnknownInput(parts[0].to_string()));
        }

        // Multiple parts: last part is main input, rest are modifiers
        let mut modifiers = ModifierSet::new();
        let mut main_input: Option<Input> = None;

        for (i, part) in parts.iter().enumerate() {
            let is_last = i == parts.len() - 1;

            if is_last {
                // Last part must be the main input
                if let Ok(inp) = self.parse_input(part) {
                    main_input = Some(inp);
                } else {
                    return Err(ParseError::UnknownInput(part.to_string()));
                }
            } else {
                // Non-last parts should be modifiers
                if let Ok(modifier) = self.parse_modifier(part) {
                    modifier.add_to(&mut modifiers);
                } else {
                    return Err(ParseError::UnknownModifier(part.to_string()));
                }
            }
        }

        match main_input {
            Some(input) => Ok(InputCombo::with_modifiers(input, modifiers)),
            None => Err(ParseError::InvalidFormat(
                "no main input found in combo".to_string(),
            )),
        }
    }
}

/// Default input parser with common key/button names.
///
/// Supports standard names like:
/// - Keys: "A"-"Z", "0"-"9", "F1"-"F24", "Enter", "Space", etc.
/// - Modifiers (generic): "Ctrl", "Control", "Alt", "Shift", "Meta", "Win", "Cmd"
/// - Modifiers (specific): "LCtrl", "RCtrl", "LAlt", "RAlt", "LShift", "RShift", "LWin", "RWin"
/// - Mouse: "LeftClick", "RightClick", "MiddleClick", "Mouse4", "Mouse5"
/// - Scroll: "ScrollUp", "ScrollDown", "ScrollLeft", "ScrollRight"
#[derive(Debug, Clone)]
pub struct DefaultInputParser {
    key_map: HashMap<String, Key>,
    modifier_map: HashMap<String, ParsedModifier>,
    mouse_map: HashMap<String, MouseButton>,
    scroll_map: HashMap<String, ScrollDirection>,
    case_sensitive: bool,
    separator: String,
}

impl Default for DefaultInputParser {
    fn default() -> Self {
        Self::new()
    }
}

impl DefaultInputParser {
    /// Create a new default parser with standard mappings.
    pub fn new() -> Self {
        Self {
            key_map: Self::default_key_map(),
            modifier_map: Self::default_modifier_map(),
            mouse_map: Self::default_mouse_map(),
            scroll_map: Self::default_scroll_map(),
            case_sensitive: false,
            separator: "+".to_string(),
        }
    }

    /// Create a case-sensitive parser.
    pub fn case_sensitive(mut self) -> Self {
        self.case_sensitive = true;
        self
    }

    /// Set a custom separator for parsing combos.
    pub fn with_separator(mut self, separator: impl Into<String>) -> Self {
        self.separator = separator.into();
        self
    }

    /// Get the current separator.
    pub fn separator(&self) -> &str {
        &self.separator
    }

    /// Add a custom key mapping.
    pub fn add_key_alias(&mut self, alias: impl Into<String>, key: Key) {
        let alias = alias.into();
        let alias = if self.case_sensitive {
            alias
        } else {
            alias.to_lowercase()
        };
        self.key_map.insert(alias, key);
    }

    /// Add a custom modifier mapping.
    pub fn add_modifier_alias(&mut self, alias: impl Into<String>, modifier: ParsedModifier) {
        let alias = alias.into();
        let alias = if self.case_sensitive {
            alias
        } else {
            alias.to_lowercase()
        };
        self.modifier_map.insert(alias, modifier);
    }

    /// Add a custom mouse button mapping.
    pub fn add_mouse_alias(&mut self, alias: impl Into<String>, button: MouseButton) {
        let alias = alias.into();
        let alias = if self.case_sensitive {
            alias
        } else {
            alias.to_lowercase()
        };
        self.mouse_map.insert(alias, button);
    }

    fn normalize(&self, s: &str) -> String {
        if self.case_sensitive {
            s.to_string()
        } else {
            s.to_lowercase()
        }
    }

    fn default_key_map() -> HashMap<String, Key> {
        let mut map = HashMap::new();

        // Letters (both cases handled by normalize)
        for (i, c) in ('a'..='z').enumerate() {
            let key = match i {
                0 => Key::A,
                1 => Key::B,
                2 => Key::C,
                3 => Key::D,
                4 => Key::E,
                5 => Key::F,
                6 => Key::G,
                7 => Key::H,
                8 => Key::I,
                9 => Key::J,
                10 => Key::K,
                11 => Key::L,
                12 => Key::M,
                13 => Key::N,
                14 => Key::O,
                15 => Key::P,
                16 => Key::Q,
                17 => Key::R,
                18 => Key::S,
                19 => Key::T,
                20 => Key::U,
                21 => Key::V,
                22 => Key::W,
                23 => Key::X,
                24 => Key::Y,
                25 => Key::Z,
                _ => unreachable!(),
            };
            map.insert(c.to_string(), key);
        }

        // Numbers
        for (i, n) in ('0'..='9').enumerate() {
            let key = match i {
                0 => Key::Num0,
                1 => Key::Num1,
                2 => Key::Num2,
                3 => Key::Num3,
                4 => Key::Num4,
                5 => Key::Num5,
                6 => Key::Num6,
                7 => Key::Num7,
                8 => Key::Num8,
                9 => Key::Num9,
                _ => unreachable!(),
            };
            map.insert(n.to_string(), key);
        }

        // Function keys
        map.insert("f1".into(), Key::F1);
        map.insert("f2".into(), Key::F2);
        map.insert("f3".into(), Key::F3);
        map.insert("f4".into(), Key::F4);
        map.insert("f5".into(), Key::F5);
        map.insert("f6".into(), Key::F6);
        map.insert("f7".into(), Key::F7);
        map.insert("f8".into(), Key::F8);
        map.insert("f9".into(), Key::F9);
        map.insert("f10".into(), Key::F10);
        map.insert("f11".into(), Key::F11);
        map.insert("f12".into(), Key::F12);
        map.insert("f13".into(), Key::F13);
        map.insert("f14".into(), Key::F14);
        map.insert("f15".into(), Key::F15);
        map.insert("f16".into(), Key::F16);
        map.insert("f17".into(), Key::F17);
        map.insert("f18".into(), Key::F18);
        map.insert("f19".into(), Key::F19);
        map.insert("f20".into(), Key::F20);
        map.insert("f21".into(), Key::F21);
        map.insert("f22".into(), Key::F22);
        map.insert("f23".into(), Key::F23);
        map.insert("f24".into(), Key::F24);

        // Navigation
        map.insert("up".into(), Key::Up);
        map.insert("down".into(), Key::Down);
        map.insert("left".into(), Key::Left);
        map.insert("right".into(), Key::Right);
        map.insert("home".into(), Key::Home);
        map.insert("end".into(), Key::End);
        map.insert("pageup".into(), Key::PageUp);
        map.insert("pagedown".into(), Key::PageDown);
        map.insert("pgup".into(), Key::PageUp);
        map.insert("pgdn".into(), Key::PageDown);

        // Editing keys
        map.insert("backspace".into(), Key::Backspace);
        map.insert("delete".into(), Key::Delete);
        map.insert("del".into(), Key::Delete);
        map.insert("insert".into(), Key::Insert);
        map.insert("ins".into(), Key::Insert);
        map.insert("enter".into(), Key::Enter);
        map.insert("return".into(), Key::Enter);
        map.insert("tab".into(), Key::Tab);
        map.insert("space".into(), Key::Space);
        map.insert("escape".into(), Key::Escape);
        map.insert("esc".into(), Key::Escape);

        // Punctuation
        map.insert("-".into(), Key::Minus);
        map.insert("minus".into(), Key::Minus);
        map.insert("=".into(), Key::Equals);
        map.insert("equals".into(), Key::Equals);
        map.insert("[".into(), Key::LeftBracket);
        map.insert("]".into(), Key::RightBracket);
        map.insert("\\".into(), Key::Backslash);
        map.insert(";".into(), Key::Semicolon);
        map.insert("'".into(), Key::Quote);
        map.insert("`".into(), Key::Grave);
        map.insert(",".into(), Key::Comma);
        map.insert(".".into(), Key::Period);
        map.insert("/".into(), Key::Slash);

        // Numpad
        map.insert("numpad0".into(), Key::Numpad0);
        map.insert("numpad1".into(), Key::Numpad1);
        map.insert("numpad2".into(), Key::Numpad2);
        map.insert("numpad3".into(), Key::Numpad3);
        map.insert("numpad4".into(), Key::Numpad4);
        map.insert("numpad5".into(), Key::Numpad5);
        map.insert("numpad6".into(), Key::Numpad6);
        map.insert("numpad7".into(), Key::Numpad7);
        map.insert("numpad8".into(), Key::Numpad8);
        map.insert("numpad9".into(), Key::Numpad9);
        map.insert("numpadadd".into(), Key::NumpadAdd);
        map.insert("numpadsubtract".into(), Key::NumpadSubtract);
        map.insert("numpadmultiply".into(), Key::NumpadMultiply);
        map.insert("numpaddivide".into(), Key::NumpadDivide);
        map.insert("numpadenter".into(), Key::NumpadEnter);
        map.insert("numpaddecimal".into(), Key::NumpadDecimal);
        map.insert("numlock".into(), Key::NumLock);

        // Modifier keys as standalone keys
        map.insert("lctrl".into(), Key::LCtrl);
        map.insert("rctrl".into(), Key::RCtrl);
        map.insert("lalt".into(), Key::LAlt);
        map.insert("ralt".into(), Key::RAlt);
        map.insert("lshift".into(), Key::LShift);
        map.insert("rshift".into(), Key::RShift);
        map.insert("lmeta".into(), Key::LMeta);
        map.insert("rmeta".into(), Key::RMeta);
        map.insert("lwin".into(), Key::LMeta);
        map.insert("rwin".into(), Key::RMeta);
        map.insert("lcmd".into(), Key::LMeta);
        map.insert("rcmd".into(), Key::RMeta);
        map.insert("lsuper".into(), Key::LMeta);
        map.insert("rsuper".into(), Key::RMeta);
        map.insert("leftctrl".into(), Key::LCtrl);
        map.insert("rightctrl".into(), Key::RCtrl);
        map.insert("leftalt".into(), Key::LAlt);
        map.insert("rightalt".into(), Key::RAlt);
        map.insert("leftshift".into(), Key::LShift);
        map.insert("rightshift".into(), Key::RShift);

        // Lock keys
        map.insert("capslock".into(), Key::CapsLock);
        map.insert("scrolllock".into(), Key::ScrollLock);

        // System keys
        map.insert("printscreen".into(), Key::PrintScreen);
        map.insert("print".into(), Key::PrintScreen);
        map.insert("prtsc".into(), Key::PrintScreen);
        map.insert("pause".into(), Key::Pause);

        // Media keys
        map.insert("playpause".into(), Key::MediaPlayPause);
        map.insert("mediaplaypause".into(), Key::MediaPlayPause);
        map.insert("mediastop".into(), Key::MediaStop);
        map.insert("stop".into(), Key::MediaStop);
        map.insert("medianext".into(), Key::MediaNext);
        map.insert("nexttrack".into(), Key::MediaNext);
        map.insert("mediaprev".into(), Key::MediaPrev);
        map.insert("prevtrack".into(), Key::MediaPrev);
        map.insert("volumeup".into(), Key::VolumeUp);
        map.insert("volumedown".into(), Key::VolumeDown);
        map.insert("volumemute".into(), Key::VolumeMute);
        map.insert("mute".into(), Key::VolumeMute);

        // Browser keys
        map.insert("browserback".into(), Key::BrowserBack);
        map.insert("browserforward".into(), Key::BrowserForward);
        map.insert("browserrefresh".into(), Key::BrowserRefresh);
        map.insert("browserhome".into(), Key::BrowserHome);

        // Misc
        map.insert("contextmenu".into(), Key::ContextMenu);
        map.insert("menu".into(), Key::ContextMenu);
        map.insert("sleep".into(), Key::Sleep);
        map.insert("wake".into(), Key::Wake);

        map
    }

    fn default_modifier_map() -> HashMap<String, ParsedModifier> {
        use super::Modifier;
        let mut map = HashMap::new();

        // Generic modifiers (left variant used by default during execution)
        map.insert("ctrl".into(), ParsedModifier::Generic(Modifier::Ctrl));
        map.insert("control".into(), ParsedModifier::Generic(Modifier::Ctrl));
        map.insert("alt".into(), ParsedModifier::Generic(Modifier::Alt));
        map.insert("option".into(), ParsedModifier::Generic(Modifier::Alt)); // macOS
        map.insert("shift".into(), ParsedModifier::Generic(Modifier::Shift));
        map.insert("meta".into(), ParsedModifier::Generic(Modifier::Meta));
        map.insert("win".into(), ParsedModifier::Generic(Modifier::Meta));
        map.insert("windows".into(), ParsedModifier::Generic(Modifier::Meta));
        map.insert("cmd".into(), ParsedModifier::Generic(Modifier::Meta));
        map.insert("command".into(), ParsedModifier::Generic(Modifier::Meta));
        map.insert("super".into(), ParsedModifier::Generic(Modifier::Meta));

        // Specific left/right modifiers
        map.insert("lctrl".into(), ParsedModifier::Specific(Key::LCtrl));
        map.insert("rctrl".into(), ParsedModifier::Specific(Key::RCtrl));
        map.insert("leftctrl".into(), ParsedModifier::Specific(Key::LCtrl));
        map.insert("rightctrl".into(), ParsedModifier::Specific(Key::RCtrl));
        map.insert("lcontrol".into(), ParsedModifier::Specific(Key::LCtrl));
        map.insert("rcontrol".into(), ParsedModifier::Specific(Key::RCtrl));

        map.insert("lalt".into(), ParsedModifier::Specific(Key::LAlt));
        map.insert("ralt".into(), ParsedModifier::Specific(Key::RAlt));
        map.insert("leftalt".into(), ParsedModifier::Specific(Key::LAlt));
        map.insert("rightalt".into(), ParsedModifier::Specific(Key::RAlt));
        map.insert("loption".into(), ParsedModifier::Specific(Key::LAlt));
        map.insert("roption".into(), ParsedModifier::Specific(Key::RAlt));

        map.insert("lshift".into(), ParsedModifier::Specific(Key::LShift));
        map.insert("rshift".into(), ParsedModifier::Specific(Key::RShift));
        map.insert("leftshift".into(), ParsedModifier::Specific(Key::LShift));
        map.insert("rightshift".into(), ParsedModifier::Specific(Key::RShift));

        map.insert("lmeta".into(), ParsedModifier::Specific(Key::LMeta));
        map.insert("rmeta".into(), ParsedModifier::Specific(Key::RMeta));
        map.insert("lwin".into(), ParsedModifier::Specific(Key::LMeta));
        map.insert("rwin".into(), ParsedModifier::Specific(Key::RMeta));
        map.insert("leftwin".into(), ParsedModifier::Specific(Key::LMeta));
        map.insert("rightwin".into(), ParsedModifier::Specific(Key::RMeta));
        map.insert("lcmd".into(), ParsedModifier::Specific(Key::LMeta));
        map.insert("rcmd".into(), ParsedModifier::Specific(Key::RMeta));
        map.insert("lsuper".into(), ParsedModifier::Specific(Key::LMeta));
        map.insert("rsuper".into(), ParsedModifier::Specific(Key::RMeta));

        map
    }

    fn default_mouse_map() -> HashMap<String, MouseButton> {
        let mut map = HashMap::new();

        map.insert("leftclick".into(), MouseButton::Left);
        map.insert("left".into(), MouseButton::Left);
        map.insert("lmb".into(), MouseButton::Left);
        map.insert("mouse1".into(), MouseButton::Left);

        map.insert("rightclick".into(), MouseButton::Right);
        map.insert("right".into(), MouseButton::Right);
        map.insert("rmb".into(), MouseButton::Right);
        map.insert("mouse2".into(), MouseButton::Right);

        map.insert("middleclick".into(), MouseButton::Middle);
        map.insert("middle".into(), MouseButton::Middle);
        map.insert("mmb".into(), MouseButton::Middle);
        map.insert("mouse3".into(), MouseButton::Middle);

        map.insert("mouse4".into(), MouseButton::X1);
        map.insert("x1".into(), MouseButton::X1);
        map.insert("back".into(), MouseButton::X1);

        map.insert("mouse5".into(), MouseButton::X2);
        map.insert("x2".into(), MouseButton::X2);
        map.insert("forward".into(), MouseButton::X2);

        map
    }

    fn default_scroll_map() -> HashMap<String, ScrollDirection> {
        let mut map = HashMap::new();

        map.insert("scrollup".into(), ScrollDirection::Up);
        map.insert("wheelup".into(), ScrollDirection::Up);
        map.insert("scrolldown".into(), ScrollDirection::Down);
        map.insert("wheeldown".into(), ScrollDirection::Down);
        map.insert("scrollleft".into(), ScrollDirection::Left);
        map.insert("wheelleft".into(), ScrollDirection::Left);
        map.insert("scrollright".into(), ScrollDirection::Right);
        map.insert("wheelright".into(), ScrollDirection::Right);

        map
    }
}

impl InputParser for DefaultInputParser {
    fn parse_key(&self, input: &str) -> Result<Key, ParseError> {
        let normalized = self.normalize(input);
        self.key_map
            .get(&normalized)
            .copied()
            .ok_or_else(|| ParseError::UnknownKey(input.to_string()))
    }

    fn parse_mouse_button(&self, input: &str) -> Result<MouseButton, ParseError> {
        let normalized = self.normalize(input);
        self.mouse_map
            .get(&normalized)
            .copied()
            .ok_or_else(|| ParseError::UnknownMouseButton(input.to_string()))
    }

    fn parse_scroll(&self, input: &str) -> Result<ScrollDirection, ParseError> {
        let normalized = self.normalize(input);
        self.scroll_map
            .get(&normalized)
            .copied()
            .ok_or_else(|| ParseError::UnknownInput(input.to_string()))
    }

    fn parse_modifier(&self, input: &str) -> Result<ParsedModifier, ParseError> {
        let normalized = self.normalize(input);
        self.modifier_map
            .get(&normalized)
            .copied()
            .ok_or_else(|| ParseError::UnknownModifier(input.to_string()))
    }

    fn separator(&self) -> &str {
        &self.separator
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Modifier;

    #[test]
    fn test_parse_simple_key() {
        let parser = DefaultInputParser::new();

        assert_eq!(parser.parse_key("A").unwrap(), Key::A);
        assert_eq!(parser.parse_key("a").unwrap(), Key::A);
        assert_eq!(parser.parse_key("Enter").unwrap(), Key::Enter);
        assert_eq!(parser.parse_key("F1").unwrap(), Key::F1);
    }

    #[test]
    fn test_parse_modifier_keys() {
        let parser = DefaultInputParser::new();

        // Parse as key (for standalone modifier press)
        assert_eq!(parser.parse_key("LShift").unwrap(), Key::LShift);
        assert_eq!(parser.parse_key("RCtrl").unwrap(), Key::RCtrl);
    }

    #[test]
    fn test_parse_modifier() {
        let parser = DefaultInputParser::new();

        // Generic
        assert!(matches!(
            parser.parse_modifier("Ctrl").unwrap(),
            ParsedModifier::Generic(Modifier::Ctrl)
        ));

        // Specific
        assert!(matches!(
            parser.parse_modifier("LCtrl").unwrap(),
            ParsedModifier::Specific(Key::LCtrl)
        ));
        assert!(matches!(
            parser.parse_modifier("RShift").unwrap(),
            ParsedModifier::Specific(Key::RShift)
        ));
    }

    #[test]
    fn test_parse_combo() {
        let parser = DefaultInputParser::new();

        // Generic modifier combo
        let combo = parser.parse_combo("Ctrl+C").unwrap();
        assert!(combo.modifiers.contains(Modifier::Ctrl));
        assert!(matches!(combo.input, Input::Key(Key::C)));

        // Specific modifier combo
        let combo2 = parser.parse_combo("LCtrl+RShift+A").unwrap();
        assert!(combo2.modifiers.contains_left(Modifier::Ctrl));
        assert!(combo2.modifiers.contains_right(Modifier::Shift));
        assert!(matches!(combo2.input, Input::Key(Key::A)));

        // Just a key
        let combo3 = parser.parse_combo("F5").unwrap();
        assert!(combo3.modifiers.is_empty());
        assert!(matches!(combo3.input, Input::Key(Key::F5)));

        // Just a modifier key (standalone)
        let combo4 = parser.parse_combo("LShift").unwrap();
        assert!(combo4.modifiers.is_empty());
        assert!(matches!(combo4.input, Input::Key(Key::LShift)));
    }

    #[test]
    fn test_parse_mouse_combo() {
        let parser = DefaultInputParser::new();

        let combo = parser.parse_combo("Ctrl+LeftClick").unwrap();
        assert!(combo.modifiers.contains(Modifier::Ctrl));
        assert!(matches!(combo.input, Input::Mouse(MouseButton::Left)));
    }

    #[test]
    fn test_custom_separator() {
        let parser = DefaultInputParser::new().with_separator("-");

        // Should parse with dash separator
        let combo = parser.parse_combo("Ctrl-Shift-A").unwrap();
        assert!(combo.modifiers.contains(Modifier::Ctrl));
        assert!(combo.modifiers.contains(Modifier::Shift));
        assert!(matches!(combo.input, Input::Key(Key::A)));

        // Should NOT parse with plus separator anymore
        let combo2 = parser.parse_combo("Ctrl+C");
        assert!(combo2.is_err()); // "Ctrl+C" is not a valid key
    }

    #[test]
    fn test_separator_getter() {
        let parser = DefaultInputParser::new();
        assert_eq!(parser.separator(), "+");

        let parser2 = DefaultInputParser::new().with_separator("::");
        assert_eq!(parser2.separator(), "::");
    }
}
