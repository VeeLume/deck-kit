// capability/layouts/mod.rs — layouts: what a device's surface is (the `layout-provider` kind).
//!
//! A [`Layout`] describes hardware, never what is on it: its regions, the grid's geometry
//! and what it can draw. Macro Deck holds a profile whose device uses the layout to that
//! grid, and renders [key images](KeyImageFormat) in the size and encoding the grid asks for.
//!
//! Layouts are per model, not per device. Give the ones known at start to
//! [`Plugin::add_layout`](crate::Plugin::add_layout); the runtime registers them with every
//! session and a device names one with [`Device::layout`](crate::Device::layout).

pub(crate) mod catalog;
mod client;
pub(crate) mod ops;
pub(crate) mod registry;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A layout: the regions of one hardware model.
///
/// `id` is the layout's local id and what devices keep referring to: stable across
/// restarts, a model name (`"mk2"`), never a serial. Macro Deck qualifies it with the
/// plugin's id.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Layout {
    id: String,
    name: String,
    regions: Vec<LayoutRegion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    capabilities: Option<LayoutCapabilities>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    metadata: BTreeMap<String, String>,
}

/// `LayoutCapabilitiesDto`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct LayoutCapabilities {
    visuals: LayoutVisuals,
}

impl Layout {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            regions: Vec::new(),
            capabilities: None,
            metadata: BTreeMap::new(),
        }
    }

    /// The layout's local id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Add the key grid, as the region `keys`. Macro Deck renders a deck onto a layout's
    /// grid only when it has exactly one.
    pub fn grid(self, grid: LayoutGrid) -> Self {
        self.region(LayoutRegion::grid("keys", grid))
    }

    /// Add a region. A region whose id is empty or repeats an earlier one is dropped.
    pub fn region(mut self, region: LayoutRegion) -> Self {
        if region.id.is_empty() || self.regions.iter().any(|r| r.id == region.id) {
            tracing::warn!(layout = %self.id, region = %region.id, "region id empty or repeated; dropped");
            return self;
        }
        self.regions.push(region);
        self
    }

    /// What the surface can draw. Without this Macro Deck assumes nothing is ruled out;
    /// with it, every flag left unset reads as "cannot".
    pub fn visuals(mut self, visuals: LayoutVisuals) -> Self {
        self.capabilities = Some(LayoutCapabilities { visuals });
        self
    }

    /// A value of the plugin's own, opaque to Macro Deck.
    pub fn metadata(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.metadata.insert(key.into(), value.into());
        self
    }

    /// Whether the layout asks Macro Deck for key images.
    pub(crate) fn wants_key_images(&self) -> bool {
        self.primary_grid().is_some_and(|g| g.key_images.is_some())
    }

    /// The grid Macro Deck renders a deck onto: the layout's only grid region.
    pub fn primary_grid(&self) -> Option<&LayoutGrid> {
        let mut grids = self.regions.iter().filter_map(|r| r.grid.as_ref());
        match (grids.next(), grids.next()) {
            (Some(grid), None) => Some(grid),
            _ => None,
        }
    }
}

/// One region of a layout: the key grid, or a number of controls of a kind.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutRegion {
    id: String,
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    grid: Option<LayoutGrid>,
    count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    visuals: Option<LayoutVisuals>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    extra: BTreeMap<String, String>,
}

impl LayoutRegion {
    /// A grid of keys. The only kind that carries geometry.
    pub fn grid(id: impl Into<String>, grid: LayoutGrid) -> Self {
        let mut region = Self::of_kind(id, "grid", 0);
        region.grid = Some(grid);
        region
    }

    /// `count` rotary encoders (dials).
    pub fn encoders(id: impl Into<String>, count: u32) -> Self {
        Self::of_kind(id, "encoder", count)
    }

    /// `count` touch strips.
    pub fn touch_strips(id: impl Into<String>, count: u32) -> Self {
        Self::of_kind(id, "touch-strip", count)
    }

    /// `count` buttons outside the grid.
    pub fn buttons(id: impl Into<String>, count: u32) -> Self {
        Self::of_kind(id, "button", count)
    }

    /// `count` pedals.
    pub fn pedals(id: impl Into<String>, count: u32) -> Self {
        Self::of_kind(id, "pedal", count)
    }

    /// A region of a kind this crate has no name for. The kind is an open string: a host
    /// that does not know it keeps the region as it is.
    pub fn of_kind(id: impl Into<String>, kind: impl Into<String>, count: u32) -> Self {
        Self {
            id: id.into(),
            kind: kind.into(),
            name: None,
            grid: None,
            count,
            visuals: None,
            extra: BTreeMap::new(),
        }
    }

    /// The name shown for the region.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// What this region can draw, where it differs from the layout's.
    pub fn visuals(mut self, visuals: LayoutVisuals) -> Self {
        self.visuals = Some(visuals);
        self
    }

    /// A hardware-specific fact, opaque to Macro Deck.
    pub fn extra(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.extra.insert(key.into(), value.into());
        self
    }
}

