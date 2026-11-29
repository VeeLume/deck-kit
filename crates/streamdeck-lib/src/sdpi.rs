// sdpi.rs

use serde::Serialize;
use serde_json::{Map, Value};

use crate::incoming::views;

/// Request from sdpi-components' datasource helper.
///
/// This corresponds to the `sendToPlugin` payload described here:
/// https://sdpi-components.dev/docs/helpers/data-source
#[derive(Debug, Clone)]
pub struct DataSourceRequest<'a> {
    /// Action id (e.g. "com.example.plugin.action")
    pub action: &'a str,
    /// Context id (Stream Deck instance context)
    pub context: &'a str,
    /// Name of the datasource event (e.g. "getColors")
    pub event: &'a str,
    /// True when this is a manual refresh (`isRefresh: true`)
    pub is_refresh: bool,
}

impl<'a> DataSourceRequest<'a> {
    /// Try to interpret a property inspector message as a datasource request.
    pub fn from_pi_message(ev: &'a views::DidReceivePropertyInspectorMessage<'a>) -> Option<Self> {
        let event = ev.payload.get("event")?.as_str()?;
        let is_refresh = ev
            .payload
            .get("isRefresh")
            .and_then(Value::as_bool)
            .unwrap_or(false);

        Some(Self {
            action: ev.action,
            context: ev.context,
            event,
            is_refresh,
        })
    }
}

// ================================
// Result item model (Rust-ified TS)
// ================================
//
// TS from docs:
//
//   type DataSourceResult = DataSourceResultItem[];
//   type DataSourceResultItem = Item | ItemGroup;
//
//   type Item = {
//       disabled?: boolean;
//       label?: string;
//       value: string;
//   };
//
//   type ItemGroup = {
//       label?: string;
//       children: Item[];
//   };

#[derive(Debug, Clone, Serialize)]
pub struct DataSourceItem {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub value: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DataSourceGroup {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub children: Vec<DataSourceItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum DataSourceResultItem {
    Item(DataSourceItem),
    Group(DataSourceGroup),
}

pub type DataSourceResult = Vec<DataSourceResultItem>;

/// Build the nested `payload` for `sendToPropertyInspector`.
///
/// Shape:
/// {
///   "event": "...",
///   "items": [ DataSourceResultItem, ... ]
/// }
pub fn build_response_payload(event: &str, items: DataSourceResult) -> Value {
    let mut payload = Map::new();
    payload.insert("event".to_string(), Value::String(event.to_string()));
    payload.insert(
        "items".to_string(),
        serde_json::to_value(items).expect("DataSourceResult is serializable"),
    );
    Value::Object(payload)
}
