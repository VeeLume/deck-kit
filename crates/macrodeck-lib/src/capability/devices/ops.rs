// capability/devices/ops.rs — the operations of the `device-provider` capability kind, the
// `devices` host API's arguments and results, and their wire DTOs.
//!
//! Mirrors the protocol's `DeviceProviderDtos`, `DeviceSurfaceDtos` and
//! `DevicesInvokeArguments` (C#; the AsyncAPI spec leaves capability payloads open). The
//! surface itself is read straight into [`DeviceSurface`](super::DeviceSurface).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::{
    Device, DeviceCapabilities, DeviceInteraction, DevicePresence, DeviceSession, DeviceSurface,
    InteractionKind, InteractionResult, LayoutRef, reasons,
};
use crate::capability::layouts::KeyImageFormat;

pub(crate) const KIND: &str = "device-provider";

/// The capability versions this runtime serves: 1 registers, 2 adds sessions (surfaces,
/// interactions, icons), 3 adds key images. The host picks; an older one never sends what
/// it does not know.
pub(crate) const MIN_VERSION: i32 = 1;
pub(crate) const MAX_VERSION: i32 = 3;
/// The capability version from which the host renders key images (Macro Deck 3.1).
pub(crate) const KEY_IMAGES_VERSION: i32 = 3;

/// One `device-provider/<operation>` call.
#[derive(Debug, Deserialize)]
#[serde(tag = "operation")]
pub(crate) enum DeviceOp {
    /// The provider's name and devices, whichever local id was asked.
    #[serde(rename = "describe")]
    Describe,
    /// The devices on their own, read again after a reconnect.
    #[serde(rename = "devices")]
    Devices,
    #[serde(rename = "session.open")]
    SessionOpen { arguments: SessionOpenArgs },
    #[serde(rename = "session.surface")]
    SessionSurface { arguments: SessionSurfaceArgs },
    #[serde(rename = "session.key-images")]
    SessionKeyImages { arguments: SessionKeyImagesArgs },
    #[serde(rename = "session.close")]
    SessionClose { arguments: SessionCloseArgs },
    #[serde(other)]
    Unsupported,
}

/// `DeviceSessionOpenArguments`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionOpenArgs {
    pub session_id: String,
    /// The host's own id for the device.
    #[serde(default)]
    pub device_id: String,
    pub provider_device_id: String,
    /// Only when the host renders key images for the session.
    #[serde(default)]
    pub key_images: Option<KeyImageFormat>,
}

impl From<SessionOpenArgs> for DeviceSession {
    fn from(a: SessionOpenArgs) -> Self {
        Self {
            id: a.session_id,
            device_id: a.device_id,
            provider_device_id: a.provider_device_id,
            key_images: a.key_images,
        }
    }
}

/// `DeviceSessionOpenResult`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionOpenResult {
    pub accepted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rejection_reason: Option<String>,
}

impl SessionOpenResult {
    pub(crate) fn accepted() -> Self {
        Self {
            accepted: true,
            rejection_reason: None,
        }
    }

    pub(crate) fn rejected(reason: impl Into<String>) -> Self {
        Self {
            accepted: false,
            rejection_reason: Some(reason.into()),
        }
    }
}

/// `DeviceSessionSurfaceArguments`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionSurfaceArgs {
    pub session_id: String,
    pub surface: DeviceSurface,
}

/// `DeviceSessionKeyImagesArguments`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionKeyImagesArgs {
    pub session_id: String,
    #[serde(default)]
    pub images: Vec<KeyImageDto>,
}

/// `DeviceSessionKeyImageDto` and `DevicesKeyImageResult`: one key's picture, inline
/// (base64) or under the id of the `host.asset.*` transfer that carries it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct KeyImageDto {
    pub row: u32,
    pub column: u32,
    pub revision: i64,
    #[serde(default)]
    pub content_type: String,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub transfer_id: Option<String>,
}

impl KeyImageDto {
    /// The picture's bytes when it travels inline. `None` for one that comes by transfer,
    /// and for content that is not base64.
    pub(crate) fn inline(&self) -> Option<Vec<u8>> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        STANDARD.decode(self.content.as_deref()?).ok()
    }

    pub(crate) fn transfer(&self) -> Option<&str> {
        self.transfer_id.as_deref().filter(|t| !t.is_empty())
    }
}

/// `DeviceSessionCloseArguments`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionCloseArgs {
    pub session_id: String,
    #[serde(default)]
    pub reason: Option<String>,
}

/// `DeviceProviderDescribePayload`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DescribeResult {
    pub provider_name: String,
    pub devices: Vec<DeviceDescriptor>,
}

/// `DeviceProviderDevicesResult`.
#[derive(Debug, Serialize)]
pub(crate) struct DevicesResult {
    pub devices: Vec<DeviceDescriptor>,
}

