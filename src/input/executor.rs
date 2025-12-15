// input/executor.rs
//! Input execution traits and default implementations.
//!
//! Provides platform-specific execution of key/mouse inputs using scan codes
//! for layout-independent key presses.

use std::thread;
use std::time::Duration;

use super::{Input, InputCombo, Key, MouseButton, ScrollDirection};

/// Error type for input execution failures.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ExecuteError {
    #[error("platform not supported")]
    PlatformNotSupported,
    #[error("key not supported: {0:?}")]
    KeyNotSupported(Key),
    #[error("mouse button not supported: {0:?}")]
    MouseNotSupported(MouseButton),
    #[error("execution failed: {0}")]
    ExecutionFailed(String),
}

/// Result type for input execution.
pub type ExecuteResult<T = ()> = Result<T, ExecuteError>;

/// Trait for executing input combinations.
///
/// Implement this trait to provide platform-specific input execution.
///
/// Keys are sent using scan codes (physical key positions) rather than
/// virtual key codes, ensuring layout-independent behavior. This means
/// if you parse "Z" from a game config, the executor will press the
/// physical Z key regardless of the user's keyboard layout.
pub trait InputExecutor: Send + Sync {
    /// Press a key down without releasing.
    fn key_down(&self, key: Key) -> ExecuteResult;

    /// Release a key.
    fn key_up(&self, key: Key) -> ExecuteResult;

    /// Press and release a key.
    fn key_press(&self, key: Key) -> ExecuteResult {
        self.key_down(key)?;
        self.key_up(key)
    }

    /// Press a mouse button down.
    fn mouse_down(&self, button: MouseButton) -> ExecuteResult;

    /// Release a mouse button.
    fn mouse_up(&self, button: MouseButton) -> ExecuteResult;

    /// Click a mouse button (press and release).
    fn mouse_click(&self, button: MouseButton) -> ExecuteResult {
        self.mouse_down(button)?;
        self.mouse_up(button)
    }

    /// Double-click a mouse button.
    fn mouse_double_click(&self, button: MouseButton) -> ExecuteResult {
        self.mouse_click(button)?;
        thread::sleep(Duration::from_millis(50));
        self.mouse_click(button)
    }

    /// Scroll in a direction.
    fn scroll(&self, direction: ScrollDirection, amount: i32) -> ExecuteResult;

    /// Execute an input (key, mouse, or scroll).
    fn execute_input(&self, input: &Input) -> ExecuteResult {
        match input {
            Input::Key(k) => self.key_press(*k),
            Input::Mouse(m) => self.mouse_click(*m),
            Input::Scroll(s) => self.scroll(*s, 1),
        }
    }

    /// Execute an input combo (with modifiers).
    ///
    /// This presses all modifier keys, executes the main input, then releases modifiers.
    /// If the combo has a hold_duration set, keys are held for that duration before release.
    fn execute_combo(&self, combo: &InputCombo) -> ExecuteResult {
        // Press modifier keys
        let modifier_keys: Vec<_> = combo.modifiers.iter_keys().collect();
        for key in &modifier_keys {
            self.key_down(*key)?;
        }

        // Small delay to ensure modifiers are registered
        if !modifier_keys.is_empty() {
            thread::sleep(Duration::from_millis(10));
        }

        // Press the main input (key down or mouse down)
        match &combo.input {
            Input::Key(k) => {
                self.key_down(*k)?;
            }
            Input::Mouse(m) => {
                self.mouse_down(*m)?;
            }
            Input::Scroll(s) => {
                self.scroll(*s, 1)?;
            }
        };

        // Hold for the specified duration if set
        if let Some(hold_duration) = combo.hold_duration {
            thread::sleep(hold_duration);
        }

        // Release main input
        match &combo.input {
            Input::Key(k) => {
                self.key_up(*k)?;
            }
            Input::Mouse(m) => {
                self.mouse_up(*m)?;
            }
            Input::Scroll(_) => {
                // Scroll is instantaneous, no release needed
            }
        }

        // Small delay before releasing modifiers
        if !modifier_keys.is_empty() {
            thread::sleep(Duration::from_millis(10));
        }

        // Release modifier keys (in reverse order)
        for key in modifier_keys.into_iter().rev() {
            self.key_up(key)?;
        }

        Ok(())
    }

