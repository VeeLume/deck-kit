// input/serializer.rs
//! Input serialization traits and default implementations.
//!
//! Provides flexible serialization of keys, mouse buttons, and combos to strings.

use super::{Input, InputCombo, Key, Modifier, ModifierSet, MouseButton, ScrollDirection};

/// Trait for serializing input types to strings.
///
/// Implement this trait to customize how inputs are converted to strings.
pub trait InputSerializer: Send + Sync {
    /// Serialize a Key to a string.
    fn serialize_key(&self, key: Key) -> String;

    /// Serialize a MouseButton to a string.
    fn serialize_mouse_button(&self, button: MouseButton) -> String;

    /// Serialize a ScrollDirection to a string.
    fn serialize_scroll(&self, scroll: ScrollDirection) -> String;

    /// Serialize an Input to a string.
    fn serialize_input(&self, input: &Input) -> String {
        match input {
            Input::Key(k) => self.serialize_key(*k),
            Input::Mouse(m) => self.serialize_mouse_button(*m),
            Input::Scroll(s) => self.serialize_scroll(*s),
        }
    }

    /// Serialize a ModifierSet to a string (using key representations).
    fn serialize_modifiers(&self, modifiers: &ModifierSet) -> String {
        modifiers
            .iter_keys()
            .map(|k| self.serialize_key(k))
            .collect::<Vec<_>>()
            .join(self.separator())
    }

    /// Get the separator used between modifiers and the main input.
    fn separator(&self) -> &str {
        "+"
    }

    /// Serialize an InputCombo to a string.
    fn serialize_combo(&self, combo: &InputCombo) -> String {
        if combo.modifiers.is_empty() {
            self.serialize_input(&combo.input)
        } else {
            format!(
                "{}{}{}",
                self.serialize_modifiers(&combo.modifiers),
                self.separator(),
                self.serialize_input(&combo.input)
            )
        }
    }
}

/// Default input serializer with standard names.
///
/// Produces output like:
/// - "LCtrl+LShift+A"
/// - "F1"
/// - "LeftClick"
/// - "ScrollUp"
#[derive(Debug, Clone, Default)]
pub struct DefaultInputSerializer {
    separator: String,
    /// If true, use short names like "LCtrl" instead of "LeftCtrl"
    short_names: bool,
}

impl DefaultInputSerializer {
    /// Create a new default serializer.
    pub fn new() -> Self {
        Self {
            separator: "+".to_string(),
            short_names: true,
        }
    }

    /// Set a custom separator.
    pub fn with_separator(mut self, separator: impl Into<String>) -> Self {
        self.separator = separator.into();
        self
    }

    /// Use long names for modifier keys (e.g., "LeftCtrl" instead of "LCtrl").
    pub fn with_long_names(mut self) -> Self {
        self.short_names = false;
        self
    }
}

