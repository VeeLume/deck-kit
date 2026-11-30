// capability/setup/mod.rs — setup flows (the `config-flow` capability kind) and reading what they stored.
//!
//! A setup flow asks the user once for what the plugin needs to run (a server address, an
//! API key, an account) in a dialog Macro Deck renders, and Macro Deck stores the answers
//! as a *config entry*. The plugin reads its entries at runtime with `cx.md().config_*`,
//! and hears about changes through [`HookEvent::ConfigChanged`](crate::HookEvent).
//!
//! This is the Macro Deck counterpart of a Stream Deck plugin's global settings: per-user
//! configuration that is not tied to one button.
//!
//! ```
//! use macrodeck_lib::prelude::*;
//!
//! #[derive(Default)]
//! struct BridgeSetup;
//!
//! impl SetupFlow for BridgeSetup {
//!     fn start(&mut self, _cx: &Context, _flow: &FlowContext) -> FlowResult {
//!         FlowResult::step(connection_step())
//!     }
//!
//!     fn submit(&mut self, _cx: &Context, _step: &str, input: &FlowInput, _flow: &FlowContext) -> FlowResult {
//!         let host = input.str("host").unwrap_or_default().trim().to_string();
//!         if !host.starts_with("http") {
//!             return FlowResult::error(connection_step(), "Check the address.")
//!                 .field_error("host", "Enter an http:// or https:// address.");
//!         }
//!         // Every field is stored; `token` encrypted, because it is a secret field.
//!         FlowResult::complete("Bridge")
//!     }
//! }
//!
//! fn connection_step() -> FlowStep {
//!     FlowStep::new("connection")
//!         .title("Connect to the bridge")
//!         .field(Param::url("host", "Address").required())
//!         .field(Param::secret("token", "API token").required())
//! }
//!
//! let plugin = Plugin::new().setup_flow(SetupFlowProvider::new(BridgeSetup::default));
//! ```

pub(crate) mod client;
pub(crate) mod ops;
pub(crate) mod registry;

use deck_core::Context;
use deck_core::settings::Settings;
use serde_json::{Map, Value};
use std::sync::Arc;

use crate::capability::actions::{ActionParams, Param};

/// One run of the setup dialog. Macro Deck starts a new session each time the user opens
/// it, and [`SetupFlowProvider`] makes a new flow for each, so per-session state can live
/// in the flow's fields. Called on a worker thread; blocking work (checking a connection)
/// is fine.
pub trait SetupFlow: Send + 'static {
    /// The first step, or an immediate result.
    fn start(&mut self, cx: &Context, flow: &FlowContext) -> FlowResult;

    /// The user submitted `step_id`. `input` holds every value collected so far, secrets
    /// as plaintext for validation: never log them or put them in an error message.
    fn submit(
        &mut self,
        cx: &Context,
        step_id: &str,
        input: &FlowInput,
        flow: &FlowContext,
    ) -> FlowResult;
}

/// The plugin's setup flow and how Macro Deck should treat its entries. Register with
/// [`Plugin::setup_flow`](crate::Plugin::setup_flow).
#[derive(Clone)]
pub struct SetupFlowProvider {
    pub(crate) factory: Arc<dyn Fn() -> Box<dyn SetupFlow> + Send + Sync>,
    pub(crate) allows_multiple: bool,
    pub(crate) requires_configuration: bool,
}

impl SetupFlowProvider {
    /// `factory` makes the flow for each new session, e.g. `MyFlow::default`.
    pub fn new<F: SetupFlow>(factory: impl Fn() -> F + Send + Sync + 'static) -> Self {
        Self {
            factory: Arc::new(move || Box::new(factory())),
            allows_multiple: true,
            requires_configuration: true,
        }
    }

    /// Only one entry makes sense (a single account). By default the user may add more.
    pub fn single_entry(mut self) -> Self {
        self.allows_multiple = false;
        self
    }

    /// The plugin runs without an entry; the flow only changes optional settings. Macro
    /// Deck then never shows the plugin as needing setup. Usually with
    /// [`single_entry`](Self::single_entry).
    pub fn optional(mut self) -> Self {
        self.requires_configuration = false;
        self
    }
}

impl std::fmt::Debug for SetupFlowProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SetupFlowProvider")
            .field("allows_multiple", &self.allows_multiple)
            .field("requires_configuration", &self.requires_configuration)
            .finish_non_exhaustive()
    }
}

/// What one `start` or `submit` call knows about its session.
#[derive(Debug, Clone, Default)]
pub struct FlowContext {
    /// For an OAuth flow: register this redirect URI with the provider.
    pub redirect_uri: String,
    /// For an OAuth flow: pass as `state` in the authorization URL.
    pub state: String,
    /// For an OAuth flow: the code the provider redirected back with, once it did.
    pub authorization_code: Option<String>,
    /// The entry's name when the user edits an existing entry (or the host asks for a
    /// name); `None` when the flow creates a new one and chooses its title.
    pub entry_title: Option<String>,
}

/// The values submitted so far, by field name.
#[derive(Debug, Clone, Default)]
pub struct FlowInput {
    pub values: Map<String, Value>,
}

impl FlowInput {
    /// The values as [`Settings`], e.g. `input.settings().parse::<BridgeSettings>()`.
    pub fn settings(&self) -> Settings {
        Settings::from(&self.values)
    }
    pub fn str(&self, name: &str) -> Option<&str> {
        self.values.get(name).and_then(Value::as_str)
    }
    pub fn f64(&self, name: &str) -> Option<f64> {
        self.values.get(name).and_then(Value::as_f64)
    }
    pub fn bool(&self, name: &str) -> Option<bool> {
        self.values.get(name).and_then(Value::as_bool)
    }
}