/// The geometry of a key grid.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutGrid {
    rows: u32,
    columns: u32,
    is_configurable: bool,
    min_rows: u32,
    max_rows: u32,
    min_columns: u32,
    max_columns: u32,
    supports_runtime_resize: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_widget_columns: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_widget_rows: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    key_size: Option<KeySize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    key_images: Option<KeyImageFormat>,
}

/// `LayoutKeySizeDto`: one key, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct KeySize {
    width: u32,
    height: u32,
}

impl LayoutGrid {
    /// A fixed grid of `rows` by `columns`: a profile for the device is held to exactly that.
    pub fn new(rows: u32, columns: u32) -> Self {
        Self {
            rows,
            columns,
            is_configurable: false,
            min_rows: 1,
            max_rows: 1,
            min_columns: 1,
            max_columns: 1,
            supports_runtime_resize: false,
            max_widget_columns: None,
            max_widget_rows: None,
            key_size: None,
            key_images: None,
        }
    }

    pub fn rows(&self) -> u32 {
        self.rows
    }

    pub fn columns(&self) -> u32 {
        self.columns
    }

    /// The pixel size of one key, where the hardware has a fixed one. Key images need it:
    /// it is the size of every delivered picture.
    pub fn key_size(mut self, width: u32, height: u32) -> Self {
        self.key_size = Some(KeySize { width, height });
        self
    }

    /// Ask Macro Deck to render a finished picture for every key of this grid, in this
    /// format, at [`key_size`](Self::key_size). Without it the device gets surfaces only.
    pub fn key_images(mut self, format: KeyImageFormat) -> Self {
        self.key_images = Some(format);
        self
    }

    /// The largest widget, in keys, on a profile this layout's device uses. Hardware made
    /// of separate key displays cannot draw one widget across the gaps: `(1, 1)`.
    pub fn max_widget_size(mut self, columns: u32, rows: u32) -> Self {
        self.max_widget_columns = Some(columns);
        self.max_widget_rows = Some(rows);
        self
    }

    /// The user may pick another size within these bounds.
    pub fn configurable(
        mut self,
        rows: std::ops::RangeInclusive<u32>,
        columns: std::ops::RangeInclusive<u32>,
    ) -> Self {
        self.is_configurable = true;
        (self.min_rows, self.max_rows) = (*rows.start(), *rows.end());
        (self.min_columns, self.max_columns) = (*columns.start(), *columns.end());
        self
    }

    /// A resize applies while the device is connected.
    pub fn runtime_resize(mut self) -> Self {
        self.supports_runtime_resize = true;
        self
    }
}

/// How Macro Deck encodes the picture of one key (`LayoutKeyImageFormat`).
///
/// The key is mirrored left to right first when [`mirrored`](Self::mirrored), then rotated
/// clockwise; the delivered picture always has the grid's key size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyImageFormat {
    pub encoding: KeyImageEncoding,
    /// Clockwise, in degrees: 0, 90, 180 or 270.
    #[serde(default)]
    pub rotation: u32,
    #[serde(default)]
    pub mirror_horizontal: bool,
    /// A fixed corner radius in pixels of one picture, replacing the profile's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corner_radius: Option<u32>,
}

impl KeyImageFormat {
    pub fn new(encoding: KeyImageEncoding) -> Self {
        Self {
            encoding,
            rotation: 0,
            mirror_horizontal: false,
            corner_radius: None,
        }
    }

    /// Baseline JPEG, quality 90.
    pub fn jpeg() -> Self {
        Self::new(KeyImageEncoding::Jpeg)
    }

    /// 24-bit BMP, rows bottom-up.
    pub fn bmp() -> Self {
        Self::new(KeyImageEncoding::Bmp)
    }

    pub fn png() -> Self {
        Self::new(KeyImageEncoding::Png)
    }

    /// 8-bit RGBA, top row first, no padding, always opaque.
    pub fn rgba() -> Self {
        Self::new(KeyImageEncoding::Rgba)
    }

    /// Rotate clockwise by 0, 90, 180 or 270 degrees.
    pub fn rotated(mut self, degrees: u32) -> Self {
        self.rotation = degrees;
        self
    }

    /// Mirror left to right, before the rotation.
    pub fn mirrored(mut self) -> Self {
        self.mirror_horizontal = true;
        self
    }

    /// Round every key by this many pixels, whatever the profile says. 0 draws square keys.
    pub fn corner_radius(mut self, pixels: u32) -> Self {
        self.corner_radius = Some(pixels);
        self
    }
}

/// `KeyImageEncodings`. The content type of a delivered picture follows from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyImageEncoding {
    /// `application/x-macrodeck-rgba`
    Rgba,
    /// `image/png`
    Png,
    /// `image/jpeg`
    Jpeg,
    /// `image/bmp`
    Bmp,
    /// An encoding this version does not know.
    #[serde(other)]
    Unknown,
}

