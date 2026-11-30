// capability/layouts/catalog.rs — the layouts the plugin currently offers.
//!
//! Kept by the runtime rather than by the plugin: the host reads the catalogue back when
//! the plugin connects (`layout-provider`/`layouts`), and every new session registers it
//! again, so a layout survives a reconnect without the plugin doing anything.

use std::sync::{Mutex, OnceLock};

use super::Layout;

#[derive(Default)]
pub(crate) struct LayoutCatalog {
    /// The plugin's id, which the host qualifies a layout's local id with.
    plugin_id: OnceLock<String>,
    entries: Mutex<Vec<Entry>>,
}

struct Entry {
    layout: Layout,
    /// The qualified id the host answered the registration with.
    qualified: Option<String>,
}

impl LayoutCatalog {
    pub(crate) fn bind(&self, plugin_id: &str) {
        let _ = self.plugin_id.set(plugin_id.to_string());
    }

    /// Add a layout, or replace the one under the same local id.
    pub(crate) fn put(&self, layout: Layout) {
        let mut entries = self.entries.lock().unwrap();
        match entries.iter_mut().find(|e| e.layout.id == layout.id) {
            Some(entry) => entry.layout = layout,
            None => entries.push(Entry {
                layout,
                qualified: None,
            }),
        }
    }

    pub(crate) fn remove(&self, local_id: &str) {
        self.entries
            .lock()
            .unwrap()
            .retain(|e| e.layout.id != local_id);
    }

    /// Remember the qualified id a registration answered.
    pub(crate) fn registered(&self, local_id: &str, qualified: &str) {
        let mut entries = self.entries.lock().unwrap();
        if let Some(entry) = entries.iter_mut().find(|e| e.layout.id == local_id) {
            entry.qualified = Some(qualified.to_string());
        }
    }

    pub(crate) fn all(&self) -> Vec<Layout> {
        let entries = self.entries.lock().unwrap();
        entries.iter().map(|e| e.layout.clone()).collect()
    }

    pub(crate) fn get(&self, local_id: &str) -> Option<Layout> {
        let entries = self.entries.lock().unwrap();
        entries
            .iter()
            .find(|e| e.layout.id == local_id)
            .map(|e| e.layout.clone())
    }

    /// The reference a device carries for one of the plugin's own layouts: the qualified
    /// id the host assigned, or, before the first registration was answered, the form the
    /// host documents (`plugin.id::layout`), so a device described early still resolves.
    pub(crate) fn reference(&self, local_id: &str) -> String {
        let entries = self.entries.lock().unwrap();
        let known = entries
            .iter()
            .find(|e| e.layout.id == local_id)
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
    fn put_replaces_and_reference_prefers_the_hosts_answer() {
        let catalog = LayoutCatalog::default();
        catalog.bind("com.example.pads");
        catalog.put(Layout::new("pad", "Pad"));
        catalog.put(Layout::new("pad", "Pad v2"));
        assert_eq!(catalog.all().len(), 1);
        assert_eq!(catalog.get("pad").unwrap().name, "Pad v2");

        assert_eq!(catalog.reference("pad"), "com.example.pads::pad");
        catalog.registered("pad", "host-says::pad");
        assert_eq!(catalog.reference("pad"), "host-says::pad");

        catalog.remove("pad");
        assert!(catalog.all().is_empty());
    }
}
