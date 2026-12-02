// capability/actions/mod.rs — the `actions` capability kind.
//!
//! Macro Deck has no per-key instances: the host asks the plugin to *describe* its actions
//! and later to *execute* one with the parameters a user configured. So an [`Action`] is a
//! single shared object per action type (`&self`, `Send + Sync`), and each execution gets
//! an [`ExecuteRequest`]. Handlers are plain blocking functions run on a worker thread;
//! they may call the host through `cx.md()` and should honour `req.cancel`.

pub(crate) mod client;
pub(crate) mod ops;
pub(crate) mod registry;

use deck_core::settings::Settings;
use deck_core::{Context, ErasedTopic};
use serde::Serialize;
use serde_json::{Map, Value};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crate::capability::actions::ops::{ActionDescriptor, ChoiceOption, ExecuteResult};
use crate::capability::ui::{Modal, ModalOutcome, UiEventKind};
use crate::capability::widget_types::ops::{ConfigNode, InputProps, Schema, SchemaType};
use crate::md_protocol::wire::{ProtocolError, to_data};
use crate::md_protocol::{MdClient, host_ops};

pub use deck_core::ActionStatic;

/// One Macro Deck action type.
pub trait Action: Send + Sync + 'static {
    /// Local action id (also the declared capability's `localId`). Usually `Self::ID`.
    fn id(&self) -> &str;

    /// What the host shows in its action picker and how it renders the configuration form.
    fn definition(&self) -> ActionDefinition;

    /// Run the action. Called on a worker thread, possibly concurrently.
    fn execute(&self, cx: &Context, req: &ExecuteRequest) -> ActionResult;

    /// Topic subscriptions for `on_notify` (optional).
    fn topics(&self) -> &'static [&'static str] {
        &[]
    }

    /// Called once on the runtime thread before the first session.
    fn init(&self, _cx: &Context) {}

    /// Topic event received (published to a subscribed topic, or targeted at this action).
    fn on_notify(&self, _cx: &Context, _event: &ErasedTopic) {}

    /// `actions/options`: fill a [`Param::dynamic_choice`] list. `req.parameters` is the
    /// (possibly unfinished) draft. Called while the user edits; keep it cheap.
    fn options(&self, _cx: &Context, _req: &OptionsRequest) -> OptionsResult {
        OptionsResult::default()
    }

    /// `actions/state`: the states a button can show and the active one, for the configured
    /// `parameters`. Polled by the host; answer from state you already hold. `None` means
    /// "nothing to report". Declare with [`ActionDefinition::provides_state`].
    fn state(&self, _cx: &Context, _parameters: &Map<String, Value>) -> Option<StateSnapshot> {
        None
    }

    /// `actions/icon`: the identity of the icon the button should show. Polled by the host;
    /// bytes are only fetched through [`icon_content`](Self::icon_content) when the version
    /// changes. `None` falls back to the button's configured icon. Declare with
    /// [`ActionDefinition::provides_icon`].
    fn icon(&self, _cx: &Context, _parameters: &Map<String, Value>) -> Option<IconSnapshot> {
        None
    }

    /// `actions/icon.content`: the bytes for `version`. Return `None` when that version has
    /// already moved on; the host then keeps the image it holds.
    fn icon_content(
        &self,
        _cx: &Context,
        _parameters: &Map<String, Value>,
        _version: &str,
    ) -> Option<IconContent> {
        None
    }
}

/// Outcome of an execution. The result is a claim: `Success` says the operation
/// completed, so never return it merely because a request was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionResult {
    /// It happened.
    Success,
    /// It happened, and the button's state provider is expected to report this state next.
    /// The host may show it until a `state` read confirms it (or 5 s pass).
    SuccessExpecting(String),
    /// The provider took the request but its API genuinely cannot confirm completion.
    /// `message` says what it is waiting on.
    Accepted {
        message: Option<String>,
        expected_state: Option<String>,
    },
    /// It did not happen. `message` is shown to the user as-is: an explanation, without
    /// provider internals, tokens or paths.
    Failed { code: ActionError, message: String },
}

impl ActionResult {
    /// Failed as a [`ActionError::ProviderError`].
    pub fn failed(message: impl Into<String>) -> Self {
        Self::failed_with(ActionError::ProviderError, message)
    }