/// `DeviceDescriptorDto`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeviceDescriptor {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout_reference: Option<String>,
    pub capabilities: DeviceCapabilities,
    pub presence: DevicePresence,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, String>,
}

impl Device {
    /// The descriptor as it goes to the host. `own_layout` turns the local id of one of
    /// the plugin's layouts into the reference the host knows it by.
    pub(crate) fn descriptor(&self, own_layout: impl Fn(&str) -> String) -> DeviceDescriptor {
        DeviceDescriptor {
            id: self.id.clone(),
            name: self.name.clone(),
            model: self.model.clone(),
            manufacturer: self.manufacturer.clone(),
            layout_reference: self.layout.as_ref().map(|l| match l {
                LayoutRef::Own(local) => own_layout(local),
                LayoutRef::Qualified(id) => id.clone(),
            }),
            capabilities: self.capabilities.clone(),
            presence: self.presence,
            metadata: self.metadata.clone(),
        }
    }
}

// ---- the `devices` host API ---------------------------------------------------

/// `DevicesRegisterArguments`, of `register` and `update`.
#[derive(Debug, Serialize)]
pub(crate) struct RegisterArguments {
    pub device: DeviceDescriptor,
}

/// `DevicesPresenceArguments`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PresenceArguments<'a> {
    pub device_id: &'a str,
    pub presence: DevicePresence,
}

/// `DevicesUnregisterArguments`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UnregisterArguments<'a> {
    pub device_id: &'a str,
}

/// `DevicesCloseArguments`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CloseArguments<'a> {
    pub session_id: &'a str,
}

/// `DevicesInteractionArguments`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InteractionArguments<'a> {
    pub session_id: &'a str,
    pub kind: InteractionKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub widget_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control_index: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface_revision: Option<i64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub data: &'a BTreeMap<String, String>,
}

impl<'a> InteractionArguments<'a> {
    pub(crate) fn new(session_id: &'a str, i: &'a DeviceInteraction) -> Self {
        Self {
            session_id,
            kind: i.kind,
            widget_id: i.widget_id.as_deref(),
            control_index: i.control_index,
            value: i.value,
            surface_revision: i.surface_revision,
            data: &i.data,
        }
    }
}

/// `DevicesInteractionResult`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct InteractionResultDto {
    pub accepted: bool,
    pub unsupported: bool,
    pub reason_code: Option<String>,
}

impl Default for InteractionResultDto {
    /// A host that answers with nothing took the interaction: only a refusal has a reason.
    fn default() -> Self {
        Self {
            accepted: true,
            unsupported: false,
            reason_code: None,
        }
    }
}

impl From<InteractionResultDto> for InteractionResult {
    fn from(r: InteractionResultDto) -> Self {
        if !r.accepted {
            let reason = r.reason_code.filter(|c| !c.is_empty());
            Self::Rejected(reason.unwrap_or_else(|| reasons::WIDGET_NOT_ON_SURFACE.into()))
        } else if r.unsupported {
            Self::NotSupported
        } else {
            Self::Accepted
        }
    }
}

/// `DevicesIconArguments`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct IconArguments<'a> {
    pub session_id: &'a str,
    pub icon_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u32>,
    #[serde(rename = "knownETag", skip_serializing_if = "Option::is_none")]
    pub known_etag: Option<&'a str>,
}

/// `DevicesWidgetIconArguments`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WidgetIconArguments<'a> {
    pub session_id: &'a str,
    pub widget_id: &'a str,
    #[serde(rename = "knownETag", skip_serializing_if = "Option::is_none")]
    pub known_etag: Option<&'a str>,
}

/// `DevicesIconResult` and `DevicesWidgetIconResult`: what the icon is, never its bytes;
/// those follow over `host.asset.*` under `transfer_id`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct IconResultDto {
    pub content_type: String,
    #[serde(rename = "eTag")]
    pub etag: String,
    pub not_modified: bool,
    pub transfer_id: Option<String>,
}

