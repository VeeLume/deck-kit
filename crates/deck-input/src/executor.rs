// input/executor.rs
//! Input execution traits and error types.

use std::thread;
use std::time::Duration;

use super::combo::{Action, InputCombo, MouseButton, ScrollDirection};
use super::key::Key;

// ─── Error / Result ──────────────────────────────────────────────────────────

/// Error type for input execution failures.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ExecuteError {
    #[error("platform not supported")]
    PlatformNotSupported,
    #[error("key not supported: {0}")]
    KeyNotSupported(Key),
    #[error("mouse button not supported: {0:?}")]
    MouseNotSupported(MouseButton),
    #[error("execution failed: {0}")]
    ExecutionFailed(String),
}

/// Result type for input execution.
pub type ExecuteResult<T = ()> = Result<T, ExecuteError>;

// ─── High-level trait ────────────────────────────────────────────────────────

/// High-level trait for executing input combos.
///
/// Implement this for a platform executor.  For direct key/mouse control see
/// [`RawInputExecutor`].
pub trait InputExecutor: Send + Sync {
    /// Execute a single combo (press modifiers, press action, hold, release).
    fn execute(&self, combo: &InputCombo) -> ExecuteResult;

    /// Execute a slice of combos with a fixed delay between each.
    fn execute_all(&self, combos: &[InputCombo], delay: Duration) -> ExecuteResult {
        for (i, combo) in combos.iter().enumerate() {
            self.execute(combo)?;
            if i < combos.len() - 1 {
                thread::sleep(delay);
            }
        }
        Ok(())
    }

    /// Type `text` character-by-character, sleeping `char_delay` between chars.
    fn type_text(&self, text: &str, char_delay: Duration) -> ExecuteResult;
}

// ─── Low-level trait ─────────────────────────────────────────────────────────

/// Low-level escape hatch for individual key/mouse events.
///
/// Prefer [`InputExecutor`] for normal use.  This trait gives full control
/// over press/release timing and raw mouse movement.
pub trait RawInputExecutor: InputExecutor {
    fn key_down(&self, key: Key) -> ExecuteResult;
    fn key_up(&self, key: Key) -> ExecuteResult;
    fn mouse_down(&self, button: MouseButton) -> ExecuteResult;
    fn mouse_up(&self, button: MouseButton) -> ExecuteResult;
    fn mouse_move_to(&self, x: i32, y: i32) -> ExecuteResult;
    fn mouse_move_by(&self, dx: i32, dy: i32) -> ExecuteResult;
    fn scroll(&self, direction: ScrollDirection, amount: i32) -> ExecuteResult;
}

// ─── Platform aliases ────────────────────────────────────────────────────────

#[cfg(target_os = "windows")]
pub use super::windows::WindowsInputExecutor;

#[cfg(not(target_os = "windows"))]
pub use super::stub::StubInputExecutor;

/// The default executor for the current platform.
#[cfg(target_os = "windows")]
pub type DefaultExecutor = WindowsInputExecutor;

/// The default executor for the current platform.
#[cfg(not(target_os = "windows"))]
pub type DefaultExecutor = StubInputExecutor;
