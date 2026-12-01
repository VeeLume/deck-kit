// capability/devices/mod.rs — devices: bringing hardware into Macro Deck (the `device-provider` kind).
//!
//! A plugin registers the hardware it finds ([`Device`], `cx.md().register_device(..)`);
//! Macro Deck owns everything else about a device: its name, its startup profile, its
//! settings. For each registered device the host opens a session and tells the plugin's
//! [`DeviceProvider`] what to show: a [`DeviceSurface`] (the widgets of the current
//! folder) and, when the device's layout asks for them, a finished picture per key
//! ([`KeyImage`]). The plugin reports presses back (`cx.md().device_key_down(..)`); the
//! host runs the actions.
//!
//! The runtime keeps the registered devices and offers them again with every session, so
//! a device is registered once when it appears and marked offline when it goes.

mod client;
pub(crate) mod hub;
pub(crate) mod ops;
pub(crate) mod registry;

use deck_core::Context;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::capability::layouts::KeyImageFormat;

// ---------------------------------------------------------------------------
// The provider
// ---------------------------------------------------------------------------

/// What a device plugin implements to render sessions; register it with
/// [`Plugin::device_provider`](crate::Plugin::device_provider). Every method has a default,
/// so a plugin that only registers devices passes `()`.
///
/// The methods run on worker threads and may block (a HID write, a host call). For one
/// session they never overlap and arrive in order: a surface or picture older than the
/// last one delivered is dropped before it reaches the provider.
pub trait DeviceProvider: Send + Sync + 'static {
    /// The name the devices are offered under. `None`: the plugin's name.
    fn provider_name(&self) -> Option<String> {
        None
    }

    /// The host opened a session for a registered device. `Err(reason)` refuses it.
    ///
    /// When the session has [key images](DeviceSession::key_images) and the device uses
    /// one of the plugin's own layouts, the runtime fetches the picture of every key right
    /// after this returns and hands each to [`key_image_changed`](Self::key_image_changed),
    /// so the deck is painted on connect.
    fn session_opened(&self, _cx: &Context, _session: &DeviceSession) -> Result<(), String> {
        Ok(())
    }

    /// What the device shows changed: always the complete surface, never a difference.
    fn surface_changed(&self, _cx: &Context, _session: &DeviceSession, _surface: &DeviceSurface) {}

    /// The picture of one key changed. Only for a session with key images.
    fn key_image_changed(&self, _cx: &Context, _session: &DeviceSession, _image: &KeyImage) {}

    /// The session ended: the host closed it, a new one replaced it, or the connection to
    /// Macro Deck dropped (the host opens a new session after a reconnect). Called once.
    fn session_closed(&self, _cx: &Context, _session: &DeviceSession, _reason: Option<&str>) {}
}

/// A plugin that registers devices and renders nothing.
impl DeviceProvider for () {}

// ---------------------------------------------------------------------------
// A device
// ---------------------------------------------------------------------------

/// A device the plugin offers.
///
/// `id` is the device's identity within the plugin: derive it from something the hardware
/// carries (a serial number), never from an enumeration index or a handle. Registering the
/// same id again is the same device, with its name and startup profile kept.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) model: Option<String>,
    pub(crate) manufacturer: Option<String>,
    pub(crate) layout: Option<LayoutRef>,
    pub(crate) capabilities: DeviceCapabilities,
    pub(crate) presence: DevicePresence,
    pub(crate) metadata: BTreeMap<String, String>,
}

/// The layout a device uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LayoutRef {
    /// One of the plugin's own, by local id.
    Own(String),
    /// A qualified reference (`plugin.id::layout`), possibly another plugin's.
    Qualified(String),
}

/// `DeviceCapabilitiesDto`: facts about the hardware a consumer can act on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeviceCapabilities {
    pub key_count: u32,
    pub dial_count: u32,
    pub display_count: u32,
    pub supports_images: bool,
    pub supports_text: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, String>,
}

