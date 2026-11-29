// input/parser.rs
//! Input parsing traits and default implementations.

use std::collections::HashMap;

use super::combo::{Action, InputCombo, MouseButton, ScrollDirection};
use super::key::Key;
use super::modifiers::Modifiers;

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

/// Trait for parsing string inputs into combo types.
pub trait InputParser: Send + Sync {
    fn parse_key(&self, input: &str) -> Result<Key, ParseError>;
    fn parse_mouse_button(&self, input: &str) -> Result<MouseButton, ParseError>;
    fn parse_scroll(&self, input: &str) -> Result<ScrollDirection, ParseError>;
    /// Returns the `Modifiers` bits for a modifier token (e.g. "ctrl" → CONTROL_LEFT).
    fn parse_modifier(&self, input: &str) -> Result<Modifiers, ParseError>;

    fn separator(&self) -> &str {
        "+"
    }

    fn parse_action(&self, input: &str) -> Result<Action, ParseError> {
        if let Ok(key) = self.parse_key(input) {
            return Ok(Action::Key(key));
        }
        if let Ok(mouse) = self.parse_mouse_button(input) {
            return Ok(Action::Mouse(mouse));
        }
        if let Ok(scroll) = self.parse_scroll(input) {
            return Ok(Action::Scroll(scroll, 1));
        }
        Err(ParseError::UnknownInput(input.to_string()))
    }

    /// Parse a combo string like `"Ctrl+C"` or `"ControlLeft+ShiftLeft+KeyA"`.
    fn parse_combo(&self, input: &str) -> Result<InputCombo, ParseError> {
        let input = input.trim();
        if input.is_empty() {
            return Err(ParseError::EmptyInput);
        }

        let sep = self.separator();
        let parts: Vec<&str> = input.split(sep).map(str::trim).collect();

        if parts.len() == 1 {
            let action = self
                .parse_action(parts[0])
                .map_err(|_| ParseError::UnknownInput(parts[0].to_string()))?;
            return Ok(InputCombo {
                action,
                modifiers: Modifiers::empty(),
                hold: None,
            });
        }

        // All but the last token are modifiers; the last is the action.
        let mut modifiers = Modifiers::empty();
        for &part in &parts[..parts.len() - 1] {
            match self.parse_modifier(part) {
                Ok(bits) => modifiers |= bits,
                Err(_) => return Err(ParseError::UnknownModifier(part.to_string())),
            }
        }

        let last = parts[parts.len() - 1];
        let action = self
            .parse_action(last)
            .map_err(|_| ParseError::UnknownInput(last.to_string()))?;

        Ok(InputCombo {
            action,
            modifiers,
            hold: None,
        })
    }
}

// ─── DefaultInputParser ──────────────────────────────────────────────────────

/// Default parser with comprehensive key/modifier/mouse/scroll name mappings.
#[derive(Debug, Clone)]
pub struct DefaultInputParser {
    key_map: HashMap<String, Key>,
    modifier_map: HashMap<String, Modifiers>,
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

    pub fn case_sensitive(mut self) -> Self {
        self.case_sensitive = true;
        self
    }

    pub fn with_separator(mut self, separator: impl Into<String>) -> Self {
        self.separator = separator.into();
        self
    }

    pub fn add_key_alias(&mut self, alias: impl Into<String>, key: Key) {
        let alias = self.normalize_owned(alias.into());
        self.key_map.insert(alias, key);
    }

    pub fn add_modifier_alias(&mut self, alias: impl Into<String>, bits: Modifiers) {
        let alias = self.normalize_owned(alias.into());
        self.modifier_map.insert(alias, bits);
    }

    pub fn add_mouse_alias(&mut self, alias: impl Into<String>, button: MouseButton) {
        let alias = self.normalize_owned(alias.into());
        self.mouse_map.insert(alias, button);
    }

