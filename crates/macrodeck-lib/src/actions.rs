//! The `actions` capability kind: describe / execute (options, state, icon not in the spike).

use crate::runtime::Host;
use futures_util::future::BoxFuture;
use serde_json::{Map, Value, json};
use std::future::Future;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// One declared parameter; the host renders the editor (no HTML property inspector).
#[derive(Clone)]
pub struct Param(Value);

impl Param {
    fn base(name: &str, ty: &str, label: &str) -> Self {
        Self(json!({ "name": name, "type": ty, "label": label }))
    }
    pub fn text(name: &str, label: &str) -> Self {
        Self::base(name, "Text", label)
    }
    pub fn slider(name: &str, label: &str, min: f64, max: f64) -> Self {
        let mut p = Self::base(name, "Slider", label);
        p.0["min"] = json!(min);
        p.0["max"] = json!(max);
        p.0["showSlider"] = json!(true);
        p
    }
    pub fn required(mut self) -> Self {
        self.0["required"] = json!(true);
        self
    }
    pub fn default_value(mut self, v: Value) -> Self {
        self.0["defaultValue"] = v;
        self
    }
}

/// Context handed to an action's execute handler.
pub struct ActionCx {
    pub parameters: Map<String, Value>,
    pub origin_client_id: Option<String>,
    pub host: Host,
    pub cancel: CancellationToken,
}

impl ActionCx {
    pub fn str_param(&self, name: &str) -> Option<&str> {
        self.parameters.get(name).and_then(Value::as_str)
    }
}

/// What an execute returns; maps to `ActionExecuteResult`.
pub enum Outcome {
    Success,
    Failed(String),
}

type ExecFn = dyn Fn(ActionCx) -> BoxFuture<'static, anyhow::Result<Outcome>> + Send + Sync;

#[derive(Clone)]
pub struct Action {
    pub(crate) id: String,
    name: String,
    description: String,
    params: Vec<Param>,
    pub(crate) exec: Arc<ExecFn>,
}

impl Action {
    pub fn new<F, Fut>(id: &str, name: &str, exec: F) -> Self
    where
        F: Fn(ActionCx) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = anyhow::Result<Outcome>> + Send + 'static,
    {
        Self {
            id: id.into(),
            name: name.into(),
            description: String::new(),
            params: vec![],
            exec: Arc::new(move |cx| Box::pin(exec(cx))),
        }
    }
    pub fn description(mut self, d: &str) -> Self {
        self.description = d.into();
        self
    }
    pub fn param(mut self, p: Param) -> Self {
        self.params.push(p);
        self
    }
    pub(crate) fn display_name(&self) -> &str {
        &self.name
    }

    pub(crate) fn descriptor(&self) -> Value {
        json!({
            "localId": self.id,
            "name": self.name,
            "description": self.description,
            "parameters": self.params.iter().map(|p| p.0.clone()).collect::<Vec<_>>(),
        })
    }
}

pub(crate) fn outcome_json(o: Outcome) -> Value {
    match o {
        Outcome::Success => json!({ "accepted": true }),
        Outcome::Failed(msg) => json!({ "accepted": false, "message": msg }),
    }
}
