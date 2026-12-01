// capability/ui/registry.rs — the `ui` capability.
//!
//! One provider-shaped capability at local id `provider`, as the .NET SDK maps
//! `IUiProvider`: `describe` answers the provider's surfaces, `session.*` drive the
//! sessions in the [`UiHub`](super::hub::UiHub), and `modal.result` wakes whoever waits on
//! a modal. Trees and patches go the other way through the `ui` host API (`client.rs`):
//! `session.snapshot` is answered at once and the tree follows as `ui/snapshot`.
//!
//! A call for a session the plugin no longer holds is answered as done: the two ends have
//! already moved apart, and the host closes or reopens the session itself.

use deck_core::Context;
use serde_json::Value;
use std::sync::Arc;

use super::hub::UiSession;
use super::ops::{
    self as ui_ops, DescribeResult, SessionOpenArgs, SessionOpenResult, SurfaceDescriptor, UiOp,
};
use super::{ModalOutcome, UiEvent, UiOrigin, UiProvider, UiSurface};
use crate::capability::actions::CancelToken;
use crate::capability::{Capability, PROVIDER_LOCAL_ID, parse_op};
use crate::md_protocol::MdClient;
use crate::md_protocol::wire::{
    CapabilityInvoke, DeclaredCapability, ProtocolError, VersionRange, codes, to_data,
};

pub(crate) struct UiRegistry {
    client: MdClient,
    provider: Arc<dyn UiProvider>,
}

impl UiRegistry {
    pub(crate) fn new(client: MdClient, provider: Arc<dyn UiProvider>) -> Self {
        Self { client, provider }
    }

    fn open(&self, cx: &Context, args: SessionOpenArgs) -> SessionOpenResult {
        let Some(version) = ui_ops::negotiate(args.ui_model_version) else {
            return SessionOpenResult::rejected("No overlapping UI model version.");
        };
        let surface = UiSurface::new(
            args.session_id,
            args.surface_kind,
            args.session_mode,
            args.surface_attributes,
            version,
        );
        let Some(view) = self.provider.open(cx, &surface) else {
            let what = surface.view_id().unwrap_or(surface.kind.as_str());
            return SessionOpenResult::rejected(format!("This plugin does not serve '{what}'."));
        };
        let Some(session) = UiSession::start(self.client.clone(), surface, view) else {
            return SessionOpenResult::rejected("The plugin could not start the session.");
        };
        self.client.ui_hub().insert(session);
        SessionOpenResult::accepted(version)
    }
}