    fn normalize<'a>(&self, s: &'a str) -> std::borrow::Cow<'a, str> {
        if self.case_sensitive {
            std::borrow::Cow::Borrowed(s)
        } else {
            std::borrow::Cow::Owned(s.to_lowercase())
        }
    }

    fn normalize_owned(&self, s: String) -> String {
        if self.case_sensitive {
            s
        } else {
            s.to_lowercase()
        }
    }

    fn default_key_map() -> HashMap<String, Key> {
        let mut m = HashMap::new();

        // ── Letters (W3C: KeyA–KeyZ) ──────────────────────────────────────────
        // Primary: "keya"–"keyz" (W3C canonical, lowercased).
        // Alias:   "a"–"z" (short form, backward-compatible).
        let letter_keys = [
            Key::KeyA,
            Key::KeyB,
            Key::KeyC,
            Key::KeyD,
            Key::KeyE,
            Key::KeyF,
            Key::KeyG,
            Key::KeyH,
            Key::KeyI,
            Key::KeyJ,
            Key::KeyK,
            Key::KeyL,
            Key::KeyM,
            Key::KeyN,
            Key::KeyO,
            Key::KeyP,
            Key::KeyQ,
            Key::KeyR,
            Key::KeyS,
            Key::KeyT,
            Key::KeyU,
            Key::KeyV,
            Key::KeyW,
            Key::KeyX,
            Key::KeyY,
            Key::KeyZ,
        ];
        for (i, &key) in letter_keys.iter().enumerate() {
            let c = (b'a' + i as u8) as char;
            m.insert(format!("key{c}"), key); // "keya"
            m.insert(c.to_string(), key); // "a" (alias)
        }

        // ── Digits (W3C: Digit0–Digit9) ───────────────────────────────────────
        // Primary: "digit0"–"digit9".  Alias: "0"–"9" and "num0"–"num9".
        let digit_keys = [
            Key::Digit0,
            Key::Digit1,
            Key::Digit2,
            Key::Digit3,
            Key::Digit4,
            Key::Digit5,
            Key::Digit6,
            Key::Digit7,
            Key::Digit8,
            Key::Digit9,
        ];
        for (i, &key) in digit_keys.iter().enumerate() {
            m.insert(format!("digit{i}"), key); // "digit0"
            m.insert(i.to_string(), key); // "0"     (alias)
            m.insert(format!("num{i}"), key); // "num0"  (alias)
        }

        // ── Function keys ─────────────────────────────────────────────────────
        let fn_keys = [
            Key::F1,
            Key::F2,
            Key::F3,
            Key::F4,
            Key::F5,
            Key::F6,
            Key::F7,
            Key::F8,
            Key::F9,
            Key::F10,
            Key::F11,
            Key::F12,
            Key::F13,
            Key::F14,
            Key::F15,
            Key::F16,
            Key::F17,
            Key::F18,
            Key::F19,
            Key::F20,
            Key::F21,
            Key::F22,
            Key::F23,
            Key::F24,
        ];
        for (i, &key) in fn_keys.iter().enumerate() {
            m.insert(format!("f{}", i + 1), key);
        }

        // ── Navigation ────────────────────────────────────────────────────────
        m.insert("arrowup".into(), Key::ArrowUp);
        m.insert("arrowdown".into(), Key::ArrowDown);
        m.insert("arrowleft".into(), Key::ArrowLeft);
        m.insert("arrowright".into(), Key::ArrowRight);
        // Backward-compatible aliases
        m.insert("up".into(), Key::ArrowUp);
        m.insert("down".into(), Key::ArrowDown);
        m.insert("left".into(), Key::ArrowLeft);
        m.insert("right".into(), Key::ArrowRight);
        m.insert("home".into(), Key::Home);
        m.insert("end".into(), Key::End);
        m.insert("pageup".into(), Key::PageUp);
        m.insert("pagedown".into(), Key::PageDown);
        m.insert("pgup".into(), Key::PageUp);
        m.insert("pgdn".into(), Key::PageDown);

        // ── Editing ───────────────────────────────────────────────────────────
        m.insert("backspace".into(), Key::Backspace);
        m.insert("delete".into(), Key::Delete);
        m.insert("del".into(), Key::Delete);
        m.insert("insert".into(), Key::Insert);
        m.insert("ins".into(), Key::Insert);
        m.insert("enter".into(), Key::Enter);
        m.insert("return".into(), Key::Enter);
        m.insert("tab".into(), Key::Tab);
        m.insert("space".into(), Key::Space);
        m.insert("escape".into(), Key::Escape);
        m.insert("esc".into(), Key::Escape);

        // ── Punctuation ───────────────────────────────────────────────────────
        m.insert("-".into(), Key::Minus);
        m.insert("minus".into(), Key::Minus);
        m.insert("=".into(), Key::Equal);
        m.insert("equal".into(), Key::Equal);
        m.insert("equals".into(), Key::Equal); // alias
        m.insert("[".into(), Key::BracketLeft);
        m.insert("bracketleft".into(), Key::BracketLeft);
        m.insert("]".into(), Key::BracketRight);
        m.insert("bracketright".into(), Key::BracketRight);
        m.insert("\\".into(), Key::Backslash);
        m.insert("backslash".into(), Key::Backslash);
        m.insert("intlbackslash".into(), Key::IntlBackslash);
        m.insert("isoextra".into(), Key::IntlBackslash); // alias
        m.insert("oem102".into(), Key::IntlBackslash); // alias
        m.insert("nonusbackslash".into(), Key::IntlBackslash); // alias
        m.insert(";".into(), Key::Semicolon);
        m.insert("semicolon".into(), Key::Semicolon);
        m.insert("'".into(), Key::Quote);
        m.insert("quote".into(), Key::Quote);
        m.insert("`".into(), Key::Backquote);
        m.insert("backquote".into(), Key::Backquote);
        m.insert("grave".into(), Key::Backquote); // alias
        m.insert(",".into(), Key::Comma);
        m.insert("comma".into(), Key::Comma);
        m.insert(".".into(), Key::Period);
        m.insert("period".into(), Key::Period);
        m.insert("/".into(), Key::Slash);
        m.insert("slash".into(), Key::Slash);

        // ── Numpad ────────────────────────────────────────────────────────────
        m.insert("numpad0".into(), Key::Numpad0);
        m.insert("numpad1".into(), Key::Numpad1);
        m.insert("numpad2".into(), Key::Numpad2);
        m.insert("numpad3".into(), Key::Numpad3);
        m.insert("numpad4".into(), Key::Numpad4);
        m.insert("numpad5".into(), Key::Numpad5);
        m.insert("numpad6".into(), Key::Numpad6);
        m.insert("numpad7".into(), Key::Numpad7);
        m.insert("numpad8".into(), Key::Numpad8);
        m.insert("numpad9".into(), Key::Numpad9);
        m.insert("numpadadd".into(), Key::NumpadAdd);
        m.insert("numpadsubtract".into(), Key::NumpadSubtract);
        m.insert("numpadmultiply".into(), Key::NumpadMultiply);
        m.insert("numpaddivide".into(), Key::NumpadDivide);
        m.insert("numpadenter".into(), Key::NumpadEnter);
        m.insert("numpaddecimal".into(), Key::NumpadDecimal);
        m.insert("numlock".into(), Key::NumLock);

        // ── Modifier keys as standalone key presses ───────────────────────────
        // W3C canonical names (lowercased):
        m.insert("controlleft".into(), Key::ControlLeft);
        m.insert("controlright".into(), Key::ControlRight);
        m.insert("altleft".into(), Key::AltLeft);
        m.insert("altright".into(), Key::AltRight);
        m.insert("shiftleft".into(), Key::ShiftLeft);
        m.insert("shiftright".into(), Key::ShiftRight);
        m.insert("metaleft".into(), Key::MetaLeft);
        m.insert("metaright".into(), Key::MetaRight);
        // Backward-compatible aliases:
        m.insert("lctrl".into(), Key::ControlLeft);
        m.insert("rctrl".into(), Key::ControlRight);
        m.insert("lalt".into(), Key::AltLeft);
        m.insert("ralt".into(), Key::AltRight);
        m.insert("lshift".into(), Key::ShiftLeft);
        m.insert("rshift".into(), Key::ShiftRight);
        m.insert("lmeta".into(), Key::MetaLeft);
        m.insert("rmeta".into(), Key::MetaRight);
        m.insert("lwin".into(), Key::MetaLeft);
        m.insert("rwin".into(), Key::MetaRight);
        m.insert("lcmd".into(), Key::MetaLeft);
        m.insert("rcmd".into(), Key::MetaRight);
        m.insert("lsuper".into(), Key::MetaLeft);
        m.insert("rsuper".into(), Key::MetaRight);
        m.insert("leftctrl".into(), Key::ControlLeft);
        m.insert("rightctrl".into(), Key::ControlRight);
        m.insert("leftalt".into(), Key::AltLeft);
        m.insert("rightalt".into(), Key::AltRight);
        m.insert("leftshift".into(), Key::ShiftLeft);
        m.insert("rightshift".into(), Key::ShiftRight);

        // ── Lock / system ─────────────────────────────────────────────────────
        m.insert("capslock".into(), Key::CapsLock);
        m.insert("scrolllock".into(), Key::ScrollLock);
        m.insert("printscreen".into(), Key::PrintScreen);
        m.insert("print".into(), Key::PrintScreen);
        m.insert("prtsc".into(), Key::PrintScreen);
        m.insert("pause".into(), Key::Pause);

        // ── Media ─────────────────────────────────────────────────────────────
        m.insert("mediaplaypause".into(), Key::MediaPlayPause);
        m.insert("playpause".into(), Key::MediaPlayPause); // alias
        m.insert("mediastop".into(), Key::MediaStop);
        m.insert("stop".into(), Key::MediaStop); // alias
        m.insert("mediatracknext".into(), Key::MediaTrackNext);
        m.insert("medianext".into(), Key::MediaTrackNext); // alias
        m.insert("nexttrack".into(), Key::MediaTrackNext); // alias
        m.insert("mediatrackprevious".into(), Key::MediaTrackPrevious);
        m.insert("mediaprev".into(), Key::MediaTrackPrevious); // alias
        m.insert("prevtrack".into(), Key::MediaTrackPrevious); // alias
        m.insert("audiovolumeup".into(), Key::AudioVolumeUp);
        m.insert("volumeup".into(), Key::AudioVolumeUp); // alias
        m.insert("audiovolumedown".into(), Key::AudioVolumeDown);
        m.insert("volumedown".into(), Key::AudioVolumeDown); // alias
        m.insert("audiovolumemute".into(), Key::AudioVolumeMute);
        m.insert("volumemute".into(), Key::AudioVolumeMute); // alias
        m.insert("mute".into(), Key::AudioVolumeMute); // alias

        // ── Browser ───────────────────────────────────────────────────────────
        m.insert("browserback".into(), Key::BrowserBack);
        m.insert("browserforward".into(), Key::BrowserForward);
        m.insert("browserrefresh".into(), Key::BrowserRefresh);
        m.insert("browserstop".into(), Key::BrowserStop);
        m.insert("browsersearch".into(), Key::BrowserSearch);
        m.insert("browserfavorites".into(), Key::BrowserFavorites);
        m.insert("browserhome".into(), Key::BrowserHome);

        // ── Misc ──────────────────────────────────────────────────────────────
        m.insert("contextmenu".into(), Key::ContextMenu);
        m.insert("menu".into(), Key::ContextMenu);
        m.insert("sleep".into(), Key::Sleep);

        m
    }

    fn default_modifier_map() -> HashMap<String, Modifiers> {
        let mut m = HashMap::new();

        // Side-agnostic — all resolve to the left-side bit.
        m.insert("ctrl".into(), Modifiers::CONTROL_LEFT);
        m.insert("control".into(), Modifiers::CONTROL_LEFT);
        m.insert("alt".into(), Modifiers::ALT_LEFT);
        m.insert("option".into(), Modifiers::ALT_LEFT);
        m.insert("shift".into(), Modifiers::SHIFT_LEFT);
        m.insert("meta".into(), Modifiers::META_LEFT);
        m.insert("win".into(), Modifiers::META_LEFT);
        m.insert("windows".into(), Modifiers::META_LEFT);
        m.insert("cmd".into(), Modifiers::META_LEFT);
        m.insert("command".into(), Modifiers::META_LEFT);
        m.insert("super".into(), Modifiers::META_LEFT);

        // W3C canonical names (lowercased):
        m.insert("controlleft".into(), Modifiers::CONTROL_LEFT);
        m.insert("controlright".into(), Modifiers::CONTROL_RIGHT);
        m.insert("altleft".into(), Modifiers::ALT_LEFT);
        m.insert("altright".into(), Modifiers::ALT_RIGHT);
        m.insert("shiftleft".into(), Modifiers::SHIFT_LEFT);
        m.insert("shiftright".into(), Modifiers::SHIFT_RIGHT);
        m.insert("metaleft".into(), Modifiers::META_LEFT);
        m.insert("metaright".into(), Modifiers::META_RIGHT);

        // Backward-compatible aliases:
        m.insert("lctrl".into(), Modifiers::CONTROL_LEFT);
        m.insert("rctrl".into(), Modifiers::CONTROL_RIGHT);
        m.insert("leftctrl".into(), Modifiers::CONTROL_LEFT);
        m.insert("rightctrl".into(), Modifiers::CONTROL_RIGHT);
        m.insert("lcontrol".into(), Modifiers::CONTROL_LEFT);
        m.insert("rcontrol".into(), Modifiers::CONTROL_RIGHT);

        m.insert("lalt".into(), Modifiers::ALT_LEFT);
        m.insert("ralt".into(), Modifiers::ALT_RIGHT);
        m.insert("leftalt".into(), Modifiers::ALT_LEFT);
        m.insert("rightalt".into(), Modifiers::ALT_RIGHT);
        m.insert("loption".into(), Modifiers::ALT_LEFT);
        m.insert("roption".into(), Modifiers::ALT_RIGHT);

        m.insert("lshift".into(), Modifiers::SHIFT_LEFT);
        m.insert("rshift".into(), Modifiers::SHIFT_RIGHT);
        m.insert("leftshift".into(), Modifiers::SHIFT_LEFT);
        m.insert("rightshift".into(), Modifiers::SHIFT_RIGHT);

        m.insert("lmeta".into(), Modifiers::META_LEFT);
        m.insert("rmeta".into(), Modifiers::META_RIGHT);
        m.insert("lwin".into(), Modifiers::META_LEFT);
        m.insert("rwin".into(), Modifiers::META_RIGHT);
        m.insert("leftwin".into(), Modifiers::META_LEFT);
        m.insert("rightwin".into(), Modifiers::META_RIGHT);
        m.insert("lcmd".into(), Modifiers::META_LEFT);
        m.insert("rcmd".into(), Modifiers::META_RIGHT);
        m.insert("lsuper".into(), Modifiers::META_LEFT);
        m.insert("rsuper".into(), Modifiers::META_RIGHT);

        m
    }

    fn default_mouse_map() -> HashMap<String, MouseButton> {
        let mut m = HashMap::new();
        m.insert("leftclick".into(), MouseButton::Left);
        m.insert("left".into(), MouseButton::Left);
        m.insert("lmb".into(), MouseButton::Left);
        m.insert("mouse1".into(), MouseButton::Left);
        m.insert("rightclick".into(), MouseButton::Right);
        m.insert("right".into(), MouseButton::Right);
        m.insert("rmb".into(), MouseButton::Right);
        m.insert("mouse2".into(), MouseButton::Right);
        m.insert("middleclick".into(), MouseButton::Middle);
        m.insert("middle".into(), MouseButton::Middle);
        m.insert("mmb".into(), MouseButton::Middle);
        m.insert("mouse3".into(), MouseButton::Middle);
        m.insert("mouse4".into(), MouseButton::X1);
        m.insert("x1".into(), MouseButton::X1);
        m.insert("back".into(), MouseButton::X1);
        m.insert("mouse5".into(), MouseButton::X2);
        m.insert("x2".into(), MouseButton::X2);
        m.insert("forward".into(), MouseButton::X2);
        m
    }

    fn default_scroll_map() -> HashMap<String, ScrollDirection> {
        let mut m = HashMap::new();
        m.insert("scrollup".into(), ScrollDirection::Up);
        m.insert("wheelup".into(), ScrollDirection::Up);
        m.insert("scrolldown".into(), ScrollDirection::Down);
        m.insert("wheeldown".into(), ScrollDirection::Down);
        m.insert("scrollleft".into(), ScrollDirection::Left);
        m.insert("wheelleft".into(), ScrollDirection::Left);
        m.insert("scrollright".into(), ScrollDirection::Right);
        m.insert("wheelright".into(), ScrollDirection::Right);
        m
    }
}

