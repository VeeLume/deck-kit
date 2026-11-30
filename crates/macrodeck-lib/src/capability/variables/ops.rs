// capability/variables/ops.rs — the operations of the `variables` capability kind and their wire DTOs.
//!
//! [`VariableOp`] is what a `variables` invocation can ask, read by serde as `actions::ops`
//! does for actions. The DTOs mirror the protocol's `VariableDtos` (C#; the AsyncAPI spec
//! leaves capability payloads open), so the public types in `variables` stay free of wire
//! details.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::capability::variables::{VariableReading, VariableType, VariableValue, WriteResult};

pub(crate) const KIND: &str = "variables";

/// The capability version this runtime serves (the .NET SDK's, too).
pub(crate) const VERSION: i32 = 2;

/// One `variables/<operation>` call. `get` and `set` address the variable by the invoke's
/// `localId`; the other operations ignore it.
#[derive(Debug, Deserialize)]
#[serde(tag = "operation", rename_all = "lowercase")]
pub(crate) enum VariableOp {
    Describe,
    Get,
    Set {
        arguments: SetArguments,
    },
    /// Catalog operations: only invoked for a provider reporting `supportsCatalog`, which
    /// this runtime does not yet, so they get the empty answers.
    Discover,
    Resolve,
    Subscribe,
    #[serde(other)]
    Unsupported,
}

/// `VariableSetArguments`.
#[derive(Debug, Deserialize)]
pub(crate) struct SetArguments {
    pub value: ValueDto,
}

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

/// `VariableValueDto`, a union tagged by `kind`. An unknown kind reads as unavailable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum ValueDto {
    Text {
        text: String,
    },
    Number {
        number: f64,
    },
    Boolean {
        boolean: bool,
    },
    #[serde(other)]
    Unavailable,
}

impl From<&VariableValue> for ValueDto {
    /// A non-finite number has no JSON form, so it is unavailable.
    fn from(v: &VariableValue) -> Self {
        match v {
            VariableValue::Text(text) => Self::Text { text: text.clone() },
            VariableValue::Number(number) if number.is_finite() => Self::Number { number: *number },
            VariableValue::Boolean(boolean) => Self::Boolean { boolean: *boolean },
            VariableValue::Number(_) | VariableValue::Unavailable => Self::Unavailable,
        }
    }
}

impl From<ValueDto> for VariableValue {
    fn from(v: ValueDto) -> Self {
        match v {
            ValueDto::Text { text } => Self::Text(text),
            ValueDto::Number { number } => Self::Number(number),
            ValueDto::Boolean { boolean } => Self::Boolean(boolean),
            ValueDto::Unavailable => Self::Unavailable,
        }
    }
}

/// `VariableReadingDto`: the value and the bounds that apply to it now.
#[derive(Debug, Serialize)]
pub(crate) struct ReadingDto {
    pub value: ValueDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
}

impl From<&VariableReading> for ReadingDto {
    fn from(r: &VariableReading) -> Self {
        let finite = |b: Option<f64>| b.filter(|b| b.is_finite());
        Self {
            value: ValueDto::from(&r.value),
            min: finite(r.min),
            max: finite(r.max),
            step: finite(r.step),
        }
    }
}

// ---------------------------------------------------------------------------
// Set
// ---------------------------------------------------------------------------

/// `VariableSetStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) enum SetStatus {
    Applied,
    NotWritable,
    NotFound,
    Unavailable,
    InvalidValue,
    Failed,
}

/// `VariableSetResult`. A refused write is an outcome, not a failed operation.
#[derive(Debug, Serialize)]
pub(crate) struct SetResult {
    pub status: SetStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl SetResult {
    /// The outcomes the runtime answers itself (`NotWritable`, `NotFound`).
    pub(crate) fn status(status: SetStatus) -> Self {
        Self {
            status,
            message: None,
        }
    }
}

impl From<WriteResult> for SetResult {
    fn from(r: WriteResult) -> Self {
        let (status, message) = match r {
            WriteResult::Applied => (SetStatus::Applied, String::new()),
            WriteResult::Unavailable(m) => (SetStatus::Unavailable, m),
            WriteResult::InvalidValue(m) => (SetStatus::InvalidValue, m),
            WriteResult::Failed(m) => (SetStatus::Failed, m),
        };
        Self {
            status,
            message: (!message.is_empty()).then_some(message),
        }
    }
}

// ---------------------------------------------------------------------------
// Describe
// ---------------------------------------------------------------------------

/// The result of `variables/describe`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DescribeResult {
    pub variables: Vec<DefinitionDto>,
    pub declared_variables: Vec<DefinitionDto>,
    pub variables_depend_on_configuration: bool,
    pub supports_catalog: bool,
    pub supports_push: bool,
    pub supports_search: bool,
}

/// `VariableDefinitionDto`. Absent fields are the protocol's defaults.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DefinitionDto {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub ty: VariableType,
    pub materialization: Materialization,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimal_places: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_interval_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub write: Option<WriteDto>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub attributes: BTreeMap<String, String>,
    /// Absent means shareable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_shareable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub configuration_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub configuration_name: Option<String>,
}

/// How the host gets a variable; this runtime declares every variable up front.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Materialization {
    Eager,
}

/// `VariableWriteDto`: present on a writable variable.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WriteDto {
    pub commit_on_release: bool,
}

// ---------------------------------------------------------------------------
// Catalog (not supported yet: the empty answers)
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Serialize)]
pub(crate) struct DiscoverResult {
    pub items: Vec<serde_json::Value>,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct ResolveResult {
    pub definition: Option<DefinitionDto>,
}

#[derive(Debug, Default, Serialize)]
pub(crate) struct SubscribeResult {
    pub values: Vec<serde_json::Value>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md_protocol::wire::to_data;
    use serde_json::json;

    #[test]
    fn values_round_trip_the_tagged_union() {
        for v in [
            VariableValue::Text("a".into()),
            VariableValue::Number(21.5),
            VariableValue::Boolean(true),
            VariableValue::Unavailable,
        ] {
            let wire = to_data(&ValueDto::from(&v));
            let back: ValueDto = serde_json::from_value(wire).unwrap();
            assert_eq!(VariableValue::from(back), v);
        }
        assert_eq!(
            to_data(&ValueDto::from(&VariableValue::Number(f64::NAN))),
            json!({ "kind": "unavailable" })
        );
        assert_eq!(
            serde_json::from_value::<ValueDto>(json!({ "kind": "colour", "colour": 1 })).unwrap(),
            ValueDto::Unavailable,
            "an unknown kind"
        );
        assert!(
            serde_json::from_value::<ValueDto>(json!({ "kind": "number" })).is_err(),
            "a number without its number is unreadable"
        );
        assert_eq!(
            to_data(&ReadingDto::from(&VariableReading::of(40).range(
                0.0,
                f64::INFINITY,
                1.0
            ))),
            json!({ "value": { "kind": "number", "number": 40.0 }, "min": 0.0, "step": 1.0 })
        );
    }

    #[test]
    fn set_results() {
        assert_eq!(
            to_data(&SetResult::from(WriteResult::Applied)),
            json!({ "status": "Applied" })
        );
        assert_eq!(
            to_data(&SetResult::from(WriteResult::InvalidValue("No".into()))),
            json!({ "status": "InvalidValue", "message": "No" })
        );
        assert_eq!(
            to_data(&SetResult::status(SetStatus::NotWritable)),
            json!({ "status": "NotWritable" })
        );
    }
}
