// input/mod.rs
//! Input handling module for parsing, executing and serializing key/mouse inputs.
//!
//! This module provides:
//! - Platform-agnostic key and mouse button types
//! - Input combinations (combos) with modifiers
//! - Traits for parsing, serializing, and executing inputs
//! - Default implementations for common use cases
//! - A default adapter for integrating with the event bus

mod adapter;
mod executor;
mod parser;
mod serializer;
mod types;

pub use adapter::*;
pub use executor::*;
pub use parser::*;
pub use serializer::*;
pub use types::*;