/// What a surface can draw (`LayoutVisualCapabilities`). Every flag starts unset.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutVisuals {
    static_icons: bool,
    animated_icons: bool,
    borders: bool,
    background_colors: bool,
    text_labels: bool,
    transparency: bool,
    widget_spacing: bool,
    corner_radius: bool,
    custom_folder_views: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    screen_savers: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_updates_per_second: Option<u32>,
}

impl LayoutVisuals {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn static_icons(mut self) -> Self {
        self.static_icons = true;
        self
    }

    /// Animated pictures play on a key (up to 10 changes a second).
    pub fn animated_icons(mut self) -> Self {
        self.animated_icons = true;
        self
    }

    pub fn borders(mut self) -> Self {
        self.borders = true;
        self
    }

    pub fn background_colors(mut self) -> Self {
        self.background_colors = true;
        self
    }

    pub fn text_labels(mut self) -> Self {
        self.text_labels = true;
        self
    }

    pub fn transparency(mut self) -> Self {
        self.transparency = true;
        self
    }

    /// The profile's widget spacing means something on this surface.
    pub fn widget_spacing(mut self) -> Self {
        self.widget_spacing = true;
        self
    }

    /// The profile's corner radius means something on this surface.
    pub fn corner_radius(mut self) -> Self {
        self.corner_radius = true;
        self
    }

    /// The surface can show a folder view. Leave unset on a grid with key images.
    pub fn custom_folder_views(mut self) -> Self {
        self.custom_folder_views = true;
        self
    }

    /// Whether the device takes part in screensavers; `false` for hardware made of
    /// separate key displays. Unset keeps Macro Deck's default.
    pub fn screen_savers(mut self, takes_part: bool) -> Self {
        self.screen_savers = Some(takes_part);
        self
    }

    /// Caps how often Macro Deck sends key images (30 a second when unset).
    pub fn max_updates_per_second(mut self, rate: u32) -> Self {
        self.max_updates_per_second = Some(rate);
        self
    }
}

/// What Macro Deck assigned a registered layout.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutRegistration {
    /// The qualified id (`plugin.id::layout`) a device's layout reference carries.
    pub layout_id: String,
    /// The plugin that owns the layout.
    #[serde(default)]
    pub provider_id: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md_protocol::wire::to_data;
    use serde_json::json;

    #[test]
    fn a_stream_deck_layout_on_the_wire() {
        let layout = Layout::new("mk2", "Stream Deck MK.2")
            .grid(
                LayoutGrid::new(3, 5)
                    .key_size(72, 72)
                    .max_widget_size(1, 1)
                    .key_images(KeyImageFormat::jpeg().rotated(180).mirrored()),
            )
            .region(LayoutRegion::encoders("dials", 4).name("Dials"))
            .region(LayoutRegion::encoders("dials", 2))
            .visuals(
                LayoutVisuals::new()
                    .static_icons()
                    .borders()
                    .screen_savers(false),
            );
        assert_eq!(
            layout.primary_grid().map(|g| (g.rows(), g.columns())),
            Some((3, 5))
        );

        let w = to_data(&layout);
        assert_eq!(w["id"], "mk2");
        assert_eq!(
            w["regions"].as_array().unwrap().len(),
            2,
            "the repeat is dropped"
        );
        assert_eq!(
            w["regions"][0],
            json!({
                "id": "keys", "kind": "grid", "count": 0,
                "grid": {
                    "rows": 3, "columns": 5, "isConfigurable": false,
                    "minRows": 1, "maxRows": 1, "minColumns": 1, "maxColumns": 1,
                    "supportsRuntimeResize": false, "maxWidgetColumns": 1, "maxWidgetRows": 1,
                    "keySize": { "width": 72, "height": 72 },
                    "keyImages": { "encoding": "jpeg", "rotation": 180, "mirrorHorizontal": true },
                },
            })
        );
        assert_eq!(
            w["regions"][1],
            json!({ "id": "dials", "kind": "encoder", "name": "Dials", "count": 4 })
        );
        let visuals = &w["capabilities"]["visuals"];
        assert_eq!(
            (&visuals["staticIcons"], &visuals["textLabels"]),
            (&json!(true), &json!(false))
        );
        assert_eq!(visuals["screenSavers"], false);
        assert!(visuals.get("maxUpdatesPerSecond").is_none());
        assert!(w.get("metadata").is_none());

        let two_grids = Layout::new("x", "X")
            .grid(LayoutGrid::new(1, 1))
            .region(LayoutRegion::grid("more", LayoutGrid::new(1, 2)));
        assert!(
            two_grids.primary_grid().is_none(),
            "Macro Deck does not guess"
        );
    }

    #[test]
    fn a_key_image_format_from_the_host() {
        let f: KeyImageFormat =
            serde_json::from_value(json!({ "encoding": "bmp", "rotation": 90 })).unwrap();
        assert_eq!(f, KeyImageFormat::bmp().rotated(90));
        let f: KeyImageFormat =
            serde_json::from_value(json!({ "encoding": "avif", "cornerRadius": 4 })).unwrap();
        assert_eq!(
            (f.encoding, f.corner_radius),
            (KeyImageEncoding::Unknown, Some(4))
        );
    }
}
