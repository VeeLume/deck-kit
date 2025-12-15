// input/types.rs
//! Platform-agnostic input types for keys, mouse buttons, and input combinations.

use std::fmt;

/// Modifier keys that can be combined with other inputs.
/// These represent logical modifiers without left/right distinction.
/// For combo modifiers, the executor will use the left variant by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Modifier {
    Ctrl,
    Alt,
    Shift,
    /// Windows key on Windows, Command on macOS, Super on Linux
    Meta,
}

impl Modifier {
    /// Returns all modifier variants.
    pub const fn all() -> &'static [Modifier] {
        &[
            Modifier::Ctrl,
            Modifier::Alt,
            Modifier::Shift,
            Modifier::Meta,
        ]
    }

    /// Convert to the corresponding left key variant.
    pub const fn to_left_key(self) -> Key {
        match self {
            Modifier::Ctrl => Key::LCtrl,
            Modifier::Alt => Key::LAlt,
            Modifier::Shift => Key::LShift,
            Modifier::Meta => Key::LMeta,
        }
    }

    /// Convert to the corresponding right key variant.
    pub const fn to_right_key(self) -> Key {
        match self {
            Modifier::Ctrl => Key::RCtrl,
            Modifier::Alt => Key::RAlt,
            Modifier::Shift => Key::RShift,
            Modifier::Meta => Key::RMeta,
        }
    }
}

impl fmt::Display for Modifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Modifier::Ctrl => write!(f, "Ctrl"),
            Modifier::Alt => write!(f, "Alt"),
            Modifier::Shift => write!(f, "Shift"),
            Modifier::Meta => write!(f, "Meta"),
        }
    }
}

/// Platform-agnostic keyboard keys.
///
/// Keys are identified by their physical position on a standard keyboard layout,
/// not by the character they produce. This means pressing the physical "Z" key
/// will always be `Key::Z`, regardless of keyboard layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Key {
    // Letters (physical positions on QWERTY layout)
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,

    // Numbers (top row)
    Num0,
    Num1,
    Num2,
    Num3,
    Num4,
    Num5,
    Num6,
    Num7,
    Num8,
    Num9,

    // Function keys
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
    F20,
    F21,
    F22,
    F23,
    F24,

    // Navigation
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,

    // Editing
    Backspace,
    Delete,
    Insert,
    Enter,
    Tab,
    Space,
    Escape,

    // Punctuation & Symbols (physical positions)
    Minus,
    Equals,
    LeftBracket,
    RightBracket,
    Backslash,
    Semicolon,
    Quote,
    Grave,
    Comma,
    Period,
    Slash,

    // Numpad
    Numpad0,
    Numpad1,
    Numpad2,
    Numpad3,
    Numpad4,
    Numpad5,
    Numpad6,
    Numpad7,
    Numpad8,
    Numpad9,
    NumpadAdd,
    NumpadSubtract,
    NumpadMultiply,
    NumpadDivide,
    NumpadEnter,
    NumpadDecimal,
    NumLock,

    // Modifier keys (left variants)
    LCtrl,
    LAlt,
    LShift,
    LMeta,
    // Modifier keys (right variants)
    RCtrl,
    RAlt,
    RShift,
    RMeta,

    // Lock keys
    CapsLock,
    ScrollLock,

    // System keys
    PrintScreen,
    Pause,

    // Media keys
    MediaPlayPause,
    MediaStop,
    MediaNext,
    MediaPrev,
    VolumeUp,
    VolumeDown,
    VolumeMute,

    // Browser keys
    BrowserBack,
    BrowserForward,
    BrowserRefresh,
    BrowserHome,

    // Application keys
    ContextMenu,
    Sleep,
    Wake,
}

impl Key {
    /// Check if this key is a modifier key.
    pub const fn is_modifier(&self) -> bool {
        matches!(
            self,
            Key::LCtrl
                | Key::RCtrl
                | Key::LAlt
                | Key::RAlt
                | Key::LShift
                | Key::RShift
                | Key::LMeta
                | Key::RMeta
        )
    }

    /// Convert a modifier key to its Modifier enum, if applicable.
    pub const fn as_modifier(&self) -> Option<Modifier> {
        match self {
            Key::LCtrl | Key::RCtrl => Some(Modifier::Ctrl),
            Key::LAlt | Key::RAlt => Some(Modifier::Alt),
            Key::LShift | Key::RShift => Some(Modifier::Shift),
            Key::LMeta | Key::RMeta => Some(Modifier::Meta),
            _ => None,
        }
    }