    /// Failed, with the reason a client can react to.
    pub fn failed_with(code: ActionError, message: impl Into<String>) -> Self {
        Self::Failed {
            code,
            message: message.into(),
        }
    }

    /// Success, naming the state id [`Action::state`] will report next.
    pub fn expecting(state_id: impl Into<String>) -> Self {
        Self::SuccessExpecting(state_id.into())
    }

    /// Taken, not yet confirmed; `message` says what it is waiting on.
    pub fn accepted(message: impl Into<String>) -> Self {
        Self::Accepted {
            message: Some(message.into()),
            expected_state: None,
        }
    }

    /// `ActionExecuteResult` on success; a failure is the invocation's error, so the host
    /// records it and tells the client that pressed.
    pub(crate) fn into_outcome(self) -> Result<Value, ProtocolError> {
        let result = match self {
            Self::Success => ExecuteResult::default(),
            Self::SuccessExpecting(id) => ExecuteResult {
                expected_state_id: Some(id),
                ..ExecuteResult::default()
            },
            Self::Accepted {
                message,
                expected_state,
            } => ExecuteResult {
                accepted: true,
                message,
                expected_state_id: expected_state,
            },
            Self::Failed { code, message } => {
                let message = if message.is_empty() {
                    "The action failed without saying why.".to_string()
                } else {
                    message
                };
                return Err(ProtocolError::new(code.as_str(), &message));
            }
        };
        Ok(to_data(&result))
    }
}

impl<E: std::fmt::Display> From<Result<(), E>> for ActionResult {
    fn from(r: Result<(), E>) -> Self {
        match r {
            Ok(()) => Self::Success,
            Err(e) => Self::failed(e.to_string()),
        }
    }
}

/// Why an action failed. Shared across plugins so a client can react to the same
/// condition the same way; reuse one of these before inventing [`Other`](Self::Other).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ActionError {
    /// No usable configuration: no account, no instance, nothing set up.
    NotConfigured,
    /// Configured, but the provider is not reachable right now.
    NotConnected,
    /// Missing scope, grant or OS permission.
    PermissionDenied,
    /// The provider errored: an unexpected response, a broken call.
    ProviderError,
    /// The provider understood the request and declined it.
    ProviderRejected,
    /// A parameter is missing, malformed or unusable.
    InvalidParameter,
    /// What the action targets does not exist.
    NotFound,
    /// Completion could not be confirmed in time.
    Timeout,
    /// Not available here: wrong platform, unsupported provider version.
    Unavailable,
    /// A code of the plugin's own (`UPPER_SNAKE_CASE`).
    Other(String),
}

impl ActionError {
    pub fn as_str(&self) -> &str {
        match self {
            Self::NotConfigured => "NOT_CONFIGURED",
            Self::NotConnected => "NOT_CONNECTED",
            Self::PermissionDenied => "PERMISSION_DENIED",
            Self::ProviderError => "PROVIDER_ERROR",
            Self::ProviderRejected => "PROVIDER_REJECTED",
            Self::InvalidParameter => "INVALID_PARAMETER",
            Self::NotFound => "NOT_FOUND",
            Self::Timeout => "TIMEOUT",
            Self::Unavailable => "UNAVAILABLE",
            Self::Other(code) => code,
        }
    }
}

/// What an action can do outside Macro Deck. Macro Deck asks the user before an AI client
/// (MCP) runs an action that declares one, so declare the category that fits best.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RiskCategory {
    /// Runs code.
    Scripts,
    /// Starts, stops or opens programs, runs a command.
    Programs,
    /// Keystrokes, mouse or text.
    Input,
    /// Requests to an address the parameters choose.
    Network,
    /// Opens, reads or writes files.
    Files,
    /// Shuts down, restarts, suspends.
    Power,
}

// ---------------------------------------------------------------------------
// Definition and parameters
// ---------------------------------------------------------------------------

/// Name, description and parameters of an action (`ActionDescriptorDto` on the wire).
#[derive(Debug, Clone)]
pub struct ActionDefinition {
    name: String,
    description: String,
    params: Vec<Param>,
    provides_state: bool,
    provides_icon: bool,
    role: Option<String>,
    risk: Option<RiskCategory>,
}

