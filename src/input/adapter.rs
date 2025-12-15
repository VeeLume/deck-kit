// input/adapter.rs
//! Default input adapter for executing input combos via the event bus.
//!
//! This adapter provides an easy way to integrate input execution into
//! the Stream Deck plugin architecture. It listens for input execution
//! requests and executes them using the platform's default executor.
//!
//! # Example
//!
//! ```ignore
//! use streamdeck_lib::input::{InputAdapter, INPUT_EXECUTE, InputCombo, Key};
//! use streamdeck_lib::events::{TopicId, ErasedTopic};
//!
//! // Register the adapter with the runtime
//! let adapter = InputAdapter::new();
//!
//! // From elsewhere, send an input execution request via the bus:
//! bus.publish_t(INPUT_EXECUTE, InputCombo::new(Key::A).ctrl());
//! ```

use std::sync::Arc;
use std::thread;

use crossbeam_channel::Receiver;
use tracing::{debug, error, trace, warn};

use crate::adapters::{Adapter, AdapterError, AdapterHandle, AdapterResult, StartPolicy};
use crate::bus::Bus;
use crate::context::Context;
use crate::events::{ErasedTopic, TopicId};

use super::{DefaultInputExecutor, DefaultInputParser, InputCombo, InputExecutor, InputParser};

// ============================================================================
// Topic IDs for input events
// ============================================================================

/// Topic for requesting execution of an InputCombo.
pub const INPUT_EXECUTE: TopicId<InputCombo> = TopicId::new("input.execute");

/// Topic for requesting execution of multiple InputCombos in sequence.
pub const INPUT_EXECUTE_SEQUENCE: TopicId<InputSequence> = TopicId::new("input.execute_sequence");

/// Topic for requesting execution of a combo string (will be parsed).
pub const INPUT_EXECUTE_STRING: TopicId<String> = TopicId::new("input.execute_string");

/// Topic for requesting execution of multiple combo strings in sequence.
pub const INPUT_EXECUTE_STRING_SEQUENCE: TopicId<StringSequence> =
    TopicId::new("input.execute_string_sequence");

/// Topic for typing text using Unicode character input.
pub const INPUT_TYPE_TEXT: TopicId<TypeTextRequest> = TopicId::new("input.type_text");

// ============================================================================
// Request types
// ============================================================================

/// A sequence of input combos with optional delay between them.
#[derive(Debug, Clone)]
pub struct InputSequence {
    /// The combos to execute in order.
    pub combos: Vec<InputCombo>,
    /// Delay in milliseconds between each combo.
    pub delay_ms: u64,
}

impl InputSequence {
    /// Create a new sequence with default 50ms delay.
    pub fn new(combos: Vec<InputCombo>) -> Self {
        Self {
            combos,
            delay_ms: 50,
        }
    }

    /// Create a new sequence with a custom delay.
    pub fn with_delay(combos: Vec<InputCombo>, delay_ms: u64) -> Self {
        Self { combos, delay_ms }
    }

    /// Create from an iterator of combos.
    pub fn from_iter(iter: impl IntoIterator<Item = InputCombo>) -> Self {
        Self::new(iter.into_iter().collect())
    }
}

/// A sequence of combo strings with optional delay between them.
#[derive(Debug, Clone)]
pub struct StringSequence {
    /// The combo strings to parse and execute in order.
    pub combos: Vec<String>,
    /// Delay in milliseconds between each combo.
    pub delay_ms: u64,
}

impl StringSequence {
    /// Create a new sequence with default 50ms delay.
    pub fn new(combos: Vec<String>) -> Self {
        Self {
            combos,
            delay_ms: 50,
        }
    }

    /// Create a new sequence with a custom delay.
    pub fn with_delay(combos: Vec<String>, delay_ms: u64) -> Self {
        Self { combos, delay_ms }
    }

    /// Create from string slices.
    pub fn from_strs(strs: &[&str]) -> Self {
        Self::new(strs.iter().map(|s| s.to_string()).collect())
    }

    /// Create from an iterator of strings.
    pub fn from_iter(iter: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self::new(iter.into_iter().map(|s| s.into()).collect())
    }
}

/// Request to type text using Unicode character input.
#[derive(Debug, Clone)]
pub struct TypeTextRequest {
    /// The text to type.
    pub text: String,
    /// Delay in milliseconds between each character (0 for no delay).
    pub delay_ms: u64,
}

