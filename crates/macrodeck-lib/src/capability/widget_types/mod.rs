// capability/widget_types/mod.rs — widget types: kinds of tile the user can put on a deck,
// drawn by the plugin.
//!
//! The `widget-type-provider` kind at local id `provider`. A [`WidgetType`] says what the
//! tile is called, what data a new one starts with and how that data is checked; the
//! runtime keeps the catalogue, registers it with every session (`widget-types/register`)
//! and answers the host's `describe` / `widget-types`. The tiles themselves are views of
//! the `ui` kind: the plugin's [`UiProvider`](crate::UiProvider) declares the `widget`
//! (and `preview`) surface and builds a view for each widget, one session per widget per
//! viewer.

pub(crate) mod catalog;
pub(crate) mod client;
mod config;
pub(crate) mod ops;
mod presses;
pub(crate) mod registry;

pub use config::WidgetConfig;
pub use presses::TilePresses;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// A kind of deck tile the plugin offers (`WidgetTypeDescriptorDto`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetType {
    pub(crate) id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    /// JSON text, as the protocol carries it.
    #[serde(skip_serializing_if = "Option::is_none")]
    default_data: Option<String>,
    /// JSON Schema text.
    #[serde(skip_serializing_if = "Option::is_none")]
    data_schema: Option<String>,
    has_configuration: bool,
    supports_flows: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    default_short_press_action: Option<DefaultAction>,
}

/// `WidgetDefaultActionDto`: one of the plugin's own actions, with text parameters.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct DefaultAction {
    action_id: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    parameters: BTreeMap<String, String>,
}

impl WidgetType {
    /// `id` is local to the plugin and what every placed widget stores (qualified by the
    /// host as `plugin.id::id`): stable lowercase kebab-case, never renamed or reused.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            description: None,
            default_data: None,
            data_schema: None,
            has_configuration: false,
            supports_flows: false,
            default_short_press_action: None,
        }
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// The stored data a new widget starts with (a JSON object; absent reads as `{}`).
    pub fn default_data(mut self, data: Value) -> Self {
        self.default_data = Some(data.to_string());
        self
    }

    /// The JSON Schema Macro Deck checks every save against.
    pub fn data_schema(mut self, schema: Value) -> Self {
        self.data_schema = Some(schema.to_string());
        self
    }

    /// Editing a widget opens the provider's `config` surface. Needs a
    /// [`data_schema`](Self::data_schema).
    pub fn configurable(mut self) -> Self {
        self.has_configuration = true;
        self
    }

    /// A press the tree does not claim runs the user's flows from the data's `flows` key.
    pub fn supports_flows(mut self) -> Self {
        self.supports_flows = true;
        self
    }

    /// Run one of the plugin's own actions (its local id) when a widget is short-pressed
    /// and the tree does not claim the press, unless the user gave the widget a Short Press
    /// action of their own. It runs like an action of the widget's own flow, on every
    /// client.
    ///
    /// **This is also what makes hardware decks press the tile.** A device plugin sends
    /// only the press kinds the host advertises for a widget, and the host advertises them
    /// for a provider's tile only when its flows have a press trigger or its type declares
    /// a default Short Press action. A tile whose tree handles presses itself (claiming
    /// `press-start` / `press-end`) declares one so hardware presses reach the tree; a
    /// claimed press never runs it.
    pub fn default_short_press(mut self, action_id: impl Into<String>) -> Self {
        self.default_short_press_action = Some(DefaultAction {
            action_id: action_id.into(),
            parameters: BTreeMap::new(),
        });
        self
    }

    /// A parameter of the [`default_short_press`](Self::default_short_press) action, as
    /// text (typed from the action's declared parameter; a template is resolved). A
    /// parameter left out takes its declared default.
    pub fn default_short_press_param(
        mut self,
        name: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        if let Some(action) = &mut self.default_short_press_action {
            action.parameters.insert(name.into(), value.into());
        }
        self
    }

    pub fn id(&self) -> &str {
        &self.id
    }
}

/// A widget's saved configuration (`widgets/get-data`), from
/// [`MdClient::widget_data`](crate::MdClient::widget_data).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredWidget {
    pub widget_id: String,
    /// The qualified widget type id.
    pub widget_type_id: String,
    /// The data as saved: never a draft.
    #[serde(default)]
    pub data: serde_json::Map<String, Value>,
}

/// What the host answered a registration with.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetTypeRegistration {
    /// The qualified id (`plugin.id::id`) a widget stores as its type, and the
    /// `widgetType` its sessions carry.
    pub widget_type_id: String,
    pub provider_id: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_descriptor_carries_its_json_as_text() {
        let t = WidgetType::new("tile", "Tile")
            .default_data(json!({ "label": "Hi" }))
            .data_schema(json!({ "type": "object" }))
            .configurable();
        assert_eq!(
            serde_json::to_value(&t).unwrap(),
            json!({ "id": "tile", "name": "Tile", "defaultData": "{\"label\":\"Hi\"}",
                    "dataSchema": "{\"type\":\"object\"}", "hasConfiguration": true,
                    "supportsFlows": false })
        );
    }

    #[test]
    fn a_default_short_press_names_an_own_action_with_text_parameters() {
        let t = WidgetType::new("tile", "Tile")
            .default_short_press("toggle")
            .default_short_press_param("room", "kitchen");
        assert_eq!(
            serde_json::to_value(&t).unwrap()["defaultShortPressAction"],
            json!({ "actionId": "toggle", "parameters": { "room": "kitchen" } })
        );
        let bare = WidgetType::new("tile", "Tile").default_short_press("toggle");
        assert_eq!(
            serde_json::to_value(&bare).unwrap()["defaultShortPressAction"],
            json!({ "actionId": "toggle" })
        );
        // A parameter without an action has nothing to belong to.
        let orphan = WidgetType::new("tile", "Tile").default_short_press_param("room", "x");
        assert!(
            serde_json::to_value(&orphan)
                .unwrap()
                .get("defaultShortPressAction")
                .is_none()
        );
    }
}
