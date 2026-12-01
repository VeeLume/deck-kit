// capability/devices/registry.rs — the `device-provider` capability.
//!
//! Mirrors the .NET SDK's handler: one provider-shaped capability at local id `provider`.
//! `describe` and `devices` answer the catalogue the runtime keeps; `session.open`,
//! `session.surface`, `session.key-images` and `session.close` drive the sessions in the
//! [`DeviceHub`](super::hub::DeviceHub) and reach the plugin's
//! [`DeviceProvider`](super::DeviceProvider). Registering devices and reporting
//! interactions go the other way, through the `devices` host API (`client.rs`).
//!
//! A push for a session the plugin no longer holds is answered as done, not as a failure:
//! the host only pushes to sessions it opened, so an unknown id means the two ends have
//! already moved apart, and what was pushed is stale by definition.

use deck_core::Context;
use serde_json::Value;
use std::sync::Arc;

use super::hub::OpenSession;
use super::ops::{
    self as device_ops, DescribeResult, DeviceDescriptor, DeviceOp, DevicesResult, KeyImageDto,
    SessionOpenResult,
};
use super::{DeviceProvider, DeviceSession};
use crate::capability::actions::CancelToken;
use crate::capability::layouts::Layout;
use crate::capability::{Capability, PROVIDER_LOCAL_ID, parse_op};
use crate::md_protocol::MdClient;
use crate::md_protocol::wire::{
    CapabilityInvoke, DeclaredCapability, ProtocolError, VersionRange, codes, to_data,
};

pub(crate) struct DeviceRegistry {
    client: MdClient,
    provider: Arc<dyn DeviceProvider>,
    /// The plugin's name, for a provider that names none.
    plugin_name: String,
}

impl DeviceRegistry {
    pub(crate) fn new(
        client: MdClient,
        provider: Arc<dyn DeviceProvider>,
        plugin_name: String,
    ) -> Self {
        client.device_hub().bind(provider.clone());
        Self {
            client,
            provider,
            plugin_name,
        }
    }

    fn devices(&self) -> Vec<DeviceDescriptor> {
        let layouts = self.client.layout_catalog();
        let devices = self.client.device_hub().devices();
        devices
            .iter()
            .map(|d| d.descriptor(|local| layouts.reference(local)))
            .collect()
    }

    fn open(&self, cx: &Context, info: DeviceSession) -> SessionOpenResult {
        let hub = self.client.device_hub();
        let (session, replaced) = hub.open(info);
        for old in replaced {
            old.close(
                cx,
                self.provider.as_ref(),
                Some("replaced by a new session"),
            );
        }
        if let Err(reason) = self.provider.session_opened(cx, &session.info) {
            hub.take(&session.info.id);
            session.close_quietly();
            return SessionOpenResult::rejected(reason);
        }
        match (
            &session.info.key_images,
            self.client.own_layout_of(&session),
        ) {
            (Some(_), Some(layout)) => self.first_paint(cx, &session, &layout),
            (None, Some(layout)) if layout.wants_key_images() => {
                self.reopen(&session.info.provider_device_id, layout.id())
            }
            _ => {}
        }
        SessionOpenResult::accepted()
    }

    /// Paint every key of a session with key images.
    fn first_paint(&self, cx: &Context, session: &OpenSession, layout: &Layout) {
        let Some(grid) = layout.primary_grid() else {
            return;
        };
        match self
            .client
            .paint_device_keys(cx, &session.info.id, grid.rows(), grid.columns())
        {
            Ok(painted) => tracing::debug!(session = %session.info.id, painted, "first paint"),
            // The host pushes every key that changes from here on.
            Err(e) => {
                tracing::warn!(session = %session.info.id, error = %e, "first paint cut short")
            }
        }
    }