    /// Execute multiple combos in sequence.
    fn execute_sequence(&self, combos: &[InputCombo], delay_ms: u64) -> ExecuteResult {
        for (i, combo) in combos.iter().enumerate() {
            self.execute_combo(combo)?;
            if i < combos.len() - 1 && delay_ms > 0 {
                thread::sleep(Duration::from_millis(delay_ms));
            }
        }
        Ok(())
    }

    /// Move the mouse to absolute coordinates.
    fn mouse_move_to(&self, x: i32, y: i32) -> ExecuteResult;

    /// Move the mouse by relative offset.
    fn mouse_move_by(&self, dx: i32, dy: i32) -> ExecuteResult;

    /// Type a string of text using Unicode character input.
    ///
    /// This method types text character-by-character using the system's
    /// Unicode input mechanism. This is layout-independent and can type
    /// any Unicode character.
    ///
    /// # Arguments
    /// * `text` - The text to type
    /// * `delay_ms` - Delay in milliseconds between each character (0 for no delay)
    fn type_text(&self, text: &str, delay_ms: u64) -> ExecuteResult;

    /// Type a single Unicode character.
    fn type_char(&self, c: char) -> ExecuteResult;
}

// ============================================================================
// Windows Implementation using Scan Codes
// ============================================================================

#[cfg(target_os = "windows")]
mod windows_impl {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS,
        MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
        MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
        MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
        SendInput, VIRTUAL_KEY,
    };

    /// Default executor using Windows SendInput API with scan codes.
    ///
    /// Uses hardware scan codes instead of virtual key codes for layout-independent
    /// key presses. This ensures that pressing "Z" will always press the physical
    /// Z key on a US QWERTY layout, regardless of what character that produces
    /// on the user's actual keyboard layout.
    #[derive(Debug, Clone, Default)]
    pub struct WindowsInputExecutor;

    impl WindowsInputExecutor {
        pub fn new() -> Self {
            Self
        }

        /// Get the hardware scan code for a key.
        ///
        /// Scan codes represent physical key positions on the keyboard,
        /// independent of the keyboard layout.
        fn key_to_scan_code(key: Key) -> Option<u16> {
            // Scan codes based on US QWERTY keyboard (Set 1 / XT scan codes)
            // Extended keys have 0xE0 prefix, represented here with bit 8 set
            let code = match key {
                // Letters (physical positions)
                Key::A => 0x1E,
                Key::B => 0x30,
                Key::C => 0x2E,
                Key::D => 0x20,
                Key::E => 0x12,
                Key::F => 0x21,
                Key::G => 0x22,
                Key::H => 0x23,
                Key::I => 0x17,
                Key::J => 0x24,
                Key::K => 0x25,
                Key::L => 0x26,
                Key::M => 0x32,
                Key::N => 0x31,
                Key::O => 0x18,
                Key::P => 0x19,
                Key::Q => 0x10,
                Key::R => 0x13,
                Key::S => 0x1F,
                Key::T => 0x14,
                Key::U => 0x16,
                Key::V => 0x2F,
                Key::W => 0x11,
                Key::X => 0x2D,
                Key::Y => 0x15,
                Key::Z => 0x2C,

                // Number row
                Key::Num1 => 0x02,
                Key::Num2 => 0x03,
                Key::Num3 => 0x04,
                Key::Num4 => 0x05,
                Key::Num5 => 0x06,
                Key::Num6 => 0x07,
                Key::Num7 => 0x08,
                Key::Num8 => 0x09,
                Key::Num9 => 0x0A,
                Key::Num0 => 0x0B,

                // Function keys
                Key::F1 => 0x3B,
                Key::F2 => 0x3C,
                Key::F3 => 0x3D,
                Key::F4 => 0x3E,
                Key::F5 => 0x3F,
                Key::F6 => 0x40,
                Key::F7 => 0x41,
                Key::F8 => 0x42,
                Key::F9 => 0x43,
                Key::F10 => 0x44,
                Key::F11 => 0x57,
                Key::F12 => 0x58,
                Key::F13 => 0x64,
                Key::F14 => 0x65,
                Key::F15 => 0x66,
                Key::F16 => 0x67,
                Key::F17 => 0x68,
                Key::F18 => 0x69,
                Key::F19 => 0x6A,
                Key::F20 => 0x6B,
                Key::F21 => 0x6C,
                Key::F22 => 0x6D,
                Key::F23 => 0x6E,
                Key::F24 => 0x76,

                // Navigation (extended keys - 0xE0 prefix)
                Key::Up => 0xE048,
                Key::Down => 0xE050,
                Key::Left => 0xE04B,
                Key::Right => 0xE04D,
                Key::Home => 0xE047,
                Key::End => 0xE04F,
                Key::PageUp => 0xE049,
                Key::PageDown => 0xE051,
                Key::Insert => 0xE052,
                Key::Delete => 0xE053,

                // Editing keys
                Key::Backspace => 0x0E,
                Key::Enter => 0x1C,
                Key::Tab => 0x0F,
                Key::Space => 0x39,
                Key::Escape => 0x01,

                // Punctuation (physical positions)
                Key::Minus => 0x0C,        // - key
                Key::Equals => 0x0D,       // = key
                Key::LeftBracket => 0x1A,  // [ key
                Key::RightBracket => 0x1B, // ] key
                Key::Backslash => 0x2B,    // \ key
                Key::Semicolon => 0x27,    // ; key
                Key::Quote => 0x28,        // ' key
                Key::Grave => 0x29,        // ` key
                Key::Comma => 0x33,        // , key
                Key::Period => 0x34,       // . key
                Key::Slash => 0x35,        // / key

                // Numpad
                Key::Numpad0 => 0x52,
                Key::Numpad1 => 0x4F,
                Key::Numpad2 => 0x50,
                Key::Numpad3 => 0x51,
                Key::Numpad4 => 0x4B,
                Key::Numpad5 => 0x4C,
                Key::Numpad6 => 0x4D,
                Key::Numpad7 => 0x47,
                Key::Numpad8 => 0x48,
                Key::Numpad9 => 0x49,
                Key::NumpadAdd => 0x4E,
                Key::NumpadSubtract => 0x4A,
                Key::NumpadMultiply => 0x37,
                Key::NumpadDivide => 0xE035, // Extended
                Key::NumpadEnter => 0xE01C,  // Extended
                Key::NumpadDecimal => 0x53,
                Key::NumLock => 0x45,

                // Modifier keys (left)
                Key::LCtrl => 0x1D,
                Key::LAlt => 0x38,
                Key::LShift => 0x2A,
                Key::LMeta => 0xE05B, // Extended (Left Windows)

                // Modifier keys (right)
                Key::RCtrl => 0xE01D, // Extended
                Key::RAlt => 0xE038,  // Extended
                Key::RShift => 0x36,
                Key::RMeta => 0xE05C, // Extended (Right Windows)

                // Lock keys
                Key::CapsLock => 0x3A,
                Key::ScrollLock => 0x46,

                // System keys
                Key::PrintScreen => 0xE037, // Extended (complicated key, using basic code)
                Key::Pause => 0x45,         // Note: Pause has special handling

                // Media keys (extended)
                Key::MediaPlayPause => 0xE022,
                Key::MediaStop => 0xE024,
                Key::MediaNext => 0xE019,
                Key::MediaPrev => 0xE010,
                Key::VolumeUp => 0xE030,
                Key::VolumeDown => 0xE02E,
                Key::VolumeMute => 0xE020,

                // Browser keys (extended)
                Key::BrowserBack => 0xE06A,
                Key::BrowserForward => 0xE069,
                Key::BrowserRefresh => 0xE067,
                Key::BrowserHome => 0xE032,

                // Misc
                Key::ContextMenu => 0xE05D, // Extended (Application key)
                Key::Sleep => 0xE05F,
                Key::Wake => 0xE063,
            };

            Some(code)
        }

        /// Check if a scan code is an extended key (has 0xE0 prefix).
        fn is_extended(scan_code: u16) -> bool {
            (scan_code & 0xFF00) == 0xE000
        }

        fn send_key_event(scan_code: u16, key_up: bool) -> ExecuteResult {
            let is_extended = Self::is_extended(scan_code);
            let scan = (scan_code & 0xFF) as u16;

            let mut flags = KEYEVENTF_SCANCODE;
            if is_extended {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            if key_up {
                flags |= KEYEVENTF_KEYUP;
            }

            let input = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0), // Not using VK, using scan code
                        wScan: scan,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };

            let result = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
            if result == 0 {
                return Err(ExecuteError::ExecutionFailed("SendInput failed".into()));
            }
            Ok(())
        }

        fn send_mouse_event(
            flags: MOUSE_EVENT_FLAGS,
            data: i32,
            dx: i32,
            dy: i32,
        ) -> ExecuteResult {
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx,
                        dy,
                        mouseData: data as u32,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };

            let result = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
            if result == 0 {
                return Err(ExecuteError::ExecutionFailed("SendInput failed".into()));
            }
            Ok(())
        }
    }

    impl InputExecutor for WindowsInputExecutor {
        fn key_down(&self, key: Key) -> ExecuteResult {
            let scan_code =
                Self::key_to_scan_code(key).ok_or(ExecuteError::KeyNotSupported(key))?;
            Self::send_key_event(scan_code, false)
        }

        fn key_up(&self, key: Key) -> ExecuteResult {
            let scan_code =
                Self::key_to_scan_code(key).ok_or(ExecuteError::KeyNotSupported(key))?;
            Self::send_key_event(scan_code, true)
        }

        fn mouse_down(&self, button: MouseButton) -> ExecuteResult {
            let (flags, data) = match button {
                MouseButton::Left => (MOUSEEVENTF_LEFTDOWN, 0),
                MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, 0),
                MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, 0),
                MouseButton::X1 => (MOUSEEVENTF_XDOWN, 1),
                MouseButton::X2 => (MOUSEEVENTF_XDOWN, 2),
            };
            Self::send_mouse_event(flags, data, 0, 0)
        }

        fn mouse_up(&self, button: MouseButton) -> ExecuteResult {
            let (flags, data) = match button {
                MouseButton::Left => (MOUSEEVENTF_LEFTUP, 0),
                MouseButton::Right => (MOUSEEVENTF_RIGHTUP, 0),
                MouseButton::Middle => (MOUSEEVENTF_MIDDLEUP, 0),
                MouseButton::X1 => (MOUSEEVENTF_XUP, 1),
                MouseButton::X2 => (MOUSEEVENTF_XUP, 2),
            };
            Self::send_mouse_event(flags, data, 0, 0)
        }

        fn scroll(&self, direction: ScrollDirection, amount: i32) -> ExecuteResult {
            let wheel_delta = 120 * amount;
            match direction {
                ScrollDirection::Up => Self::send_mouse_event(MOUSEEVENTF_WHEEL, wheel_delta, 0, 0),
                ScrollDirection::Down => {
                    Self::send_mouse_event(MOUSEEVENTF_WHEEL, -wheel_delta, 0, 0)
                }
                ScrollDirection::Left => {
                    Self::send_mouse_event(MOUSEEVENTF_HWHEEL, -wheel_delta, 0, 0)
                }
                ScrollDirection::Right => {
                    Self::send_mouse_event(MOUSEEVENTF_HWHEEL, wheel_delta, 0, 0)
                }
            }
        }

        fn mouse_move_to(&self, x: i32, y: i32) -> ExecuteResult {
            // Convert to normalized absolute coordinates (0-65535)
            let screen_width = unsafe {
                windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                    windows::Win32::UI::WindowsAndMessaging::SM_CXSCREEN,
                )
            };
            let screen_height = unsafe {
                windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                    windows::Win32::UI::WindowsAndMessaging::SM_CYSCREEN,
                )
            };

            let norm_x = (x * 65535) / screen_width;
            let norm_y = (y * 65535) / screen_height;

            Self::send_mouse_event(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, 0, norm_x, norm_y)
        }

        fn mouse_move_by(&self, dx: i32, dy: i32) -> ExecuteResult {
            Self::send_mouse_event(MOUSEEVENTF_MOVE, 0, dx, dy)
        }

        fn type_char(&self, c: char) -> ExecuteResult {
            // For characters in the BMP (Basic Multilingual Plane), we can send directly
            // For characters outside BMP, we need to send surrogate pairs
            let mut utf16_buf = [0u16; 2];
            let utf16 = c.encode_utf16(&mut utf16_buf);

            for code_unit in utf16.iter().copied() {
                // Key down
                let input_down = INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(0),
                            wScan: code_unit,
                            dwFlags: KEYEVENTF_UNICODE,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                };

                // Key up
                let input_up = INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(0),
                            wScan: code_unit,
                            dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                };

                let inputs = [input_down, input_up];
                let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
                if sent != 2 {
                    return Err(ExecuteError::ExecutionFailed(format!(
                        "Failed to type character '{}'",
                        c
                    )));
                }
            }

            Ok(())
        }

        fn type_text(&self, text: &str, delay_ms: u64) -> ExecuteResult {
            for (i, c) in text.chars().enumerate() {
                self.type_char(c)?;
                if delay_ms > 0 && i < text.chars().count() - 1 {
                    thread::sleep(Duration::from_millis(delay_ms));
                }
            }
            Ok(())
        }
    }
}

