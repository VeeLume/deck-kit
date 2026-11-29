//! The context handed to actions and adapters, and the typed extension registry.

use std::{
    any::{Any, TypeId},
    collections::HashMap,
    sync::{Arc, RwLock},
};

use crate::bus::Bus;

// ======================================
// Type-safe extension registry (plugins)
// ======================================

/// A type-indexed store for plugin-specific shared state.
/// Insert once; fetch anywhere by concrete type.
#[derive(Clone, Default)]
pub struct Extensions(pub Arc<RwLock<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>>);

impl Extensions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Provide a typed extension (e.g., `TemplateStore`, `ActiveChar`, `BindingsStore`).
    pub fn provide<T>(&self, value: Arc<T>) -> &Self
    where
        T: Send + Sync + 'static,
    {
        if let Ok(mut w) = self.0.write() {
            w.insert(TypeId::of::<T>(), value);
        }
        self
    }

    /// Fetch a typed extension. Returns `None` if not registered.
    pub fn get<T>(&self) -> Option<Arc<T>>
    where
        T: Send + Sync + 'static,
    {
        self.0
            .read()
            .ok()
            .and_then(|m| m.get(&TypeId::of::<T>()).cloned())
            .and_then(|arc_any| arc_any.downcast::<T>().ok())
    }

    pub fn require<T>(&self) -> Arc<T>
    where
        T: Send + Sync + 'static,
    {
        self.get::<T>().unwrap_or_else(|| {
            panic!(
                "Extensions: missing required extension {}",
                std::any::type_name::<T>()
            )
        })
    }
}

// ======================
// Context handed around
// ======================

/// Shared by every platform. Platform-specific access (the Stream Deck client, Macro Deck
/// host calls, settings) lives in a type-erased `platform` handle that the platform crate
/// exposes through an extension trait, so `Context` is one concrete type everywhere and an
/// adapter written against it runs on any platform.
#[derive(Clone)]
pub struct Context {
    plugin_id: String,
    exts: Extensions,
    bus: Arc<dyn Bus>,
    platform: Arc<dyn Any + Send + Sync>,
}

impl Context {
    pub fn new(
        plugin_id: impl Into<String>,
        exts: Extensions,
        bus: Arc<dyn Bus>,
        platform: Arc<dyn Any + Send + Sync>,
    ) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            exts,
            bus,
            platform,
        }
    }

    pub fn bus(&self) -> Arc<dyn Bus> {
        Arc::clone(&self.bus)
    }

    /// The plugin's id (Stream Deck plugin UUID / Macro Deck plugin id).
    pub fn uuid(&self) -> &str {
        &self.plugin_id
    }

    pub fn exts(&self) -> Extensions {
        self.exts.clone()
    }

    pub fn try_ext<T>(&self) -> Option<Arc<T>>
    where
        T: Send + Sync + 'static,
    {
        self.exts.get::<T>()
    }

    /// The platform handle, if it is of type `P`. Platform crates wrap this in an extension
    /// trait; plugin code rarely needs it directly.
    pub fn platform<P: Any>(&self) -> Option<&P> {
        self.platform.downcast_ref::<P>()
    }
}

impl std::fmt::Debug for Context {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Context")
            .field("plugin_id", &self.plugin_id)
            .finish()
    }
}