    /// The session came without key images although the device's layout asks for them:
    /// have the host open it again, once per connection. On a thread, because the calls
    /// wait for the host and this open has to be answered first.
    fn reopen(&self, device_id: &str, layout_id: &str) {
        if !self.client.device_hub().first_reopen(device_id) {
            return;
        }
        // A Macro Deck before 3.1 has no key images: asking again would change nothing.
        let version = self
            .client
            .capability_version(device_ops::KIND)
            .unwrap_or(0);
        if version < device_ops::KEY_IMAGES_VERSION {
            tracing::warn!(
                device = device_id,
                version,
                "this Macro Deck does not render key images (it serves device-provider version \
                 {version}; key images need version 3, Macro Deck 3.1 or later): the provider \
                 has to draw the surface itself"
            );
            return;
        }
        let (client, device_id, layout_id) = (
            self.client.clone(),
            device_id.to_string(),
            layout_id.to_string(),
        );
        let spawned = std::thread::Builder::new()
            .name("macrodeck-device-reopen".into())
            .spawn(move || client.reopen_for_key_images(&device_id, &layout_id));
        if let Err(e) = spawned {
            tracing::warn!("no thread to reopen the device session: {e}");
        }
    }

    fn key_images(&self, cx: &Context, session: Arc<OpenSession>, images: Vec<KeyImageDto>) {
        let (inline, by_transfer): (Vec<_>, Vec<_>) =
            images.into_iter().partition(|i| i.transfer().is_none());
        for dto in &inline {
            match self.client.key_image(dto) {
                Some(image) => {
                    session.apply_key_image(cx, self.provider.as_ref(), &image);
                }
                None => tracing::warn!(row = dto.row, column = dto.column, "unreadable key image"),
            }
        }
        if by_transfer.is_empty() {
            return;
        }
        // Not awaited by the push: the transfer arrives on the connection this push is
        // answered on. The revision check keeps a late one from overtaking a newer picture.
        let (client, provider, cx) = (self.client.clone(), self.provider.clone(), cx.clone());
        let spawned = std::thread::Builder::new()
            .name("macrodeck-key-images".into())
            .spawn(move || {
                for dto in &by_transfer {
                    if let Some(image) = client.key_image(dto) {
                        session.apply_key_image(&cx, provider.as_ref(), &image);
                    }
                }
            });
        if let Err(e) = spawned {
            tracing::warn!("no thread for transferred key images: {e}");
        }
    }
}

