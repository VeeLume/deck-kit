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
pub(crate) mod ops;
pub(crate) mod registry;

use serde::{Deserialize, Serialize};
use serde_json::Value;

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

    pub fn id(&self) -> &str {
        &self.id
    }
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
}
