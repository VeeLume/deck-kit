// input/adapter.rs
//! Bus adapter for dispatching input combos to the platform executor.

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crossbeam_channel::Receiver;
use tracing::{debug, error, trace, warn};

use crate::adapters::{Adapter, AdapterError, AdapterHandle, AdapterResult, StartPolicy};
use crate::bus::Bus;
use crate::context::Context;
use crate::events::{ErasedTopic, TopicId};

use super::combo::InputCombo;
use super::executor::{DefaultExecutor, InputExecutor};
use super::parser::{DefaultInputParser, InputParser};

// ─── Topic IDs ───────────────────────────────────────────────────────────────

/// Execute a single `InputCombo`.
pub const INPUT_EXECUTE: TopicId<InputCombo> = TopicId::new("input.execute");

/// Execute a sequence of `InputCombo`s with a delay between each.
pub const INPUT_EXECUTE_SEQUENCE: TopicId<Sequence> = TopicId::new("input.execute_sequence");

/// Parse and execute a single combo string (e.g. `"Ctrl+C"`).
pub const INPUT_EXECUTE_STRING: TopicId<String> = TopicId::new("input.execute_string");

/// Type text using Unicode character input.
pub const INPUT_TYPE_TEXT: TopicId<TypeTextRequest> = TopicId::new("input.type_text");

// ─── Request types ────────────────────────────────────────────────────────────

/// A sequence of combos with a configurable inter-combo delay.
#[derive(Debug, Clone)]
pub struct Sequence {
    pub combos: Vec<InputCombo>,
    pub delay_ms: u64,
}

impl Sequence {
    pub fn new(combos: Vec<InputCombo>) -> Self {
        Self {
            combos,
            delay_ms: 50,
        }
    }

    pub fn with_delay(combos: Vec<InputCombo>, delay_ms: u64) -> Self {
        Self { combos, delay_ms }
    }
}

/// Request to type text character-by-character.
#[derive(Debug, Clone)]
pub struct TypeTextRequest {
    pub text: String,
    pub delay_ms: u64,
}

impl TypeTextRequest {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            delay_ms: 0,
        }
    }

    pub fn with_delay(text: impl Into<String>, delay_ms: u64) -> Self {
        Self {
            text: text.into(),
            delay_ms,
        }
    }
}

// ─── InputAdapter ─────────────────────────────────────────────────────────────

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
    pub fn new() -> Self {
        Self {
            policy: StartPolicy::Eager,
            parser: Arc::new(DefaultInputParser::new()),
            executor: Arc::new(DefaultExecutor::new()),
        }
    }

    pub fn with_policy(mut self, policy: StartPolicy) -> Self {
        self.policy = policy;
        self
    }

    pub fn with_parser(mut self, parser: impl InputParser + 'static) -> Self {
        self.parser = Arc::new(parser);
        self
    }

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

        let (shutdown_tx, shutdown_rx) = crossbeam_channel::bounded::<()>(1);

        let handle = thread::Builder::new()
            .name("input-adapter".into())
            .spawn(move || {
                debug!("Input adapter started");
                let worker = Worker { parser, executor };
                loop {
                    crossbeam_channel::select! {
                        recv(rx) -> msg => match msg {
                            Ok(event) => worker.process(&event),
                            Err(_)    => { debug!("Input adapter channel closed"); break; }
                        },
                        recv(shutdown_rx) -> _ => {
                            debug!("Input adapter received shutdown");
                            break;
                        }
                    }
                }
                debug!("Input adapter stopped");
            })
            .map_err(|e| {
                AdapterError::Init(format!("failed to spawn input-adapter thread: {e}"))
            })?;

        Ok(AdapterHandle::from_crossbeam(handle, shutdown_tx))
    }
}

struct Worker {
    parser: Arc<dyn InputParser>,
    executor: Arc<dyn InputExecutor>,
}

impl Worker {
    fn process(&self, event: &ErasedTopic) {
        if let Some(combo) = event.downcast(INPUT_EXECUTE) {
            trace!("execute combo: {combo}");
            if let Err(e) = self.executor.execute(combo) {
                error!("execute combo failed: {e}");
            }
            return;
        }

        if let Some(seq) = event.downcast(INPUT_EXECUTE_SEQUENCE) {
            trace!("execute sequence of {} combos", seq.combos.len());
            let delay = Duration::from_millis(seq.delay_ms);
            if let Err(e) = self.executor.execute_all(&seq.combos, delay) {
                error!("execute sequence failed: {e}");
            }
            return;
        }

        if let Some(s) = event.downcast(INPUT_EXECUTE_STRING) {
            trace!("execute string: {s}");
            match self.parser.parse_combo(s) {
                Ok(combo) => {
                    if let Err(e) = self.executor.execute(&combo) {
                        error!("execute parsed combo '{s}' failed: {e}");
                    }
                }
                Err(e) => warn!("parse combo '{s}' failed: {e}"),
            }
            return;
        }

        if let Some(req) = event.downcast(INPUT_TYPE_TEXT) {
            trace!("type text: {} chars", req.text.len());
            let delay = Duration::from_millis(req.delay_ms);
            if let Err(e) = self.executor.type_text(&req.text, delay) {
                error!("type text failed: {e}");
            }
        }
    }
}

// ─── InputBusExt ─────────────────────────────────────────────────────────────

/// Convenience extension trait for publishing input events on the bus.
pub trait InputBusExt {
    /// Execute a single combo (accepts anything that converts to `InputCombo`).
    fn execute(&self, combo: impl Into<InputCombo>);
    /// Execute a sequence of combos with `delay_ms` between each.
    fn execute_all(&self, combos: Vec<InputCombo>, delay_ms: u64);
    /// Parse and execute a combo string like `"Ctrl+C"`.
    fn execute_str(&self, combo: impl Into<String>);
    /// Type text with no inter-character delay.
    fn type_text(&self, text: impl Into<String>);
    /// Type text with `delay_ms` between each character.
    fn type_text_slow(&self, text: impl Into<String>, delay_ms: u64);
}

impl<B: Bus + ?Sized> InputBusExt for B {
    fn execute(&self, combo: impl Into<InputCombo>) {
        self.publish(Arc::new(ErasedTopic::new(INPUT_EXECUTE, combo.into())));
    }

    fn execute_all(&self, combos: Vec<InputCombo>, delay_ms: u64) {
        self.publish(Arc::new(ErasedTopic::new(
            INPUT_EXECUTE_SEQUENCE,
            Sequence::with_delay(combos, delay_ms),
        )));
    }

    fn execute_str(&self, combo: impl Into<String>) {
        self.publish(Arc::new(ErasedTopic::new(
            INPUT_EXECUTE_STRING,
            combo.into(),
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
