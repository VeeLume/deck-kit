// hooks.rs — app-level event hooks, mirroring streamdeck-lib's `AppHooks`.

use deck_core::{AdapterControl, AdapterTarget, Context, ErasedTopic};
use serde_json::Value;
use std::sync::Arc;

/// Everything a hook can observe. All hooks run on the runtime thread, in order.
#[non_exhaustive]
pub enum HookEvent<'a> {
    // Lifecycle
    Init,
    Exit,

    // Session
    /// A session is open (`resumed`: the previous one was resumed, state kept).
    SessionOpened {
        resumed: bool,
        negotiated_version: i32,
    },
    /// The session dropped; the runtime is reconnecting.
    SessionLost,
    /// A `host.state` push: `api` names the host API (`config`, `deck`, `http`, …);
    /// `data` is its snapshot (`Null` for pure invalidations such as `config`).
    HostState {
        api: &'a str,
        data: &'a Value,
    },

    // Runtime mirrors
    ActionNotify(&'a ErasedTopic),
    AdapterNotify(&'a AdapterTarget, &'a ErasedTopic),
    AdapterControl(&'a AdapterControl),
}

pub type HookFn = dyn for<'a> Fn(&'a Context, &'a HookEvent<'a>) + Send + Sync;

/// A tiny bus of closures.
#[derive(Clone, Default)]
pub struct AppHooks {
    listeners: Vec<Arc<HookFn>>,
}

impl AppHooks {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn append<F>(mut self, f: F) -> Self
    where
        F: for<'a> Fn(&'a Context, &'a HookEvent<'a>) + Send + Sync + 'static,
    {
        self.listeners.push(Arc::new(f));
        self
    }

    pub fn push<F>(&mut self, f: F)
    where
        F: for<'a> Fn(&'a Context, &'a HookEvent<'a>) + Send + Sync + 'static,
    {
        self.listeners.push(Arc::new(f));
    }

    #[inline]
    pub fn fire(&self, cx: &Context, ev: &HookEvent) {
        for l in &self.listeners {
            l(cx, ev);
        }
    }
}