#[cfg(target_os = "windows")]
pub use windows_impl::WindowsInputExecutor;

/// Type alias for the platform-specific default executor.
#[cfg(target_os = "windows")]
pub type DefaultInputExecutor = WindowsInputExecutor;

// ============================================================================
// Stub implementation for non-Windows platforms
// ============================================================================

#[cfg(not(target_os = "windows"))]
mod stub_impl {
    use super::*;

    /// Stub executor for unsupported platforms.
    ///
    /// All methods return `PlatformNotSupported` error.
    #[derive(Debug, Clone, Default)]
    pub struct StubInputExecutor;

    impl StubInputExecutor {
        pub fn new() -> Self {
            Self
        }
    }

    impl InputExecutor for StubInputExecutor {
        fn key_down(&self, _key: Key) -> ExecuteResult {
            Err(ExecuteError::PlatformNotSupported)
        }

        fn key_up(&self, _key: Key) -> ExecuteResult {
            Err(ExecuteError::PlatformNotSupported)
        }

        fn mouse_down(&self, _button: MouseButton) -> ExecuteResult {
            Err(ExecuteError::PlatformNotSupported)
        }

        fn mouse_up(&self, _button: MouseButton) -> ExecuteResult {
            Err(ExecuteError::PlatformNotSupported)
        }

