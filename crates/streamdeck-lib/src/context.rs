// context.rs — Stream Deck access on the shared `deck_core::Context`.
use std::sync::{Arc, RwLock};

use serde_json::{Map, Value};
use tracing::error;

pub use deck_core::{Context, Extensions};

use crate::sd_protocol::SdClient;

// ======================
// Global Settings
// ======================

/// Thread-safe, push-on-write global settings cache.
/// All mutations push to Stream Deck automatically.
/// Only `hydrate_from_sd` writes without pushing (used when SD sends us a snapshot).
#[derive(Clone)]
pub struct GlobalSettings {
    sd: Arc<SdClient>,
    map: Arc<RwLock<Map<String, Value>>>,
}

impl GlobalSettings {
    pub(crate) fn new(sd: Arc<SdClient>) -> Self {
        Self {
            sd,
            map: Arc::new(RwLock::new(Map::new())),
        }
    }

    // ---- SD <-> cache sync (no push) -----------------------------------

    /// Replace the whole map from Stream Deck's snapshot (no push).
    /// Call from your `didReceiveGlobalSettings` handler.
    pub(crate) fn hydrate_from_sd(&self, from_sd: Map<String, Value>) {
        match self.map.write() {
            Ok(mut w) => {
                *w = from_sd;
            }
            Err(_) => error!(
                "GlobalSettings: write lock poisoned while hydrating from SD; keeping old cache"
            ),
        }
    }

    // ---- Reads ----------------------------------------------------------

    /// Clone of the entire map.
    pub fn snapshot(&self) -> Map<String, Value> {
        match self.map.read() {
            Ok(r) => r.clone(),
            Err(_) => {
                error!("GlobalSettings: read lock poisoned during snapshot; returning empty map");
                Map::new()
            }
        }
    }

    /// Get a single key.
    pub fn get(&self, key: &str) -> Option<Value> {
        match self.map.read() {
            Ok(r) => r.get(key).cloned(),
            Err(_) => {
                error!("GlobalSettings: read lock poisoned during get; returning None");
                None
            }
        }
    }

    /// Get multiple keys (present keys only).
    pub fn get_many(&self, keys: &[&str]) -> Map<String, Value> {
        let mut out = Map::new();
        match self.map.read() {
            Ok(r) => {
                for &k in keys {
                    if let Some(v) = r.get(k).cloned() {
                        out.insert(k.to_string(), v);
                    }
                }
            }
            Err(_) => error!("GlobalSettings: read lock poisoned during get_many; returning empty"),
        }
        out
    }

    // ---- Writes (auto-push) --------------------------------------------

    /// Replace all settings and push.
    pub fn replace(&self, new_map: Map<String, Value>) {
        if let Some(snapshot) = self.with_write_snapshot(|w| {
            *w = new_map;
        }) {
            self.sd.set_global_settings(snapshot);
        }
    }

    /// Set a single key and push.
    pub fn set(&self, key: impl Into<String>, value: Value) {
        if let Some(snapshot) = self.with_write_snapshot(|w| {
            w.insert(key.into(), value);
        }) {
            self.sd.set_global_settings(snapshot);
        }
    }