impl Capability for UiRegistry {
    fn kind(&self) -> &'static str {
        ui_ops::KIND
    }

    fn declared(&self, _cx: &Context) -> Vec<DeclaredCapability> {
        vec![DeclaredCapability {
            kind: ui_ops::KIND.into(),
            local_id: PROVIDER_LOCAL_ID.into(),
            version_range: VersionRange {
                minimum: ui_ops::MIN_VERSION,
                maximum: ui_ops::MAX_VERSION,
            },
            display_name: None,
        }]
    }

    fn invoke(
        &self,
        cx: &Context,
        _id: &str,
        call: &CapabilityInvoke,
        _cancel: &CancelToken,
    ) -> Result<Value, ProtocolError> {
        let op: UiOp = parse_op(ui_ops::KIND, call)?;
        if !matches!(op, UiOp::Describe) && call.local_id != PROVIDER_LOCAL_ID {
            return Err(ProtocolError::new(
                codes::CAPABILITY_UNAVAILABLE,
                &format!(
                    "No UI provider '{}' is registered in this plugin.",
                    call.local_id
                ),
            ));
        }
        let hub = self.client.ui_hub();
        Ok(match op {
            UiOp::Describe => to_data(&DescribeResult {
                surfaces: self
                    .provider
                    .surfaces()
                    .into_iter()
                    .map(|s| SurfaceDescriptor {
                        kind: s.kind,
                        session_mode: s.session_mode,
                    })
                    .collect(),
                ui_model_version: ui_ops::UI_MODEL_CURRENT,
            }),
            UiOp::SessionOpen { arguments } => to_data(&self.open(cx, arguments)),
            UiOp::SessionSnapshot { arguments } => {
                if let Some(session) = hub.session(&arguments.session_id) {
                    session.snapshot(cx);
                }
                Value::Null
            }
            UiOp::SessionEvent { arguments } => {
                if let Some(session) = hub.session(&arguments.session_id) {
                    let origin = UiOrigin::new(
                        self.client.clone(),
                        arguments.session_id,
                        arguments.client_id,
                    );
                    let event = UiEvent {
                        node_id: arguments.node_id,
                        kind: arguments.kind,
                        data: arguments.data,
                        revision: arguments.revision,
                    };
                    session.event(cx, &event, &origin);
                }
                Value::Null
            }
            UiOp::SessionFlush { arguments } => {
                if let Some(session) = hub.session(&arguments.session_id) {
                    session.flush(self.client.limits().default_request);
                }
                Value::Null
            }
            UiOp::SessionClose { arguments } => {
                if let Some(session) = hub.take(&arguments.session_id) {
                    session.close(cx, arguments.reason.as_deref());
                }
                Value::Null
            }
            UiOp::ModalResult { arguments } => {
                let outcome = match (arguments.cancelled, arguments.value) {
                    (false, Some(value)) => ModalOutcome::Completed(value),
                    _ => ModalOutcome::Cancelled,
                };
                hub.settle(&arguments.modal_id, outcome);
                Value::Null
            }
            UiOp::Unsupported => {
                return Err(ProtocolError::unsupported(ui_ops::KIND, &call.operation));
            }
        })
    }

    fn session_opened(&self, cx: &Context) {
        // A new plugin session holds none of the plugin's resources: register them again,
        // on a thread of its own (the calls wait for the host).
        if self.client.ui_hub().kept_resources().is_empty() {
            return;
        }
        let client = self.client.clone();
        let cx = cx.clone();
        let spawned = std::thread::Builder::new()
            .name("macrodeck-ui-resources".into())
            .spawn(move || client.reregister_ui_resources(&cx));
        if let Err(e) = spawned {
            tracing::warn!("no thread to register the UI resources again: {e}");
        }
    }

    fn session_lost(&self, cx: &Context) {
        // UI sessions are never resumed, and the host cancels every open modal.
        let hub = self.client.ui_hub();
        for session in hub.take_all() {
            session.close(cx, Some("connection to Macro Deck lost"));
        }
        hub.cancel_modals();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::test_cx;
    use crate::capability::ui::hub::tests::Counter;
    use crate::capability::ui::{UiSurfaceKind, UiView};
    use serde_json::json;
    use std::sync::Mutex;

    struct Provider {
        seen: Arc<Mutex<Vec<String>>>,
    }

    impl UiProvider for Provider {
        fn surfaces(&self) -> Vec<UiSurfaceKind> {
            vec![UiSurfaceKind::dialog(), UiSurfaceKind::widget()]
        }

        fn open(&self, _cx: &Context, surface: &UiSurface) -> Option<Box<dyn UiView>> {
            (surface.view_id() == Some("counter")).then(|| {
                Box::new(Counter {
                    count: 0,
                    seen: self.seen.clone(),
                }) as Box<dyn UiView>
            })
        }
    }

    fn registry() -> (UiRegistry, Arc<Mutex<Vec<String>>>, Context) {
        let seen = Arc::new(Mutex::new(vec![]));
        let provider = Arc::new(Provider { seen: seen.clone() });
        (UiRegistry::new(MdClient::new(), provider), seen, test_cx())
    }

    fn call(r: &UiRegistry, cx: &Context, local_id: &str, op: &str, args: Value) -> Value {
        let call = CapabilityInvoke {
            kind: ui_ops::KIND.into(),
            local_id: local_id.into(),
            operation: op.into(),
            arguments: Some(args),
        };
        r.invoke(cx, "inv", &call, &CancelToken::default())
            .unwrap_or_else(|e| json!({ "error": e.code }))
    }

    fn open(view: &str, version: i32) -> Value {
        json!({ "sessionId": "s1", "surfaceKind": "dialog", "sessionMode": "exclusive",
                "surfaceAttributes": { "viewId": view, "modalId": "m1" }, "uiModelVersion": version })
    }

    #[test]
    fn describes_its_surfaces() {
        let (r, _, cx) = registry();
        assert_eq!(r.declared(&cx)[0].kind, "ui");
        assert_eq!(r.declared(&cx)[0].local_id, "provider");
        assert_eq!(
            call(&r, &cx, "anything", "describe", json!({})),
            json!({ "surfaces": [
                { "kind": "dialog", "sessionMode": "exclusive" },
                { "kind": "widget", "sessionMode": "shared" }
            ], "uiModelVersion": 4 })
        );
        assert_eq!(
            call(
                &r,
                &cx,
                "other",
                "session.close",
                json!({ "sessionId": "x" })
            )["error"],
            "CAPABILITY_UNAVAILABLE"
        );
        assert_eq!(
            call(&r, &cx, "provider", "notification.result", json!({}))["error"],
            "CAPABILITY_UNSUPPORTED"
        );
    }

    #[test]
    fn opens_declines_and_closes_sessions() {
        let (r, seen, cx) = registry();
        assert_eq!(
            call(&r, &cx, "provider", "session.open", open("nope", 4)),
            json!({ "accepted": false, "rejectionReason": "This plugin does not serve 'nope'." })
        );
        assert_eq!(
            call(&r, &cx, "provider", "session.open", open("counter", 2))["accepted"],
            false
        );
        assert_eq!(
            call(&r, &cx, "provider", "session.open", open("counter", 9)),
            json!({ "accepted": true, "negotiatedUiModelVersion": 4 })
        );
        let hub = r.client.ui_hub();
        assert_eq!(hub.session("s1").unwrap().surface.modal_id(), Some("m1"));

        // Not connected: what the view sends is dropped by its thread, the calls still answer.
        assert!(
            call(
                &r,
                &cx,
                "provider",
                "session.snapshot",
                json!({ "sessionId": "s1" })
            )
            .is_null()
        );
        let press =
            json!({ "sessionId": "s1", "nodeId": "counter", "name": "press", "clientId": "c1" });
        assert!(call(&r, &cx, "provider", "session.event", press).is_null());
        assert!(
            call(
                &r,
                &cx,
                "provider",
                "session.flush",
                json!({ "sessionId": "s1" })
            )
            .is_null()
        );
        let gone = json!({ "sessionId": "gone", "nodeId": "x", "name": "press" });
        assert!(call(&r, &cx, "provider", "session.event", gone).is_null());

        let close = json!({ "sessionId": "s1", "reason": "dismissed" });
        assert!(call(&r, &cx, "provider", "session.close", close.clone()).is_null());
        assert!(call(&r, &cx, "provider", "session.close", close).is_null());
        assert!(hub.session("s1").is_none());
        assert_eq!(
            *seen.lock().unwrap(),
            ["press counter c1", "closed dismissed"]
        );
    }

    #[test]
    fn a_modal_result_reaches_its_opener() {
        let (r, _, cx) = registry();
        let answer = json!({ "modalId": "m1", "cancelled": false, "value": "kitchen" });
        assert!(call(&r, &cx, "provider", "modal.result", answer).is_null());
        let dismissed = json!({ "modalId": "m2", "cancelled": true });
        call(&r, &cx, "provider", "modal.result", dismissed);
        let cancel = CancelToken::default();
        assert_eq!(
            r.client.await_modal("m1", &cancel).as_str(),
            Some("kitchen")
        );
        assert_eq!(r.client.await_modal("m2", &cancel), ModalOutcome::Cancelled);
    }

    #[test]
    fn a_lost_connection_closes_sessions() {
        let (r, seen, cx) = registry();
        call(&r, &cx, "provider", "session.open", open("counter", 4));
        r.session_lost(&cx);
        r.session_lost(&cx);
        assert!(r.client.ui_hub().session("s1").is_none());
        assert_eq!(
            *seen.lock().unwrap(),
            ["closed connection to Macro Deck lost"]
        );
    }
}
