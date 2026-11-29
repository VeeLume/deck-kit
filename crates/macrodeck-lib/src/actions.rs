// actions.rs — the `actions` capability kind.
//!
//! Macro Deck has no per-key instances: the host asks the plugin to *describe* its actions
//! and later to *execute* one with the parameters a user configured. So an [`Action`] is a
//! single shared object per action type (`&self`, `Send + Sync`), and each execution gets
//! an [`ExecuteRequest`]. Handlers are plain blocking functions run on a worker thread;
//! they may call the host through `cx.md()` and should honour `req.cancel`.

use deck_core::{Context, ErasedTopic};
use serde_json::{Map, Value, json};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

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
}

/// Outcome of an execution. `Failed` is shown to the user who pressed the button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionResult {
    Success,
    Failed(String),
}

impl ActionResult {
    pub fn failed(message: impl Into<String>) -> Self {
        Self::Failed(message.into())
    }

    pub(crate) fn to_wire(&self) -> Value {
        match self {
            Self::Success => json!({ "accepted": true }),
            Self::Failed(m) => json!({ "accepted": false, "message": m }),
        }
    }
}

impl<E: std::fmt::Display> From<Result<(), E>> for ActionResult {
    fn from(r: Result<(), E>) -> Self {
        match r {
            Ok(()) => Self::Success,
            Err(e) => Self::Failed(e.to_string()),
        }
    }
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
}

impl ActionDefinition {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: String::new(),
            params: vec![],
        }
    }
    pub fn description(mut self, d: impl Into<String>) -> Self {
        self.description = d.into();
        self
    }
    pub fn param(mut self, p: Param) -> Self {
        self.params.push(p);
        self
    }
    pub fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn to_wire(&self, local_id: &str) -> Value {
        json!({
            "localId": local_id,
            "name": self.name,
            "description": self.description,
            "parameters": self.params.iter().map(|p| p.0.clone()).collect::<Vec<_>>(),
        })
    }
}

/// One declared parameter. The host renders the editor; there is no HTML inspector.
#[derive(Debug, Clone)]
pub struct Param(Value);

impl Param {
    fn base(name: &str, ty: &str, label: &str) -> Self {
        Self(json!({ "name": name, "type": ty, "label": label }))
    }
    pub fn text(name: &str, label: &str) -> Self {
        Self::base(name, "Text", label)
    }
    pub fn multiline_text(name: &str, label: &str) -> Self {
        let mut p = Self::base(name, "Text", label);
        p.0["multiline"] = json!(true);
        p
    }
    pub fn number(name: &str, label: &str) -> Self {
        Self::base(name, "Number", label)
    }
    pub fn slider(name: &str, label: &str, min: f64, max: f64) -> Self {
        let mut p = Self::base(name, "Slider", label);
        p.0["min"] = json!(min);
        p.0["max"] = json!(max);
        p.0["showSlider"] = json!(true);
        p
    }
    pub fn toggle(name: &str, label: &str) -> Self {
        Self::base(name, "Toggle", label)
    }
    /// A fixed list of `(value, label)` options.
    pub fn choice(name: &str, label: &str, options: &[(&str, &str)]) -> Self {
        let mut p = Self::base(name, "Choice", label);
        p.0["options"] = options
            .iter()
            .map(|(v, l)| json!({ "value": v, "label": l }))
            .collect();
        p
    }
    pub fn required(mut self) -> Self {
        self.0["required"] = json!(true);
        self
    }
    pub fn default_value(mut self, v: impl Into<Value>) -> Self {
        self.0["defaultValue"] = v.into();
        self
    }
    pub fn placeholder(mut self, text: &str) -> Self {
        self.0["placeholder"] = json!(text);
        self
    }
    /// Show this parameter only while `other` has one of `values`.
    pub fn only_when(mut self, other: &str, values: &[&str]) -> Self {
        self.0["visibleWhen"] = json!({ "parameterName": other, "values": values });
        self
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
}

impl ExecuteRequest {
    pub fn str_param(&self, name: &str) -> Option<&str> {
        self.parameters.get(name).and_then(Value::as_str)
    }
    pub fn f64_param(&self, name: &str) -> Option<f64> {
        self.parameters.get(name).and_then(Value::as_f64)
    }
    pub fn bool_param(&self, name: &str) -> Option<bool> {
        self.parameters.get(name).and_then(Value::as_bool)
    }

    pub(crate) fn from_wire(args: &Value, cancel: CancelToken) -> Self {
        let s = |k: &str| args[k].as_str().map(str::to_string);
        Self {
            parameters: args["parameters"].as_object().cloned().unwrap_or_default(),
            origin_client_id: s("originClientId"),
            owner_widget_id: s("ownerWidgetId"),
            script_id: s("scriptId"),
            automation_id: s("automationId"),
            cancel,
        }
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
        let w = d.to_wire("say-hello");
        assert_eq!(w["localId"], "say-hello");
        assert_eq!(w["parameters"][0]["type"], "Text");
        assert_eq!(w["parameters"][0]["required"], true);
        assert_eq!(w["parameters"][1]["options"][0]["value"], "a");
        assert_eq!(w["parameters"][1]["visibleWhen"]["parameterName"], "name");
        assert_eq!(ActionResult::Success.to_wire(), json!({ "accepted": true }));
        assert_eq!(ActionResult::failed("x").to_wire()["accepted"], false);
    }

    #[test]
    fn execute_request_from_wire() {
        let r = ExecuteRequest::from_wire(
            &json!({ "parameters": { "n": 2.5 }, "originClientId": "c1" }),
            CancelToken::default(),
        );
        assert_eq!(r.f64_param("n"), Some(2.5));
        assert_eq!(r.origin_client_id.as_deref(), Some("c1"));
        assert!(r.owner_widget_id.is_none());
    }
}
