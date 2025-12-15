// lib.rs

mod action_manager;
mod actions;
mod adapters;
mod adapters_manager;
mod bus;
mod context;
mod events;
mod hooks;
pub mod input;
mod launch;
mod logger;
mod plugin;
mod runtime;
pub mod sd_protocol;
mod sdpi;

// Public surface (root-level re-exports)
pub use crate::actions::{Action, ActionFactory, ActionId, ActionStatic};
pub use crate::adapters::{
    Adapter, AdapterError, AdapterHandle, AdapterResult, AdapterStatic, StartPolicy,
};
pub use crate::bus::{Bus, BusTyped};
pub use crate::context::{Context, Extensions, GlobalSettings};
pub use crate::events::{ActionTarget, AdapterControl, AdapterTarget, ErasedTopic, TopicId};
pub use crate::hooks::{AppHooks, HookEvent, HookFn};
pub use crate::launch::run_plugin;
pub use crate::launch::{LaunchArgError, LaunchArgs, parse_from, parse_launch_args};
pub use crate::logger::{init, init_with};
pub use crate::plugin::Plugin;
pub use crate::runtime::run_with_defaults;
pub use crate::sd_protocol::{SdClient, incoming, outgoing};
pub use crate::sdpi::{
    DataSourceGroup, DataSourceItem, DataSourceRequest, DataSourceResult, DataSourceResultItem,
};

pub mod prelude {
    pub use crate::actions::{Action, ActionFactory, ActionStatic};
    pub use crate::adapters::{
        Adapter, AdapterError, AdapterHandle, AdapterResult, AdapterStatic, StartPolicy,
    };
    pub use crate::bus::{Bus, BusTyped};
    pub use crate::context::{Context, Extensions, GlobalSettings};
    pub use crate::events::{ErasedTopic, TopicId};
    pub use crate::hooks::{AppHooks, HookEvent};
    pub use crate::launch::run_plugin;
    pub use crate::launch::{LaunchArgError, parse_launch_args};
    pub use crate::logger::{init, init_with};
    pub use crate::plugin::Plugin;
    pub use crate::runtime::run_with_defaults;
    pub use crate::sd_protocol::{SdClient, incoming, outgoing};
    pub use crate::sdpi::{
        DataSourceGroup, DataSourceItem, DataSourceRequest, DataSourceResult, DataSourceResultItem,
    };
    pub use crate::simple_action_factory;
}
