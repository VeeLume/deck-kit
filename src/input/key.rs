// input/key.rs
//! Platform-agnostic keyboard key definitions.

use std::fmt;

use crate::input::Modifiers;

include!(concat!(env!("OUT_DIR"), "/key_enum.rs"));

impl Key {
    /// Returns `true` if this key is any modifier key (L or R side).
    pub const fn is_modifier(self) -> bool {
        matches!(
            self,
            Key::ControlLeft
                | Key::ControlRight
                | Key::AltLeft
                | Key::AltRight
                | Key::ShiftLeft
                | Key::ShiftRight
                | Key::MetaLeft
                | Key::MetaRight
        )
    }

    /// Returns the abstract `Modifier` bits for modifier keys, or `None`.
    pub const fn as_modifier(self) -> Option<Modifiers> {
        match self {
            Key::ControlLeft => Some(Modifiers::CONTROL_LEFT),
            Key::ControlRight => Some(Modifiers::CONTROL_RIGHT),
            Key::AltLeft => Some(Modifiers::ALT_LEFT),
            Key::AltRight => Some(Modifiers::ALT_RIGHT),
            Key::ShiftLeft => Some(Modifiers::SHIFT_LEFT),
            Key::ShiftRight => Some(Modifiers::SHIFT_RIGHT),
            Key::MetaLeft => Some(Modifiers::META_LEFT),
            Key::MetaRight => Some(Modifiers::META_RIGHT),
            _ => None,
        }
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Vk(n) => write!(f, "Vk({n:#06x})"),
            // For all named variants, the Display string is the variant name.
            other => write!(f, "{other:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vk_not_equal_named() {
        assert_ne!(Key::Vk(0x41), Key::KeyA);
    }

    #[test]
    fn is_modifier() {
        assert!(Key::ControlLeft.is_modifier());
        assert!(Key::ShiftRight.is_modifier());
        assert!(!Key::KeyA.is_modifier());
        assert!(!Key::Space.is_modifier());
    }

    #[test]
    fn as_modifier() {
        assert_eq!(
            Key::ControlLeft.as_modifier(),
            Some(Modifiers::CONTROL_LEFT)
        );
        assert_eq!(Key::AltRight.as_modifier(), Some(Modifiers::ALT_RIGHT));
        assert_eq!(Key::KeyA.as_modifier(), None);
    }

    #[test]
    fn display() {
        assert_eq!(Key::KeyA.to_string(), "KeyA");
        assert_eq!(Key::ControlLeft.to_string(), "ControlLeft");
        assert_eq!(Key::Vk(0x1234).to_string(), "Vk(0x1234)");
    }
}
