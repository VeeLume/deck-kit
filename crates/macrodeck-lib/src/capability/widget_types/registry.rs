// capability/widget_types/registry.rs — the `widget-type-provider` capability.
//!
//! One provider-shaped capability at local id `provider` that only describes the provider
//! and answers its catalogue; registering goes the other way (`client.rs`). The tiles are
//! drawn through the `ui` kind.

use deck_core::Context;
use serde_json::Value;

use super::ops::{self as widget_ops, DescribeResult, WidgetTypeOp, WidgetTypesResult};
use crate::capability::actions::CancelToken;
use crate::capability::{Capability, PROVIDER_LOCAL_ID, parse_op};
use crate::md_protocol::MdClient;
use crate::md_protocol::wire::{
    CapabilityInvoke, DeclaredCapability, ProtocolError, VersionRange, codes, to_data,
};

pub(crate) struct WidgetTypeRegistry {
    client: MdClient,
    /// The plugin's name, which the types are offered under.
    plugin_name: String,
}

impl WidgetTypeRegistry {
    pub(crate) fn new(client: MdClient, plugin_name: String) -> Self {
        Self {
            client,
            plugin_name,
        }
    }
}

impl Capability for WidgetTypeRegistry {
    fn kind(&self) -> &'static str {
        widget_ops::KIND
    }

    fn declared(&self, _cx: &Context) -> Vec<DeclaredCapability> {
        vec![DeclaredCapability {
            kind: widget_ops::KIND.into(),
            local_id: PROVIDER_LOCAL_ID.into(),
            version_range: VersionRange {
                minimum: widget_ops::VERSION,
                maximum: widget_ops::VERSION,
            },
            display_name: None,
        }]
    }

    fn invoke(
        &self,
        _cx: &Context,
        _id: &str,
        call: &CapabilityInvoke,
        _cancel: &CancelToken,
    ) -> Result<Value, ProtocolError> {
        let op: WidgetTypeOp = parse_op(widget_ops::KIND, call)?;
        if !matches!(op, WidgetTypeOp::Describe) && call.local_id != PROVIDER_LOCAL_ID {
            return Err(ProtocolError::new(
                codes::CAPABILITY_UNAVAILABLE,
                &format!(
                    "No widget type provider '{}' is registered in this plugin.",
                    call.local_id
                ),
            ));
        }
        let widget_types = self.client.widget_type_catalog().all();
        Ok(match op {
            WidgetTypeOp::Describe => to_data(&DescribeResult {
                provider_name: self.plugin_name.clone(),
                widget_types,
            }),
            WidgetTypeOp::WidgetTypes => to_data(&WidgetTypesResult { widget_types }),
            WidgetTypeOp::Unsupported => {
                return Err(ProtocolError::unsupported(
                    widget_ops::KIND,
                    &call.operation,
                ));
            }
        })
    }

    fn session_opened(&self, _cx: &Context) {
        // Registration is a push and waits for the host: a thread of its own.
        let client = self.client.clone();
        let spawned = std::thread::Builder::new()
            .name("macrodeck-widget-types".into())
            .spawn(move || client.send_widget_types());
        if let Err(e) = spawned {
            tracing::warn!("no thread to register the widget types: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::test_cx;
    use crate::capability::widget_types::WidgetType;
    use serde_json::json;

    #[test]
    fn answers_the_catalogue() {
        let client = MdClient::new();
        client.widget_type_catalog().bind("com.example.tiles");
        assert_eq!(
            client.register_widget_type(WidgetType::new("tile", "Tile")),
            Ok(None),
            "kept while not connected"
        );
        let r = WidgetTypeRegistry::new(client, "Tiles".into());
        let cx = test_cx();
        assert_eq!(r.declared(&cx)[0].kind, "widget-type-provider");
        let call = |local: &str, op: &str| {
            let call = CapabilityInvoke {
                kind: widget_ops::KIND.into(),
                local_id: local.into(),
                operation: op.into(),
                arguments: None,
            };
            r.invoke(&cx, "inv", &call, &CancelToken::default())
                .unwrap_or_else(|e| json!({ "error": e.code }))
        };
        let d = call("anything", "describe");
        assert_eq!(d["providerName"], "Tiles");
        assert_eq!(d["widgetTypes"][0]["id"], "tile");
        assert_eq!(
            call("provider", "widget-types")["widgetTypes"][0]["name"],
            "Tile"
        );
        assert_eq!(
            call("other", "widget-types")["error"],
            "CAPABILITY_UNAVAILABLE"
        );
        assert_eq!(call("provider", "nope")["error"], "CAPABILITY_UNSUPPORTED");
    }
}
