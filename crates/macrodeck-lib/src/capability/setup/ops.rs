// capability/setup/ops.rs — the operations of the `config-flow` capability kind and their wire DTOs.
//!
//! Mirrors the protocol's `ConfigFlowDtos` (C#; the AsyncAPI spec leaves capability
//! payloads open). A session id is minted by the host on `flow.start` and carried by every
//! `flow.submit` / `flow.abandon` of the same dialog.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

use crate::capability::actions::Param;
use crate::capability::setup::{FlowContext, FlowResult, FlowStep, FlowValue};

pub(crate) const KIND: &str = "config-flow";

/// The capability version this runtime serves (the .NET SDK's, too).
pub(crate) const VERSION: i32 = 1;

/// One `config-flow/<operation>` call.
#[derive(Debug, Deserialize)]
#[serde(tag = "operation")]
pub(crate) enum SetupOp {
    #[serde(rename = "describe")]
    Describe,
    #[serde(rename = "flow.start")]
    Start { arguments: StartArgs },
    #[serde(rename = "flow.submit")]
    Submit { arguments: SubmitArgs },
    #[serde(rename = "flow.abandon")]
    Abandon { arguments: AbandonArgs },
    #[serde(other)]
    Unsupported,
}

/// `FlowStartArguments`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StartArgs {
    pub session_id: String,
    #[serde(rename = "oAuth")]
    pub oauth: OAuthDto,
    #[serde(default)]
    pub entry_title: Option<String>,
}

/// `FlowSubmitArguments`. Secrets in `input` are already plaintext.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SubmitArgs {
    pub session_id: String,
    pub step_id: String,
    pub input: Map<String, Value>,
    #[serde(rename = "oAuth")]
    pub oauth: OAuthDto,
    #[serde(default)]
    pub entry_title: Option<String>,
}

/// `FlowAbandonArguments`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AbandonArgs {
    pub session_id: String,
}

/// `ConfigFlowOAuthContextDto`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OAuthDto {
    pub redirect_uri: String,
    pub state: String,
    #[serde(default)]
    pub authorization_code: Option<String>,
}

impl OAuthDto {
    pub(crate) fn into_context(self, entry_title: Option<String>) -> FlowContext {
        FlowContext {
            redirect_uri: self.redirect_uri,
            state: self.state,
            authorization_code: self.authorization_code,
            entry_title,
        }
    }
}

/// `ConfigFlowDescribePayload`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DescribeResult {
    pub allows_multiple_configurations: bool,
    /// Flows here are step forms, never a custom UI tree.
    pub serves_config_ui_tree: bool,
    pub requires_configuration: bool,
}

/// `ConfigFlowResultDto`: every field any of the outcomes sets, the rest absent.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResultDto {
    pub kind: ResultKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_step: Option<StepDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field_errors: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entry_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub values: Option<BTreeMap<String, ValueDto>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_step_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub without_entry: Option<bool>,
}

/// `ConfigFlowResultKind`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) enum ResultKind {
    #[default]
    Step,
    Error,
    Complete,
    External,
}

/// `ConfigFlowStepDto`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StepDto {
    pub step_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub values: Vec<CopyValueDto>,
    pub instructions: Vec<InstructionDto>,
    pub links: Vec<LinkDto>,
    pub fields: Vec<Param>,
    pub advanced_fields: Vec<Param>,
}

/// `ConfigFlowCopyValueDto`.
#[derive(Debug, Serialize)]
pub(crate) struct CopyValueDto {
    pub label: String,
    pub value: String,
}

/// `ConfigFlowInstructionDto`.
#[derive(Debug, Serialize)]
pub(crate) struct InstructionDto {
    pub text: String,
    pub values: Vec<CopyValueDto>,
}

/// `ConfigFlowLinkDto`.
#[derive(Debug, Serialize)]
pub(crate) struct LinkDto {
    pub label: String,
    pub url: String,
}

/// `ConfigFlowValueDto`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ValueDto {
    pub value: String,
    pub is_secret: bool,
}

fn copy_values(values: Vec<(String, String)>) -> Vec<CopyValueDto> {
    values
        .into_iter()
        .map(|(label, value)| CopyValueDto { label, value })
        .collect()
}

impl From<FlowStep> for StepDto {
    fn from(s: FlowStep) -> Self {
        Self {
            step_id: s.id,
            title: s.title,
            description: s.description,
            values: copy_values(s.values),
            instructions: s
                .instructions
                .into_iter()
                .map(|(text, values)| InstructionDto {
                    text,
                    values: copy_values(values),
                })
                .collect(),
            links: s
                .links
                .into_iter()
                .map(|(label, url)| LinkDto { label, url })
                .collect(),
            fields: s.fields,
            advanced_fields: s.advanced,
        }
    }
}

