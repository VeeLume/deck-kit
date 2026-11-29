// bus.rs — the Stream Deck runtime's implementation of `deck_core::Bus`.
use crossbeam_channel::Sender;
use std::sync::Arc;

use deck_core::{ActionTarget, AdapterControl, AdapterTarget, Bus, ErasedTopic};

use crate::sd_protocol::{incoming::IncomingEvent, outgoing::OutgoingEvent};

/// Everything the Stream Deck main loop handles, on one channel.
pub(crate) enum RuntimeMsg {
    Outgoing(OutgoingEvent),
    Incoming(IncomingEvent),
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
    Exit,
}

/// Thin, threadsafe bridge for threads to talk to the main loop.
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