impl Device {
    /// `name` is only proposed: a name the user gave the device wins.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            model: None,
            manufacturer: None,
            layout: None,
            capabilities: DeviceCapabilities::default(),
            presence: DevicePresence::Online,
            metadata: BTreeMap::new(),
        }
    }

    /// The device's id within the plugin.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Shown in the device settings.
    pub fn model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    /// Shown in the device settings.
    pub fn manufacturer(mut self, manufacturer: impl Into<String>) -> Self {
        self.manufacturer = Some(manufacturer.into());
        self
    }

    /// The device uses one of the plugin's own layouts, named by its local id.
    pub fn layout(mut self, layout_id: impl Into<String>) -> Self {
        self.layout = Some(LayoutRef::Own(layout_id.into()));
        self
    }

    /// The device uses a layout named by its qualified id (`plugin.id::layout`), which may
    /// be another plugin's. A reference that resolves to nothing is not an error.
    pub fn layout_reference(mut self, qualified_id: impl Into<String>) -> Self {
        self.layout = Some(LayoutRef::Qualified(qualified_id.into()));
        self
    }

    pub fn keys(mut self, count: u32) -> Self {
        self.capabilities.key_count = count;
        self
    }

    pub fn dials(mut self, count: u32) -> Self {
        self.capabilities.dial_count = count;
        self
    }

    pub fn displays(mut self, count: u32) -> Self {
        self.capabilities.display_count = count;
        self
    }

    /// The device can show images.
    pub fn supports_images(mut self) -> Self {
        self.capabilities.supports_images = true;
        self
    }

    /// The device can show text.
    pub fn supports_text(mut self) -> Self {
        self.capabilities.supports_text = true;
        self
    }

    /// A hardware-specific fact next to the counts above.
    pub fn capability(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.capabilities.extra.insert(key.into(), value.into());
        self
    }

    /// Whether the device is reachable when it is registered (online unless said).
    pub fn presence(mut self, presence: DevicePresence) -> Self {
        self.presence = presence;
        self
    }

    /// A value of the plugin's own, opaque to Macro Deck.
    pub fn metadata(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.metadata.insert(key.into(), value.into());
        self
    }
}

/// Whether a device is reachable right now (`DevicePresence`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DevicePresence {
    Online,
    Offline,
    Unknown,
}

/// What Macro Deck assigned a registered device.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRegistration {
    /// Macro Deck's own id for the device.
    pub device_id: String,
    /// The id the plugin registered it under.
    #[serde(default)]
    pub provider_device_id: String,
}

// ---------------------------------------------------------------------------
// A session and what it shows
// ---------------------------------------------------------------------------

/// One open session of a device. A reconnect opens a new one, with a new id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceSession {
    /// Names the session in every `cx.md().device_*` call.
    pub id: String,
    /// Macro Deck's own id for the device.
    pub device_id: String,
    /// The id the plugin registered the device under.
    pub provider_device_id: String,
    /// The format Macro Deck renders this session's key pictures in, fixed for the
    /// session. `None`: the layout asks for none (or the host cannot honour its format),
    /// and the provider draws the [surface](DeviceProvider::surface_changed) itself.
    pub key_images: Option<KeyImageFormat>,
}

/// Everything a device shows right now (`DeviceSurface`): a complete snapshot.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[non_exhaustive]
pub struct DeviceSurface {
    /// From 1 with the first surface of a session, increasing within that session only.
    /// 0 is the empty surface a session has before the host sent one.
    pub revision: i64,
    pub profile: Option<SurfaceProfile>,
    pub folder: Option<SurfaceFolder>,
    pub layout: SurfaceLayout,
    /// Every widget of the folder, and pinned ones that reach it, each once.
    pub widgets: Vec<SurfaceWidget>,
}

impl DeviceSurface {
    /// The widget that covers the cell at `row`, `column` (from 0 at the top left).
    pub fn widget_at(&self, row: u32, column: u32) -> Option<&SurfaceWidget> {
        let (row, column) = (i64::from(row), i64::from(column));
        self.widgets.iter().find(|w| {
            (w.position_x..w.position_x + w.width.max(1)).contains(&column)
                && (w.position_y..w.position_y + w.height.max(1)).contains(&row)
        })
    }

    pub fn widget(&self, id: &str) -> Option<&SurfaceWidget> {
        self.widgets.iter().find(|w| w.id == id)
    }
}

/// `DeviceSurfaceProfile`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct SurfaceProfile {
    pub id: String,
    pub name: String,
}

/// `DeviceSurfaceFolder`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[non_exhaustive]
pub struct SurfaceFolder {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub is_root: bool,
}

/// `DeviceSurfaceLayout`: the folder's grid, already resolved. It is the profile's, not
/// the hardware's: a profile larger than the device arrives whole.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[non_exhaustive]
pub struct SurfaceLayout {
    pub rows: i64,
    pub columns: i64,
    pub widget_spacing: i64,
    pub widget_border_radius: i64,
    /// As the user stored it: `#rrggbb`, another CSS colour, or `transparent`.
    pub background_color: Option<String>,
    /// The device's declared layout reference, unchanged.
    pub layout_reference: Option<String>,
}

/// `DeviceSurfaceWidget`: one widget and where it sits, in cells.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[non_exhaustive]
pub struct SurfaceWidget {
    /// What an interaction names.
    pub id: String,
    #[serde(rename = "type")]
    pub widget_type: String,
    /// The column of its left edge.
    pub position_x: i64,
    /// The row of its top edge.
    pub position_y: i64,
    pub width: i64,
    pub height: i64,
    pub is_pinned: bool,
    pub state_id: Option<String>,
    pub state_label: Option<String>,
    pub appearance: Option<SurfaceAppearance>,
    /// The [`InteractionKind`] names the widget reacts to. Empty: a press there does nothing.
    pub supported_interactions: Vec<String>,
}

