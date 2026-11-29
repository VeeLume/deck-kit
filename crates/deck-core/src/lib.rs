//! Platform-neutral building blocks shared by `streamdeck-lib` and `macrodeck-lib`:
//! typed topics, the bus traits, adapters and their manager, extensions, the shared
//! [`Context`], and logging.
//!
//! Plugin authors normally use these through a platform crate's `prelude`, which
//! re-exports everything here.

mod actions;
mod adapters;
mod adapters_manager;
mod bus;
mod context;
mod events;
mod logger;

pub use crate::actions::ActionStatic;
pub use crate::adapters::{
    Adapter, AdapterError, AdapterHandle, AdapterResult, AdapterStatic, StartPolicy,
};
pub use crate::adapters_manager::AdapterManager;
pub use crate::bus::{Bus, BusTyped};
pub use crate::context::{Context, Extensions};
pub use crate::events::{ActionTarget, AdapterControl, AdapterTarget, ErasedTopic, TopicId};
pub use crate::logger::{init, init_with};

pub mod prelude {
    pub use crate::{
        ActionStatic, Adapter, AdapterError, AdapterHandle, AdapterResult, AdapterStatic, Bus,
        BusTyped, Context, ErasedTopic, Extensions, StartPolicy, TopicId, init, init_with,
    };
}
