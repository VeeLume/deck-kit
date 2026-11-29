// input/combo.rs
//! Action, InputCombo, MouseButton and ScrollDirection types.

use std::fmt;
use std::time::Duration;

use super::key::Key;
use super::modifiers::Modifiers;

// ─── MouseButton ────────────────────────────────────────────────────────────

/// Mouse buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    /// Extra mouse buttons (X1/Back, X2/Forward).
    X1,
    X2,
}

impl fmt::Display for MouseButton {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MouseButton::Left => write!(f, "LeftClick"),
            MouseButton::Right => write!(f, "RightClick"),
            MouseButton::Middle => write!(f, "MiddleClick"),
            MouseButton::X1 => write!(f, "Mouse4"),
            MouseButton::X2 => write!(f, "Mouse5"),
        }
    }
}

// ─── ScrollDirection ────────────────────────────────────────────────────────

/// Mouse scroll directions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ScrollDirection {
    Up,
    Down,
    Left,
    Right,
}

impl fmt::Display for ScrollDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ScrollDirection::Up => write!(f, "ScrollUp"),
            ScrollDirection::Down => write!(f, "ScrollDown"),
            ScrollDirection::Left => write!(f, "ScrollLeft"),
            ScrollDirection::Right => write!(f, "ScrollRight"),
        }
    }
}

// ─── Action ─────────────────────────────────────────────────────────────────

/// The primary action in an `InputCombo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Key(Key),
    Mouse(MouseButton),
    /// Scroll in a direction by `amount` ticks (1 tick = one wheel detent).
    Scroll(ScrollDirection, u32),
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Action::Key(k) => write!(f, "{k}"),
            Action::Mouse(b) => write!(f, "{b}"),
            Action::Scroll(d, 1) => write!(f, "{d}"),
            Action::Scroll(d, n) => write!(f, "{d}({n})"),
        }
    }
}

// ─── InputCombo ─────────────────────────────────────────────────────────────

/// An action paired with optional modifier keys and an optional hold duration.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InputCombo {
    pub action: Action,
    pub modifiers: Modifiers,
    pub hold: Option<Duration>,
}

impl InputCombo {
    // ── Constructors ────────────────────────────────────────────────────────

    /// Create a combo for a keyboard key (no modifiers, no hold).
    pub fn key(key: Key) -> Self {
        Self {
            action: Action::Key(key),
            modifiers: Modifiers::empty(),
            hold: None,
        }
    }

    /// Create a combo for a mouse button (no modifiers, no hold).
    pub fn mouse(button: MouseButton) -> Self {
        Self {
            action: Action::Mouse(button),
            modifiers: Modifiers::empty(),
            hold: None,
        }
    }

    /// Create a combo for a scroll action.
    pub fn scroll(direction: ScrollDirection, amount: u32) -> Self {
        Self {
            action: Action::Scroll(direction, amount),
            modifiers: Modifiers::empty(),
            hold: None,
        }
    }

    // ── Builder methods ─────────────────────────────────────────────────────

    /// Set modifiers, replacing any existing ones.
    pub fn with(mut self, modifiers: Modifiers) -> Self {
        self.modifiers = modifiers;
        self
    }

    /// Add modifiers (bitwise OR with existing).
    pub fn also(mut self, modifiers: Modifiers) -> Self {
        self.modifiers |= modifiers;
        self
    }

    /// Hold keys for the given duration before releasing.
    pub fn held(mut self, duration: Duration) -> Self {
        self.hold = Some(duration);
        self
    }

    /// Hold keys for the given number of milliseconds before releasing.
    pub fn held_ms(self, ms: u64) -> Self {
        self.held(Duration::from_millis(ms))
    }
}

// ── From impls ───────────────────────────────────────────────────────────────

impl From<Key> for InputCombo {
    fn from(key: Key) -> Self {
        InputCombo::key(key)
    }
}

impl From<MouseButton> for InputCombo {
    fn from(button: MouseButton) -> Self {
        InputCombo::mouse(button)
    }
}

// ── Display ──────────────────────────────────────────────────────────────────

impl fmt::Display for InputCombo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mods = self.modifiers.to_string();
        if mods.is_empty() {
            write!(f, "{}", self.action)
        } else {
            write!(f, "{}+{}", mods, self.action)
        }
    }
}

// ── Convenience constructors ─────────────────────────────────────────────────

impl InputCombo {
    pub fn copy() -> Self {
        Self::key(Key::KeyC).with(Modifiers::CONTROL)
    }
    pub fn paste() -> Self {
        Self::key(Key::KeyV).with(Modifiers::CONTROL)
    }
    pub fn cut() -> Self {
        Self::key(Key::KeyX).with(Modifiers::CONTROL)
    }
    pub fn undo() -> Self {
        Self::key(Key::KeyZ).with(Modifiers::CONTROL)
    }
    pub fn redo() -> Self {
        Self::key(Key::KeyY).with(Modifiers::CONTROL)
    }
    pub fn save() -> Self {
        Self::key(Key::KeyS).with(Modifiers::CONTROL)
    }
    pub fn select_all() -> Self {
        Self::key(Key::KeyA).with(Modifiers::CONTROL)
    }
    pub fn switch_window() -> Self {
        Self::key(Key::Tab).with(Modifiers::ALT)
    }
    pub fn close_window() -> Self {
        Self::key(Key::F4).with(Modifiers::ALT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_with_replaces() {
        let c = InputCombo::key(Key::KeyA)
            .with(Modifiers::CONTROL_LEFT | Modifiers::SHIFT_LEFT)
            .with(Modifiers::ALT_LEFT);
        assert_eq!(c.modifiers, Modifiers::ALT_LEFT);
    }

    #[test]
    fn builder_also_adds() {
        let c = InputCombo::key(Key::KeyA)
            .with(Modifiers::CONTROL_LEFT)
            .also(Modifiers::SHIFT_LEFT);
        assert!(c.modifiers.contains(Modifiers::CONTROL_LEFT));
        assert!(c.modifiers.contains(Modifiers::SHIFT_LEFT));
    }

    #[test]
    fn from_key_no_modifiers() {
        let c = InputCombo::from(Key::KeyC);
        assert_eq!(c.modifiers, Modifiers::empty());
        assert!(matches!(c.action, Action::Key(Key::KeyC)));
    }

    #[test]
    fn held_ms() {
        let c = InputCombo::key(Key::KeyA).held_ms(500);
        assert_eq!(c.hold, Some(Duration::from_millis(500)));
    }

    #[test]
    fn display_combo() {
        assert_eq!(
            InputCombo::key(Key::KeyC)
                .with(Modifiers::CONTROL_LEFT)
                .to_string(),
            "ControlLeft+KeyC"
        );
        assert_eq!(InputCombo::key(Key::F5).to_string(), "F5");
        assert_eq!(
            InputCombo::key(Key::KeyA)
                .with(Modifiers::CONTROL_LEFT | Modifiers::SHIFT_LEFT)
                .to_string(),
            "ControlLeft+ShiftLeft+KeyA"
        );
    }

    #[test]
    fn convenience_copy() {
        let c = InputCombo::copy();
        assert!(c.modifiers.contains(Modifiers::CONTROL_LEFT));
        assert!(matches!(c.action, Action::Key(Key::KeyC)));
    }
}
