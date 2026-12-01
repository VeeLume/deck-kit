// capability/devices/client.rs — offering devices and serving their sessions (the `devices`
// host API).

use deck_core::Context;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::sync::Arc;

use super::hub::OpenSession;
use super::ops::{
    CloseArguments, IconArguments, IconResultDto, InteractionArguments, InteractionResultDto,
    KeyImageArguments, KeyImageDto, PresenceArguments, RegisterArguments, UnregisterArguments,
    WidgetIconArguments,
};
use super::{
    Device, DeviceIcon, DeviceInteraction, DevicePresence, DeviceRegistration, DeviceSession,
    DeviceSurface, InteractionKind, InteractionResult, KeyImage,
};
use crate::capability::layouts::Layout;
use crate::md_protocol::wire::{ProtocolError, codes};
use crate::md_protocol::{HostOp, MdClient, host_ops};

impl MdClient {
    // ---- offering devices ---------------------------------------------------

    /// Offer a device, or the same device again under an id already known
    /// (`devices`/`register`). Blocks.
    ///
    /// The runtime keeps the device and offers it again with every session, so call this
    /// once when the hardware appears. While no session is open the device is only kept
    /// and registered once one opens: `Ok(None)`.
    pub fn register_device(
        &self,
        device: Device,
    ) -> Result<Option<DeviceRegistration>, ProtocolError> {
        let id = device.id().to_string();
        self.device_hub().put(device);
        if !self.is_connected() {
            return Ok(None);
        }
        self.send_device(&id, host_ops::DEVICES_REGISTER)
    }

    /// Refresh a registered device's name, model, layout or capabilities
    /// (`devices`/`update`). Blocks.
    pub fn update_device(&self, device: Device) -> Result<(), ProtocolError> {
        let id = device.id().to_string();
        self.device_hub().put(device);
        if !self.is_connected() {
            return Ok(());
        }
        self.send_device(&id, host_ops::DEVICES_UPDATE).map(|_| ())
    }

    /// Say whether a registered device is reachable right now (`devices`/`presence`): the
    /// hardware was unplugged, or is back. An offline device keeps its session; the host
    /// sends it nothing and draws every key again when it returns. Blocks.
    pub fn set_device_presence(
        &self,
        device_id: &str,
        presence: DevicePresence,
    ) -> Result<(), ProtocolError> {
        if !self.device_hub().set_presence(device_id, presence) || !self.is_connected() {
            return Ok(());
        }
        let arguments = PresenceArguments {
            device_id,
            presence,
        };
        self.invoke_op(host_ops::DEVICES_PRESENCE, Some(arguments))
            .map(|_| ())
    }

    /// Stop offering a device (`devices`/`unregister`). Macro Deck keeps it, offline, with
    /// its name and profile: only the user deletes a device. Blocks.
    pub fn unregister_device(&self, device_id: &str) -> Result<(), ProtocolError> {
        self.device_hub().remove(device_id);
        if !self.is_connected() {
            return Ok(());
        }
        let arguments = UnregisterArguments { device_id };
        self.invoke_op(host_ops::DEVICES_UNREGISTER, Some(arguments))
            .map(|_| ())
    }

    /// Send one device of the catalogue to the host.
    fn send_device(
        &self,
        device_id: &str,
        op: HostOp,
    ) -> Result<Option<DeviceRegistration>, ProtocolError> {
        let Some(device) = self.device_hub().device(device_id) else {
            return Ok(None);
        };
        let arguments = RegisterArguments {
            device: device.descriptor(|local| self.layout_catalog().reference(local)),
        };
        let data = self.invoke_op(op, Some(arguments))?;
        Ok(serde_json::from_value(data).ok())
    }

    /// Register the layouts, then every device of the catalogue (a session just opened).
    /// Blocks.
    pub(crate) fn send_devices(&self) {
        self.send_layouts();
        for device in self.device_hub().devices() {
            match self.send_device(device.id(), host_ops::DEVICES_REGISTER) {
                Ok(_) => {}
                // The session dropped meanwhile; the next one registers again.
                Err(e) if e.code == codes::CANCELLED => {
                    tracing::debug!(device = device.id(), "device registration cut off: {e}")
                }
                Err(e) => tracing::warn!(device = device.id(), error = %e, "device not registered"),
            }
        }
    }

    // ---- sessions -----------------------------------------------------------

    /// The open session of a device, by the id the plugin registered it under. `None`
    /// while the host has none open (the device was just registered, or the connection
    /// dropped).
    pub fn device_session(&self, device_id: &str) -> Option<DeviceSession> {
        let session = self.device_hub().session_of(device_id)?;
        Some(session.info.clone())
    }

    /// What a session shows right now: the newest surface the host sent (revision 0, with
    /// no widgets, before the first).
    pub fn device_surface(&self, session_id: &str) -> Option<Arc<DeviceSurface>> {
        Some(self.device_hub().session(session_id)?.surface())
    }

