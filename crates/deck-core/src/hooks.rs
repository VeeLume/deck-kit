//! App-level hooks: closures that observe everything the runtime does.
//!
//! The registry ([`Hooks`]) is shared; what can be observed differs per platform. Each
//! platform crate defines its `HookEvent` enum and a marker type implementing
//! [`HookKind`] that names it, and exposes `AppHooks = Hooks<Marker>`. The five events
//! every runtime fires (init, exit and the bus mirrors) are constructed through the trait,
//! so the shared runtime can fire them without knowing the platform's enum.

use std::sync::Arc;

use crate::{
    context::Context,
    events::{AdapterControl, AdapterTarget, ErasedTopic},
};

/// Names a platform's hook event type and builds the events common to every platform.
pub trait HookKind: 'static {
    /// The platform's `HookEvent<'a>`.
    type Event<'a>;

    fn init<'a>() -> Self::Event<'a>;
    fn exit<'a>() -> Self::Event<'a>;
    fn action_notify<'a>(event: &'a ErasedTopic) -> Self::Event<'a>;
    fn adapter_notify<'a>(target: &'a AdapterTarget, event: &'a ErasedTopic) -> Self::Event<'a>;
    fn adapter_control<'a>(ctl: &'a AdapterControl) -> Self::Event<'a>;
}

/// A hook listener. The event's borrow and the data it points at have separate lifetimes,
/// so the runtime can build an event in place and fire it.
pub type HookFn<K> =
    dyn for<'r, 'e> Fn(&'r Context, &'r <K as HookKind>::Event<'e>) + Send + Sync + 'static;

/// A tiny bus of closures. All hooks run on the runtime thread, in registration order.
pub struct Hooks<K: HookKind> {
    listeners: Vec<Arc<HookFn<K>>>,
}

impl<K: HookKind> Default for Hooks<K> {
    fn default() -> Self {
        Self { listeners: vec![] }
    }
}

impl<K: HookKind> Clone for Hooks<K> {
    fn clone(&self) -> Self {
        Self {
            listeners: self.listeners.clone(),
        }
    }
}

impl<K: HookKind> Hooks<K> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a listener (chainable).
    pub fn append<F>(mut self, f: F) -> Self
    where
        F: for<'r, 'e> Fn(&'r Context, &'r K::Event<'e>) + Send + Sync + 'static,
    {
        self.listeners.push(Arc::new(f));
        self
    }

    /// Add a listener in place.
    pub fn push<F>(&mut self, f: F)
    where
        F: for<'r, 'e> Fn(&'r Context, &'r K::Event<'e>) + Send + Sync + 'static,
    {
        self.listeners.push(Arc::new(f));
    }

    #[inline]
    pub fn fire(&self, cx: &Context, ev: &K::Event<'_>) {
        for l in &self.listeners {
            l(cx, ev);
        }
    }
}