    /// Check if this is a left modifier key.
    pub const fn is_left_modifier(&self) -> bool {
        matches!(self, Key::LCtrl | Key::LAlt | Key::LShift | Key::LMeta)
    }

    /// Check if this is a right modifier key.
    pub const fn is_right_modifier(&self) -> bool {
        matches!(self, Key::RCtrl | Key::RAlt | Key::RShift | Key::RMeta)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // Modifier keys with side prefix
            Key::LCtrl => write!(f, "LCtrl"),
            Key::RCtrl => write!(f, "RCtrl"),
            Key::LAlt => write!(f, "LAlt"),
            Key::RAlt => write!(f, "RAlt"),
            Key::LShift => write!(f, "LShift"),
            Key::RShift => write!(f, "RShift"),
            Key::LMeta => write!(f, "LMeta"),
            Key::RMeta => write!(f, "RMeta"),
            // Use debug format for other keys
            other => write!(f, "{:?}", other),
        }
    }
}

/// Mouse buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    /// Extra mouse buttons (X1/Back, X2/Forward)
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

/// A primary input that can be either a key, mouse button, or scroll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Input {
    Key(Key),
    Mouse(MouseButton),
    Scroll(ScrollDirection),
}

impl fmt::Display for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Input::Key(k) => write!(f, "{}", k),
            Input::Mouse(m) => write!(f, "{}", m),
            Input::Scroll(s) => write!(f, "{}", s),
        }
    }
}

impl From<Key> for Input {
    fn from(key: Key) -> Self {
        Input::Key(key)
    }
}

impl From<MouseButton> for Input {
    fn from(button: MouseButton) -> Self {
        Input::Mouse(button)
    }
}

impl From<ScrollDirection> for Input {
    fn from(scroll: ScrollDirection) -> Self {
        Input::Scroll(scroll)
    }
}

/// A set of modifiers with left/right tracking.
///
/// When adding a modifier without specifying side, left is used by default.
/// You can explicitly add left or right variants.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ModifierSet {
    lctrl: bool,
    rctrl: bool,
    lalt: bool,
    ralt: bool,
    lshift: bool,
    rshift: bool,
    lmeta: bool,
    rmeta: bool,
}

impl ModifierSet {
    /// Create an empty modifier set.
    pub const fn new() -> Self {
        Self {
            lctrl: false,
            rctrl: false,
            lalt: false,
            ralt: false,
            lshift: false,
            rshift: false,
            lmeta: false,
            rmeta: false,
        }
    }

    /// Create a modifier set with the given modifiers (uses left variants).
    pub fn from_modifiers(modifiers: impl IntoIterator<Item = Modifier>) -> Self {
        let mut set = Self::new();
        for m in modifiers {
            set.add(m);
        }
        set
    }

    /// Add a modifier (uses left variant by default).
    pub fn add(&mut self, modifier: Modifier) {
        self.add_left(modifier);
    }

    /// Add the left variant of a modifier.
    pub fn add_left(&mut self, modifier: Modifier) {
        match modifier {
            Modifier::Ctrl => self.lctrl = true,
            Modifier::Alt => self.lalt = true,
            Modifier::Shift => self.lshift = true,
            Modifier::Meta => self.lmeta = true,
        }
    }

    /// Add the right variant of a modifier.
    pub fn add_right(&mut self, modifier: Modifier) {
        match modifier {
            Modifier::Ctrl => self.rctrl = true,
            Modifier::Alt => self.ralt = true,
            Modifier::Shift => self.rshift = true,
            Modifier::Meta => self.rmeta = true,
        }
    }

    /// Add a modifier key directly.
    pub fn add_key(&mut self, key: Key) {
        match key {
            Key::LCtrl => self.lctrl = true,
            Key::RCtrl => self.rctrl = true,
            Key::LAlt => self.lalt = true,
            Key::RAlt => self.ralt = true,
            Key::LShift => self.lshift = true,
            Key::RShift => self.rshift = true,
            Key::LMeta => self.lmeta = true,
            Key::RMeta => self.rmeta = true,
            _ => {}
        }
    }