impl ActionDefinition {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: String::new(),
            params: vec![],
            provides_state: false,
            provides_icon: false,
            role: None,
            risk: None,
        }
    }
    /// A job the action does for Macro Deck itself (an SDK `ActionRoles` value such as
    /// `run-script`). A role fixes the parameters the action must declare.
    pub fn role(mut self, role: impl Into<String>) -> Self {
        self.role = Some(role.into());
        self
    }
    /// What the action can do outside Macro Deck; see [`RiskCategory`].
    pub fn risk(mut self, category: RiskCategory) -> Self {
        self.risk = Some(category);
        self
    }
    /// The action implements [`Action::state`]; a button can adopt it as its state provider.
    pub fn provides_state(mut self) -> Self {
        self.provides_state = true;
        self
    }
    /// The action implements [`Action::icon`]; a button can adopt it as its icon provider.
    pub fn provides_icon(mut self) -> Self {
        self.provides_icon = true;
        self
    }
    pub fn description(mut self, d: impl Into<String>) -> Self {
        self.description = d.into();
        self
    }
    pub fn param(mut self, p: Param) -> Self {
        self.params.push(p);
        self
    }
    /// Take the parameters from a `#[derive(ActionParams)]` struct, one per field.
    pub fn params<T: ActionParams>(mut self) -> Self {
        self.params.extend(T::params());
        self
    }
    pub fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn descriptor(&self, local_id: &str) -> ActionDescriptor {
        ActionDescriptor {
            local_id: local_id.to_string(),
            name: self.name.clone(),
            description: self.description.clone(),
            parameters: self.params.clone(),
            supports_dynamic_options: self.params.iter().any(Param::has_dynamic_options),
            provides_state: self.provides_state,
            provides_icon: self.provides_icon,
            role: self.role.clone(),
            risk_category: self.risk,
        }
    }
}

/// One declared parameter (`ActionParameterDto`). The host renders the editor; there is
/// no HTML inspector.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Param {
    name: String,
    #[serde(rename = "type")]
    ty: ParamKind,
    label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    placeholder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    default_value: Option<Value>,
    #[serde(skip_serializing_if = "is_false")]
    required: bool,
    #[serde(skip_serializing_if = "is_false")]
    multiline: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<f64>,
    #[serde(skip_serializing_if = "is_false")]
    show_slider: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<Vec<ChoiceOption>>,
    #[serde(skip_serializing_if = "is_false")]
    dynamic_options: bool,
    #[serde(skip_serializing_if = "is_false")]
    searchable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    visible_when: Option<VisibleWhen>,
}