impl SurfaceWidget {
    pub fn supports(&self, kind: InteractionKind) -> bool {
        self.supported_interactions.iter().any(|k| k == kind.name())
    }

    /// Whether a plugin or integration serves this tile (a widget type of its own, named
    /// `provider::type`): its UI tree may claim a press it does not advertise.
    pub fn is_served(&self) -> bool {
        self.widget_type.contains("::")
    }
}

/// `DeviceSurfaceAppearance`: how a widget looks, with labels resolved and localized.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[non_exhaustive]
pub struct SurfaceAppearance {
    pub label: Option<String>,
    pub label_color: Option<String>,
    /// `None` for a transparent widget: draw the folder's background.
    pub background_color: Option<String>,
    /// Fetch it with `cx.md().device_icon(..)`; cache by this and `icon_version`.
    pub icon_id: Option<String>,
    /// Changes when the icon's bytes do.
    pub icon_version: Option<String>,
    /// The icon comes from an action, has no `icon_id`, and is fetched with
    /// `cx.md().device_widget_icon(..)`.
    pub has_provider_icon: bool,
    pub icon_fit: Option<String>,
    pub icon_zoom: Option<f64>,
    pub icon_offset_x: Option<f64>,
    pub icon_offset_y: Option<f64>,
    pub font_size: Option<i64>,
    /// `left`, `center` or `right`.
    pub text_align: Option<String>,
    /// `top`, `center` or `bottom`.
    pub label_position: Option<String>,
    /// The label's position as a percentage of the content box, once the widget stores one.
    pub label_x: Option<f64>,
    pub label_y: Option<f64>,
    /// Further labels of an Action Button, in drawing order.
    pub extra_labels: Vec<SurfaceLabel>,
    pub extra: BTreeMap<String, String>,
}

/// `DeviceSurfaceLabel`: one extra label, positioned in percent of the content box.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[non_exhaustive]
pub struct SurfaceLabel {
    pub text: Option<String>,
    pub color: Option<String>,
    pub font_size: Option<f64>,
    pub x: f64,
    pub y: f64,
}

impl Default for SurfaceLabel {
    fn default() -> Self {
        Self {
            text: None,
            color: None,
            font_size: None,
            x: 50.0,
            y: 50.0,
        }
    }
}

/// The finished picture of one key (`DeviceKeyImage`), in the session's
/// [format](DeviceSession::key_images) and the layout's key size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyImage {
    /// From 0 at the top, over the hardware grid.
    pub row: u32,
    /// From 0 at the left.
    pub column: u32,
    /// Per cell, increasing with every change.
    pub revision: i64,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

/// An icon fetched for a surface (`DeviceIconImage`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceIcon {
    pub content_type: String,
    /// Pass it as `known_etag` next time to skip an unchanged transfer.
    pub etag: String,
    /// Empty when `not_modified`.
    pub bytes: Vec<u8>,
    /// The `known_etag` still matches; keep what is cached.
    pub not_modified: bool,
}

// ---------------------------------------------------------------------------
// Interactions
// ---------------------------------------------------------------------------

/// What the hardware reported (`DeviceInteractionKind`). Only the four presses run
/// something today; the host answers the others [`NotSupported`](InteractionResult::NotSupported).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum InteractionKind {
    /// A key went down. With [`Release`](Self::Release) the host tells short from long
    /// presses (600 ms) and recognises double taps.
    Press,
    Release,
    /// A whole short press, from hardware that tells them apart itself.
    ShortPress,
    LongPress,
    EncoderTurn,
    EncoderPress,
    EncoderRelease,
    TouchStart,
    TouchMove,
    TouchEnd,
    Analog,
}

impl InteractionKind {
    /// The name a widget's `supported_interactions` lists it under.
    pub fn name(self) -> &'static str {
        match self {
            Self::Press => "Press",
            Self::Release => "Release",
            Self::ShortPress => "ShortPress",
            Self::LongPress => "LongPress",
            Self::EncoderTurn => "EncoderTurn",
            Self::EncoderPress => "EncoderPress",
            Self::EncoderRelease => "EncoderRelease",
            Self::TouchStart => "TouchStart",
            Self::TouchMove => "TouchMove",
            Self::TouchEnd => "TouchEnd",
            Self::Analog => "Analog",
        }
    }
}

/// One interaction to report with `cx.md().device_interaction(..)`.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceInteraction {
    pub(crate) kind: InteractionKind,
    pub(crate) widget_id: Option<String>,
    pub(crate) control_index: Option<u32>,
    pub(crate) value: Option<f64>,
    pub(crate) surface_revision: Option<i64>,
    pub(crate) data: BTreeMap<String, String>,
}

