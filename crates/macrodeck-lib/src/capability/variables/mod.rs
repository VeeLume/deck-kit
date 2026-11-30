// capability/variables/mod.rs — variables a plugin supplies (the `variables` capability kind).
//!
//! A [`VariableProvider`] lists [`VariableDefinition`]s and answers reads (and, for a
//! variable declared writable, writes). The user then has `{{ vars.<name> }}` in labels,
//! conditions and templates. The host **polls**: it calls `read` for each variable at the
//! variable's refresh interval (or its own default), so a provider answers from state it
//! already holds, as action `state` does. To have the host read sooner, call
//! `cx.md().refresh_variables(..)`; when the set of variables itself changed, call
//! `cx.md().variables_changed()`.
//!
//! ```
//! use macrodeck_lib::prelude::*;
//!
//! struct Player;
//!
//! impl VariableProvider for Player {
//!     fn variables(&self, _cx: &Context) -> Vec<VariableDefinition> {
//!         vec![
//!             VariableDefinition::new("track", "music_track", VariableType::Text),
//!             VariableDefinition::new("volume", "music_volume", VariableType::Numeric)
//!                 .unit("%")
//!                 .semantic_kind(semantic_kind::PERCENTAGE)
//!                 .writable(),
//!         ]
//!     }
//!
//!     fn read(&self, _cx: &Context, id: &str) -> VariableReading {
//!         match id {
//!             "track" => VariableReading::of("Intro"),
//!             "volume" => VariableReading::of(40).range(0.0, 100.0, 1.0),
//!             _ => VariableReading::unavailable(),
//!         }
//!     }
//!
//!     fn write(&self, _cx: &Context, id: &str, value: VariableValue) -> WriteResult {
//!         match (id, value.as_f64()) {
//!             ("volume", Some(_v)) => WriteResult::Applied,
//!             _ => WriteResult::InvalidValue("Expected a number".into()),
//!         }
//!     }
//! }
//! ```

pub(crate) mod client;
pub(crate) mod ops;
pub(crate) mod registry;

use deck_core::Context;
use serde::Serialize;
use std::collections::BTreeMap;
use std::time::Duration;

use crate::capability::variables::ops::{DefinitionDto, Materialization, WriteDto};

/// Supplies variables to Macro Deck. Register with `Plugin::add_variables`; several
/// providers may be registered, and their variables are offered together.
///
/// Every method runs on a worker thread and may be called often (the host polls), so it
/// answers from state the plugin already holds and never does I/O.
pub trait VariableProvider: Send + Sync + 'static {
    /// The variables this provider supplies now.
    fn variables(&self, cx: &Context) -> Vec<VariableDefinition>;

    /// The variables to offer before the plugin is configured, and the ones declared to
    /// the host when a session opens. Defaults to [`variables`](Self::variables).
    fn declared_variables(&self, cx: &Context) -> Vec<VariableDefinition> {
        self.variables(cx)
    }

    /// Whether the set of variables changes with configuration (call
    /// `cx.md().variables_changed()` after it did).
    fn depends_on_configuration(&self) -> bool {
        false
    }

    /// The current value of the variable `id`. Return
    /// [`VariableReading::unavailable`] for "no value right now" (not connected, not
    /// configured), rather than an empty text or zero.
    fn read(&self, cx: &Context, id: &str) -> VariableReading;

    /// Apply `value` to the variable `id`. Only called for a variable declared
    /// [`writable`](VariableDefinition::writable); every other write is refused before it
    /// gets here. `Applied` means it was applied: the host does not echo the value, the
    /// next `read` is the truth (so clamping needs no extra work).
    fn write(&self, _cx: &Context, _id: &str, _value: VariableValue) -> WriteResult {
        WriteResult::Failed("This variable cannot be written.".into())
    }
}

/// A variable's type. A `Color` value is text, `#rrggbb` or `#rrggbbaa`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VariableType {
    Text,
    Numeric,
    Boolean,
    Color,
}

/// How the host formats a number (an open vocabulary: an unknown kind renders as a plain
/// number with its unit). Use with [`VariableDefinition::semantic_kind`].
pub mod semantic_kind {
    /// Seconds, rendered `03:07`.
    pub const DURATION: &str = "duration";
    /// Rendered `12.5 %`.
    pub const PERCENTAGE: &str = "percentage";
    /// A value in bytes, rendered `1.5 KB`.
    pub const BYTES: &str = "bytes";
    /// Bytes per second, rendered `3.5 MB/s`.
    pub const BYTES_PER_SECOND: &str = "bytesPerSecond";
    /// No formatting beyond the unit.
    pub const NONE: &str = "none";
}