/// The editor a parameter gets, as the SDK's `ActionParameterType` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
enum ParamKind {
    String,
    Number,
    Boolean,
    Password,
    Secret,
    Url,
    Choice,
    DynamicChoice,
    Color,
    File,
    Folder,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VisibleWhen {
    parameter_name: String,
    values: Vec<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl Param {
    /// A list filled through an `options` operation.
    pub(crate) fn has_dynamic_options(&self) -> bool {
        self.dynamic_options
    }

    fn base(name: &str, ty: ParamKind, label: &str) -> Self {
        Self {
            name: name.to_string(),
            ty,
            label: label.to_string(),
            description: None,
            placeholder: None,
            default_value: None,
            required: false,
            multiline: false,
            min: None,
            max: None,
            show_slider: false,
            options: None,
            dynamic_options: false,
            searchable: false,
            visible_when: None,
        }
    }
    pub fn text(name: &str, label: &str) -> Self {
        Self::base(name, ParamKind::String, label)
    }
    pub fn multiline_text(name: &str, label: &str) -> Self {
        Self {
            multiline: true,
            ..Self::base(name, ParamKind::String, label)
        }
    }
    pub fn number(name: &str, label: &str) -> Self {
        Self::base(name, ParamKind::Number, label)
    }
    /// A number between `min` and `max`, edited with a slider.
    pub fn slider(name: &str, label: &str, min: f64, max: f64) -> Self {
        Self {
            min: Some(min),
            max: Some(max),
            show_slider: true,
            ..Self::base(name, ParamKind::Number, label)
        }
    }
    pub fn toggle(name: &str, label: &str) -> Self {
        Self::base(name, ParamKind::Boolean, label)
    }
    /// An address (`http(s)://…`).
    pub fn url(name: &str, label: &str) -> Self {
        Self::base(name, ParamKind::Url, label)
    }
    /// A credential such as an API key: masked, and stored encrypted by the host when it is
    /// a setup-flow field. The plugin receives the plaintext; never log it.
    pub fn secret(name: &str, label: &str) -> Self {
        Self::base(name, ParamKind::Secret, label)
    }
    /// A password: like [`secret`](Self::secret).
    pub fn password(name: &str, label: &str) -> Self {
        Self::base(name, ParamKind::Password, label)
    }
    /// A fixed list of `(value, label)` options.
    pub fn choice(name: &str, label: &str, options: &[(&str, &str)]) -> Self {
        let options = options
            .iter()
            .map(|(value, label)| ChoiceOption {
                value: value.to_string(),
                label: label.to_string(),
            })
            .collect();
        Self {
            options: Some(options),
            ..Self::base(name, ParamKind::Choice, label)
        }
    }
    /// A list filled by [`Action::options`] each time it opens.
    pub fn dynamic_choice(name: &str, label: &str) -> Self {
        Self {
            dynamic_options: true,
            ..Self::base(name, ParamKind::DynamicChoice, label)
        }
    }
    /// `#rrggbb` colour picker.
    pub fn color(name: &str, label: &str) -> Self {
        Self::base(name, ParamKind::Color, label)
    }
    pub fn file(name: &str, label: &str) -> Self {
        Self::base(name, ParamKind::File, label)
    }
    pub fn folder(name: &str, label: &str) -> Self {
        Self::base(name, ParamKind::Folder, label)
    }
    /// Let the user type to filter a (dynamic) choice by label.
    pub fn searchable(mut self) -> Self {
        self.searchable = true;
        self
    }
    pub fn description(mut self, text: &str) -> Self {
        self.description = Some(text.to_string());
        self
    }
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
    pub fn default_value(mut self, v: impl Into<Value>) -> Self {
        self.default_value = Some(v.into());
        self
    }
    pub fn placeholder(mut self, text: &str) -> Self {
        self.placeholder = Some(text.to_string());
        self
    }
    /// Show this parameter only while `other` has one of `values`.
    pub fn only_when(mut self, other: &str, values: &[&str]) -> Self {
        self.visible_when = Some(VisibleWhen {
            parameter_name: other.to_string(),
            values: values.iter().map(|v| v.to_string()).collect(),
        });
        self
    }
}

/// The same parameter as a configuration input and a data schema property (a widget's
/// configuration form, [`WidgetConfig`](crate::WidgetConfig)).
impl Param {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn default(&self) -> Option<&Value> {
        self.default_value.as_ref()
    }

    /// The node type of the matching configuration input.
    pub(crate) fn config_node(&self) -> ConfigNode {
        match self.ty {
            ParamKind::String => ConfigNode::String,
            ParamKind::Number => ConfigNode::Number,
            ParamKind::Boolean => ConfigNode::Boolean,
            ParamKind::Password => ConfigNode::Password,
            ParamKind::Secret => ConfigNode::Secret,
            ParamKind::Url => ConfigNode::Url,
            ParamKind::Choice => ConfigNode::Choice,
            ParamKind::DynamicChoice => ConfigNode::DynamicChoice,
            ParamKind::Color => ConfigNode::Color,
            ParamKind::File => ConfigNode::File,
            ParamKind::Folder => ConfigNode::Folder,
        }
    }

    /// What the input raises: every input `change`, a dynamic list also `open` and `filter`.
    pub(crate) fn input_events(&self) -> Vec<UiEventKind> {
        let mut events = vec![UiEventKind::Change];
        if self.dynamic_options {
            events.extend([UiEventKind::Open, UiEventKind::Filter]);
        }
        events
    }

    /// The input's properties, without its value. Static options travel with the parameter.
    pub(crate) fn input_props(&self) -> InputProps {
        InputProps {
            label: Some(self.label.clone()),
            description: self.description.clone(),
            placeholder: self.placeholder.clone(),
            default_value: self.default_value.clone(),
            required: self.required,
            multiline: self.multiline,
            min: self.min,
            max: self.max,
            show_slider: self.show_slider,
            searchable: self.searchable,
            visible_when: self.visible_when.clone(),
            options: self.options.clone(),
            ..InputProps::default()
        }
    }

    /// The schema of the value this parameter stores. Permissive on purpose: Macro Deck
    /// checks every save against it, so a draft the form allows must pass.
    pub(crate) fn schema(&self) -> Schema {
        match self.ty {
            ParamKind::Number => Schema {
                minimum: self.min,
                maximum: self.max,
                ..Schema::of(SchemaType::Number)
            },
            ParamKind::Boolean => Schema::of(SchemaType::Boolean),
            _ => Schema::of(SchemaType::String),
        }
    }
}

/// The configuration form of an action, declared by the struct that holds its settings.
/// Generated with `#[derive(ActionParams)]`; use it with [`ActionDefinition::params`].
pub trait ActionParams {
    /// One parameter per field, in order.
    fn params() -> Vec<Param>;
}

/// `#[derive(ActionParams)]`.
pub use macrodeck_macros::ActionParams;

/// The editor a field of this type gets when `#[param(..)]` names none.
pub trait ParamType {
    fn param(name: &str, label: &str) -> Param;
}

impl ParamType for String {
    fn param(name: &str, label: &str) -> Param {
        Param::text(name, label)
    }
}
impl ParamType for bool {
    fn param(name: &str, label: &str) -> Param {
        Param::toggle(name, label)
    }
}
impl ParamType for std::path::PathBuf {
    fn param(name: &str, label: &str) -> Param {
        Param::file(name, label)
    }
}
macro_rules! number_param {
    ($($t:ty),*) => {$(
        impl ParamType for $t {
            fn param(name: &str, label: &str) -> Param {
                Param::number(name, label)
            }
        }
    )*};
}
number_param!(u8, u16, u32, u64, i32, i64, f64);
impl<T: ParamType> ParamType for Option<T> {
    fn param(name: &str, label: &str) -> Param {
        T::param(name, label)
    }
}

// ---------------------------------------------------------------------------
// Dynamic options, state and icon
// ---------------------------------------------------------------------------

/// One `actions/options` request.
#[derive(Debug, Clone)]
pub struct OptionsRequest {
    /// The parameter whose list is wanted.
    pub parameter: String,
    /// Text the user typed into a searchable field.
    pub filter: Option<String>,
    /// The rest of the draft, possibly unfinished.
    pub parameters: Map<String, Value>,
}

impl OptionsRequest {
    /// The draft as [`Settings`], e.g. `req.settings().parse::<MySettings>()`.
    pub fn settings(&self) -> Settings {
        Settings::from(&self.parameters)
    }
    pub fn str_param(&self, name: &str) -> Option<&str> {
        self.parameters.get(name).and_then(Value::as_str)
    }
}

/// Answer to an `actions/options` request.
#[derive(Debug, Clone, Default)]
pub struct OptionsResult {
    /// `(value, label)` pairs.
    pub options: Vec<(String, String)>,
    /// Explains an empty list (not connected, a prerequisite missing). Replaces the options.
    pub error: Option<String>,
    /// Let the user type a value that is not in the list.
    pub allows_custom_value: bool,
    /// Let the editor reuse the answer for this long.
    pub cache_seconds: Option<u32>,
}

impl OptionsResult {
    pub fn new(options: impl IntoIterator<Item = (String, String)>) -> Self {
        Self {
            options: options.into_iter().collect(),
            ..Self::default()
        }
    }
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            error: Some(message.into()),
            ..Self::default()
        }
    }
}