    /// Set multiple keys and push.
    pub fn set_many<I, K>(&self, entries: I)
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        if let Some(snapshot) = self.with_write_snapshot(|w| {
            for (k, v) in entries {
                w.insert(k.into(), v);
            }
        }) {
            self.sd.set_global_settings(snapshot);
        }
    }

    /// Delete everything and push (leaves an empty object on SD).
    pub fn delete_all(&self) {
        if let Some(snapshot) = self.with_write_snapshot(|w| w.clear()) {
            self.sd.set_global_settings(snapshot);
        }
    }

    /// Delete a single key and push.
    pub fn delete(&self, key: &str) {
        if let Some(snapshot) = self.with_write_snapshot(|w| {
            w.remove(key);
        }) {
            self.sd.set_global_settings(snapshot);
        }
    }

    /// Delete multiple keys and push.
    pub fn delete_many(&self, keys: &[&str]) {
        if let Some(snapshot) = self.with_write_snapshot(|w| {
            for &k in keys {
                w.remove(k);
            }
        }) {
            self.sd.set_global_settings(snapshot);
        }
    }

    /// Batch-edit the settings and push once to Stream Deck.
    ///
    /// The closure receives a mutable view of the cached map. After it returns,
    /// the fresh snapshot is pushed via `set_global_settings`.
    /// Returns the closure's value on success, or `None` if the write lock was poisoned.
    pub fn with_mut<R, F>(&self, f: F) -> Option<R>
    where
        F: FnOnce(&mut Map<String, Value>) -> R,
    {
        match self.map.write() {
            Ok(mut w) => {
                let ret = f(&mut w);
                let snapshot = w.clone(); // single push with the final state
                drop(w);
                self.sd.set_global_settings(snapshot);
                Some(ret)
            }
            Err(_) => {
                error!(
                    "GlobalSettings: write lock poisoned during with_mut; skipping mutation & push"
                );
                None
            }
        }
    }

    // ---- Internals ------------------------------------------------------

    /// Helper: run a write op and return the fresh snapshot, logging on lock errors.
    fn with_write_snapshot<F>(&self, f: F) -> Option<Map<String, Value>>
    where
        F: FnOnce(&mut Map<String, Value>),
    {
        match self.map.write() {
            Ok(mut w) => {
                f(&mut w);
                Some(w.clone())
            }
            Err(_) => {
                error!(
                    "GlobalSettings: write lock poisoned during mutation; skipping mutation & push"
                );
                None
            }
        }
    }
}

// ======================================
// Stream Deck handle on the shared Context
// ======================================

/// What the Stream Deck runtime stores as the `deck_core::Context` platform handle.
pub(crate) struct SdPlatform {
    pub(crate) sd: Arc<SdClient>,
    pub(crate) globals: GlobalSettings,
}

impl SdPlatform {
    pub(crate) fn new(sd: Arc<SdClient>) -> Self {
        let globals = GlobalSettings::new(Arc::clone(&sd));
        Self { sd, globals }
    }
}

/// Stream Deck access on [`Context`]: `cx.sd()`, `cx.globals()`, `cx.sdpi()`.
///
/// In the prelude, so existing plugin code keeps calling these as before. Panics only if
/// called on a context that the Stream Deck runtime did not create (e.g. a Macro Deck one).
pub trait SdContextExt {
    fn sd(&self) -> &SdClient;
    fn globals(&self) -> GlobalSettings;
    fn sdpi(&self) -> Sdpi<'_>;
}

impl SdContextExt for Context {
    fn sd(&self) -> &SdClient {
        &sd_platform(self).sd
    }
    fn globals(&self) -> GlobalSettings {
        sd_platform(self).globals.clone()
    }
    fn sdpi(&self) -> Sdpi<'_> {
        Sdpi { cx: self }
    }
}

fn sd_platform(cx: &Context) -> &SdPlatform {
    cx.platform::<SdPlatform>().expect(
        "not a Stream Deck context: cx.sd()/globals()/sdpi() need the streamdeck-lib runtime",
    )
}

#[derive(Clone)]
pub struct Sdpi<'a> {
    cx: &'a Context,
}

impl<'a> Sdpi<'a> {
    /// Reply to an sdpi-components datasource request.
    ///
    /// Example:
    /// cx.sdpi().reply(req, [
    ///     DataSourceResultItem::Item(DataSourceItem {
    ///         disabled: None,
    ///         label: Some("Red".into()),
    ///         value: "#ff0000".into(),
    ///     }),
    /// ]);
    pub fn reply(
        &self,
        req: &crate::sdpi::DataSourceRequest<'_>,
        items: impl IntoIterator<Item = crate::sdpi::DataSourceResultItem>,
    ) {
        let payload = crate::sdpi::build_response_payload(req.event, items.into_iter().collect());

        self.cx
            .sd()
            .send_to_property_inspector(req.context, payload);
    }
}
