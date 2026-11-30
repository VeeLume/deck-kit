// lib.rs
//! Stream Deck plugin framework. Platform-neutral pieces (topics, bus, adapters,
//! extensions, `Context`, logging) come from `deck-core`; input simulation from
//! `deck-input`. Both are re-exported here so plugins only depend on this crate.

mod action_manager;
mod actions;
mod bus;
mod context;
mod hooks;
mod launch;
mod plugin;
mod runtime;
pub mod sd_protocol;
mod sdpi;

/// Typed action settings (`Settings`, `#[derive(ActionSettings)]`).
pub use deck_core::settings;
/// Keyboard/mouse input simulation (re-export of `deck-input`).
pub use deck_input as input;

// Public surface (root-level re-exports)
pub use crate::actions::{Action, ActionFactory, ActionId, ActionStatic};
pub use crate::context::{Context, Extensions, GlobalSettings, SdContextExt, Sdpi};
pub use crate::hooks::{AppHooks, HookEvent, HookFn};
pub use crate::launch::run_plugin;
pub use crate::launch::{LaunchArgError, LaunchArgs, parse_from, parse_launch_args};
pub use crate::plugin::Plugin;
pub use crate::runtime::run_with_defaults;
pub use crate::sd_protocol::{SdClient, incoming, outgoing};
pub use crate::sdpi::{
    DataSourceGroup, DataSourceItem, DataSourceRequest, DataSourceResult, DataSourceResultItem,
};
pub use deck_core::{
    ActionTarget, Adapter, AdapterControl, AdapterError, AdapterHandle, AdapterResult,
    AdapterStatic, AdapterTarget, Bus, BusTyped, ErasedTopic, StartPolicy, TopicId, init,
    init_with,
};

pub mod prelude {
    pub use crate::actions::{Action, ActionFactory, ActionStatic};
    pub use crate::context::{Context, Extensions, GlobalSettings, SdContextExt};
    pub use crate::hooks::{AppHooks, HookEvent};
    pub use crate::launch::run_plugin;
    pub use crate::launch::{LaunchArgError, parse_launch_args};
    pub use crate::plugin::Plugin;
    pub use crate::runtime::run_with_defaults;
    pub use crate::sd_protocol::{SdClient, incoming, outgoing};
    pub use crate::sdpi::{
        DataSourceGroup, DataSourceItem, DataSourceRequest, DataSourceResult, DataSourceResultItem,
    };
    pub use crate::simple_action_factory;
    pub use deck_core::settings::{ActionSettings, Settings};
    pub use deck_core::{
        Adapter, AdapterError, AdapterHandle, AdapterResult, AdapterStatic, Bus, BusTyped,
        ErasedTopic, StartPolicy, TopicId, init, init_with,
    };
}