/// One state a button can be in. `id` is persisted in the user's profile: stable
/// lowercase kebab-case, never renamed.
///
/// Everything but `id` and `label` is how a button looks in this state until the user styles
/// it: Macro Deck applies it only when a button adopts the state for the first time.
#[derive(Debug, Clone)]
pub struct StateDef {
    pub id: String,
    /// The state's name.
    pub label: String,
    /// The button's label (`None`: the state's name; empty: no label).
    pub button_label: Option<String>,
    /// `#rrggbb` (`None`: the button's default).
    pub background_color: Option<String>,
    /// `#rrggbb` (`None`: the button's default).
    pub label_color: Option<String>,
    /// The button's icon, as an id of Macro Deck's icon packs (`None`: no icon).
    pub icon_id: Option<String>,
}

impl StateDef {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            button_label: None,
            background_color: None,
            label_color: None,
            icon_id: None,
        }
    }
    /// The button's label in this state, instead of the state's name. Empty for an icon-only
    /// state, e.g. when [`Action::icon`] already draws the text.
    pub fn button_label(mut self, label: impl Into<String>) -> Self {
        self.button_label = Some(label.into());
        self
    }
    pub fn background(mut self, color: impl Into<String>) -> Self {
        self.background_color = Some(color.into());
        self
    }
    pub fn label_color(mut self, color: impl Into<String>) -> Self {
        self.label_color = Some(color.into());
        self
    }
    /// An icon from Macro Deck's icon packs. Only an id the host can resolve: an unknown one
    /// is stored on the button, shows no icon, and the user has to clear it by hand.
    pub fn icon_id(mut self, id: impl Into<String>) -> Self {
        self.icon_id = Some(id.into());
        self
    }
}