impl From<FlowResult> for ResultDto {
    fn from(r: FlowResult) -> Self {
        match r {
            FlowResult::Step(step) => Self {
                kind: ResultKind::Step,
                next_step: Some(step.into()),
                ..Self::default()
            },
            FlowResult::Error {
                step,
                message,
                field_errors,
            } => Self {
                kind: ResultKind::Error,
                next_step: Some(step.into()),
                error_message: message.filter(|m| !m.is_empty()),
                field_errors: (!field_errors.is_empty())
                    .then(|| field_errors.into_iter().collect()),
                ..Self::default()
            },
            FlowResult::External {
                url,
                resume_step_id,
            } => Self {
                kind: ResultKind::External,
                external_url: Some(url),
                resume_step_id: Some(resume_step_id),
                ..Self::default()
            },
            FlowResult::Complete { title, values } => Self {
                kind: ResultKind::Complete,
                entry_title: Some(title),
                values: Some(
                    values
                        .into_iter()
                        .filter_map(|(key, v)| match v {
                            FlowValue::Plain(value) => Some((
                                key,
                                ValueDto {
                                    value,
                                    is_secret: false,
                                },
                            )),
                            FlowValue::Secret(value) if value.is_empty() => None,
                            FlowValue::Secret(value) => Some((
                                key,
                                ValueDto {
                                    value,
                                    is_secret: true,
                                },
                            )),
                        })
                        .collect(),
                ),
                ..Self::default()
            },
            FlowResult::CompleteWithoutEntry => Self {
                kind: ResultKind::Complete,
                without_entry: Some(true),
                ..Self::default()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::parse_op;
    use crate::md_protocol::wire::{CapabilityInvoke, to_data};
    use serde_json::json;

    fn parse(op: &str, args: Value) -> SetupOp {
        let call: CapabilityInvoke = serde_json::from_value(json!({
            "kind": KIND, "localId": "provider", "operation": op, "arguments": args,
        }))
        .unwrap();
        parse_op(KIND, &call).unwrap()
    }

    #[test]
    fn operations() {
        let oauth = json!({ "redirectUri": "http://127.0.0.1/cb", "state": "s" });
        let SetupOp::Start { arguments } =
            parse("flow.start", json!({ "sessionId": "a", "oAuth": oauth }))
        else {
            panic!("a start")
        };
        let cx = arguments.oauth.into_context(arguments.entry_title);
        assert_eq!(
            (cx.redirect_uri.as_str(), cx.entry_title),
            ("http://127.0.0.1/cb", None)
        );

        let SetupOp::Submit { arguments } = parse(
            "flow.submit",
            json!({ "sessionId": "a", "stepId": "s1", "input": { "host": "x" }, "oAuth": oauth,
                    "entryTitle": "Home" }),
        ) else {
            panic!("a submit")
        };
        assert_eq!(arguments.input["host"], "x");
        assert_eq!(arguments.entry_title.as_deref(), Some("Home"));
        assert!(matches!(
            parse("flow.abandon", json!({ "sessionId": "a" })),
            SetupOp::Abandon { .. }
        ));
        assert!(matches!(parse("describe", Value::Null), SetupOp::Describe));
        assert!(matches!(
            parse("flow.jump", json!({})),
            SetupOp::Unsupported
        ));
    }

    #[test]
    fn results() {
        let step = || {
            FlowStep::new("conn")
                .title("Connect")
                .field(Param::secret("key", "Key"))
        };
        let w = to_data(&ResultDto::from(FlowResult::step(step())));
        assert_eq!(w["kind"], "Step");
        assert_eq!(w["nextStep"]["stepId"], "conn");
        assert_eq!(w["nextStep"]["fields"][0]["type"], "Secret");
        assert_eq!(w["nextStep"]["advancedFields"], json!([]));
        assert!(w.get("errorMessage").is_none());

        let w = to_data(&ResultDto::from(
            FlowResult::error(step(), "").field_error("key", "Wrong key"),
        ));
        assert_eq!(w["kind"], "Error");
        assert!(
            w.get("errorMessage").is_none(),
            "an empty message is no message"
        );
        assert_eq!(w["fieldErrors"], json!({ "key": "Wrong key" }));

        let w = to_data(&ResultDto::from(
            FlowResult::complete("Bridge")
                .with_value("token", FlowValue::Secret("t".into()))
                .with_value("empty", FlowValue::Secret(String::new()))
                .with_value("name", FlowValue::Plain("n".into())),
        ));
        assert_eq!(w["kind"], "Complete");
        assert_eq!(w["entryTitle"], "Bridge");
        assert_eq!(
            w["values"],
            json!({ "token": { "value": "t", "isSecret": true }, "name": { "value": "n", "isSecret": false } })
        );
        assert!(w.get("withoutEntry").is_none());

        let w = to_data(&ResultDto::from(FlowResult::complete_without_entry()));
        assert_eq!(
            (&w["kind"], &w["withoutEntry"]),
            (&json!("Complete"), &json!(true))
        );
        let w = to_data(&ResultDto::from(FlowResult::external("https://x", "auth")));
        assert_eq!(
            (&w["externalUrl"], &w["resumeStepId"]),
            (&json!("https://x"), &json!("auth"))
        );
    }
}