/// One page of the setup dialog.
#[derive(Debug, Clone)]
pub struct FlowStep {
    pub(crate) id: String,
    pub(crate) title: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) values: Vec<(String, String)>,
    pub(crate) instructions: Vec<(String, Vec<(String, String)>)>,
    pub(crate) links: Vec<(String, String)>,
    pub(crate) fields: Vec<Param>,
    pub(crate) advanced: Vec<Param>,
}

impl FlowStep {
    /// `id` names the step in [`SetupFlow::submit`].
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: None,
            description: None,
            values: Vec::new(),
            instructions: Vec::new(),
            links: Vec::new(),
            fields: Vec::new(),
            advanced: Vec::new(),
        }
    }

    pub fn title(mut self, text: impl Into<String>) -> Self {
        self.title = Some(text.into());
        self
    }

    /// The sentence introducing the step.
    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    /// A labelled value with a copy button (a redirect URI to register).
    pub fn copy_value(mut self, label: impl Into<String>, value: impl Into<String>) -> Self {
        self.values.push((label.into(), value.into()));
        self
    }

    /// One item of a numbered list; never number the text yourself.
    pub fn instruction(mut self, text: impl Into<String>) -> Self {
        self.instructions.push((text.into(), Vec::new()));
        self
    }

    /// An instruction with its own copy values, as `(label, value)`.
    pub fn instruction_with_values(
        mut self,
        text: impl Into<String>,
        values: &[(&str, &str)],
    ) -> Self {
        let values = values
            .iter()
            .map(|(l, v)| (l.to_string(), v.to_string()))
            .collect();
        self.instructions.push((text.into(), values));
        self
    }

    /// A labelled link, such as a developer portal.
    pub fn link(mut self, label: impl Into<String>, url: impl Into<String>) -> Self {
        self.links.push((label.into(), url.into()));
        self
    }

    /// A form field. [`Param::secret`] and [`Param::password`] fields are stored encrypted.
    pub fn field(mut self, p: Param) -> Self {
        self.fields.push(p);
        self
    }

    /// Form fields from a `#[derive(ActionParams)]` struct.
    pub fn fields<T: ActionParams>(mut self) -> Self {
        self.fields.extend(T::params());
        self
    }

    /// A field behind an "Advanced configuration" switch (an own OAuth client id, another
    /// endpoint). Never required.
    pub fn advanced(mut self, p: Param) -> Self {
        self.advanced.push(p);
        self
    }
}

/// What the dialog does next.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum FlowResult {
    /// Show this step.
    Step(FlowStep),
    /// Show the step again with a general message and/or messages per field. Values from
    /// this submit are discarded.
    Error {
        step: FlowStep,
        message: Option<String>,
        field_errors: Vec<(String, String)>,
    },
    /// Open `url` in the browser (an OAuth authorization), wait for the redirect, then
    /// submit `resume_step_id` with [`FlowContext::authorization_code`] set.
    External { url: String, resume_step_id: String },
    /// Store the entry: every collected field, plus `values` the user never saw (tokens).
    /// `title` names a new entry; an existing entry keeps its own.
    Complete {
        title: String,
        values: Vec<(String, FlowValue)>,
    },
    /// Close the dialog and store nothing (the plugin creates its entries itself).
    CompleteWithoutEntry,
}

impl FlowResult {
    pub fn step(step: FlowStep) -> Self {
        Self::Step(step)
    }

    /// `step` again with a general message; add per-field ones with
    /// [`field_error`](Self::field_error). Expected failures (a wrong password, an
    /// unreachable server) are errors, not panics.
    pub fn error(step: FlowStep, message: impl Into<String>) -> Self {
        Self::Error {
            step,
            message: Some(message.into()),
            field_errors: Vec::new(),
        }
    }

    /// A message under one field. On a result that is not an [`Error`](Self::Error) it does
    /// nothing.
    pub fn field_error(mut self, field: impl Into<String>, message: impl Into<String>) -> Self {
        if let Self::Error { field_errors, .. } = &mut self {
            field_errors.push((field.into(), message.into()));
        }
        self
    }

    pub fn external(url: impl Into<String>, resume_step_id: impl Into<String>) -> Self {
        Self::External {
            url: url.into(),
            resume_step_id: resume_step_id.into(),
        }
    }

    pub fn complete(title: impl Into<String>) -> Self {
        Self::Complete {
            title: title.into(),
            values: Vec::new(),
        }
    }

    /// Store an extra value with a [`Complete`](Self::Complete) entry; does nothing on
    /// another result.
    pub fn with_value(mut self, key: impl Into<String>, value: FlowValue) -> Self {
        if let Self::Complete { values, .. } = &mut self {
            values.push((key.into(), value));
        }
        self
    }

    pub fn complete_without_entry() -> Self {
        Self::CompleteWithoutEntry
    }
}

/// An extra value stored with an entry.
#[derive(Clone, PartialEq, Eq)]
pub enum FlowValue {
    /// Stored as it is.
    Plain(String),
    /// Stored encrypted; an empty one is skipped.
    Secret(String),
}

impl std::fmt::Debug for FlowValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Plain(v) => f.debug_tuple("Plain").field(v).finish(),
            Self::Secret(_) => f.write_str("Secret(..)"),
        }
    }
}

/// One stored config entry (`ConfigEntrySnapshot`). Read its values with
/// `cx.md().config_string(&entry.id, key)` and, for secret fields, `config_secret`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct ConfigEntry {
    pub id: String,
    /// The name the user sees.
    pub title: String,
}