impl InputSerializer for DefaultInputSerializer {
    fn serialize_key(&self, key: Key) -> String {
        match key {
            // Modifier keys (left)
            Key::LCtrl => if self.short_names {
                "LCtrl"
            } else {
                "LeftCtrl"
            }
            .into(),
            Key::LAlt => if self.short_names { "LAlt" } else { "LeftAlt" }.into(),
            Key::LShift => if self.short_names {
                "LShift"
            } else {
                "LeftShift"
            }
            .into(),
            Key::LMeta => if self.short_names {
                "LMeta"
            } else {
                "LeftMeta"
            }
            .into(),

            // Modifier keys (right)
            Key::RCtrl => if self.short_names {
                "RCtrl"
            } else {
                "RightCtrl"
            }
            .into(),
            Key::RAlt => if self.short_names { "RAlt" } else { "RightAlt" }.into(),
            Key::RShift => if self.short_names {
                "RShift"
            } else {
                "RightShift"
            }
            .into(),
            Key::RMeta => if self.short_names {
                "RMeta"
            } else {
                "RightMeta"
            }
            .into(),

            // Letters
            Key::A => "A".into(),
            Key::B => "B".into(),
            Key::C => "C".into(),
            Key::D => "D".into(),
            Key::E => "E".into(),
            Key::F => "F".into(),
            Key::G => "G".into(),
            Key::H => "H".into(),
            Key::I => "I".into(),
            Key::J => "J".into(),
            Key::K => "K".into(),
            Key::L => "L".into(),
            Key::M => "M".into(),
            Key::N => "N".into(),
            Key::O => "O".into(),
            Key::P => "P".into(),
            Key::Q => "Q".into(),
            Key::R => "R".into(),
            Key::S => "S".into(),
            Key::T => "T".into(),
            Key::U => "U".into(),
            Key::V => "V".into(),
            Key::W => "W".into(),
            Key::X => "X".into(),
            Key::Y => "Y".into(),
            Key::Z => "Z".into(),

            // Numbers
            Key::Num0 => "0".into(),
            Key::Num1 => "1".into(),
            Key::Num2 => "2".into(),
            Key::Num3 => "3".into(),
            Key::Num4 => "4".into(),
            Key::Num5 => "5".into(),
            Key::Num6 => "6".into(),
            Key::Num7 => "7".into(),
            Key::Num8 => "8".into(),
            Key::Num9 => "9".into(),

            // Function keys
            Key::F1 => "F1".into(),
            Key::F2 => "F2".into(),
            Key::F3 => "F3".into(),
            Key::F4 => "F4".into(),
            Key::F5 => "F5".into(),
            Key::F6 => "F6".into(),
            Key::F7 => "F7".into(),
            Key::F8 => "F8".into(),
            Key::F9 => "F9".into(),
            Key::F10 => "F10".into(),
            Key::F11 => "F11".into(),
            Key::F12 => "F12".into(),
            Key::F13 => "F13".into(),
            Key::F14 => "F14".into(),
            Key::F15 => "F15".into(),
            Key::F16 => "F16".into(),
            Key::F17 => "F17".into(),
            Key::F18 => "F18".into(),
            Key::F19 => "F19".into(),
            Key::F20 => "F20".into(),
            Key::F21 => "F21".into(),
            Key::F22 => "F22".into(),
            Key::F23 => "F23".into(),
            Key::F24 => "F24".into(),

            // Navigation
            Key::Up => "Up".into(),
            Key::Down => "Down".into(),
            Key::Left => "Left".into(),
            Key::Right => "Right".into(),
            Key::Home => "Home".into(),
            Key::End => "End".into(),
            Key::PageUp => "PageUp".into(),
            Key::PageDown => "PageDown".into(),

            // Editing
            Key::Backspace => "Backspace".into(),
            Key::Delete => "Delete".into(),
            Key::Insert => "Insert".into(),
            Key::Enter => "Enter".into(),
            Key::Tab => "Tab".into(),
            Key::Space => "Space".into(),
            Key::Escape => "Escape".into(),

            // Punctuation
            Key::Minus => "Minus".into(),
            Key::Equals => "Equals".into(),
            Key::LeftBracket => "[".into(),
            Key::RightBracket => "]".into(),
            Key::Backslash => "\\".into(),
            Key::Semicolon => ";".into(),
            Key::Quote => "'".into(),
            Key::Grave => "`".into(),
            Key::Comma => ",".into(),
            Key::Period => ".".into(),
            Key::Slash => "/".into(),

            // Numpad
            Key::Numpad0 => "Numpad0".into(),
            Key::Numpad1 => "Numpad1".into(),
            Key::Numpad2 => "Numpad2".into(),
            Key::Numpad3 => "Numpad3".into(),
            Key::Numpad4 => "Numpad4".into(),
            Key::Numpad5 => "Numpad5".into(),
            Key::Numpad6 => "Numpad6".into(),
            Key::Numpad7 => "Numpad7".into(),
            Key::Numpad8 => "Numpad8".into(),
            Key::Numpad9 => "Numpad9".into(),
            Key::NumpadAdd => "NumpadAdd".into(),
            Key::NumpadSubtract => "NumpadSubtract".into(),
            Key::NumpadMultiply => "NumpadMultiply".into(),
            Key::NumpadDivide => "NumpadDivide".into(),
            Key::NumpadEnter => "NumpadEnter".into(),
            Key::NumpadDecimal => "NumpadDecimal".into(),
            Key::NumLock => "NumLock".into(),

            // Lock keys
            Key::CapsLock => "CapsLock".into(),
            Key::ScrollLock => "ScrollLock".into(),

            // System
            Key::PrintScreen => "PrintScreen".into(),
            Key::Pause => "Pause".into(),

            // Media
            Key::MediaPlayPause => "PlayPause".into(),
            Key::MediaStop => "Stop".into(),
            Key::MediaNext => "NextTrack".into(),
            Key::MediaPrev => "PrevTrack".into(),
            Key::VolumeUp => "VolumeUp".into(),
            Key::VolumeDown => "VolumeDown".into(),
            Key::VolumeMute => "Mute".into(),

            // Browser
            Key::BrowserBack => "BrowserBack".into(),
            Key::BrowserForward => "BrowserForward".into(),
            Key::BrowserRefresh => "BrowserRefresh".into(),
            Key::BrowserHome => "BrowserHome".into(),

            // Misc
            Key::ContextMenu => "ContextMenu".into(),
            Key::Sleep => "Sleep".into(),
            Key::Wake => "Wake".into(),
        }
    }