impl Capability for DeviceRegistry {
    fn kind(&self) -> &'static str {
        device_ops::KIND
    }

    fn declared(&self, _cx: &Context) -> Vec<DeclaredCapability> {
        vec![DeclaredCapability {
            kind: device_ops::KIND.into(),
            local_id: PROVIDER_LOCAL_ID.into(),
            version_range: VersionRange {
                minimum: device_ops::MIN_VERSION,
                maximum: device_ops::MAX_VERSION,
            },
            display_name: None,
        }]
    }

    fn invoke(
        &self,
        cx: &Context,
        _id: &str,
        call: &CapabilityInvoke,
        _cancel: &CancelToken,
    ) -> Result<Value, ProtocolError> {
        let op: DeviceOp = parse_op(device_ops::KIND, call)?;
        if !matches!(op, DeviceOp::Describe) && call.local_id != PROVIDER_LOCAL_ID {
            return Err(ProtocolError::new(
                codes::CAPABILITY_UNAVAILABLE,
                &format!(
                    "No device provider '{}' is registered in this plugin.",
                    call.local_id
                ),
            ));
        }
        let hub = self.client.device_hub();
        Ok(match op {
            DeviceOp::Describe => to_data(&DescribeResult {
                provider_name: self
                    .provider
                    .provider_name()
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| self.plugin_name.clone()),
                devices: self.devices(),
            }),
            DeviceOp::Devices => to_data(&DevicesResult {
                devices: self.devices(),
            }),
            DeviceOp::SessionOpen { arguments } => to_data(&self.open(cx, arguments.into())),
            DeviceOp::SessionSurface { arguments } => {
                if let Some(session) = hub.session(&arguments.session_id) {
                    session.apply_surface(cx, self.provider.as_ref(), arguments.surface);
                }
                Value::Null
            }
            DeviceOp::SessionKeyImages { arguments } => {
                if let Some(session) = hub.session(&arguments.session_id) {
                    self.key_images(cx, session, arguments.images);
                }
                Value::Null
            }
            DeviceOp::SessionClose { arguments } => {
                if let Some(session) = hub.take(&arguments.session_id) {
                    session.close(cx, self.provider.as_ref(), arguments.reason.as_deref());
                }
                Value::Null
            }
            DeviceOp::Unsupported => {
                return Err(ProtocolError::unsupported(
                    device_ops::KIND,
                    &call.operation,
                ));
            }
        })
    }

    fn session_opened(&self, _cx: &Context) {
        // The host reads the catalogue back by itself; registering as well covers a host
        // that does not. Both are the same device to it.
        let client = self.client.clone();
        let spawned = std::thread::Builder::new()
            .name("macrodeck-devices".into())
            .spawn(move || client.send_devices());
        if let Err(e) = spawned {
            tracing::warn!("no thread to register the devices: {e}");
        }
    }

    fn session_lost(&self, cx: &Context) {
        // Device sessions are never resumed: the host opens new ones after a reconnect.
        for session in self.client.device_hub().take_all() {
            session.close(
                cx,
                self.provider.as_ref(),
                Some("connection to Macro Deck lost"),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::devices::hub::tests::Recorder;
    use crate::capability::devices::{Device, DevicePresence};
    use crate::capability::layouts::{Layout, LayoutGrid};
    use crate::capability::test_cx;
    use serde_json::json;

    fn registry(refuse: bool) -> (DeviceRegistry, Arc<Recorder>, Context) {
        let client = MdClient::new();
        client.layout_catalog().bind("com.example.pads");
        let recorder = Arc::new(Recorder {
            refuse,
            ..Default::default()
        });
        let registry = DeviceRegistry::new(client, recorder.clone(), "Pads".into());
        (registry, recorder, test_cx())
    }

    fn call(r: &DeviceRegistry, cx: &Context, local_id: &str, op: &str, args: Value) -> Value {
        let call = CapabilityInvoke {
            kind: device_ops::KIND.into(),
            local_id: local_id.into(),
            operation: op.into(),
            arguments: Some(args),
        };
        r.invoke(cx, "inv", &call, &CancelToken::default())
            .unwrap_or_else(|e| json!({ "error": e.code }))
    }

    #[test]
    fn declares_versions_and_answers_the_catalogue() {
        let (r, _, cx) = registry(false);
        let declared = r.declared(&cx);
        assert_eq!(declared[0].kind, "device-provider");
        assert_eq!(
            (
                declared[0].version_range.minimum,
                declared[0].version_range.maximum
            ),
            (1, 3)
        );

        r.client
            .register_layout(Layout::new("pad", "Pad").grid(LayoutGrid::new(2, 3)))
            .unwrap();
        // Not connected: kept, and offered when the host asks.
        assert_eq!(
            r.client
                .register_device(Device::new("SERIAL-1", "Pad").layout("pad").keys(6)),
            Ok(None)
        );
        r.client
            .set_device_presence("SERIAL-1", DevicePresence::Offline)
            .unwrap();

        let d = call(&r, &cx, "anything", "describe", json!({}));
        assert_eq!(d["providerName"], "Pads");
        assert_eq!(d["devices"][0]["layoutReference"], "com.example.pads::pad");
        assert_eq!(d["devices"][0]["presence"], "Offline");
        let devices = call(&r, &cx, "provider", "devices", json!({}));
        assert_eq!(devices["devices"][0]["id"], "SERIAL-1");

        assert_eq!(
            call(&r, &cx, "other", "devices", json!({}))["error"],
            "CAPABILITY_UNAVAILABLE"
        );
        assert_eq!(
            call(&r, &cx, "provider", "session.pause", json!({}))["error"],
            "CAPABILITY_UNSUPPORTED"
        );

        r.client.unregister_device("SERIAL-1").unwrap();
        let devices = call(&r, &cx, "provider", "devices", json!({}));
        assert_eq!(devices["devices"], json!([]));
    }

    #[test]
    fn a_session_from_open_to_close() {
        let (r, rec, cx) = registry(false);
        let open =
            |id: &str| json!({ "sessionId": id, "deviceId": "g", "providerDeviceId": "SERIAL-1" });
        assert_eq!(
            call(&r, &cx, "provider", "session.open", open("s1")),
            json!({ "accepted": true })
        );
        assert_eq!(r.client.device_session("SERIAL-1").unwrap().id, "s1");
        assert_eq!(r.client.device_surface("s1").unwrap().revision, 0);

        let surface = |session: &str, revision: i64| {
            json!({ "sessionId": session, "surface": { "revision": revision,
                "layout": { "rows": 2, "columns": 3 }, "widgets": [] } })
        };
        assert!(call(&r, &cx, "provider", "session.surface", surface("s1", 1)).is_null());
        assert!(call(&r, &cx, "provider", "session.surface", surface("s1", 1)).is_null());
        assert!(call(&r, &cx, "provider", "session.surface", surface("nope", 5)).is_null());
        assert_eq!(r.client.device_surface("s1").unwrap().layout.columns, 3);

        let images = json!({ "sessionId": "s1", "images": [
            { "row": 0, "column": 0, "revision": 1, "contentType": "image/jpeg", "content": "AQID" },
            { "row": 0, "column": 0, "revision": 1, "contentType": "image/jpeg", "content": "AQID" },
            { "row": 1, "column": 2, "revision": 4, "contentType": "image/jpeg", "content": "AQIDBA==" },
        ]});
        assert!(call(&r, &cx, "provider", "session.key-images", images).is_null());

        // A reconnect: the host opens a new session for the same device.
        call(&r, &cx, "provider", "session.open", open("s2"));
        let close = json!({ "sessionId": "s2", "reason": "device removed" });
        assert!(call(&r, &cx, "provider", "session.close", close.clone()).is_null());
        assert!(call(&r, &cx, "provider", "session.close", close).is_null());
        assert!(r.client.device_session("SERIAL-1").is_none());

        assert_eq!(
            rec.seen(),
            [
                "open s1",
                "surface 1",
                "key 0,0 r1 3b",
                "key 1,2 r4 4b",
                "close s1 replaced by a new session",
                "open s2",
                "close s2 device removed",
            ]
        );
    }

    #[test]
    fn a_refused_open_and_a_lost_connection() {
        let (r, rec, cx) = registry(true);
        let open = json!({ "sessionId": "s1", "deviceId": "g", "providerDeviceId": "SERIAL-1" });
        assert_eq!(
            call(&r, &cx, "provider", "session.open", open.clone()),
            json!({ "accepted": false, "rejectionReason": "no such pad" })
        );
        assert!(r.client.device_session("SERIAL-1").is_none());
        assert_eq!(rec.seen(), ["open s1"], "a refused session is not closed");

        let (r, rec, cx) = registry(false);
        call(&r, &cx, "provider", "session.open", open);
        r.session_lost(&cx);
        r.session_lost(&cx);
        assert!(r.client.device_session("SERIAL-1").is_none());
        assert_eq!(
            rec.seen(),
            ["open s1", "close s1 connection to Macro Deck lost"]
        );
    }

    #[test]
    fn a_key_press_names_the_widget_under_it() {
        let (r, _, cx) = registry(false);
        let open = json!({ "sessionId": "s1", "deviceId": "g", "providerDeviceId": "SERIAL-1" });
        call(&r, &cx, "provider", "session.open", open);
        let surface = json!({ "sessionId": "s1", "surface": { "revision": 1,
            "layout": { "rows": 2, "columns": 3 },
            "widgets": [
                { "id": "plain", "type": "label", "positionX": 0, "positionY": 0, "width": 1, "height": 1 },
            ] } });
        call(&r, &cx, "provider", "session.surface", surface);
        // Nothing reacts there, so nothing is sent (a send would fail: no session is open).
        assert_eq!(r.client.device_key_down("s1", 0, 0), Ok(None));
        assert_eq!(
            r.client.device_key_down("s1", 1, 1),
            Ok(None),
            "an empty key"
        );
        assert_eq!(r.client.device_key_up("s1", 0, 0), Ok(None), "nothing held");
        assert_eq!(r.client.device_key_down("gone", 0, 0), Ok(None));
    }

    #[test]
    fn a_served_tile_gets_the_press_it_does_not_advertise() {
        let (r, _, cx) = registry(false);
        let open = json!({ "sessionId": "s1", "deviceId": "g", "providerDeviceId": "SERIAL-1" });
        call(&r, &cx, "provider", "session.open", open);
        let surface = json!({ "sessionId": "s1", "surface": { "revision": 1,
            "layout": { "rows": 1, "columns": 1 },
            "widgets": [
                { "id": "tile", "type": "com.example.tiles::tile", "positionX": 0, "positionY": 0,
                  "width": 1, "height": 1, "supportedInteractions": [] },
            ] } });
        call(&r, &cx, "provider", "session.surface", surface);
        // Sent (and refused here only because no session is open), then held for the release.
        assert!(r.client.device_key_down("s1", 0, 0).is_err());
        assert!(
            r.client.device_key_up("s1", 0, 0).is_err(),
            "the release follows"
        );
    }
}
