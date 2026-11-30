// capability/variables/registry.rs — the plugin's variable providers: the `variables` capability.
//!
//! Mirrors the .NET SDK's handler: one declared capability per variable, at its id;
//! `describe` lists every provider's variables; `get` and `set` go to the provider that
//! lists the variable. A write is refused here unless the variable declared `write`, so
//! a provider's `write` only sees variables that accept one.

use deck_core::Context;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Arc;

use crate::capability::actions::CancelToken;
use crate::capability::variables::ops::{
    self as variable_ops, DescribeResult, DiscoverResult, ReadingDto, ResolveResult, SetResult,
    SetStatus, SubscribeResult, VariableOp,
};
use crate::capability::variables::{VariableDefinition, VariableProvider};
use crate::capability::{Capability, parse_op};
use crate::md_protocol::wire::{
    CapabilityInvoke, DeclaredCapability, ProtocolError, VersionRange, codes, to_data,
};

/// `VariableLimits.MaxEagerVariablesPerProvider`, counted across the whole plugin (the
/// host keeps the first ones and drops the rest).
const MAX_EAGER: usize = 256;

pub(crate) struct VariableRegistry {
    providers: Vec<Arc<dyn VariableProvider>>,
}

impl VariableRegistry {
    pub(crate) fn new(providers: Vec<Arc<dyn VariableProvider>>) -> Self {
        Self { providers }
    }

    /// Every provider's list, in order, without repeated ids and within the limit.
    fn collect(
        &self,
        list: impl Fn(&dyn VariableProvider) -> Vec<VariableDefinition>,
    ) -> Vec<(usize, VariableDefinition)> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (i, p) in self.providers.iter().enumerate() {
            for d in list(p.as_ref()) {
                if d.id().is_empty() || !seen.insert(d.id().to_string()) {
                    tracing::warn!(id = d.id(), "variable id empty or repeated; dropped");
                    continue;
                }
                if out.len() == MAX_EAGER {
                    tracing::error!(
                        "more than {MAX_EAGER} variables; the first {MAX_EAGER} are kept"
                    );
                    return out;
                }
                out.push((i, d));
            }
        }
        out
    }

    /// The provider listing `id` now, with its definition.
    fn find(&self, cx: &Context, id: &str) -> Option<(&dyn VariableProvider, VariableDefinition)> {
        self.collect(|p| p.variables(cx))
            .into_iter()
            .find(|(_, d)| d.id() == id)
            .map(|(i, d)| (self.providers[i].as_ref(), d))
    }

    fn describe(&self, cx: &Context) -> DescribeResult {
        let dtos = |defs: Vec<(usize, VariableDefinition)>| {
            defs.iter().map(|(_, d)| d.to_dto()).collect::<Vec<_>>()
        };
        DescribeResult {
            variables: dtos(self.collect(|p| p.variables(cx))),
            declared_variables: dtos(self.collect(|p| p.declared_variables(cx))),
            variables_depend_on_configuration: self
                .providers
                .iter()
                .any(|p| p.depends_on_configuration()),
            supports_catalog: false,
            supports_push: false,
            supports_search: false,
        }
    }
}