/// The state set and the active state (`None`: the set is known, none is active).
#[derive(Debug, Clone)]
pub struct StateSnapshot {
    pub states: Vec<StateDef>,
    pub active: Option<String>,
}

impl StateSnapshot {
    pub fn new(states: Vec<StateDef>, active: Option<&str>) -> Self {
        Self {
            states,
            active: active.map(str::to_string),
        }
    }
}

/// What a button's icon currently is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IconSnapshot {
    /// Deliberately blank.
    NoIcon,
    /// The plugin's own bytes, fetched through [`Action::icon_content`] when `version`
    /// changes. `media_type` must be `image/*`.
    Content { version: String, media_type: String },
    /// An icon the host already has (`ty`: `icon-pack` or `plugin-icon`). No bytes.
    Reference {
        version: String,
        ty: String,
        reference: String,
    },
}

impl IconSnapshot {
    pub fn content(version: impl Into<String>, media_type: impl Into<String>) -> Self {
        Self::Content {
            version: version.into(),
            media_type: media_type.into(),
        }
    }
}

/// Icon bytes for one version.
#[derive(Debug, Clone)]
pub struct IconContent {
    pub bytes: Vec<u8>,
    pub media_type: String,
}

impl IconContent {
    pub fn png(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            media_type: "image/png".into(),
        }
    }
}

// ---------------------------------------------------------------------------
// Execution
// ---------------------------------------------------------------------------

/// One `actions/execute` invocation.
#[derive(Debug, Clone)]
pub struct ExecuteRequest {
    /// The parameter values the user configured, by parameter name.
    pub parameters: Map<String, Value>,
    /// The client that pressed, or `None` for a backend-initiated run.
    pub origin_client_id: Option<String>,
    /// The widget the action belongs to, when it runs from a widget.
    pub owner_widget_id: Option<String>,
    pub script_id: Option<String>,
    pub automation_id: Option<String>,
    /// Set when the host cancels the invocation or its deadline passes.
    pub cancel: CancelToken,
    /// Ask the client that pressed to pick something, while this execution runs.
    pub interactions: Interactions,
}

impl ExecuteRequest {
    /// The parameters as [`Settings`], e.g. `req.settings().parse::<MySettings>()`.
    pub fn settings(&self) -> Settings {
        Settings::from(&self.parameters)
    }
    pub fn str_param(&self, name: &str) -> Option<&str> {
        self.parameters.get(name).and_then(Value::as_str)
    }
    pub fn f64_param(&self, name: &str) -> Option<f64> {
        self.parameters.get(name).and_then(Value::as_f64)
    }
    pub fn bool_param(&self, name: &str) -> Option<bool> {
        self.parameters.get(name).and_then(Value::as_bool)
    }
}

/// What a music-player item picker lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum CatalogItemKind {
    Track,
    Playlist,
}

/// Pickers and dialogs the host shows on the client that pressed (`action-interactions`).
///
/// The host honours a request only while the execution it belongs to is still running, so
/// call these from [`Action::execute`] before returning. A picker call blocks until the
/// host has taken the request (not until the user picked); the choice reaches the music
/// player `instance_id` names, not this action. `Ok` does not mean a picker opened: there
/// may be no client to show it on.
#[derive(Clone)]
pub struct Interactions {
    client: MdClient,
    execute_id: String,
    origin_client_id: Option<String>,
    /// The execute's own: a wait on a modal ends with it.
    cancel: CancelToken,
}

