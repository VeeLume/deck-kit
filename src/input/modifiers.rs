// input/modifiers.rs
//! Modifier-key bitflags.

use std::fmt;

use bitflags::bitflags;

bitflags! {
    /// A set of modifier keys, tracking left/right side independently.
    ///
    /// Constant names mirror the corresponding [`Key`](super::Key) variant names
    /// (W3C UIEvents KeyboardEvent.code convention). Use the side-agnostic aliases
    /// (`CONTROL`, `SHIFT`, `ALT`, `META`) when the physical side does not matter.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct Modifiers: u8 {
        const SHIFT_LEFT    = 0b0000_0001;
        const SHIFT_RIGHT   = 0b0000_0010;
        const CONTROL_LEFT  = 0b0000_0100;
        const CONTROL_RIGHT = 0b0000_1000;
        const ALT_LEFT      = 0b0001_0000;
        const ALT_RIGHT     = 0b0010_0000;
        const META_LEFT     = 0b0100_0000;
        const META_RIGHT    = 0b1000_0000;
    }
}

impl Modifiers {
    /// Convenience alias — left Control. Prefer when side doesn't matter.
    pub const CONTROL: Self = Self::CONTROL_LEFT;
    /// Convenience alias — left Shift. Prefer when side doesn't matter.
    pub const SHIFT: Self = Self::SHIFT_LEFT;
    /// Convenience alias — left Alt. Prefer when side doesn't matter.
    pub const ALT: Self = Self::ALT_LEFT;
    /// Convenience alias — left Meta (Win/Cmd/Super). Prefer when side doesn't matter.
    pub const META: Self = Self::META_LEFT;
}

impl fmt::Display for Modifiers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<&str> = Vec::new();
        if self.contains(Modifiers::CONTROL_LEFT) {
            parts.push("ControlLeft");
        }
        if self.contains(Modifiers::CONTROL_RIGHT) {
            parts.push("ControlRight");
        }
        if self.contains(Modifiers::ALT_LEFT) {
            parts.push("AltLeft");
        }
        if self.contains(Modifiers::ALT_RIGHT) {
            parts.push("AltRight");
        }
        if self.contains(Modifiers::SHIFT_LEFT) {
            parts.push("ShiftLeft");
        }
        if self.contains(Modifiers::SHIFT_RIGHT) {
            parts.push("ShiftRight");
        }
        if self.contains(Modifiers::META_LEFT) {
            parts.push("MetaLeft");
        }
        if self.contains(Modifiers::META_RIGHT) {
            parts.push("MetaRight");
        }
        write!(f, "{}", parts.join("+"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_equal_left_bits() {
        assert_eq!(Modifiers::CONTROL, Modifiers::CONTROL_LEFT);
        assert_eq!(Modifiers::SHIFT, Modifiers::SHIFT_LEFT);
        assert_eq!(Modifiers::ALT, Modifiers::ALT_LEFT);
        assert_eq!(Modifiers::META, Modifiers::META_LEFT);
    }

    #[test]
    fn bitwise_or_combines() {
        let m = Modifiers::CONTROL | Modifiers::SHIFT;
        assert!(m.contains(Modifiers::CONTROL_LEFT));
        assert!(m.contains(Modifiers::SHIFT_LEFT));
        assert!(!m.contains(Modifiers::ALT_LEFT));
    }

    #[test]
    fn both_sides() {
        let m = Modifiers::CONTROL_LEFT | Modifiers::CONTROL_RIGHT;
        assert!(m.contains(Modifiers::CONTROL_LEFT));
        assert!(m.contains(Modifiers::CONTROL_RIGHT));
    }

    #[test]
    fn display() {
        assert_eq!(Modifiers::empty().to_string(), "");
        assert_eq!(Modifiers::CONTROL_LEFT.to_string(), "ControlLeft");
        assert_eq!(
            (Modifiers::CONTROL_LEFT | Modifiers::SHIFT_LEFT).to_string(),
            "ControlLeft+ShiftLeft"
        );
    }
}
