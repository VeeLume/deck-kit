//! The part of a plugin runtime that is the same on every platform.
//!
//! A platform runtime is one thread draining one channel. Some of what arrives is platform
//! traffic (Stream Deck events, Macro Deck session changes); the rest is what plugin code
//! sent through the [`Bus`]: topic publishes, targeted notifies and adapter control. That
//! second part lives here:
//!
//! - [`CoreMsg`]: the bus messages. A platform's message enum wraps it in one variant.
//! - [`ChannelBus`]: the [`Bus`] implementation that sends them into the runtime channel.
//! - [`CoreRuntime`]: owns the hooks and the [`AdapterManager`], runs the lifecycle
//!   (init, eager adapters, exit) and handles every [`CoreMsg`].
//! - [`ActionSink`]: how the platform's action store receives notifies.

use crossbeam_channel::Sender;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use crate::{
    adapters::{Adapter, StartPolicy},
    adapters_manager::AdapterManager,
    bus::Bus,
    context::Context,
    events::{ActionTarget, AdapterControl, AdapterTarget, ErasedTopic},
    hooks::{HookKind, Hooks},
};

/// What plugin code can send to the runtime thread through the [`Bus`].
pub enum CoreMsg {
    Publish(Arc<ErasedTopic>),
    ActionNotify {
        target: ActionTarget,
        event: Arc<ErasedTopic>,
    },
    AdapterNotify {
        target: AdapterTarget,
        event: Arc<ErasedTopic>,
    },
    Adapter(AdapterControl),
}

/// The [`Bus`] of a channel-driven runtime: every call becomes a [`CoreMsg`] on the
/// runtime's channel, wrapped into the platform's message type `M`.
pub struct ChannelBus<M> {
    tx: Sender<M>,
}

impl<M> ChannelBus<M> {
    pub fn new(tx: Sender<M>) -> Self {
        Self { tx }
    }
}

impl<M> Clone for ChannelBus<M> {
    fn clone(&self) -> Self {
        Self {
            tx: self.tx.clone(),
        }
    }
}

impl<M: From<CoreMsg> + Send + 'static> Bus for ChannelBus<M> {
    fn action_notify(&self, target: ActionTarget, event: Arc<ErasedTopic>) {
        let _ = self.tx.send(CoreMsg::ActionNotify { target, event }.into());
    }

    fn adapters_notify(&self, target: AdapterTarget, event: Arc<ErasedTopic>) {
        let _ = self
            .tx
            .send(CoreMsg::AdapterNotify { target, event }.into());
    }

    fn publish(&self, event: Arc<ErasedTopic>) {
        let _ = self.tx.send(CoreMsg::Publish(event).into());
    }

    fn adapter(&self, ctl: AdapterControl) {
        let _ = self.tx.send(CoreMsg::Adapter(ctl).into());
    }
}

/// The platform's actions, as far as the bus is concerned.
pub trait ActionSink {
    /// An event was published: deliver it to the actions subscribed to its topic.
    fn notify_topic(&mut self, cx: &Context, event: &Arc<ErasedTopic>);
    /// An event was sent to specific actions.
    fn notify_target(&mut self, cx: &Context, target: ActionTarget, event: &Arc<ErasedTopic>);
}

/// Hooks, adapters and bus dispatch for one plugin. Lives on the runtime thread.
pub struct CoreRuntime<K: HookKind> {
    cx: Context,
    hooks: Hooks<K>,
    adapters: AdapterManager,
}

impl<K: HookKind> CoreRuntime<K> {
    pub fn new(
        cx: Context,
        hooks: Hooks<K>,
        adapters: &[Arc<dyn Adapter + Send + Sync + 'static>],
    ) -> Self {
        let adapters = AdapterManager::new(adapters, cx.bus());
        Self {
            cx,
            hooks,
            adapters,
        }
    }

    pub fn cx(&self) -> &Context {
        &self.cx
    }

    /// Fire a platform hook event.
    pub fn fire(&self, ev: &K::Event<'_>) {
        self.hooks.fire(&self.cx, ev);
    }

    /// For the platform's own adapter signals (application launch, tick).
    pub fn adapters(&mut self) -> &mut AdapterManager {
        &mut self.adapters
    }

    /// Fire the init hook. Call once, before anything else is dispatched.
    pub fn init(&self) {
        self.fire(&K::init());
    }

    /// Start the adapters that run for the whole plugin lifetime.
    pub fn start_eager_adapters(&mut self) {
        self.adapters.start_by_policy(&self.cx, StartPolicy::Eager);
    }

    /// Handle one bus message: mirror it to the hooks, then deliver it.
    ///
    /// A panic in a hook or an action's `on_notify` is logged and contained, so one faulty
    /// handler cannot take the runtime thread (and with it the whole bus) down.
    pub fn handle(&mut self, msg: CoreMsg, actions: &mut dyn ActionSink) {
        let outcome = catch_unwind(AssertUnwindSafe(|| match msg {
            CoreMsg::Publish(event) => {
                self.fire(&K::action_notify(&event));
                self.fire(&K::adapter_notify(&AdapterTarget::All, &event));
                actions.notify_topic(&self.cx, &event);
                self.adapters.notify_topic_name(event.name(), event);
            }
            CoreMsg::ActionNotify { target, event } => {
                self.fire(&K::action_notify(&event));
                actions.notify_target(&self.cx, target, &event);
            }
            CoreMsg::AdapterNotify { target, event } => {
                self.fire(&K::adapter_notify(&target, &event));
                self.adapters.notify_target(target, event);
            }
            CoreMsg::Adapter(ctl) => {
                self.fire(&K::adapter_control(&ctl));
                self.adapters.control(&self.cx, ctl);
            }
        }));
        if let Err(panic) = outcome {
            let what = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown panic".into());
            tracing::error!("a hook or action panicked while handling a bus message: {what}");
        }
    }

    /// Fire the exit hook and stop every adapter.
    pub fn shutdown(self) {
        self.fire(&K::exit());
        self.adapters.shutdown();
    }
}