    /// Report that the key at `row`, `column` went down (`devices`/`interaction`). Blocks.
    ///
    /// The runtime finds the widget there on the session's current surface and sends what
    /// it reacts to: a `Press`, to be followed by [`device_key_up`](Self::device_key_up),
    /// or a `ShortPress` for a widget that only takes whole presses. A tile a plugin or
    /// integration serves (its type is qualified, `provider::type`) gets a `Press` even
    /// when it advertises nothing: the host asks the tile's own UI tree, which may claim
    /// the press, and advertises only what the tile's flows give it. `Ok(None)`: no open
    /// session, no widget on that key, or a built-in one that reacts to no press.
    pub fn device_key_down(
        &self,
        session_id: &str,
        row: u32,
        column: u32,
    ) -> Result<Option<InteractionResult>, ProtocolError> {
        let Some(session) = self.device_hub().session(session_id) else {
            return Ok(None);
        };
        let surface = session.surface();
        let Some(widget) = surface.widget_at(row, column) else {
            return Ok(None);
        };
        let kind = if widget.supports(InteractionKind::Press) || widget.is_served() {
            session.hold(row, column, &widget.id);
            InteractionKind::Press
        } else if widget.supports(InteractionKind::ShortPress) {
            InteractionKind::ShortPress
        } else {
            return Ok(None);
        };
        let interaction = DeviceInteraction::new(kind).widget(&widget.id);
        self.device_interaction(session_id, &interaction).map(Some)
    }

    /// Report that the key at `row`, `column` came up. The `Release` names the widget the
    /// key went down on, even when the surface changed meanwhile. `Ok(None)`: nothing was
    /// held there. Blocks.
    pub fn device_key_up(
        &self,
        session_id: &str,
        row: u32,
        column: u32,
    ) -> Result<Option<InteractionResult>, ProtocolError> {
        let Some(session) = self.device_hub().session(session_id) else {
            return Ok(None);
        };
        let Some(widget_id) = session.let_go(row, column) else {
            return Ok(None);
        };
        let interaction = DeviceInteraction::release(widget_id);
        self.device_interaction(session_id, &interaction).map(Some)
    }

    /// Report a hardware interaction (`devices`/`interaction`); the host finds the widget
    /// and runs its actions. For keys of a grid, [`device_key_down`](Self::device_key_down)
    /// and [`device_key_up`](Self::device_key_up) do the lookup. Blocks.
    pub fn device_interaction(
        &self,
        session_id: &str,
        interaction: &DeviceInteraction,
    ) -> Result<InteractionResult, ProtocolError> {
        let arguments = InteractionArguments::new(session_id, interaction);
        let result: Option<InteractionResultDto> =
            self.devices_call(host_ops::DEVICES_INTERACTION, arguments)?;
        Ok(result.unwrap_or_default().into())
    }

    /// Fetch an icon a surface names in `icon_id` (`devices`/`icon`), at `size` pixels or,
    /// with `None`, at its largest (512). With the `known_etag` of a cached copy an
    /// unchanged icon comes back `not_modified`, without bytes. `Ok(None)`: the host has
    /// nothing to serve. An icon over the transfer limit is `ASSET_TOO_LARGE`. Blocks.
    pub fn device_icon(
        &self,
        session_id: &str,
        icon_id: &str,
        size: Option<u32>,
        known_etag: Option<&str>,
    ) -> Result<Option<DeviceIcon>, ProtocolError> {
        let arguments = IconArguments {
            session_id,
            icon_id,
            size,
            known_etag,
        };
        let result = self.devices_call(host_ops::DEVICES_ICON, arguments)?;
        Ok(self.icon_bytes(result))
    }

    /// Fetch the icon an action provides for a widget (its appearance says
    /// `has_provider_icon`) (`devices`/`widget-icon`). `Ok(None)`: nothing to serve right
    /// now; draw label and colour. Blocks.
    pub fn device_widget_icon(
        &self,
        session_id: &str,
        widget_id: &str,
        known_etag: Option<&str>,
    ) -> Result<Option<DeviceIcon>, ProtocolError> {
        let arguments = WidgetIconArguments {
            session_id,
            widget_id,
            known_etag,
        };
        let result = self.devices_call(host_ops::DEVICES_WIDGET_ICON, arguments)?;
        Ok(self.icon_bytes(result))
    }

    /// The icon a result describes, with the bytes of the transfer it names.
    fn icon_bytes(&self, result: Option<IconResultDto>) -> Option<DeviceIcon> {
        let result = result?;
        if result.not_modified {
            return Some(DeviceIcon {
                content_type: result.content_type,
                etag: result.etag,
                bytes: Vec::new(),
                not_modified: true,
            });
        }
        let transfer = result.transfer_id.filter(|t| !t.is_empty())?;
        let asset = self.await_asset(&transfer, self.limits().asset_upload)?;
        Some(DeviceIcon {
            content_type: result.content_type,
            etag: result.etag,
            bytes: asset.bytes,
            not_modified: false,
        })
    }

