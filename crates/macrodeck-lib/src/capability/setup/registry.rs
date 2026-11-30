// capability/setup/registry.rs — the plugin's setup flow: the `config-flow` capability.
//!
//! Mirrors the .NET SDK's handler: one provider-shaped capability at local id `provider`,
//! one [`SetupFlow`] per host-minted session id, released when the flow completes, when
//! the host abandons it, or after 15 idle minutes.

use deck_core::Context;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::capability::actions::CancelToken;
use crate::capability::setup::ops::{self as setup_ops, DescribeResult, ResultDto, SetupOp};
use crate::capability::setup::{FlowInput, FlowResult, SetupFlow, SetupFlowProvider};
use crate::capability::{Capability, PROVIDER_LOCAL_ID, parse_op};
use crate::md_protocol::wire::{
    CapabilityInvoke, DeclaredCapability, ProtocolError, VersionRange, codes, to_data,
};

/// `PluginConfigFlowSessions.IdleTimeout`.
const IDLE_TIMEOUT: Duration = Duration::from_secs(15 * 60);

type Flow = Arc<Mutex<Box<dyn SetupFlow>>>;

pub(crate) struct SetupRegistry {
    provider: SetupFlowProvider,
    /// Live sessions by id, with when each was last used.
    sessions: Mutex<HashMap<String, (Flow, Instant)>>,
}

