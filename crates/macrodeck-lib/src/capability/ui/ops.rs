// capability/ui/ops.rs — the operations of the `ui` capability kind and their wire DTOs.
//!
//! Mirrors the protocol's `UiCapabilityDtos` (C#; the AsyncAPI spec leaves capability
//! payloads open). What goes the other way (trees, patches, faults, the origin's calls,
//! opening a modal) is in `client.rs`.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use super::vocab::{ConfigEntryPoint, SessionMode, SurfaceKind, UiEventKind};
use crate::md_protocol::wire::or_default;

pub(crate) const KIND: &str = "ui";

/// The capability version range this runtime serves.
pub(crate) const MIN_VERSION: i32 = 1;
pub(crate) const MAX_VERSION: i32 = 1;

/// The UI model versions this runtime writes (`UiModelVersions.Minimum` / `.Current`).
pub(crate) const UI_MODEL_MIN: i32 = 3;
pub(crate) const UI_MODEL_CURRENT: i32 = 4;

/// One `ui/<operation>` call.
#[derive(Debug, Deserialize)]
#[serde(tag = "operation")]
pub(crate) enum UiOp {
    #[serde(rename = "describe")]
    Describe,
    #[serde(rename = "session.open")]
    SessionOpen { arguments: SessionOpenArgs },
    #[serde(rename = "session.snapshot")]
    SessionSnapshot { arguments: SessionArgs },
    #[serde(rename = "session.event")]
    SessionEvent { arguments: SessionEventArgs },
    #[serde(rename = "session.flush")]
    SessionFlush { arguments: SessionArgs },
    #[serde(rename = "session.close")]
    SessionClose { arguments: SessionCloseArgs },
    #[serde(rename = "modal.result")]
    ModalResult { arguments: ModalResultArgs },
    /// `notification.result` and anything newer.
    #[serde(other)]
    Unsupported,
}

/// `UiSessionOpenArguments`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionOpenArgs {
    pub session_id: String,
    pub surface_kind: SurfaceKind,
    pub session_mode: SessionMode,
    #[serde(default, deserialize_with = "or_default")]
    pub surface_attributes: Map<String, Value>,
    pub ui_model_version: i32,
}

/// `UiSessionSnapshotArguments`, `UiSessionFlushArguments`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionArgs {
    pub session_id: String,
}

/// `UiSessionEventArguments`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionEventArgs {
    pub session_id: String,
    pub node_id: String,
    #[serde(rename = "name")]
    pub kind: UiEventKind,
    /// Kept as sent: an explicit `null` is not the same as no data.
    #[serde(default)]
    pub data: Option<Value>,
    #[serde(default)]
    pub revision: Option<i64>,
    #[serde(default)]
    pub client_id: Option<String>,
}

/// `UiSessionCloseArguments`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionCloseArgs {
    pub session_id: String,
    #[serde(default)]
    pub reason: Option<String>,
}

/// `UiModalResultArguments`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModalResultArgs {
    pub modal_id: String,
    pub cancelled: bool,
    #[serde(default)]
    pub value: Option<Value>,
}

/// `UiDescribePayload`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DescribeResult {
    pub surfaces: Vec<SurfaceDescriptor>,
    pub ui_model_version: i32,
}

/// `UiSurfaceDescriptorDto`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SurfaceDescriptor {
    pub kind: SurfaceKind,
    pub session_mode: SessionMode,
}

/// The surface attributes this crate reads (`UiDialogSurfaceAttributes`,
/// `UiWidgetSurfaceAttributes`, `UiConfigSurfaceAttributes`). Each is read on its own: one
/// of the wrong shape reads as absent rather than losing the others.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct SurfaceAttributes {
    #[serde(deserialize_with = "lenient")]
    pub view_id: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub modal_id: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub entry_point: Option<ConfigEntryPoint>,
    #[serde(deserialize_with = "lenient")]
    pub widget_id: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub widget_type: Option<String>,
    /// A configuration surface's draft.
    #[serde(deserialize_with = "lenient_object")]
    pub widget_data: Option<Map<String, Value>>,
    /// A dialog's data, or a widget's stored data.
    #[serde(deserialize_with = "lenient_object")]
    pub data: Option<Map<String, Value>>,
    #[serde(deserialize_with = "lenient")]
    pub sample: Option<bool>,
    /// The radius the tile is drawn with, in reference pixels (`UiWidgetSurfaceAttributes`).
    #[serde(deserialize_with = "lenient")]
    pub corner_radius: Option<i32>,
    #[serde(deserialize_with = "lenient")]
    pub culture: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub hour_cycle: Option<String>,
}

