// capability/layouts/ops.rs — the operations of the `layout-provider` capability kind and
// the `layouts` host API's arguments.
//!
//! Mirrors the protocol's `LayoutProviderDtos` and `LayoutsInvokeArguments` (C#; the
//! AsyncAPI spec leaves capability payloads open). The descriptor itself is
//! [`Layout`](super::Layout), which serializes as `LayoutDescriptorDto`.

use serde::{Deserialize, Serialize};

use super::Layout;

pub(crate) const KIND: &str = "layout-provider";

/// The capability version this runtime serves (the .NET SDK's, too).
pub(crate) const VERSION: i32 = 1;

/// One `layout-provider/<operation>` call. Neither takes arguments.
#[derive(Debug, Deserialize)]
#[serde(tag = "operation", rename_all = "lowercase")]
pub(crate) enum LayoutOp {
    /// The provider's name and catalogue, whichever local id was asked.
    Describe,
    /// The catalogue on its own, read again after a reconnect.
    Layouts,
    #[serde(other)]
    Unsupported,
}

/// `LayoutProviderDescribePayload`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DescribeResult {
    pub provider_name: String,
    pub layouts: Vec<Layout>,
}

/// `LayoutProviderLayoutsResult`.
#[derive(Debug, Serialize)]
pub(crate) struct LayoutsResult {
    pub layouts: Vec<Layout>,
}

/// `LayoutsRegisterArguments`.
#[derive(Debug, Serialize)]
pub(crate) struct RegisterArguments<'a> {
    pub layout: &'a Layout,
}

/// `LayoutsUnregisterArguments`: the layout's local id.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UnregisterArguments<'a> {
    pub layout_id: &'a str,
}
