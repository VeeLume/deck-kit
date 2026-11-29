// bus.rs — the Macro Deck runtime's implementation of `deck_core::Bus`.
use crossbeam_channel::Sender;
use serde_json::Value;
use std::sync::Arc;

use deck_core::{ActionTarget, AdapterControl, AdapterTarget, Bus, ErasedTopic};

/// Session lifecycle as the runtime thread sees it.
#[derive(Debug, Clone)]
pub(crate) enum SessionEvent {
    Opened {
        resumed: bool,
        negotiated_version: i32,
    },
    Lost,
}

/// Everything the runtime (dispatcher) thread handles, on one channel.
pub(crate) enum RuntimeMsg {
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
    Session(SessionEvent),
    HostState {
        api: String,
        data: Value,
    },
    Exit,
}

/// Thin, threadsafe bridge for threads to talk to the runtime thread.
#[derive(Clone)]
pub(crate) struct Emitter {
    tx: Sender<RuntimeMsg>,
}

impl Emitter {
    pub(crate) fn new(tx: Sender<RuntimeMsg>) -> Self {
        Self { tx }
    }
}

impl Bus for Emitter {
    fn action_notify(&self, target: ActionTarget, event: Arc<ErasedTopic>) {
        let _ = self.tx.send(RuntimeMsg::ActionNotify { target, event });
    }

    fn adapters_notify(&self, target: AdapterTarget, event: Arc<ErasedTopic>) {
        let _ = self.tx.send(RuntimeMsg::AdapterNotify { target, event });
    }

    fn publish(&self, event: Arc<ErasedTopic>) {
        let _ = self.tx.send(RuntimeMsg::Publish(event));
    }

    fn adapter(&self, ctl: AdapterControl) {
        let _ = self.tx.send(RuntimeMsg::Adapter(ctl));
    }
}