impl DeviceInteraction {
    pub fn new(kind: InteractionKind) -> Self {
        Self {
            kind,
            widget_id: None,
            control_index: None,
            value: None,
            surface_revision: None,
            data: BTreeMap::new(),
        }
    }

    /// A key over `widget_id` went down.
    pub fn press(widget_id: impl Into<String>) -> Self {
        Self::new(InteractionKind::Press).widget(widget_id)
    }

    /// The key over `widget_id` came up.
    pub fn release(widget_id: impl Into<String>) -> Self {
        Self::new(InteractionKind::Release).widget(widget_id)
    }

    /// The widget the interaction is for; its id must come from the session's current surface.
    pub fn widget(mut self, widget_id: impl Into<String>) -> Self {
        self.widget_id = Some(widget_id.into());
        self
    }

    /// Which control of its kind (the second dial: 1).
    pub fn control(mut self, index: u32) -> Self {
        self.control_index = Some(index);
        self
    }

    /// The control's value (an encoder's ticks, an analog level).
    pub fn value(mut self, value: f64) -> Self {
        self.value = Some(value);
        self
    }

    /// The revision of the surface the interaction was made on, so the host can discard
    /// one aimed at a surface that has since been replaced.
    pub fn on_revision(mut self, revision: i64) -> Self {
        self.surface_revision = Some(revision);
        self
    }

    pub fn data(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.data.insert(key.into(), value.into());
        self
    }
}

/// The host's answer to an interaction. A refusal is normal: nothing ran, the session
/// stays open and the next press works.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InteractionResult {
    /// The host took it. For a short or long press on a tile a plugin serves it can mean
    /// queued rather than run.
    Accepted,
    /// A kind with no widget model yet. Nothing ran.
    NotSupported,
    /// Nothing ran; the code is one of [`reasons`].
    Rejected(String),
}

/// The codes an interaction is rejected under (`DeviceSessionReasons`).
pub mod reasons {
    /// The widget is not on the device's current surface: the press raced a new surface.
    pub const WIDGET_NOT_ON_SURFACE: &str = "DEVICE_WIDGET_NOT_ON_SURFACE";
    /// The host is locked and runs nothing until it is unlocked.
    pub const HOST_LOCKED: &str = "HOST_LOCKED";
    /// The host no longer holds the session; it is about to be closed.
    pub const SESSION_NOT_FOUND: &str = "DEVICE_SESSION_NOT_FOUND";
    /// The widget was edited or deleted between the surface and the press.
    pub const TRIGGER_FAILED: &str = "DEVICE_TRIGGER_FAILED";
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_surface_from_the_host() {
        let surface: DeviceSurface = serde_json::from_value(json!({
            "revision": 4,
            "profile": { "id": "p", "name": "Deck" },
            "folder": { "id": "f", "name": "Root", "parentId": null, "isRoot": true },
            "layout": { "rows": 3, "columns": 5, "backgroundColor": "transparent", "layoutReference": "x::mk2" },
            "widgets": [
                { "id": "w1", "type": "action-button", "positionX": 1, "positionY": 0, "width": 2, "height": 1,
                  "supportedInteractions": ["Press", "Release"],
                  "appearance": { "label": "Hi", "iconId": "i1", "extraLabels": [{ "text": "x" }], "somethingNew": 1 } },
                { "id": "w2", "type": "clock", "positionX": 0, "positionY": 2, "width": 1, "height": 1, "appearance": null },
            ],
            "futureField": true,
        }))
        .unwrap();
        assert_eq!(surface.revision, 4);
        assert!(surface.folder.as_ref().is_some_and(|f| f.is_root));
        assert_eq!(surface.layout.columns, 5);

        assert_eq!(surface.widget_at(0, 1).map(|w| w.id.as_str()), Some("w1"));
        assert_eq!(surface.widget_at(0, 2).map(|w| w.id.as_str()), Some("w1"));
        assert!(surface.widget_at(0, 3).is_none());
        assert!(surface.widget_at(1, 1).is_none());
        assert_eq!(surface.widget_at(2, 0).map(|w| w.id.as_str()), Some("w2"));

        let w1 = surface.widget("w1").unwrap();
        assert!(w1.supports(InteractionKind::Press) && !w1.supports(InteractionKind::LongPress));
        let appearance = w1.appearance.as_ref().unwrap();
        assert_eq!(appearance.label.as_deref(), Some("Hi"));
        assert_eq!(
            appearance.extra_labels[0].x, 50.0,
            "an unplaced label is centered"
        );
        assert!(surface.widget("w2").unwrap().appearance.is_none());

        // What a session holds before the first push.
        assert_eq!(DeviceSurface::default().revision, 0);
    }
}
