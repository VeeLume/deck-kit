// capability/widget_types/catalog.rs — the widget types the plugin currently offers.
//!
//! Kept by the runtime, as the layout catalogue is: the host reads it back after a
//! reconnect (`widget-type-provider`/`widget-types`) and every new session registers it
//! again.

use std::sync::{Mutex, OnceLock};

use super::WidgetType;

#[derive(Default)]
pub(crate) struct WidgetTypeCatalog {
    /// The plugin's id, which the host qualifies a type's local id with.
    plugin_id: OnceLock<String>,
    entries: Mutex<Vec<Entry>>,
}

struct Entry {
    widget_type: WidgetType,
    /// The qualified id the host answered the registration with.
    qualified: Option<String>,
}

impl WidgetTypeCatalog {
    pub(crate) fn bind(&self, plugin_id: &str) {
        let _ = self.plugin_id.set(plugin_id.to_string());
    }

    /// Add a type, or replace the one under the same local id.
    pub(crate) fn put(&self, widget_type: WidgetType) {
        let mut entries = self.entries.lock().unwrap();
        match entries
            .iter_mut()
            .find(|e| e.widget_type.id == widget_type.id)
        {
            Some(entry) => entry.widget_type = widget_type,
            None => entries.push(Entry {
                widget_type,
                qualified: None,
            }),
        }
    }

    pub(crate) fn remove(&self, local_id: &str) {
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|e| e.widget_type.id != local_id);
    }

    pub(crate) fn registered(&self, local_id: &str, qualified: &str) {
        let mut entries = self.entries.lock().unwrap();
        if let Some(entry) = entries.iter_mut().find(|e| e.widget_type.id == local_id) {
            entry.qualified = Some(qualified.to_string());
        }
    }

    pub(crate) fn all(&self) -> Vec<WidgetType> {
        let entries = self.entries.lock().unwrap();
        entries.iter().map(|e| e.widget_type.clone()).collect()
    }

    pub(crate) fn get(&self, local_id: &str) -> Option<WidgetType> {
        let entries = self.entries.lock().unwrap();
        entries
            .iter()
            .find(|e| e.widget_type.id == local_id)
            .map(|e| e.widget_type.clone())
    }

    /// The qualified id of one of the plugin's types: what the host answered, or before
    /// that the form it documents (`plugin.id::id`).
    pub(crate) fn qualified(&self, local_id: &str) -> String {
        let entries = self.entries.lock().unwrap();
        let known = entries
            .iter()
            .find(|e| e.widget_type.id == local_id)
            .and_then(|e| e.qualified.clone());
        known.unwrap_or_else(|| match self.plugin_id.get() {
            Some(plugin_id) => format!("{plugin_id}::{local_id}"),
            None => local_id.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_replaces_and_the_hosts_id_wins() {
        let catalog = WidgetTypeCatalog::default();
        catalog.bind("com.example.tiles");
        catalog.put(WidgetType::new("tile", "Tile"));
        catalog.put(WidgetType::new("tile", "Tile v2"));
        assert_eq!(catalog.all().len(), 1);
        assert_eq!(catalog.qualified("tile"), "com.example.tiles::tile");
        catalog.registered("tile", "host::tile");
        assert_eq!(catalog.qualified("tile"), "host::tile");
        catalog.remove("tile");
        assert!(catalog.get("tile").is_none());
    }
}