    /// Remove a modifier (removes both left and right).
    pub fn remove(&mut self, modifier: Modifier) {
        match modifier {
            Modifier::Ctrl => {
                self.lctrl = false;
                self.rctrl = false;
            }
            Modifier::Alt => {
                self.lalt = false;
                self.ralt = false;
            }
            Modifier::Shift => {
                self.lshift = false;
                self.rshift = false;
            }
            Modifier::Meta => {
                self.lmeta = false;
                self.rmeta = false;
            }
        }
    }

    /// Check if a modifier is in the set (either left or right).
    pub fn contains(&self, modifier: Modifier) -> bool {
        match modifier {
            Modifier::Ctrl => self.lctrl || self.rctrl,
            Modifier::Alt => self.lalt || self.ralt,
            Modifier::Shift => self.lshift || self.rshift,
            Modifier::Meta => self.lmeta || self.rmeta,
        }
    }

    /// Check if the left variant of a modifier is set.
    pub fn contains_left(&self, modifier: Modifier) -> bool {
        match modifier {
            Modifier::Ctrl => self.lctrl,
            Modifier::Alt => self.lalt,
            Modifier::Shift => self.lshift,
            Modifier::Meta => self.lmeta,
        }
    }

    /// Check if the right variant of a modifier is set.
    pub fn contains_right(&self, modifier: Modifier) -> bool {
        match modifier {
            Modifier::Ctrl => self.rctrl,
            Modifier::Alt => self.ralt,
            Modifier::Shift => self.rshift,
            Modifier::Meta => self.rmeta,
        }
    }

    /// Check if the set is empty.
    pub fn is_empty(&self) -> bool {
        !self.lctrl
            && !self.rctrl
            && !self.lalt
            && !self.ralt
            && !self.lshift
            && !self.rshift
            && !self.lmeta
            && !self.rmeta
    }

    /// Iterate over the modifier keys in the set.
    pub fn iter_keys(&self) -> impl Iterator<Item = Key> + '_ {
        [
            (self.lctrl, Key::LCtrl),
            (self.rctrl, Key::RCtrl),
            (self.lalt, Key::LAlt),
            (self.ralt, Key::RAlt),
            (self.lshift, Key::LShift),
            (self.rshift, Key::RShift),
            (self.lmeta, Key::LMeta),
            (self.rmeta, Key::RMeta),
        ]
        .into_iter()
        .filter_map(|(active, k)| if active { Some(k) } else { None })
    }

    /// Iterate over unique modifiers (without left/right distinction).
    pub fn iter(&self) -> impl Iterator<Item = Modifier> + '_ {
        [
            (self.lctrl || self.rctrl, Modifier::Ctrl),
            (self.lalt || self.ralt, Modifier::Alt),
            (self.lshift || self.rshift, Modifier::Shift),
            (self.lmeta || self.rmeta, Modifier::Meta),
        ]
        .into_iter()
        .filter_map(|(active, m)| if active { Some(m) } else { None })
    }

    /// Get the count of modifier keys (counting left/right separately).
    pub fn len(&self) -> usize {
        self.iter_keys().count()
    }

    // Convenience methods for common patterns
    pub fn ctrl() -> Self {
        Self::from_modifiers([Modifier::Ctrl])
    }

    pub fn alt() -> Self {
        Self::from_modifiers([Modifier::Alt])
    }

    pub fn shift() -> Self {
        Self::from_modifiers([Modifier::Shift])
    }

    pub fn meta() -> Self {
        Self::from_modifiers([Modifier::Meta])
    }

    pub fn ctrl_shift() -> Self {
        Self::from_modifiers([Modifier::Ctrl, Modifier::Shift])
    }

    pub fn ctrl_alt() -> Self {
        Self::from_modifiers([Modifier::Ctrl, Modifier::Alt])
    }

    pub fn ctrl_alt_shift() -> Self {
        Self::from_modifiers([Modifier::Ctrl, Modifier::Alt, Modifier::Shift])
    }
}

use std::time::Duration;

/// An input combination consisting of a primary input and optional modifiers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InputCombo {
    /// The primary input (key, mouse button, or scroll).
    pub input: Input,
    /// The modifier keys to be held.
    pub modifiers: ModifierSet,
    /// Optional duration to hold the keys before releasing.
    /// If None, keys are pressed and released immediately (tap).
    pub hold_duration: Option<Duration>,
}