        fn scroll(&self, _direction: ScrollDirection, _amount: i32) -> ExecuteResult {
            Err(ExecuteError::PlatformNotSupported)
        }

        fn mouse_move_to(&self, _x: i32, _y: i32) -> ExecuteResult {
            Err(ExecuteError::PlatformNotSupported)
        }

        fn mouse_move_by(&self, _dx: i32, _dy: i32) -> ExecuteResult {
            Err(ExecuteError::PlatformNotSupported)
        }

        fn type_char(&self, _c: char) -> ExecuteResult {
            Err(ExecuteError::PlatformNotSupported)
        }

        fn type_text(&self, _text: &str, _delay_ms: u64) -> ExecuteResult {
            Err(ExecuteError::PlatformNotSupported)
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub use stub_impl::StubInputExecutor;

#[cfg(not(target_os = "windows"))]
pub type DefaultInputExecutor = StubInputExecutor;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::InputCombo;

    #[test]
    fn test_executor_creation() {
        let _executor = DefaultInputExecutor::new();
    }

    #[test]
    fn test_combo_with_modifiers() {
        // Just testing the combo structure, not actual execution
        let combo = InputCombo::new(Key::C).lctrl();
        let keys: Vec<_> = combo.modifiers.iter_keys().collect();
        assert_eq!(keys, vec![Key::LCtrl]);
    }

    #[test]
    fn test_modifier_only_combo() {
        let combo = InputCombo::new(Key::LShift);
        assert!(combo.is_modifier_only());
    }
}