    /// Fetch the current picture of one key of a session with key images
    /// (`devices`/`key-image`). `Ok(None)`: the session has no key images, the cell is
    /// outside the grid, or the host serves none. Blocks.
    ///
    /// The picture is not checked against what the provider was already given; to paint a
    /// whole deck use [`paint_device_keys`](Self::paint_device_keys). These fetches have a
    /// budget of about two full repaints, refilled at one a second; beyond it is
    /// `RATE_LIMITED`.
    pub fn device_key_image(
        &self,
        session_id: &str,
        row: u32,
        column: u32,
    ) -> Result<Option<KeyImage>, ProtocolError> {
        let arguments = KeyImageArguments {
            session_id,
            row,
            column,
        };
        let result: Option<KeyImageDto> =
            match self.devices_call(host_ops::DEVICES_KEY_IMAGE, arguments) {
                Ok(result) => result,
                // A host that predates key images.
                Err(e) if e.code == codes::CAPABILITY_UNSUPPORTED => None,
                Err(e) => return Err(e),
            };
        Ok(result.and_then(|dto| self.key_image(&dto)))
    }

    /// A pushed or fetched picture with its bytes, inline or from its transfer.
    pub(crate) fn key_image(&self, dto: &KeyImageDto) -> Option<KeyImage> {
        let bytes = match dto.transfer() {
            Some(transfer) => {
                self.await_asset(transfer, self.limits().asset_upload)?
                    .bytes
            }
            None => dto.inline()?,
        };
        Some(KeyImage {
            row: dto.row,
            column: dto.column,
            revision: dto.revision,
            content_type: dto.content_type.clone(),
            bytes,
        })
    }

    /// Fetch the picture of every key of a `rows` by `columns` grid and hand each to the
    /// provider's [`key_image_changed`](super::DeviceProvider::key_image_changed), exactly
    /// as a pushed one: a cell that already shows that picture or a newer one is skipped.
    /// Returns how many were delivered. Blocks.
    ///
    /// The runtime does this by itself when a session opens for a device that uses one of
    /// the plugin's own layouts; call it for a foreign layout, from
    /// [`session_opened`](super::DeviceProvider::session_opened). Never call it from
    /// `surface_changed` or `key_image_changed`: a session delivers one thing at a time.
    pub fn paint_device_keys(
        &self,
        cx: &Context,
        session_id: &str,
        rows: u32,
        columns: u32,
    ) -> Result<usize, ProtocolError> {
        let hub = self.device_hub();
        let (Some(session), Some(provider)) = (hub.session(session_id), hub.provider()) else {
            return Ok(0);
        };
        let mut painted = 0;
        for row in 0..rows {
            for column in 0..columns {
                if let Some(image) = self.device_key_image(session_id, row, column)?
                    && session.apply_key_image(cx, provider.as_ref(), &image)
                {
                    painted += 1;
                }
            }
        }
        Ok(painted)
    }

    /// The plugin's own layout a session's device uses, if it has one.
    pub(crate) fn own_layout_of(&self, session: &OpenSession) -> Option<Layout> {
        let device = self.device_hub().device(&session.info.provider_device_id)?;
        let super::LayoutRef::Own(local) = device.layout? else {
            return None;
        };
        self.layout_catalog().get(&local)
    }

    /// Make the host open a device's session again, now that it knows the device's layout.
    ///
    /// The host fixes a session's key-image format when it opens it, from the layout it
    /// has resolved for the device by then. A device it learns of before the layout (it
    /// reads the plugin's devices as soon as the plugin connects) gets a session without
    /// key images, and registering the layout later does not change that session. Taking
    /// the device back and offering it again does: the host closes the session and opens a
    /// new one. Blocks.
    pub(crate) fn reopen_for_key_images(&self, device_id: &str, layout_id: &str) {
        let reopened = self
            .send_layout(layout_id)
            .and_then(|_| {
                let arguments = UnregisterArguments { device_id };
                self.invoke_op(host_ops::DEVICES_UNREGISTER, Some(arguments))
            })
            .and_then(|_| self.send_device(device_id, host_ops::DEVICES_REGISTER));
        match reopened {
            Ok(_) => tracing::info!(
                device = device_id,
                "offered the device again to get key images"
            ),
            Err(e) => {
                tracing::warn!(device = device_id, error = %e, "the device's session keeps no key images")
            }
        }
    }

    /// End a session from the plugin's side (`devices`/`close`): the host sends it nothing
    /// more. The provider's `session_closed` is not called for a close it asked for.
    /// Blocks.
    pub fn close_device_session(&self, session_id: &str) -> Result<(), ProtocolError> {
        if let Some(session) = self.device_hub().take(session_id) {
            session.close_quietly();
        }
        let arguments = CloseArguments { session_id };
        self.invoke_op(host_ops::DEVICES_CLOSE, Some(arguments))
            .map(|_| ())
    }

    /// Call a `devices` operation and read its result; a host that answers nothing is `None`.
    fn devices_call<A: Serialize, R: DeserializeOwned>(
        &self,
        op: HostOp,
        arguments: A,
    ) -> Result<Option<R>, ProtocolError> {
        let data = self.invoke_op(op, Some(arguments))?;
        if data.is_null() {
            return Ok(None);
        }
        serde_json::from_value(data).map(Some).map_err(|e| {
            ProtocolError::new(
                codes::INVALID_PAYLOAD,
                &format!("{}/{}: {e}", op.api, op.operation),
            )
        })
    }
}