    fn serialize_mouse_button(&self, button: MouseButton) -> String {
        match button {
            MouseButton::Left => "LeftClick".into(),
            MouseButton::Right => "RightClick".into(),
            MouseButton::Middle => "MiddleClick".into(),
            MouseButton::X1 => "Mouse4".into(),
            MouseButton::X2 => "Mouse5".into(),
        }
    }

    fn serialize_scroll(&self, scroll: ScrollDirection) -> String {
        match scroll {
            ScrollDirection::Up => "ScrollUp".into(),
            ScrollDirection::Down => "ScrollDown".into(),
            ScrollDirection::Left => "ScrollLeft".into(),
            ScrollDirection::Right => "ScrollRight".into(),
        }
    }

    fn separator(&self) -> &str {
        &self.separator
    }
}

/// A serializer that uses platform-specific names for modifier keys.
///
/// On Windows: "LCtrl", "LAlt", "LShift", "LWin"
/// On macOS: "⌃", "⌥", "⇧", "⌘"
/// On Linux: "LCtrl", "LAlt", "LShift", "Super"
#[derive(Debug, Clone, Default)]
pub struct PlatformInputSerializer {
    inner: DefaultInputSerializer,
}

impl PlatformInputSerializer {
    pub fn new() -> Self {
        Self {
            inner: DefaultInputSerializer::new(),
        }
    }
}

impl InputSerializer for PlatformInputSerializer {
    fn serialize_key(&self, key: Key) -> String {
        // Override modifier key serialization for platform-specific names
        #[cfg(target_os = "macos")]
        {
            match key {
                Key::LCtrl | Key::RCtrl => "⌃".into(),
                Key::LAlt | Key::RAlt => "⌥".into(),
                Key::LShift | Key::RShift => "⇧".into(),
                Key::LMeta | Key::RMeta => "⌘".into(),
                _ => self.inner.serialize_key(key),
            }
        }
        #[cfg(target_os = "windows")]
        {
            match key {
                Key::LMeta => "LWin".into(),
                Key::RMeta => "RWin".into(),
                _ => self.inner.serialize_key(key),
            }
        }
        #[cfg(target_os = "linux")]
        {
            match key {
                Key::LMeta => "Super".into(),
                Key::RMeta => "Super".into(),
                _ => self.inner.serialize_key(key),
            }
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
        {
            self.inner.serialize_key(key)
        }
    }

    fn serialize_mouse_button(&self, button: MouseButton) -> String {
        self.inner.serialize_mouse_button(button)
    }

    fn serialize_scroll(&self, scroll: ScrollDirection) -> String {
        self.inner.serialize_scroll(scroll)
    }

    fn separator(&self) -> &str {
        #[cfg(target_os = "macos")]
        {
            ""
        }
        #[cfg(not(target_os = "macos"))]
        {
            "+"
        }
    }
}

/// A serializer that collapses left/right modifiers into generic names.
///
/// Produces output like "Ctrl+Shift+A" instead of "LCtrl+LShift+A".
/// Note: Information about which side (left/right) is lost.
#[derive(Debug, Clone, Default)]
pub struct GenericModifierSerializer {
    inner: DefaultInputSerializer,
}

impl GenericModifierSerializer {
    pub fn new() -> Self {
        Self {
            inner: DefaultInputSerializer::new(),
        }
    }