impl TypeTextRequest {
    /// Create a new text typing request with no delay between characters.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            delay_ms: 0,
        }
    }

    /// Create a new text typing request with a specified delay between characters.
    pub fn with_delay(text: impl Into<String>, delay_ms: u64) -> Self {
        Self {
            text: text.into(),
            delay_ms,
        }
    }
}

// ============================================================================
// InputAdapter
// ============================================================================

/// Default adapter for executing input combos.
///
/// This adapter listens for input execution requests on the bus and executes
/// them using the platform's default executor.
///
/// # Topics
///
/// The adapter listens on the following topics:
/// - `INPUT_EXECUTE` - Execute a single `InputCombo`
/// - `INPUT_EXECUTE_SEQUENCE` - Execute multiple `InputCombo`s in sequence
/// - `INPUT_EXECUTE_STRING` - Parse and execute a combo string like "Ctrl+C"
/// - `INPUT_EXECUTE_STRING_SEQUENCE` - Parse and execute multiple combo strings
///
/// # Example
///
/// ```ignore
/// use streamdeck_lib::input::{InputAdapter, INPUT_EXECUTE, InputCombo, Key};
///
/// // Create and register the adapter
/// let adapter = InputAdapter::new();
///
/// // The adapter will be started by the runtime and listen for requests
/// ```
pub struct InputAdapter {
    policy: StartPolicy,
    parser: Arc<dyn InputParser>,
    executor: Arc<dyn InputExecutor>,
}

impl Default for InputAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl InputAdapter {
    /// Create a new input adapter with default parser and executor.
    pub fn new() -> Self {
        Self {
            policy: StartPolicy::Eager,
            parser: Arc::new(DefaultInputParser::new()),
            executor: Arc::new(DefaultInputExecutor::new()),
        }
    }

    /// Set the start policy for this adapter.
    pub fn with_policy(mut self, policy: StartPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Use a custom parser for parsing combo strings.
    pub fn with_parser(mut self, parser: impl InputParser + 'static) -> Self {
        self.parser = Arc::new(parser);
        self
    }

    /// Use a custom executor for executing combos.
    pub fn with_executor(mut self, executor: impl InputExecutor + 'static) -> Self {
        self.executor = Arc::new(executor);
        self
    }
}

impl Adapter for InputAdapter {
    fn name(&self) -> &'static str {
        "input"
    }

    fn policy(&self) -> StartPolicy {
        self.policy
    }

    fn topics(&self) -> &'static [&'static str] {
        &[
            "input.execute",
            "input.execute_sequence",
            "input.execute_string",
            "input.execute_string_sequence",
            "input.type_text",
        ]
    }

    fn start(
        &self,
        _cx: &Context,
        _bus: Arc<dyn Bus>,
        rx: Receiver<Arc<ErasedTopic>>,
    ) -> AdapterResult {
        let parser = Arc::clone(&self.parser);
        let executor = Arc::clone(&self.executor);

        // Create shutdown channel
        let (shutdown_tx, shutdown_rx) = crossbeam_channel::bounded::<()>(1);

        let handle = thread::Builder::new()
            .name("input-adapter".into())
            .spawn(move || {
                debug!("Input adapter started");

                // Create a local adapter instance for processing
                let adapter = InputAdapterWorker { parser, executor };

                loop {
                    crossbeam_channel::select! {
                        recv(rx) -> msg => {
                            match msg {
                                Ok(event) => adapter.process_event(&event),
                                Err(_) => {
                                    debug!("Input adapter channel closed");
                                    break;
                                }
                            }
                        }
                        recv(shutdown_rx) -> _ => {
                            debug!("Input adapter received shutdown signal");
                            break;
                        }
                    }
                }

                debug!("Input adapter stopped");
            })
            .map_err(|e| {
                AdapterError::Init(format!("Failed to spawn input adapter thread: {}", e))
            })?;

        Ok(AdapterHandle::from_crossbeam(handle, shutdown_tx))
    }
}

/// Internal worker struct for the adapter thread.
struct InputAdapterWorker {
    parser: Arc<dyn InputParser>,
    executor: Arc<dyn InputExecutor>,
}