/// One variable. `id` is what [`VariableProvider::read`] receives and what saved profiles
/// keep: stable once shipped, lowercase kebab-case. `name` is what the user types in
/// templates: `^[a-z][a-z0-9_]*$`, prefixed with the plugin so it does not collide with
/// another one's.
#[derive(Debug, Clone)]
pub struct VariableDefinition {
    id: String,
    name: String,
    ty: VariableType,
    display_name: Option<String>,
    description: Option<String>,
    icon: Option<String>,
    unit: Option<String>,
    semantic_kind: Option<String>,
    decimal_places: Option<u32>,
    refresh_interval: Option<Duration>,
    attributes: BTreeMap<String, String>,
    write: Option<bool>,
    shareable: bool,
    configuration: Option<(String, String)>,
}

impl VariableDefinition {
    pub fn new(id: impl Into<String>, name: impl Into<String>, ty: VariableType) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            ty,
            display_name: None,
            description: None,
            icon: None,
            unit: None,
            semantic_kind: None,
            decimal_places: None,
            refresh_interval: None,
            attributes: BTreeMap::new(),
            write: None,
            shareable: true,
            configuration: None,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn ty(&self) -> VariableType {
        self.ty
    }

    /// Whether the host may write it (see [`writable`](Self::writable)).
    pub fn is_writable(&self) -> bool {
        self.write.is_some()
    }

    /// Text shown in the variable picker (defaults to the name).
    pub fn display_name(mut self, text: impl Into<String>) -> Self {
        self.display_name = Some(text.into());
        self
    }

    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Symbol shown next to the value (`°C`, `%`, `GB`), readable as `vars.x.unit`.
    pub fn unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    /// How the host formats a number, one of [`semantic_kind`] or any other string.
    pub fn semantic_kind(mut self, kind: impl Into<String>) -> Self {
        self.semantic_kind = Some(kind.into());
        self
    }

    /// Digits shown for a numeric value.
    pub fn decimal_places(mut self, places: u32) -> Self {
        self.decimal_places = Some(places);
        self
    }

    /// How often the host reads it (the host's default when not set).
    pub fn refresh_every(mut self, interval: Duration) -> Self {
        self.refresh_interval = Some(interval);
        self
    }

    /// A free-form attribute, readable as `vars.x.<key>`; the host does not interpret it.
    pub fn attribute(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.attributes.insert(key.into(), value.into());
        self
    }

    /// Accept writes (a bound Slider widget writes through [`VariableProvider::write`]).
    /// Declare it only on a variable whose writes you apply.
    pub fn writable(mut self) -> Self {
        self.write.get_or_insert(false);
        self
    }

    /// Writable, and a continuous control sends the value once on release instead of
    /// during the drag (seeking a track).
    pub fn commit_on_release(mut self) -> Self {
        self.write = Some(true);
        self
    }

    /// Keep the variable on this Macro Deck: the user cannot share it with other ones.
    pub fn not_shareable(mut self) -> Self {
        self.shareable = false;
        self
    }

    /// Group the variable under one configured instance (two connections of one service).
    pub fn configuration(mut self, key: impl Into<String>, name: impl Into<String>) -> Self {
        self.configuration = Some((key.into(), name.into()));
        self
    }

    pub(crate) fn to_dto(&self) -> DefinitionDto {
        let (configuration_key, configuration_name) = self.configuration.clone().unzip();
        DefinitionDto {
            id: self.id.clone(),
            name: self.name.clone(),
            ty: self.ty,
            materialization: Materialization::Eager,
            display_name: self.display_name.clone(),
            description: self.description.clone(),
            icon: self.icon.clone(),
            unit: self.unit.clone(),
            semantic_kind: self.semantic_kind.clone(),
            decimal_places: self.decimal_places,
            refresh_interval_seconds: self.refresh_interval.map(|d| d.as_secs_f64()),
            write: self
                .write
                .map(|commit_on_release| WriteDto { commit_on_release }),
            attributes: self.attributes.clone(),
            is_shareable: (!self.shareable).then_some(false),
            configuration_key,
            configuration_name,
        }
    }
}