impl Interactions {
    pub(crate) fn new(
        client: MdClient,
        execute_id: String,
        origin_client_id: Option<String>,
        cancel: CancelToken,
    ) -> Self {
        Self {
            client,
            execute_id,
            origin_client_id,
            cancel,
        }
    }

    /// Open one of the plugin's dialogs ([`UiProvider`](crate::UiProvider)) on the client
    /// that ran the action, without waiting for an answer. `true` when it opened; `false`
    /// when there was nobody to show it to.
    pub fn show_modal(&self, modal: &Modal) -> Result<bool, ProtocolError> {
        self.client
            .action_show_modal(
                &self.execute_id,
                self.origin_client_id.as_deref(),
                modal,
                false,
            )
            .map(|id| id.is_some())
    }

    /// Open one of the plugin's dialogs and wait for the person's answer.
    ///
    /// Blocks the execute until the person answers or the dialog goes away. The wait ends
    /// with the execute's deadline (`req.cancel`), which the host sets for the whole run, so
    /// a dialog left open that long reads as [`ModalOutcome::Cancelled`].
    pub fn show_modal_and_wait(&self, modal: &Modal) -> Result<ModalOutcome, ProtocolError> {
        let opened = self.client.action_show_modal(
            &self.execute_id,
            self.origin_client_id.as_deref(),
            modal,
            true,
        )?;
        Ok(match opened {
            Some(modal_id) => self.client.await_modal(&modal_id, &self.cancel),
            None => ModalOutcome::NotShown,
        })
    }

    /// Let the user pick a track or playlist of the music player `instance_id` to play.
    pub fn request_item_picker(
        &self,
        instance_id: &str,
        kind: CatalogItemKind,
        prompt: Option<&str>,
    ) -> Result<(), ProtocolError> {
        self.request(
            host_ops::REQUEST_ITEM_PICKER,
            PickerArguments {
                instance_id,
                kind: Some(kind),
                start_playback: None,
                ..self.picker(prompt)
            },
        )
    }

    /// Let the user pick the device the music player `instance_id` plays on, optionally
    /// starting playback there.
    pub fn request_device_picker(
        &self,
        instance_id: &str,
        start_playback: bool,
        prompt: Option<&str>,
    ) -> Result<(), ProtocolError> {
        self.request(
            host_ops::REQUEST_DEVICE_PICKER,
            PickerArguments {
                instance_id,
                kind: None,
                start_playback: Some(start_playback),
                ..self.picker(prompt)
            },
        )
    }

    /// The arguments every picker request carries.
    fn picker<'a>(&'a self, prompt: Option<&'a str>) -> PickerArguments<'a> {
        PickerArguments {
            // The host checks that this names a live execute of this plugin.
            execute_correlation_id: &self.execute_id,
            origin_client_id: self.origin_client_id.as_deref(),
            prompt,
            instance_id: "",
            kind: None,
            start_playback: None,
        }
    }

    fn request(
        &self,
        op: crate::md_protocol::HostOp,
        arguments: PickerArguments<'_>,
    ) -> Result<(), ProtocolError> {
        self.client.invoke_op(op, Some(arguments)).map(|_| ())
    }
}

/// The arguments of `action-interactions/request-item-picker` and `request-device-picker`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickerArguments<'a> {
    execute_correlation_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    origin_client_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    prompt: Option<&'a str>,
    instance_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<CatalogItemKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_playback: Option<bool>,
}

impl std::fmt::Debug for Interactions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Interactions")
            .field("execute_id", &self.execute_id)
            .finish_non_exhaustive()
    }
}

/// Cancellation for blocking handlers: poll [`is_cancelled`](Self::is_cancelled) or sleep
/// with [`wait`](Self::wait), which wakes early on cancel.
#[derive(Clone, Default)]
pub struct CancelToken(Arc<(Mutex<bool>, Condvar)>);

impl CancelToken {
    pub fn is_cancelled(&self) -> bool {
        *self.0.0.lock().unwrap()
    }