impl SetupRegistry {
    pub(crate) fn new(provider: SetupFlowProvider) -> Self {
        Self {
            provider,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    fn sessions(&self) -> std::sync::MutexGuard<'_, HashMap<String, (Flow, Instant)>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The session's flow, marked as used now.
    fn flow(&self, session_id: &str) -> Option<Flow> {
        let mut sessions = self.sessions();
        let (flow, touched) = sessions.get_mut(session_id)?;
        *touched = Instant::now();
        Some(flow.clone())
    }
}

/// Run one flow call. Only one call per session runs at a time; a flow that panicked
/// before stays usable (its state is whatever the panic left).
fn call(flow: &Flow, f: impl FnOnce(&mut dyn SetupFlow) -> FlowResult) -> FlowResult {
    let mut flow = flow.lock().unwrap_or_else(|e| e.into_inner());
    f(flow.as_mut())
}

impl Capability for SetupRegistry {
    fn kind(&self) -> &'static str {
        setup_ops::KIND
    }

    fn declared(&self, _cx: &Context) -> Vec<DeclaredCapability> {
        vec![DeclaredCapability {
            kind: setup_ops::KIND.into(),
            local_id: PROVIDER_LOCAL_ID.into(),
            version_range: VersionRange {
                minimum: setup_ops::VERSION,
                maximum: setup_ops::VERSION,
            },
            display_name: None,
        }]
    }

    fn invoke(
        &self,
        cx: &Context,
        _id: &str,
        call_: &CapabilityInvoke,
        _cancel: &CancelToken,
    ) -> Result<Value, ProtocolError> {
        self.sessions()
            .retain(|_, (_, touched)| touched.elapsed() < IDLE_TIMEOUT);

        let op: SetupOp = parse_op(setup_ops::KIND, call_)?;
        if !matches!(op, SetupOp::Describe) && call_.local_id != PROVIDER_LOCAL_ID {
            return Err(ProtocolError::new(
                codes::CAPABILITY_UNAVAILABLE,
                &format!(
                    "No setup flow provider '{}' is registered in this plugin.",
                    call_.local_id
                ),
            ));
        }
        Ok(match op {
            SetupOp::Describe => to_data(&DescribeResult {
                allows_multiple_configurations: self.provider.allows_multiple,
                serves_config_ui_tree: false,
                requires_configuration: self.provider.requires_configuration,
            }),
            SetupOp::Start { arguments } => {
                let flow: Flow = Arc::new(Mutex::new((self.provider.factory)()));
                // A repeated start for one session replaces the flow it had.
                self.sessions()
                    .insert(arguments.session_id, (flow.clone(), Instant::now()));
                let context = arguments.oauth.into_context(arguments.entry_title);
                to_data(&ResultDto::from(call(&flow, |f| f.start(cx, &context))))
            }
            SetupOp::Submit { arguments } => {
                let Some(flow) = self.flow(&arguments.session_id) else {
                    return Err(ProtocolError::new(
                        codes::CAPABILITY_UNAVAILABLE,
                        "This setup session has expired or was never started. Please restart setup.",
                    ));
                };
                let context = arguments.oauth.into_context(arguments.entry_title);
                let input = FlowInput {
                    values: arguments.input,
                };
                let result = call(&flow, |f| {
                    f.submit(cx, &arguments.step_id, &input, &context)
                });
                if matches!(
                    result,
                    FlowResult::Complete { .. } | FlowResult::CompleteWithoutEntry
                ) {
                    self.sessions().remove(&arguments.session_id);
                }
                to_data(&ResultDto::from(result))
            }
            // An unknown or already released session is no error: the host may abandon one
            // this side swept for being idle.
            SetupOp::Abandon { arguments } => {
                self.sessions().remove(&arguments.session_id);
                Value::Null
            }
            SetupOp::Unsupported => {
                return Err(ProtocolError::unsupported(
                    setup_ops::KIND,
                    &call_.operation,
                ));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::setup::{FlowContext, FlowStep};
    use serde_json::json;

    /// Counts its steps: per-session state in the flow.
    #[derive(Default)]
    struct Counting(u32);

    impl SetupFlow for Counting {
        fn start(&mut self, _cx: &Context, flow: &FlowContext) -> FlowResult {
            FlowResult::step(FlowStep::new("one").title(flow.redirect_uri.clone()))
        }

        fn submit(
            &mut self,
            _cx: &Context,
            step_id: &str,
            input: &FlowInput,
            _flow: &FlowContext,
        ) -> FlowResult {
            self.0 += 1;
            match (step_id, input.str("name")) {
                (_, None) => FlowResult::error(FlowStep::new(step_id), "")
                    .field_error("name", format!("missing on try {}", self.0)),
                (_, Some(name)) => FlowResult::complete(name),
            }
        }
    }

    fn cx() -> Context {
        use deck_core::{CoreMsg, Extensions};
        let (tx, _rx) = crossbeam_channel::unbounded::<CoreMsg>();
        Context::new(
            "t",
            Extensions::new(),
            Arc::new(deck_core::ChannelBus::new(tx)),
            Arc::new(()),
        )
    }

    fn invoke(r: &SetupRegistry, op: &str, args: Value) -> Value {
        let call = CapabilityInvoke {
            kind: "config-flow".into(),
            local_id: "provider".into(),
            operation: op.into(),
            arguments: Some(args),
        };
        r.invoke(&cx(), "inv", &call, &CancelToken::default())
            .unwrap_or_else(|e| json!({ "error": e.code }))
    }

    #[test]
    fn sessions_keep_their_flow_until_complete() {
        let r = SetupRegistry::new(SetupFlowProvider::new(Counting::default).single_entry());
        let d = invoke(&r, "describe", Value::Null);
        assert_eq!(
            d,
            json!({ "allowsMultipleConfigurations": false, "servesConfigUiTree": false, "requiresConfiguration": true })
        );

        let oauth = json!({ "redirectUri": "http://cb", "state": "s" });
        let start = |id: &str| invoke(&r, "flow.start", json!({ "sessionId": id, "oAuth": oauth }));
        let submit = |id: &str, input: Value| {
            invoke(
                &r,
                "flow.submit",
                json!({ "sessionId": id, "stepId": "one", "input": input, "oAuth": oauth }),
            )
        };
        assert_eq!(start("a")["nextStep"]["title"], "http://cb");
        start("b");
        assert_eq!(
            submit("a", json!({}))["fieldErrors"]["name"],
            "missing on try 1"
        );
        assert_eq!(
            submit("a", json!({}))["fieldErrors"]["name"],
            "missing on try 2"
        );
        assert_eq!(
            submit("b", json!({}))["fieldErrors"]["name"],
            "missing on try 1",
            "each session has its own flow"
        );
        assert_eq!(submit("a", json!({ "name": "Home" }))["entryTitle"], "Home");
        assert_eq!(
            submit("a", json!({ "name": "Home" }))["error"],
            "CAPABILITY_UNAVAILABLE",
            "a completed session is released"
        );
        assert_eq!(
            invoke(&r, "flow.abandon", json!({ "sessionId": "b" })),
            Value::Null
        );
        assert_eq!(
            invoke(&r, "flow.abandon", json!({ "sessionId": "zz" })),
            Value::Null
        );
        assert_eq!(submit("b", json!({}))["error"], "CAPABILITY_UNAVAILABLE");
        assert_eq!(
            invoke(&r, "flow.start", json!({}))["error"],
            "INVALID_PAYLOAD"
        );
    }
}