/// A variable's value: text (also a colour), a number or a boolean.
#[derive(Debug, Clone, PartialEq)]
pub enum VariableValue {
    Text(String),
    Number(f64),
    Boolean(bool),
    /// No value right now; also what an unreadable value written by the host becomes.
    Unavailable,
}

impl VariableValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Boolean(b) => Some(*b),
            _ => None,
        }
    }
}

impl From<&str> for VariableValue {
    fn from(v: &str) -> Self {
        Self::Text(v.into())
    }
}

impl From<String> for VariableValue {
    fn from(v: String) -> Self {
        Self::Text(v)
    }
}

impl From<bool> for VariableValue {
    fn from(v: bool) -> Self {
        Self::Boolean(v)
    }
}

macro_rules! number_from {
    ($($t:ty),*) => {$(
        impl From<$t> for VariableValue {
            fn from(v: $t) -> Self {
                Self::Number(v as f64)
            }
        }
    )*};
}
number_from!(f64, f32, i64, i32, i16, i8, u64, u32, u16, u8, usize, isize);

impl<T: Into<VariableValue>> From<Option<T>> for VariableValue {
    fn from(v: Option<T>) -> Self {
        v.map_or(Self::Unavailable, Into::into)
    }
}

/// One read: the value plus the bounds that apply to it right now (a bound Slider's range;
/// a seek bar's maximum changes with the track, so bounds travel with the reading).
#[derive(Debug, Clone, PartialEq)]
pub struct VariableReading {
    pub value: VariableValue,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
}

impl VariableReading {
    pub fn of(value: impl Into<VariableValue>) -> Self {
        Self {
            value: value.into(),
            min: None,
            max: None,
            step: None,
        }
    }

    /// "No value right now".
    pub fn unavailable() -> Self {
        Self::of(VariableValue::Unavailable)
    }

    /// Range and step for a bound Slider. A user may give the slider its own step, so a
    /// write can be off this grid, but it is always within `min` and `max`.
    pub fn range(mut self, min: f64, max: f64, step: f64) -> Self {
        self.min = Some(min);
        self.max = Some(max);
        self.step = Some(step);
        self
    }
}

/// The outcome of [`VariableProvider::write`]. A refused write is an outcome, not a
/// failed operation. A message (may be empty) is shown to the user.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum WriteResult {
    Applied,
    /// Writable, just not right now (disconnected).
    Unavailable(String),
    /// The value is not one this variable accepts.
    InvalidValue(String),
    Failed(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::md_protocol::wire::to_data;
    use serde_json::json;

    #[test]
    fn definition_wire_shape() {
        let d = VariableDefinition::new("volume", "music_volume", VariableType::Numeric)
            .unit("%")
            .semantic_kind(semantic_kind::PERCENTAGE)
            .refresh_every(Duration::from_millis(1500))
            .writable()
            .not_shareable();
        let w = to_data(&d.to_dto());
        assert_eq!(w["id"], "volume");
        assert_eq!(w["name"], "music_volume");
        assert_eq!(w["type"], "Numeric");
        assert_eq!(w["materialization"], "eager");
        assert_eq!(w["refreshIntervalSeconds"], 1.5);
        assert_eq!(w["write"], json!({ "commitOnRelease": false }));
        assert_eq!(w["isShareable"], false);
        assert!(w.get("displayName").is_none());

        let plain = VariableDefinition::new("track", "music_track", VariableType::Text)
            .configuration("home", "Home");
        let plain = to_data(&plain.to_dto());
        assert!(plain.get("write").is_none());
        assert!(plain.get("isShareable").is_none());
        assert!(plain.get("attributes").is_none());
        assert_eq!(
            (&plain["configurationKey"], &plain["configurationName"]),
            (&json!("home"), &json!("Home"))
        );
        let seek = VariableDefinition::new("seek", "s", VariableType::Numeric).commit_on_release();
        assert_eq!(to_data(&seek.to_dto())["write"]["commitOnRelease"], true);
    }

    #[test]
    fn values_from_rust_types() {
        assert_eq!(VariableValue::from(None::<i32>), VariableValue::Unavailable);
        assert_eq!(VariableValue::from(Some(2u8)), VariableValue::Number(2.0));
        assert_eq!(VariableValue::from("a"), VariableValue::Text("a".into()));
    }
}
