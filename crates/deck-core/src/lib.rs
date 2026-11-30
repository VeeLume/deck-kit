//! Platform-neutral building blocks shared by `streamdeck-lib` and `macrodeck-lib`:
//! typed topics, the bus traits, adapters and their manager, extensions, the shared
//! [`Context`], and logging.
//!
//! Plugin authors normally use these through a platform crate's `prelude`, which
//! re-exports everything here. Code shared by a Stream Deck and a Macro Deck plugin
//! depends on this crate directly (at the same version as the platform crates) and uses
//! [`prelude`]; whatever compiles against it alone runs on both platforms.

mod actions;
mod adapters;
mod adapters_manager;
mod bus;
mod context;
mod events;
mod hooks;
mod logger;
mod runtime;
pub mod settings;

pub use crate::actions::ActionStatic;
pub use crate::adapters::{
    Adapter, AdapterError, AdapterHandle, AdapterResult, AdapterStatic, StartPolicy,
};
pub use crate::adapters_manager::AdapterManager;
pub use crate::bus::{Bus, BusTyped};
pub use crate::context::{Context, Extensions};
pub use crate::events::{ActionTarget, AdapterControl, AdapterTarget, ErasedTopic, TopicId};
pub use crate::hooks::{HookFn, HookKind, Hooks};
pub use crate::logger::{BoxedLayer, init, init_layered, init_with};
pub use crate::runtime::{ActionSink, ChannelBus, CoreMsg, CoreRuntime};
pub use crate::settings::{ActionSettings, SettingValue, Settings};

pub mod prelude {
    pub use crate::settings::{ActionSettings, Settings};
    pub use crate::{
        ActionStatic, Adapter, AdapterError, AdapterHandle, AdapterResult, AdapterStatic, Bus,
        BusTyped, Context, ErasedTopic, Extensions, StartPolicy, TopicId, init, init_with,
    };
}