impl InputCombo {
    /// Create a new input combo with no modifiers (tap, no hold).
    pub fn new(input: impl Into<Input>) -> Self {
        Self {
            input: input.into(),
            modifiers: ModifierSet::new(),
            hold_duration: None,
        }
    }

    /// Create a new input combo with the given modifiers.
    pub fn with_modifiers(input: impl Into<Input>, modifiers: ModifierSet) -> Self {
        Self {
            input: input.into(),
            modifiers,
            hold_duration: None,
        }
    }

    /// Builder: set a hold duration for the combo.
    /// The keys will be held down for this duration before being released.
    pub fn hold(mut self, duration: Duration) -> Self {
        self.hold_duration = Some(duration);
        self
    }

    /// Builder: set hold duration in milliseconds.
    pub fn hold_ms(self, ms: u64) -> Self {
        self.hold(Duration::from_millis(ms))
    }

    /// Builder: set hold duration in seconds.
    pub fn hold_secs(self, secs: u64) -> Self {
        self.hold(Duration::from_secs(secs))
    }

    /// Check if this combo has a hold duration.
    pub fn is_held(&self) -> bool {
        self.hold_duration.is_some()
    }

    /// Create a combo that's just a modifier key press (e.g., just Shift).
    pub fn modifier_only(key: Key) -> Option<Self> {
        if key.is_modifier() {
            Some(Self::new(key))
        } else {
            None
        }
    }

    /// Builder: add left Ctrl modifier.
    pub fn lctrl(mut self) -> Self {
        self.modifiers.add_left(Modifier::Ctrl);
        self
    }

    /// Builder: add right Ctrl modifier.
    pub fn rctrl(mut self) -> Self {
        self.modifiers.add_right(Modifier::Ctrl);
        self
    }

    /// Builder: add Ctrl modifier (left variant).
    pub fn ctrl(mut self) -> Self {
        self.modifiers.add(Modifier::Ctrl);
        self
    }

    /// Builder: add left Alt modifier.
    pub fn lalt(mut self) -> Self {
        self.modifiers.add_left(Modifier::Alt);
        self
    }

    /// Builder: add right Alt modifier.
    pub fn ralt(mut self) -> Self {
        self.modifiers.add_right(Modifier::Alt);
        self
    }

    /// Builder: add Alt modifier (left variant).
    pub fn alt(mut self) -> Self {
        self.modifiers.add(Modifier::Alt);
        self
    }

    /// Builder: add left Shift modifier.
    pub fn lshift(mut self) -> Self {
        self.modifiers.add_left(Modifier::Shift);
        self
    }

    /// Builder: add right Shift modifier.
    pub fn rshift(mut self) -> Self {
        self.modifiers.add_right(Modifier::Shift);
        self
    }

    /// Builder: add Shift modifier (left variant).
    pub fn shift(mut self) -> Self {
        self.modifiers.add(Modifier::Shift);
        self
    }

    /// Builder: add left Meta modifier.
    pub fn lmeta(mut self) -> Self {
        self.modifiers.add_left(Modifier::Meta);
        self
    }

    /// Builder: add right Meta modifier.
    pub fn rmeta(mut self) -> Self {
        self.modifiers.add_right(Modifier::Meta);
        self
    }

    /// Builder: add Meta modifier (left variant).
    pub fn meta(mut self) -> Self {
        self.modifiers.add(Modifier::Meta);
        self
    }

    /// Check if this combo has any modifiers.
    pub fn has_modifiers(&self) -> bool {
        !self.modifiers.is_empty()
    }

    /// Check if the main input is a modifier key.
    pub fn is_modifier_only(&self) -> bool {
        matches!(self.input, Input::Key(k) if k.is_modifier()) && self.modifiers.is_empty()
    }
}

impl fmt::Display for InputCombo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mods: Vec<_> = self.modifiers.iter_keys().map(|k| k.to_string()).collect();
        if mods.is_empty() {
            write!(f, "{}", self.input)
        } else {
            write!(f, "{}+{}", mods.join("+"), self.input)
        }
    }
}

/// Convenience constructors for common key combos.
impl InputCombo {
    /// Ctrl+C
    pub fn copy() -> Self {
        Self::new(Key::C).ctrl()
    }

    /// Ctrl+V
    pub fn paste() -> Self {
        Self::new(Key::V).ctrl()
    }

    /// Ctrl+X
    pub fn cut() -> Self {
        Self::new(Key::X).ctrl()
    }