/// `DevicesKeyImageArguments`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct KeyImageArguments<'a> {
    pub session_id: &'a str,
    pub row: u32,
    pub column: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::layouts::KeyImageEncoding;
    use crate::capability::parse_op;
    use crate::md_protocol::wire::{CapabilityInvoke, to_data};
    use serde_json::{Value, json};

    fn op(operation: &str, arguments: Value) -> Result<DeviceOp, String> {
        let call: CapabilityInvoke = serde_json::from_value(json!({
            "kind": KIND, "localId": "provider", "operation": operation, "arguments": arguments,
        }))
        .unwrap();
        parse_op(KIND, &call).map_err(|e| e.code)
    }

    #[test]
    fn session_operations() {
        let Ok(DeviceOp::SessionOpen { arguments }) = op(
            "session.open",
            json!({ "sessionId": "s", "deviceId": "g", "providerDeviceId": "SERIAL",
                    "keyImages": { "encoding": "jpeg", "rotation": 180 } }),
        ) else {
            panic!("a session.open")
        };
        let session = DeviceSession::from(arguments);
        assert_eq!(session.provider_device_id, "SERIAL");
        assert_eq!(session.key_images.unwrap().encoding, KeyImageEncoding::Jpeg);

        let Ok(DeviceOp::SessionOpen { arguments }) = op(
            "session.open",
            json!({ "sessionId": "s", "deviceId": "g", "providerDeviceId": "SERIAL", "keyImages": null }),
        ) else {
            panic!("a session.open without key images")
        };
        assert!(arguments.key_images.is_none());

        let Ok(DeviceOp::SessionKeyImages { arguments }) = op(
            "session.key-images",
            json!({ "sessionId": "s", "images": [
                { "row": 0, "column": 2, "revision": 7, "contentType": "image/jpeg", "content": "AQID" },
                { "row": 1, "column": 0, "revision": 1, "contentType": "image/jpeg", "transferId": "t1" },
            ]}),
        ) else {
            panic!("a session.key-images")
        };
        assert_eq!(arguments.images[0].inline(), Some(vec![1, 2, 3]));
        assert_eq!(arguments.images[0].transfer(), None);
        assert_eq!(arguments.images[1].inline(), None);
        assert_eq!(arguments.images[1].transfer(), Some("t1"));

        assert!(matches!(
            op("session.close", json!({ "sessionId": "s" })),
            Ok(DeviceOp::SessionClose { arguments }) if arguments.reason.is_none()
        ));
        assert!(matches!(
            op("describe", Value::Null),
            Ok(DeviceOp::Describe)
        ));
        assert!(matches!(op("devices", json!({})), Ok(DeviceOp::Devices)));
        assert!(matches!(
            op("session.resize", json!({})),
            Ok(DeviceOp::Unsupported)
        ));
        assert_eq!(
            op("session.open", json!({})).unwrap_err(),
            "INVALID_PAYLOAD"
        );
    }

    #[test]
    fn a_descriptor_and_an_interaction_on_the_wire() {
        let device = Device::new("SERIAL-1", "Stream Deck")
            .model("MK.2")
            .manufacturer("Elgato")
            .layout("mk2")
            .keys(15)
            .supports_images()
            .presence(DevicePresence::Offline);
        let w = to_data(&device.descriptor(|local| format!("com.example::{local}")));
        assert_eq!(
            w,
            json!({
                "id": "SERIAL-1", "name": "Stream Deck", "model": "MK.2", "manufacturer": "Elgato",
                "layoutReference": "com.example::mk2", "presence": "Offline",
                "capabilities": { "keyCount": 15, "dialCount": 0, "displayCount": 0,
                                  "supportsImages": true, "supportsText": false },
            })
        );
        let foreign = Device::new("a", "A").layout_reference("other.plugin::pad");
        let w = to_data(&foreign.descriptor(|_| unreachable!()));
        assert_eq!(w["layoutReference"], "other.plugin::pad");

        let press = DeviceInteraction::press("w1").on_revision(4);
        assert_eq!(
            to_data(&InteractionArguments::new("s", &press)),
            json!({ "sessionId": "s", "kind": "Press", "widgetId": "w1", "surfaceRevision": 4 })
        );
        let turn = DeviceInteraction::new(InteractionKind::EncoderTurn)
            .control(1)
            .value(-2.0);
        assert_eq!(
            to_data(&InteractionArguments::new("s", &turn)),
            json!({ "sessionId": "s", "kind": "EncoderTurn", "controlIndex": 1, "value": -2.0 })
        );

        let icon = IconArguments {
            session_id: "s",
            icon_id: "i",
            size: Some(72),
            known_etag: Some("e"),
        };
        assert_eq!(
            to_data(&icon),
            json!({ "sessionId": "s", "iconId": "i", "size": 72, "knownETag": "e" })
        );
    }

    #[test]
    fn interaction_results() {
        let read = |v: Value| -> InteractionResult {
            serde_json::from_value::<InteractionResultDto>(v)
                .unwrap()
                .into()
        };
        assert_eq!(
            read(json!({ "accepted": true, "unsupported": false })),
            InteractionResult::Accepted
        );
        assert_eq!(
            read(json!({ "accepted": true, "unsupported": true })),
            InteractionResult::NotSupported
        );
        assert_eq!(
            read(json!({ "accepted": false, "unsupported": false, "reasonCode": "HOST_LOCKED" })),
            InteractionResult::Rejected(reasons::HOST_LOCKED.into())
        );
        assert_eq!(read(json!({})), InteractionResult::Accepted);

        let icon: IconResultDto = serde_json::from_value(
            json!({ "contentType": "image/png", "eTag": "abc", "byteLength": 9, "notModified": false, "transferId": "t" }),
        )
        .unwrap();
        assert_eq!(
            (icon.etag.as_str(), icon.transfer_id.as_deref()),
            ("abc", Some("t"))
        );
    }
}
