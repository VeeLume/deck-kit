// action_ops.rs — the operations of the `actions` capability kind, typed.
//!
//! The wire names an operation with a string and carries its arguments as free-form JSON.
//! [`ActionOp::parse`] is the one place that reads both; everything after it works with a
//! variant and a struct per operation.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::actions::{CancelToken, ExecuteRequest, Interactions, OptionsRequest};
use crate::md_protocol::MdClient;
use crate::md_protocol::wire::{CapabilityInvoke, ProtocolError, codes};

pub(crate) const KIND: &str = "actions";

/// One `actions/<operation>` call with its arguments.
pub(crate) enum ActionOp {
    /// The whole catalogue.
    Describe,
    Execute(ExecuteArgs),
    Options(OptionsArgs),
    State(InstanceArgs),
    Icon(InstanceArgs),
    IconContent(IconContentArgs),
}

impl ActionOp {
    pub(crate) fn parse(call: &CapabilityInvoke) -> Result<Self, ProtocolError> {
        Ok(match call.operation.as_str() {
            "describe" => Self::Describe,
            "execute" => Self::Execute(arguments(call)?),
            "options" => Self::Options(arguments(call)?),
            "state" => Self::State(arguments(call)?),
            "icon" => Self::Icon(arguments(call)?),
            "icon.content" => Self::IconContent(arguments(call)?),
            other => return Err(ProtocolError::unsupported(KIND, other)),
        })
    }
}

/// Read an operation's arguments; every field is optional on the wire, so a missing or
/// null `arguments` is the all-defaults value.
fn arguments<T: for<'de> Deserialize<'de> + Default>(
    call: &CapabilityInvoke,
) -> Result<T, ProtocolError> {
    match &call.arguments {
        None | Some(Value::Null) => Ok(T::default()),
        Some(v) => T::deserialize(v).map_err(|e| {
            ProtocolError::new(
                codes::INVALID_PAYLOAD,
                &format!("{KIND}/{} arguments: {e}", call.operation),
            )
        }),
    }
}

/// `ActionExecuteArguments`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct ExecuteArgs {
    pub parameters: Map<String, Value>,
    pub origin_client_id: Option<String>,
    pub owner_widget_id: Option<String>,
    pub script_id: Option<String>,
    pub automation_id: Option<String>,
}

impl ExecuteArgs {
    /// `execute_id` is the invocation's envelope id, which pickers name to the host.
    pub(crate) fn into_request(
        self,
        cancel: CancelToken,
        client: MdClient,
        execute_id: &str,
    ) -> ExecuteRequest {
        ExecuteRequest {
            interactions: Interactions::new(
                client,
                execute_id.to_string(),
                self.origin_client_id.clone(),
            ),
            parameters: self.parameters,
            origin_client_id: self.origin_client_id,
            owner_widget_id: self.owner_widget_id,
            script_id: self.script_id,
            automation_id: self.automation_id,
            cancel,
        }
    }
}

/// `DynamicOptionsArguments`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct OptionsArgs {
    pub parameter_name: String,
    pub filter: Option<String>,
    pub current_parameters: Map<String, Value>,
}

impl From<OptionsArgs> for OptionsRequest {
    fn from(a: OptionsArgs) -> Self {
        Self {
            parameter: a.parameter_name,
            filter: a.filter,
            parameters: a.current_parameters,
        }
    }
}

/// The arguments of `state` and `icon`: one configured instance of the action.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct InstanceArgs {
    pub parameters: Map<String, Value>,
}

/// `ActionIconContentArguments`.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct IconContentArgs {
    pub parameters: Map<String, Value>,
    pub version: String,
}

/// `ActionIconContentResult`: the bytes went over the asset pipeline; this names them.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IconContentResult {
    pub has_value: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
}

impl IconContentResult {
    /// The asked version moved on: the host keeps the image it holds.
    pub(crate) fn moved_on() -> Self {
        Self {
            has_value: false,
            content_hash: None,
            media_type: None,
        }
    }
    pub(crate) fn uploaded(content_hash: String, media_type: String) -> Self {
        Self {
            has_value: true,
            content_hash: Some(content_hash),
            media_type: Some(media_type),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(operation: &str, arguments: Option<Value>) -> CapabilityInvoke {
        serde_json::from_value(json!({
            "kind": KIND, "localId": "a", "operation": operation, "arguments": arguments,
        }))
        .unwrap()
    }

    #[test]
    fn execute_arguments() {
        let op = ActionOp::parse(&call(
            "execute",
            Some(json!({ "parameters": { "n": 2.5 }, "originClientId": "c1" })),
        ));
        let Ok(ActionOp::Execute(args)) = op else {
            panic!("an execute")
        };
        let r = args.into_request(CancelToken::default(), MdClient::default(), "inv-1");
        assert_eq!(r.f64_param("n"), Some(2.5));
        assert_eq!(r.origin_client_id.as_deref(), Some("c1"));
        assert!(r.owner_widget_id.is_none());
    }

    #[test]
    fn options_arguments() {
        let op = ActionOp::parse(&call(
            "options",
            Some(json!({
                "parameterName": "light", "filter": "ki",
                "currentParameters": { "room": "1" },
            })),
        ));
        let Ok(ActionOp::Options(args)) = op else {
            panic!("an options")
        };
        let r = OptionsRequest::from(args);
        assert_eq!(
            (r.parameter.as_str(), r.filter.as_deref()),
            ("light", Some("ki"))
        );
        assert_eq!(r.str_param("room"), Some("1"));
    }

    #[test]
    fn missing_arguments_are_defaults() {
        assert!(matches!(
            ActionOp::parse(&call("describe", None)),
            Ok(ActionOp::Describe)
        ));
        assert!(matches!(
            ActionOp::parse(&call("state", None)),
            Ok(ActionOp::State(a)) if a.parameters.is_empty()
        ));
        assert!(matches!(
            ActionOp::parse(&call("icon.content", Some(json!({ "version": "v2" })))),
            Ok(ActionOp::IconContent(a)) if a.version == "v2"
        ));
    }

    #[test]
    fn bad_input_is_named() {
        let e = ActionOp::parse(&call("explode", None)).err().unwrap();
        assert_eq!(e.code, codes::CAPABILITY_UNSUPPORTED);
        assert_eq!(e.details.unwrap()["operation"], "explode");

        let e = ActionOp::parse(&call("execute", Some(json!({ "parameters": 3 }))))
            .err()
            .unwrap();
        assert_eq!(e.code, codes::INVALID_PAYLOAD);
        assert!(e.message.contains("actions/execute"));
    }

    #[test]
    fn icon_content_result_shapes() {
        assert_eq!(
            serde_json::to_value(IconContentResult::moved_on()).unwrap(),
            json!({ "hasValue": false })
        );
        assert_eq!(
            serde_json::to_value(IconContentResult::uploaded(
                "abc".into(),
                "image/png".into()
            ))
            .unwrap(),
            json!({ "hasValue": true, "contentHash": "abc", "mediaType": "image/png" })
        );
    }
}
