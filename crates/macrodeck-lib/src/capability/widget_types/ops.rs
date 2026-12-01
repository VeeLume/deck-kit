// capability/widget_types/ops.rs — the operations of the `widget-type-provider` kind, the
// `widget-types` host API's arguments, and their wire DTOs.
//!
//! Mirrors the protocol's `WidgetTypeProviderDtos` and `WidgetTypesInvokeArguments` (C#).

use serde::{Deserialize, Serialize};

use super::WidgetType;

pub(crate) const KIND: &str = "widget-type-provider";
pub(crate) const VERSION: i32 = 1;

/// One `widget-type-provider/<operation>` call.
#[derive(Debug, Deserialize)]
#[serde(tag = "operation")]
pub(crate) enum WidgetTypeOp {
    /// The provider's name and catalogue, whichever local id was asked.
    #[serde(rename = "describe")]
    Describe,
    /// The catalogue on its own, read again after a reconnect.
    #[serde(rename = "widget-types")]
    WidgetTypes,
    #[serde(other)]
    Unsupported,
}

/// `WidgetTypeProviderDescribePayload`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DescribeResult {
    pub provider_name: String,
    pub widget_types: Vec<WidgetType>,
}

/// `WidgetTypeProviderWidgetTypesResult`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WidgetTypesResult {
    pub widget_types: Vec<WidgetType>,
}

/// `WidgetTypesRegisterArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RegisterArguments<'a> {
    pub widget_type: &'a WidgetType,
}

/// `WidgetTypesUnregisterArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UnregisterArguments<'a> {
    /// The local id.
    pub widget_type_id: &'a str,
}