impl Capability for VariableRegistry {
    fn kind(&self) -> &'static str {
        variable_ops::KIND
    }

    fn declared(&self, cx: &Context) -> Vec<DeclaredCapability> {
        self.collect(|p| p.declared_variables(cx))
            .into_iter()
            .map(|(_, d)| DeclaredCapability {
                kind: variable_ops::KIND.into(),
                local_id: d.id().to_string(),
                version_range: VersionRange {
                    minimum: variable_ops::VERSION,
                    maximum: variable_ops::VERSION,
                },
                display_name: Some(d.name().to_string()),
            })
            .collect()
    }

    fn invoke(
        &self,
        cx: &Context,
        _id: &str,
        call: &CapabilityInvoke,
        _cancel: &CancelToken,
    ) -> Result<Value, ProtocolError> {
        Ok(match parse_op(variable_ops::KIND, call)? {
            VariableOp::Describe => to_data(&self.describe(cx)),
            VariableOp::Get => {
                let Some((provider, _)) = self.find(cx, &call.local_id) else {
                    return Err(ProtocolError::new(
                        codes::CAPABILITY_UNAVAILABLE,
                        &format!(
                            "No variable '{}' is registered in this plugin.",
                            call.local_id
                        ),
                    ));
                };
                to_data(&ReadingDto::from(&provider.read(cx, &call.local_id)))
            }
            VariableOp::Set { arguments } => to_data(&match self.find(cx, &call.local_id) {
                None => SetResult::status(SetStatus::NotFound),
                Some((_, d)) if !d.is_writable() => SetResult::status(SetStatus::NotWritable),
                Some((provider, _)) => {
                    SetResult::from(provider.write(cx, &call.local_id, arguments.value.into()))
                }
            }),
            VariableOp::Discover => to_data(&DiscoverResult::default()),
            VariableOp::Resolve => to_data(&ResolveResult::default()),
            VariableOp::Subscribe => to_data(&SubscribeResult::default()),
            VariableOp::Unsupported => {
                return Err(ProtocolError::unsupported(
                    variable_ops::KIND,
                    &call.operation,
                ));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::variables::{VariableReading, VariableType, VariableValue, WriteResult};
    use serde_json::json;
    use std::sync::Mutex;

    struct Volume(Mutex<f64>);

    impl VariableProvider for Volume {
        fn variables(&self, _cx: &Context) -> Vec<VariableDefinition> {
            vec![
                VariableDefinition::new("volume", "t_volume", VariableType::Numeric).writable(),
                VariableDefinition::new("muted", "t_muted", VariableType::Boolean),
                VariableDefinition::new("volume", "t_again", VariableType::Text),
            ]
        }

        fn read(&self, _cx: &Context, id: &str) -> VariableReading {
            match id {
                "volume" => VariableReading::of(*self.0.lock().unwrap()),
                _ => VariableReading::unavailable(),
            }
        }

        fn write(&self, _cx: &Context, _id: &str, value: VariableValue) -> WriteResult {
            match value.as_f64() {
                Some(v) => {
                    *self.0.lock().unwrap() = v.clamp(0.0, 100.0);
                    WriteResult::Applied
                }
                None => WriteResult::InvalidValue("Expected a number".into()),
            }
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

    fn call(registry: &VariableRegistry, local_id: &str, op: &str, args: Value) -> Value {
        let call = CapabilityInvoke {
            kind: "variables".into(),
            local_id: local_id.into(),
            operation: op.into(),
            arguments: Some(args),
        };
        registry
            .invoke(&cx(), "inv", &call, &CancelToken::default())
            .unwrap_or_else(|e| json!({ "error": e.code }))
    }

    #[test]
    fn declare_describe_get_set() {
        let r = VariableRegistry::new(vec![Arc::new(Volume(Mutex::new(40.0)))]);

        let declared = r.declared(&cx());
        assert_eq!(declared.len(), 2, "the repeated id is dropped");
        assert_eq!(declared[0].local_id, "volume");
        assert_eq!(declared[0].version_range.minimum, 2);
        assert_eq!(declared[0].display_name.as_deref(), Some("t_volume"));

        let d = call(&r, "", "describe", Value::Null);
        assert_eq!(d["variables"].as_array().unwrap().len(), 2);
        assert_eq!(d["declaredVariables"][1]["name"], "t_muted");
        assert_eq!(d["supportsCatalog"], false);

        assert_eq!(
            call(&r, "volume", "get", Value::Null)["value"]["number"],
            40.0
        );
        assert_eq!(
            call(&r, "muted", "get", Value::Null)["value"]["kind"],
            "unavailable"
        );
        assert_eq!(
            call(&r, "nope", "get", Value::Null)["error"],
            "CAPABILITY_UNAVAILABLE"
        );

        let set = |id, v: Value| call(&r, id, "set", json!({ "value": v }));
        assert_eq!(
            set("volume", json!({"kind":"number","number":250}))["status"],
            "Applied"
        );
        assert_eq!(
            call(&r, "volume", "get", Value::Null)["value"]["number"],
            100.0
        );
        assert_eq!(
            set("volume", json!({"kind":"text","text":"x"}))["status"],
            "InvalidValue"
        );
        assert_eq!(
            set("muted", json!({"kind":"boolean","boolean":true}))["status"],
            "NotWritable"
        );
        assert_eq!(
            set("nope", json!({"kind":"boolean","boolean":true}))["status"],
            "NotFound"
        );
        assert_eq!(
            call(&r, "volume", "set", json!({}))["error"],
            "INVALID_PAYLOAD"
        );
        assert_eq!(call(&r, "", "discover", json!({}))["items"], json!([]));
        assert_eq!(
            call(&r, "", "frobnicate", json!({}))["error"],
            "CAPABILITY_UNSUPPORTED"
        );
    }
}