    /// Set a custom separator.
    pub fn with_separator(mut self, separator: impl Into<String>) -> Self {
        self.inner = self.inner.with_separator(separator);
        self
    }
}

impl InputSerializer for GenericModifierSerializer {
    fn serialize_key(&self, key: Key) -> String {
        match key {
            Key::LCtrl | Key::RCtrl => "Ctrl".into(),
            Key::LAlt | Key::RAlt => "Alt".into(),
            Key::LShift | Key::RShift => "Shift".into(),
            Key::LMeta | Key::RMeta => "Meta".into(),
            _ => self.inner.serialize_key(key),
        }
    }

    fn serialize_mouse_button(&self, button: MouseButton) -> String {
        self.inner.serialize_mouse_button(button)
    }

    fn serialize_scroll(&self, scroll: ScrollDirection) -> String {
        self.inner.serialize_scroll(scroll)
    }

    fn separator(&self) -> &str {
        self.inner.separator()
    }

    fn serialize_modifiers(&self, modifiers: &ModifierSet) -> String {
        // Use iter() to get unique modifiers, losing left/right distinction
        modifiers
            .iter()
            .map(|m| match m {
                Modifier::Ctrl => "Ctrl".to_string(),
                Modifier::Alt => "Alt".to_string(),
                Modifier::Shift => "Shift".to_string(),
                Modifier::Meta => "Meta".to_string(),
            })
            .collect::<Vec<_>>()
            .join(self.separator())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::InputCombo;

    #[test]
    fn test_serialize_key() {
        let serializer = DefaultInputSerializer::new();
        assert_eq!(serializer.serialize_key(Key::A), "A");
        assert_eq!(serializer.serialize_key(Key::Enter), "Enter");
        assert_eq!(serializer.serialize_key(Key::F1), "F1");
        assert_eq!(serializer.serialize_key(Key::LCtrl), "LCtrl");
        assert_eq!(serializer.serialize_key(Key::RShift), "RShift");
    }

    #[test]
    fn test_serialize_combo() {
        let serializer = DefaultInputSerializer::new();

        let combo = InputCombo::new(Key::C).ctrl();
        assert_eq!(serializer.serialize_combo(&combo), "LCtrl+C");

        let combo2 = InputCombo::new(Key::A).lctrl().rshift();
        assert_eq!(serializer.serialize_combo(&combo2), "LCtrl+RShift+A");

        let combo3 = InputCombo::new(Key::F5);
        assert_eq!(serializer.serialize_combo(&combo3), "F5");

        // Standalone modifier key
        let combo4 = InputCombo::new(Key::LShift);
        assert_eq!(serializer.serialize_combo(&combo4), "LShift");
    }

    #[test]
    fn test_generic_modifier_serializer() {
        let serializer = GenericModifierSerializer::new();

        let combo = InputCombo::new(Key::C).lctrl();
        assert_eq!(serializer.serialize_combo(&combo), "Ctrl+C");

        let combo2 = InputCombo::new(Key::A).rctrl().lshift();
        assert_eq!(serializer.serialize_combo(&combo2), "Ctrl+Shift+A");
    }

    #[test]
    fn test_custom_separator() {
        let serializer = DefaultInputSerializer::new().with_separator(" + ");

        let combo = InputCombo::new(Key::C).ctrl();
        assert_eq!(serializer.serialize_combo(&combo), "LCtrl + C");
    }

    #[test]
    fn test_long_names() {
        let serializer = DefaultInputSerializer::new().with_long_names();

        assert_eq!(serializer.serialize_key(Key::LCtrl), "LeftCtrl");
        assert_eq!(serializer.serialize_key(Key::RShift), "RightShift");
    }
}
