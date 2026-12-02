// capability/actions/ops.rs — the operations of the `actions` capability kind, typed.
//!
//! [`ActionOp`] is what an `actions` invocation can ask, with each operation's arguments
//! as a struct. serde reads the operation name and its arguments into it
//! ([`capability::parse_op`](crate::capability::parse_op)); every argument is optional on
//! the wire, so a missing or null `arguments` is the all-defaults value.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::capability::actions::{
    CancelToken, ExecuteRequest, IconSnapshot, Interactions, OptionsRequest, OptionsResult, Param,
    RiskCategory, StateDef, StateSnapshot,
};
use crate::md_protocol::MdClient;
use crate::md_protocol::wire::or_default;

pub(crate) const KIND: &str = "actions";

/// One `actions/<operation>` call with its arguments.
#[derive(Debug, Deserialize)]
#[serde(tag = "operation", rename_all = "lowercase")]
pub(crate) enum ActionOp {
    /// The whole catalogue.
    Describe,
    Execute {
        #[serde(default, deserialize_with = "or_default")]
        arguments: ExecuteArgs,
    },
    Options {
        #[serde(default, deserialize_with = "or_default")]
        arguments: OptionsArgs,
    },
    State {
        #[serde(default, deserialize_with = "or_default")]
        arguments: InstanceArgs,
    },
    Icon {
        #[serde(default, deserialize_with = "or_default")]
        arguments: InstanceArgs,
    },
    #[serde(rename = "icon.content")]
    IconContent {
        #[serde(default, deserialize_with = "or_default")]
        arguments: IconContentArgs,
    },
    #[serde(other)]
    Unsupported,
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
                cancel.clone(),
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

// ---------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------

fn is_false(b: &bool) -> bool {
    !*b
}

/// The result of `actions/describe`: the whole catalogue.
#[derive(Debug, Serialize)]
pub(crate) struct DescribeResult {
    pub actions: Vec<ActionDescriptor>,
}

/// `ActionDescriptorDto`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActionDescriptor {
    pub local_id: String,
    pub name: String,
    pub description: String,
    pub parameters: Vec<Param>,
    pub supports_dynamic_options: bool,
    pub provides_state: bool,
    pub provides_icon: bool,
    /// Absent means none, which is what a host that predates the field expects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risk_category: Option<RiskCategory>,
}

/// `ActionExecuteResult` of a success. `accepted` means "taken, not confirmed", so a plain
/// success leaves it out.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExecuteResult {
    #[serde(skip_serializing_if = "is_false")]
    pub accepted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_state_id: Option<String>,
}

/// `DynamicOptionsResult`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OptionsResultDto {
    pub options: Vec<ChoiceOption>,
    pub allows_custom_value: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_seconds: Option<u32>,
}

/// One entry of a choice list, static or dynamic.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ChoiceOption {
    pub value: String,
    pub label: String,
}

impl From<&OptionsResult> for OptionsResultDto {
    fn from(r: &OptionsResult) -> Self {
        Self {
            options: r
                .options
                .iter()
                .map(|(value, label)| ChoiceOption {
                    value: value.clone(),
                    label: label.clone(),
                })
                .collect(),
            allows_custom_value: r.allows_custom_value,
            error: r.error.clone(),
            cache_seconds: r.cache_seconds,
        }
    }
}

/// `ActionStateResult`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StateResult {
    pub has_value: bool,
    pub states: Vec<StateDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_state_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StateDto {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_appearance: Option<Appearance>,
}

/// `ActionStateAppearanceDto`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Appearance {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label_color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_id: Option<String>,
}

impl Appearance {
    /// `None` when the state sets none of it.
    fn of(state: &StateDef) -> Option<Self> {
        let any = state.button_label.is_some()
            || state.background_color.is_some()
            || state.label_color.is_some()
            || state.icon_id.is_some();
        any.then(|| Self {
            label: state.button_label.clone(),
            background_color: state.background_color.clone(),
            label_color: state.label_color.clone(),
            icon_id: state.icon_id.clone(),
        })
    }
}

impl From<Option<&StateSnapshot>> for StateResult {
    fn from(s: Option<&StateSnapshot>) -> Self {
        let Some(s) = s.filter(|s| !s.states.is_empty()) else {
            return Self {
                has_value: false,
                states: Vec::new(),
                active_state_id: None,
            };
        };
        let states = s
            .states
            .iter()
            .map(|d| StateDto {
                id: d.id.clone(),
                label: d.label.clone(),
                default_appearance: Appearance::of(d),
            })
            .collect();
        Self {
            has_value: true,
            states,
            active_state_id: s.active.clone(),
        }
    }
}