impl InputParser for DefaultInputParser {
    fn parse_key(&self, input: &str) -> Result<Key, ParseError> {
        let n = self.normalize(input);
        self.key_map
            .get(n.as_ref())
            .copied()
            .ok_or_else(|| ParseError::UnknownKey(input.to_string()))
    }

    fn parse_mouse_button(&self, input: &str) -> Result<MouseButton, ParseError> {
        let n = self.normalize(input);
        self.mouse_map
            .get(n.as_ref())
            .copied()
            .ok_or_else(|| ParseError::UnknownMouseButton(input.to_string()))
    }

    fn parse_scroll(&self, input: &str) -> Result<ScrollDirection, ParseError> {
        let n = self.normalize(input);
        self.scroll_map
            .get(n.as_ref())
            .copied()
            .ok_or_else(|| ParseError::UnknownInput(input.to_string()))
    }

    fn parse_modifier(&self, input: &str) -> Result<Modifiers, ParseError> {
        let n = self.normalize(input);
        self.modifier_map
            .get(n.as_ref())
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

    #[test]
    fn parse_simple_key() {
        let p = DefaultInputParser::new();
        assert_eq!(p.parse_key("A").unwrap(), Key::KeyA);
        assert_eq!(p.parse_key("a").unwrap(), Key::KeyA);
        assert_eq!(p.parse_key("KeyA").unwrap(), Key::KeyA);
        assert_eq!(p.parse_key("F1").unwrap(), Key::F1);
        assert_eq!(p.parse_key("Enter").unwrap(), Key::Enter);
    }

    #[test]
    fn parse_modifier_bits() {
        let p = DefaultInputParser::new();
        assert_eq!(p.parse_modifier("Ctrl").unwrap(), Modifiers::CONTROL_LEFT);
        assert_eq!(
            p.parse_modifier("ControlLeft").unwrap(),
            Modifiers::CONTROL_LEFT
        );
        assert_eq!(
            p.parse_modifier("ControlRight").unwrap(),
            Modifiers::CONTROL_RIGHT
        );
        assert_eq!(
            p.parse_modifier("ShiftRight").unwrap(),
            Modifiers::SHIFT_RIGHT
        );
        // backward-compat aliases
        assert_eq!(p.parse_modifier("LCtrl").unwrap(), Modifiers::CONTROL_LEFT);
        assert_eq!(p.parse_modifier("RCtrl").unwrap(), Modifiers::CONTROL_RIGHT);
    }

    #[test]
    fn parse_ctrl_c() {
        let p = DefaultInputParser::new();
        let c = p.parse_combo("Ctrl+C").unwrap();
        assert_eq!(c.modifiers, Modifiers::CONTROL_LEFT);
        assert!(matches!(c.action, Action::Key(Key::KeyC)));
    }

    #[test]
    fn parse_lctrl_rshift_a() {
        let p = DefaultInputParser::new();
        let c = p.parse_combo("LCtrl+RShift+A").unwrap();
        assert!(c.modifiers.contains(Modifiers::CONTROL_LEFT));
        assert!(c.modifiers.contains(Modifiers::SHIFT_RIGHT));
        assert!(matches!(c.action, Action::Key(Key::KeyA)));
    }

    #[test]
    fn parse_f5_no_modifiers() {
        let p = DefaultInputParser::new();
        let c = p.parse_combo("F5").unwrap();
        assert_eq!(c.modifiers, Modifiers::empty());
        assert!(matches!(c.action, Action::Key(Key::F5)));
    }

    #[test]
    fn unknown_key_error() {
        let p = DefaultInputParser::new();
        assert!(matches!(
            p.parse_combo("Ctrl+UNKNOWNKEY"),
            Err(ParseError::UnknownInput(_))
        ));
    }

    #[test]
    fn w3c_names_resolve() {
        let p = DefaultInputParser::new();
        assert_eq!(p.parse_key("ArrowUp").unwrap(), Key::ArrowUp);
        assert_eq!(p.parse_key("Digit1").unwrap(), Key::Digit1);
        assert_eq!(p.parse_key("Equal").unwrap(), Key::Equal);
        assert_eq!(p.parse_key("Backquote").unwrap(), Key::Backquote);
    }
}