impl SurfaceAttributes {
    pub(crate) fn read(attributes: &Map<String, Value>) -> Self {
        Self::deserialize(Value::Object(attributes.clone())).unwrap_or_default()
    }

    /// The widget's data: the configuration draft, else the stored data.
    pub(crate) fn widget_data(&self) -> Option<&Map<String, Value>> {
        self.widget_data.as_ref().or(self.data.as_ref())
    }
}

/// An attribute of the wrong shape reads as absent.
fn lenient<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let value = Value::deserialize(d)?;
    Ok(serde_json::from_value(value).ok())
}

/// A JSON object, or JSON text holding one (a client may send a draft as text).
fn lenient_object<'de, D>(d: D) -> Result<Option<Map<String, Value>>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match Value::deserialize(d)? {
        Value::Object(map) => Some(map),
        Value::String(text) => serde_json::from_str(&text).ok(),
        _ => None,
    })
}

/// `UiSessionOpenResult`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionOpenResult {
    pub accepted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub negotiated_ui_model_version: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rejection_reason: Option<String>,
}

impl SessionOpenResult {
    pub(crate) fn accepted(version: i32) -> Self {
        Self {
            accepted: true,
            negotiated_ui_model_version: Some(version),
            rejection_reason: None,
        }
    }

    pub(crate) fn rejected(reason: impl Into<String>) -> Self {
        Self {
            accepted: false,
            negotiated_ui_model_version: None,
            rejection_reason: Some(reason.into()),
        }
    }
}

/// The model version to serve a session at: the host's, capped at the newest this
/// runtime writes. `None` when they do not overlap.
pub(crate) fn negotiate(host_version: i32) -> Option<i32> {
    let version = host_version.min(UI_MODEL_CURRENT);
    (version >= UI_MODEL_MIN).then_some(version)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::parse_op;
    use crate::md_protocol::wire::CapabilityInvoke;
    use serde_json::json;

    fn op(operation: &str, arguments: Value) -> UiOp {
        let call = CapabilityInvoke {
            kind: KIND.into(),
            local_id: "provider".into(),
            operation: operation.into(),
            arguments: Some(arguments),
        };
        parse_op(KIND, &call).unwrap()
    }

    #[test]
    fn operations_parse() {
        let open = op(
            "session.open",
            json!({ "sessionId": "s", "surfaceKind": "dialog", "sessionMode": "exclusive",
                    "surfaceAttributes": { "viewId": "pick", "modalId": "m1" }, "uiModelVersion": 4 }),
        );
        let UiOp::SessionOpen { arguments } = open else {
            panic!("{open:?}")
        };
        assert_eq!(arguments.surface_attributes["viewId"], "pick");

        let open = op(
            "session.open",
            json!({ "sessionId": "s", "surfaceKind": "dialog", "sessionMode": "exclusive",
                    "surfaceAttributes": null, "uiModelVersion": 4 }),
        );
        assert!(
            matches!(open, UiOp::SessionOpen { arguments } if arguments.surface_attributes.is_empty())
        );

        let event = op(
            "session.event",
            json!({ "sessionId": "s", "nodeId": "a.b", "name": "press", "data": null, "clientId": "c1" }),
        );
        assert!(
            matches!(event, UiOp::SessionEvent { arguments } if arguments.client_id.as_deref() == Some("c1"))
        );

        let result = op(
            "modal.result",
            json!({ "modalId": "m1", "cancelled": false, "value": "x" }),
        );
        assert!(
            matches!(result, UiOp::ModalResult { arguments } if arguments.value == Some(json!("x")))
        );

        assert!(matches!(
            op("notification.result", json!({})),
            UiOp::Unsupported
        ));
    }

    #[test]
    fn attributes_are_read_field_by_field() {
        let attrs: Map<String, Value> = serde_json::from_value(json!({
            "entryPoint": "widget-config", "widgetType": "p::tile", "widgetId": 7,
            "widgetData": r#"{"label":"Hi"}"#, "sample": true
        }))
        .unwrap();
        let a = SurfaceAttributes::read(&attrs);
        assert_eq!(a.entry_point, Some(ConfigEntryPoint::WidgetConfig));
        assert_eq!(a.widget_type.as_deref(), Some("p::tile"));
        assert_eq!(
            a.widget_id, None,
            "a number is not an id; the rest still reads"
        );
        assert_eq!(
            a.widget_data().unwrap()["label"],
            "Hi",
            "JSON text is read too"
        );
        assert_eq!(a.sample, Some(true));
    }

    #[test]
    fn model_versions_negotiate_down() {
        assert_eq!(negotiate(9), Some(4));
        assert_eq!(negotiate(3), Some(3));
        assert_eq!(negotiate(2), None);
    }
}
