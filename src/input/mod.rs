// input/mod.rs
//! Input handling module — key/mouse input types, execution, and parsing.

mod adapter;
mod combo;
mod executor;
mod key;
mod modifiers;
mod parser;

#[cfg(target_os = "windows")]
mod windows;

pub use adapter::{
    INPUT_EXECUTE, INPUT_EXECUTE_SEQUENCE, INPUT_EXECUTE_STRING, INPUT_TYPE_TEXT, InputAdapter,
    InputBusExt, Sequence, TypeTextRequest,
};
pub use combo::{Action, InputCombo, MouseButton, ScrollDirection};
pub use executor::{DefaultExecutor, ExecuteError, ExecuteResult, InputExecutor, RawInputExecutor};
pub use key::Key;
pub use modifiers::Modifiers;
pub use parser::{DefaultInputParser, InputParser, ParseError};

#[cfg(target_os = "windows")]
pub use windows::key_from_vk;