    /// Ctrl+Z
    pub fn undo() -> Self {
        Self::new(Key::Z).ctrl()
    }

    /// Ctrl+Y
    pub fn redo() -> Self {
        Self::new(Key::Y).ctrl()
    }

    /// Ctrl+S
    pub fn save() -> Self {
        Self::new(Key::S).ctrl()
    }

    /// Ctrl+A
    pub fn select_all() -> Self {
        Self::new(Key::A).ctrl()
    }

    /// Alt+Tab
    pub fn switch_window() -> Self {
        Self::new(Key::Tab).alt()
    }

    /// Alt+F4
    pub fn close_window() -> Self {
        Self::new(Key::F4).alt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_modifier_set() {
        let mut set = ModifierSet::new();
        assert!(set.is_empty());

        set.add(Modifier::Ctrl);
        set.add(Modifier::Shift);
        assert!(!set.is_empty());
        assert!(set.contains(Modifier::Ctrl));
        assert!(set.contains(Modifier::Shift));
        assert!(!set.contains(Modifier::Alt));

        let mods: Vec<_> = set.iter().collect();
        assert_eq!(mods.len(), 2);
    }

    #[test]
    fn test_modifier_left_right() {
        let mut set = ModifierSet::new();
        set.add_left(Modifier::Ctrl);
        set.add_right(Modifier::Shift);

        assert!(set.contains_left(Modifier::Ctrl));
        assert!(!set.contains_right(Modifier::Ctrl));
        assert!(!set.contains_left(Modifier::Shift));
        assert!(set.contains_right(Modifier::Shift));

        let keys: Vec<_> = set.iter_keys().collect();
        assert!(keys.contains(&Key::LCtrl));
        assert!(keys.contains(&Key::RShift));
    }

    #[test]
    fn test_modifier_as_key() {
        // Test pressing just Shift as a combo
        let combo = InputCombo::new(Key::LShift);
        assert!(combo.is_modifier_only());
        assert!(!combo.has_modifiers());

        // Test Ctrl+Shift
        let combo2 = InputCombo::new(Key::LShift).ctrl();
        assert!(!combo2.is_modifier_only());
        assert!(combo2.has_modifiers());
    }

    #[test]
    fn test_input_combo_display() {
        let combo = InputCombo::new(Key::C).ctrl();
        assert_eq!(combo.to_string(), "LCtrl+C");

        let combo2 = InputCombo::new(Key::V).ctrl().rshift();
        assert_eq!(combo2.to_string(), "LCtrl+RShift+V");

        let combo3 = InputCombo::new(Key::A);
        assert_eq!(combo3.to_string(), "A");

        let combo4 = InputCombo::new(Key::LShift);
        assert_eq!(combo4.to_string(), "LShift");
    }

    #[test]
    fn test_convenience_combos() {
        let copy = InputCombo::copy();
        assert!(copy.modifiers.contains(Modifier::Ctrl));
        assert!(matches!(copy.input, Input::Key(Key::C)));
    }

    #[test]
    fn test_key_is_modifier() {
        assert!(Key::LCtrl.is_modifier());
        assert!(Key::RShift.is_modifier());
        assert!(!Key::A.is_modifier());
        assert!(!Key::Space.is_modifier());
    }

    #[test]
    fn test_hold_duration() {
        let combo = InputCombo::new(Key::A);
        assert!(combo.hold_duration.is_none());
        assert!(!combo.is_held());

        let combo_held = InputCombo::new(Key::A).hold_ms(500);
        assert!(combo_held.is_held());
        assert_eq!(combo_held.hold_duration, Some(Duration::from_millis(500)));

        let combo_secs = InputCombo::new(Key::A).hold_secs(2);
        assert_eq!(combo_secs.hold_duration, Some(Duration::from_secs(2)));

        let combo_custom = InputCombo::new(Key::A).hold(Duration::from_micros(100));
        assert_eq!(combo_custom.hold_duration, Some(Duration::from_micros(100)));
    }

    #[test]
    fn test_hold_with_modifiers() {
        let combo = InputCombo::new(Key::A).ctrl().shift().hold_ms(1000);

        assert!(combo.modifiers.contains(Modifier::Ctrl));
        assert!(combo.modifiers.contains(Modifier::Shift));
        assert!(combo.is_held());
        assert_eq!(combo.hold_duration, Some(Duration::from_millis(1000)));
    }
}
