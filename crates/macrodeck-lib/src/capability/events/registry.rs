// capability/events/registry.rs — the plugin's event providers: the `events` capability.
//!
//! Mirrors the .NET SDK's handler: one provider-shaped capability at local id `provider`;
//! `describe` merges every provider's events, `options` goes to the provider that lists
//! the event.

use deck_core::Context;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Arc;

use crate::capability::actions::CancelToken;
use crate::capability::actions::ops::OptionsResultDto;
use crate::capability::events::ops::{self as event_ops, EventCatalog, EventOp};
use crate::capability::events::{EventDefinition, EventProvider};
use crate::capability::{Capability, PROVIDER_LOCAL_ID, parse_op};
use crate::md_protocol::wire::{
    CapabilityInvoke, DeclaredCapability, ProtocolError, VersionRange, codes, to_data,
};

pub(crate) struct EventRegistry {
    providers: Vec<Arc<dyn EventProvider>>,
    /// The plugin's name, for a catalogue no provider names.
    plugin_name: String,
}

impl EventRegistry {
    pub(crate) fn new(providers: Vec<Arc<dyn EventProvider>>, plugin_name: String) -> Self {
        Self {
            providers,
            plugin_name,
        }
    }

    /// Every provider's events, in order, without repeated ids.
    fn collect(&self, cx: &Context) -> Vec<(usize, EventDefinition)> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (i, p) in self.providers.iter().enumerate() {
            for d in p.events(cx) {
                if d.id().is_empty() || !seen.insert(d.id().to_string()) {
                    tracing::warn!(id = d.id(), "event id empty or repeated; dropped");
                    continue;
                }
                out.push((i, d));
            }
        }
        out
    }

    fn describe(&self, cx: &Context) -> EventCatalog {
        let events = self.collect(cx);
        EventCatalog {
            provider_name: self
                .providers
                .iter()
                .find_map(|p| p.provider_name().filter(|n| !n.is_empty()))
                .unwrap_or_else(|| self.plugin_name.clone()),
            has_dynamic_event_options: events.iter().any(|(_, d)| d.has_dynamic_options()),
            events: events.iter().map(|(_, d)| d.descriptor()).collect(),
        }
    }
}

impl Capability for EventRegistry {
    fn kind(&self) -> &'static str {
        event_ops::KIND
    }

    fn declared(&self, _cx: &Context) -> Vec<DeclaredCapability> {
        vec![DeclaredCapability {
            kind: event_ops::KIND.into(),
            local_id: PROVIDER_LOCAL_ID.into(),
            version_range: VersionRange {
                minimum: event_ops::VERSION,
                maximum: event_ops::VERSION,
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
        let op: EventOp = parse_op(event_ops::KIND, call)?;
        if !matches!(op, EventOp::Describe) && call.local_id != PROVIDER_LOCAL_ID {
            return Err(ProtocolError::new(
                codes::CAPABILITY_UNAVAILABLE,
                &format!(
                    "No events provider '{}' is registered in this plugin.",
                    call.local_id
                ),
            ));
        }
        Ok(match op {
            EventOp::Describe => to_data(&self.describe(cx)),
            EventOp::Options { arguments } => {
                let (event_id, req) = arguments.into_request();
                let Some((i, _)) = self
                    .collect(cx)
                    .into_iter()
                    .find(|(_, d)| d.id() == event_id && d.has_dynamic_options())
                else {
                    return Err(ProtocolError::new(
                        codes::CAPABILITY_UNAVAILABLE,
                        &format!("Event '{event_id}' does not support dynamic options."),
                    ));
                };
                let result = self.providers[i].options(cx, &event_id, &req);
                to_data(&OptionsResultDto::from(&result))
            }
            EventOp::Unsupported => {
                return Err(ProtocolError::unsupported(event_ops::KIND, &call.operation));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::actions::{OptionsRequest, OptionsResult, Param};
    use serde_json::json;

    struct Studio;

    impl EventProvider for Studio {
        fn events(&self, _cx: &Context) -> Vec<EventDefinition> {
            vec![
                EventDefinition::new("scene-changed", "Scene changed")
                    .param(Param::dynamic_choice("sceneId", "Scene")),
                EventDefinition::new("stream-started", "Stream started"),
                EventDefinition::new("scene-changed", "Again"),
            ]
        }

        fn options(&self, _cx: &Context, event_id: &str, req: &OptionsRequest) -> OptionsResult {
            OptionsResult::new([(event_id.to_string(), req.parameter.clone())])
        }
    }

    fn cx() -> Context {
        use deck_core::{CoreMsg, Extensions};
        let (tx, _rx) = crossbeam_channel::unbounded::<CoreMsg>();
        Context::new(
            "com.example.test",
            Extensions::new(),
            Arc::new(deck_core::ChannelBus::new(tx)),
            Arc::new(()),
        )
    }

    fn call(r: &EventRegistry, local_id: &str, op: &str, args: Value) -> Value {
        let call = CapabilityInvoke {
            kind: "events".into(),
            local_id: local_id.into(),
            operation: op.into(),
            arguments: Some(args),
        };
        r.invoke(&cx(), "inv", &call, &CancelToken::default())
            .unwrap_or_else(|e| json!({ "error": e.code }))
    }

    #[test]
    fn declare_describe_options() {
        let r = EventRegistry::new(vec![Arc::new(Studio)], "Studio plugin".into());
        let declared = r.declared(&cx());
        assert_eq!(declared.len(), 1);
        assert_eq!(
            (
                declared[0].local_id.as_str(),
                declared[0].version_range.minimum
            ),
            ("provider", 1)
        );

        let d = call(&r, "provider", "describe", json!({}));
        assert_eq!(d["providerName"], "Studio plugin");
        assert_eq!(
            d["events"].as_array().unwrap().len(),
            2,
            "the repeat is dropped"
        );
        assert_eq!(d["hasDynamicEventOptions"], true);

        let args = |event: &str| json!({ "eventId": event, "parameterName": "sceneId" });
        let o = call(&r, "provider", "options", args("scene-changed"));
        assert_eq!(
            o["options"][0],
            json!({ "value": "scene-changed", "label": "sceneId" })
        );
        assert_eq!(
            call(&r, "provider", "options", args("stream-started"))["error"],
            "CAPABILITY_UNAVAILABLE",
            "no dynamic choice to fill"
        );
        assert_eq!(
            call(&r, "other", "options", args("scene-changed"))["error"],
            "CAPABILITY_UNAVAILABLE"
        );
        assert_eq!(
            call(&r, "provider", "trigger", json!({}))["error"],
            "CAPABILITY_UNSUPPORTED"
        );
    }
}