    /// Sleep up to `timeout`. Returns `true` if cancelled (early or already).
    pub fn wait(&self, timeout: Duration) -> bool {
        let (lock, cv) = &*self.0;
        let guard = lock.lock().unwrap();
        let (guard, _) = cv.wait_timeout_while(guard, timeout, |c| !*c).unwrap();
        *guard
    }

    pub(crate) fn cancel(&self) {
        let (lock, cv) = &*self.0;
        *lock.lock().unwrap() = true;
        cv.notify_all();
    }
}

impl std::fmt::Debug for CancelToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("CancelToken")
            .field(&self.is_cancelled())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Instant;

    #[test]
    fn cancel_wakes_wait_early() {
        let t = CancelToken::default();
        let t2 = t.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            t2.cancel();
        });
        let start = Instant::now();
        assert!(t.wait(Duration::from_secs(10)));
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(t.is_cancelled());
    }

    #[test]
    fn wait_times_out_without_cancel() {
        assert!(!CancelToken::default().wait(Duration::from_millis(20)));
    }

    #[test]
    fn definition_and_result_wire_shapes() {
        let d = ActionDefinition::new("Say hello")
            .param(
                Param::text("name", "Name")
                    .required()
                    .default_value("world"),
            )
            .param(Param::choice("mode", "Mode", &[("a", "A")]).only_when("name", &["x"]));
        let w = to_data(&d.descriptor("say-hello"));
        assert_eq!(w["localId"], "say-hello");
        assert_eq!(w["parameters"][0]["type"], "String");
        assert_eq!(w["parameters"][0]["required"], true);
        assert_eq!(w["parameters"][1]["options"][0]["value"], "a");
        assert_eq!(w["parameters"][1]["visibleWhen"]["parameterName"], "name");
        assert_eq!(w["parameters"][0]["defaultValue"], "world");
        assert!(
            w["parameters"][0].get("multiline").is_none(),
            "unset is absent"
        );
        assert_eq!(w["supportsDynamicOptions"], false);
        assert!(w.get("role").is_none() && w.get("riskCategory").is_none());

        let slider = to_data(&Param::slider("b", "B", 0.0, 100.0));
        assert_eq!(
            slider,
            json!({ "name": "b", "type": "Number", "label": "B", "min": 0.0, "max": 100.0, "showSlider": true })
        );
        let w = ActionDefinition::new("Pick")
            .param(Param::dynamic_choice("light", "Light").searchable())
            .descriptor("pick");
        let w = to_data(&w);
        assert_eq!(w["parameters"][0]["type"], "DynamicChoice");
        assert_eq!(w["supportsDynamicOptions"], true);

        let w = ActionDefinition::new("Run")
            .role("run-script")
            .risk(RiskCategory::Programs)
            .descriptor("run");
        let w = to_data(&w);
        assert_eq!(
            (w["role"].as_str(), w["riskCategory"].as_str()),
            (Some("run-script"), Some("programs"))
        );
    }

    #[test]
    fn results_map_to_the_execute_contract() {
        // Success carries no `accepted`: on the wire that flag means "not confirmed".
        assert_eq!(ActionResult::Success.into_outcome().unwrap(), json!({}));
        assert_eq!(
            ActionResult::expecting("on").into_outcome().unwrap(),
            json!({ "expectedStateId": "on" })
        );
        assert_eq!(
            ActionResult::accepted("waiting for the bridge")
                .into_outcome()
                .unwrap(),
            json!({ "accepted": true, "message": "waiting for the bridge" })
        );

        // A failure is the invocation's error, coded.
        let e = ActionResult::failed_with(ActionError::NotConnected, "Bridge offline")
            .into_outcome()
            .unwrap_err();
        assert_eq!(
            (e.code.as_str(), e.message.as_str()),
            ("NOT_CONNECTED", "Bridge offline")
        );
        let e = ActionResult::failed("").into_outcome().unwrap_err();
        assert_eq!(e.code, "PROVIDER_ERROR");
        assert!(!e.message.is_empty());
        let e = ActionResult::from(Err::<(), _>("boom"))
            .into_outcome()
            .unwrap_err();
        assert_eq!(
            (e.code.as_str(), e.message.as_str()),
            ("PROVIDER_ERROR", "boom")
        );
        assert_eq!(ActionError::Other("MY_CODE".into()).as_str(), "MY_CODE");
    }
}