impl InputAdapterWorker {
    fn process_event(&self, event: &ErasedTopic) {
        // Single combo execution
        if let Some(combo) = event.downcast(INPUT_EXECUTE) {
            trace!("Executing combo: {:?}", combo);
            if let Err(e) = self.executor.execute_combo(combo) {
                error!("Failed to execute combo: {}", e);
            }
            return;
        }

        // Sequence execution
        if let Some(seq) = event.downcast(INPUT_EXECUTE_SEQUENCE) {
            trace!("Executing sequence of {} combos", seq.combos.len());
            if let Err(e) = self.executor.execute_sequence(&seq.combos, seq.delay_ms) {
                error!("Failed to execute sequence: {}", e);
            }
            return;
        }

        // String parsing and execution
        if let Some(combo_str) = event.downcast(INPUT_EXECUTE_STRING) {
            trace!("Parsing and executing: {}", combo_str);
            match self.parser.parse_combo(combo_str) {
                Ok(combo) => {
                    if let Err(e) = self.executor.execute_combo(&combo) {
                        error!("Failed to execute parsed combo '{}': {}", combo_str, e);
                    }
                }
                Err(e) => {
                    warn!("Failed to parse combo '{}': {}", combo_str, e);
                }
            }
            return;
        }

        // String sequence parsing and execution
        if let Some(seq) = event.downcast(INPUT_EXECUTE_STRING_SEQUENCE) {
            trace!("Parsing and executing {} combo strings", seq.combos.len());
            let mut parsed = Vec::with_capacity(seq.combos.len());
            for combo_str in &seq.combos {
                match self.parser.parse_combo(combo_str) {
                    Ok(combo) => parsed.push(combo),
                    Err(e) => {
                        warn!("Failed to parse combo '{}': {}, skipping", combo_str, e);
                    }
                }
            }
            if !parsed.is_empty() {
                if let Err(e) = self.executor.execute_sequence(&parsed, seq.delay_ms) {
                    error!("Failed to execute parsed sequence: {}", e);
                }
            }
            return;
        }

        // Text typing
        if let Some(req) = event.downcast(INPUT_TYPE_TEXT) {
            trace!("Typing text: {} chars", req.text.len());
            if let Err(e) = self.executor.type_text(&req.text, req.delay_ms) {
                error!("Failed to type text: {}", e);
            }
        }
    }
}

// ============================================================================
// Convenience functions for publishing input events
// ============================================================================

/// Extension trait for easily publishing input events to the bus.
pub trait InputBusExt {
    /// Execute a single input combo.
    fn execute_combo(&self, combo: InputCombo);

    /// Execute a sequence of input combos.
    fn execute_sequence(&self, combos: Vec<InputCombo>, delay_ms: u64);

    /// Parse and execute a combo string like "Ctrl+C".
    fn execute_string(&self, combo: impl Into<String>);

    /// Parse and execute a sequence of combo strings.
    fn execute_string_sequence(&self, combos: &[&str], delay_ms: u64);

    /// Type a string of text using Unicode character input.
    ///
    /// This types text character-by-character, which works with any Unicode
    /// character and is independent of keyboard layout.
    ///
    /// # Arguments
    /// * `text` - The text to type
    fn type_text(&self, text: impl Into<String>);

    /// Type a string of text with a delay between each character.
    ///
    /// # Arguments
    /// * `text` - The text to type
    /// * `delay_ms` - Delay in milliseconds between each character
    fn type_text_slow(&self, text: impl Into<String>, delay_ms: u64);
}

impl<B: Bus + ?Sized> InputBusExt for B {
    fn execute_combo(&self, combo: InputCombo) {
        self.publish(Arc::new(ErasedTopic::new(INPUT_EXECUTE, combo)));
    }

    fn execute_sequence(&self, combos: Vec<InputCombo>, delay_ms: u64) {
        self.publish(Arc::new(ErasedTopic::new(
            INPUT_EXECUTE_SEQUENCE,
            InputSequence::with_delay(combos, delay_ms),
        )));
    }

    fn execute_string(&self, combo: impl Into<String>) {
        self.publish(Arc::new(ErasedTopic::new(
            INPUT_EXECUTE_STRING,
            combo.into(),
        )));
    }

    fn execute_string_sequence(&self, combos: &[&str], delay_ms: u64) {
        self.publish(Arc::new(ErasedTopic::new(
            INPUT_EXECUTE_STRING_SEQUENCE,
            StringSequence::with_delay(combos.iter().map(|s| s.to_string()).collect(), delay_ms),
        )));
    }

    fn type_text(&self, text: impl Into<String>) {
        self.publish(Arc::new(ErasedTopic::new(
            INPUT_TYPE_TEXT,
            TypeTextRequest::new(text),
        )));
    }

    fn type_text_slow(&self, text: impl Into<String>, delay_ms: u64) {
        self.publish(Arc::new(ErasedTopic::new(
            INPUT_TYPE_TEXT,
            TypeTextRequest::with_delay(text, delay_ms),
        )));
    }
}