/// `ActionIconResult`: the identity of the current icon, never its bytes.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IconResult {
    pub has_value: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub no_icon: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<IconReference>,
}

#[derive(Debug, Serialize)]
pub(crate) struct IconReference {
    #[serde(rename = "type")]
    pub ty: String,
    pub reference: String,
}

impl From<Option<&IconSnapshot>> for IconResult {
    fn from(s: Option<&IconSnapshot>) -> Self {
        let Some(s) = s else {
            return Self::default();
        };
        let mut r = Self {
            has_value: true,
            ..Self::default()
        };
        match s {
            IconSnapshot::NoIcon => {
                r.version = Some(String::new());
                r.no_icon = true;
            }
            IconSnapshot::Content {
                version,
                media_type,
            } => {
                r.version = Some(version.clone());
                r.media_type = Some(media_type.clone());
            }
            IconSnapshot::Reference {
                version,
                ty,
                reference,
            } => {
                r.version = Some(version.clone());
                r.reference = Some(IconReference {
                    ty: ty.clone(),
                    reference: reference.clone(),
                });
            }
        }
        r
    }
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
    use crate::capability::parse_op;
    use crate::md_protocol::wire::{CapabilityInvoke, ProtocolError, codes};
    use serde_json::json;

    fn parse(operation: &str, arguments: Option<Value>) -> Result<ActionOp, ProtocolError> {
        let call: CapabilityInvoke = serde_json::from_value(json!({
            "kind": KIND, "localId": "a", "operation": operation, "arguments": arguments,
        }))
        .unwrap();
        parse_op(KIND, &call)
    }

    #[test]
    fn a_states_default_appearance() {
        let snapshot = StateSnapshot::new(
            vec![
                StateDef::new("plain", "Plain"),
                StateDef::new("icon-only", "Icon only").button_label(""),
                StateDef::new("named", "Named")
                    .button_label("Go")
                    .background("#112233")
                    .label_color("#ffffff")
                    .icon_id("pack.go"),
                StateDef::new("pictured", "Pictured").icon_id("pack.go"),
            ],
            None,
        );
        let result = serde_json::to_value(StateResult::from(Some(&snapshot))).unwrap();
        assert_eq!(
            result["states"],
            json!([
                { "id": "plain", "label": "Plain" },
                { "id": "icon-only", "label": "Icon only", "defaultAppearance": { "label": "" } },
                {
                    "id": "named",
                    "label": "Named",
                    "defaultAppearance": {
                        "label": "Go",
                        "backgroundColor": "#112233",
                        "labelColor": "#ffffff",
                        "iconId": "pack.go",
                    },
                },
                {
                    "id": "pictured",
                    "label": "Pictured",
                    "defaultAppearance": { "iconId": "pack.go" },
                },
            ])
        );
    }

    #[test]
    fn execute_arguments() {
        let op = parse(
            "execute",
            Some(json!({ "parameters": { "n": 2.5 }, "originClientId": "c1" })),
        );
        let Ok(ActionOp::Execute { arguments: args }) = op else {
            panic!("an execute")
        };
        let r = args.into_request(CancelToken::default(), MdClient::default(), "inv-1");
        assert_eq!(r.f64_param("n"), Some(2.5));
        assert_eq!(r.origin_client_id.as_deref(), Some("c1"));
        assert!(r.owner_widget_id.is_none());
    }

    #[test]
    fn options_arguments() {
        let op = parse(
            "options",
            Some(json!({
                "parameterName": "light", "filter": "ki",
                "currentParameters": { "room": "1" },
            })),
        );
        let Ok(ActionOp::Options { arguments: args }) = op else {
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
        assert!(matches!(parse("describe", None), Ok(ActionOp::Describe)));
        assert!(matches!(
            parse("describe", Some(json!({}))),
            Ok(ActionOp::Describe)
        ));
        assert!(matches!(
            parse("state", None),
            Ok(ActionOp::State { arguments: a }) if a.parameters.is_empty()
        ));
        assert!(matches!(
            parse("icon", Some(Value::Null)),
            Ok(ActionOp::Icon { arguments: a }) if a.parameters.is_empty()
        ));
        assert!(matches!(
            parse("icon.content", Some(json!({ "version": "v2" }))),
            Ok(ActionOp::IconContent { arguments: a }) if a.version == "v2"
        ));
    }

    #[test]
    fn bad_input_is_named() {
        // An unknown operation, with or without arguments, is for the registry to refuse.
        assert!(matches!(parse("explode", None), Ok(ActionOp::Unsupported)));
        assert!(matches!(
            parse("explode", Some(json!({ "x": [1] }))),
            Ok(ActionOp::Unsupported)
        ));

        let e = parse("execute", Some(json!({ "parameters": 3 }))).unwrap_err();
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
