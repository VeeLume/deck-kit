// bus.rs — what the Macro Deck runtime thread handles, on one channel.
use deck_core::{ChannelBus, CoreMsg};
use serde_json::Value;

/// Session lifecycle as the runtime thread sees it.
#[derive(Debug, Clone)]
pub(crate) enum SessionEvent {
    Opened {
        resumed: bool,
        negotiated_version: i32,
    },
    Lost,
}

pub(crate) enum RuntimeMsg {
    /// Sent by plugin code through the bus (publish, notify, adapter control).
    Core(CoreMsg),
    Session(SessionEvent),
    HostState {
        api: String,
        data: Value,
    },
    /// The development sync of bundled icon packs is through for this connection.
    IconPacksReady {
        changed: bool,
    },
    Exit,
}

impl From<CoreMsg> for RuntimeMsg {
    fn from(msg: CoreMsg) -> Self {
        Self::Core(msg)
    }
}

/// The `deck_core::Bus` plugin code gets from `cx.bus()`.
pub(crate) type Emitter = ChannelBus<RuntimeMsg>;
