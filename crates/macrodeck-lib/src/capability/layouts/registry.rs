// capability/layouts/registry.rs — the `layout-provider` capability.
//!
//! Mirrors the .NET SDK's handler: one provider-shaped capability at local id `provider`,
//! which only describes the provider and answers its catalogue. Registering goes the other
//! way, through the `layouts` host API (`client.rs`).

use deck_core::Context;
use serde_json::Value;

use super::ops::{self as layout_ops, DescribeResult, LayoutOp, LayoutsResult};
use crate::capability::actions::CancelToken;
use crate::capability::{Capability, PROVIDER_LOCAL_ID, parse_op};
use crate::md_protocol::MdClient;
use crate::md_protocol::wire::{
    CapabilityInvoke, DeclaredCapability, ProtocolError, VersionRange, codes, to_data,
};

pub(crate) struct LayoutRegistry {
    client: MdClient,
    /// The plugin's name, which the catalogue is offered under.
    plugin_name: String,
}

impl LayoutRegistry {
    pub(crate) fn new(client: MdClient, plugin_name: String) -> Self {
        Self {
            client,
            plugin_name,
        }
    }
}

impl Capability for LayoutRegistry {
    fn kind(&self) -> &'static str {
        layout_ops::KIND
    }

    fn declared(&self, _cx: &Context) -> Vec<DeclaredCapability> {
        vec![DeclaredCapability {
            kind: layout_ops::KIND.into(),
            local_id: PROVIDER_LOCAL_ID.into(),
            version_range: VersionRange {
                minimum: layout_ops::VERSION,
                maximum: layout_ops::VERSION,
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
        let op: LayoutOp = parse_op(layout_ops::KIND, call)?;
        if !matches!(op, LayoutOp::Describe) && call.local_id != PROVIDER_LOCAL_ID {
            return Err(ProtocolError::new(
                codes::CAPABILITY_UNAVAILABLE,
                &format!(
                    "No layout provider '{}' is registered in this plugin.",
                    call.local_id
                ),
            ));
        }
        let layouts = self.client.layout_catalog().all();
        Ok(match op {
            LayoutOp::Describe => to_data(&DescribeResult {
                provider_name: self.plugin_name.clone(),
                layouts,
            }),
            LayoutOp::Layouts => to_data(&LayoutsResult { layouts }),
            LayoutOp::Unsupported => {
                return Err(ProtocolError::unsupported(
                    layout_ops::KIND,
                    &call.operation,
                ));
            }
        })
    }

    fn session_opened(&self, _cx: &Context) {
        // Layouts go first: a device registered right after names one of them. The device
        // kind registers them itself when the plugin has one, in that order.
        if self.client.device_hub().has_provider() {
            return;
        }
        let client = self.client.clone();
        let spawned = std::thread::Builder::new()
            .name("macrodeck-layouts".into())
            .spawn(move || client.send_layouts());
        if let Err(e) = spawned {
            tracing::warn!("no thread to register the layouts: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::layouts::{Layout, LayoutGrid};
    use crate::capability::test_cx;
    use serde_json::json;

    fn call(r: &LayoutRegistry, local_id: &str, op: &str) -> Value {
        let call = CapabilityInvoke {
            kind: layout_ops::KIND.into(),
            local_id: local_id.into(),
            operation: op.into(),
            arguments: None,
        };
        r.invoke(&test_cx(), "inv", &call, &CancelToken::default())
            .unwrap_or_else(|e| json!({ "error": e.code }))
    }

    #[test]
    fn declare_describe_layouts() {
        let client = MdClient::new();
        client
            .register_layout(Layout::new("pad", "Pad").grid(LayoutGrid::new(2, 3)))
            .unwrap();
        let r = LayoutRegistry::new(client, "Pads".into());

        let declared = r.declared(&test_cx());
        assert_eq!(
            (declared[0].kind.as_str(), declared[0].local_id.as_str()),
            ("layout-provider", "provider")
        );

        let d = call(&r, "anything", "describe");
        assert_eq!(d["providerName"], "Pads");
        assert_eq!(d["layouts"][0]["regions"][0]["grid"]["columns"], 3);
        assert_eq!(call(&r, "provider", "layouts")["layouts"][0]["id"], "pad");
        assert_eq!(
            call(&r, "other", "layouts")["error"],
            "CAPABILITY_UNAVAILABLE"
        );
        assert_eq!(
            call(&r, "provider", "resize")["error"],
            "CAPABILITY_UNSUPPORTED"
        );
    }
}
