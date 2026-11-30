// lib.rs
//! Macro Deck 3 plugin framework over the out-of-process protocol (`macrodeck.plugin.v1`).
//!
//! Same shape as `streamdeck-lib`: a [`Plugin`] builder of actions, adapters, extensions
//! and hooks; `deck-core`'s shared [`Context`], bus and topics; Macro Deck access through
//! [`MdContextExt`] (`cx.md()`); and [`run_plugin`] as the entry point. Adapters and
//! extensions written against `deck-core` run here unchanged.
//!
//! Passes the official `macrodeck-plugin test` conformance suite for the `actions` kind.

mod action_ops;
mod action_registry;
mod actions;
mod bus;
mod capability;
mod context;
mod health;
mod hooks;
mod host_watch;
mod launch;
pub mod md_protocol;
mod plugin;
mod runtime;
mod session;

/// Typed action settings (`Settings`, `#[derive(ActionSettings)]`).
pub use deck_core::settings;
/// Keyboard/mouse input simulation (re-export of `deck-input`).
pub use deck_input as input;

// Public surface (root-level re-exports)
pub use crate::actions::{
    Action, ActionDefinition, ActionError, ActionParams, ActionResult, ActionStatic, CancelToken,
    CatalogItemKind, ExecuteRequest, IconContent, IconSnapshot, Interactions, OptionsRequest,
    OptionsResult, Param, ParamType, RiskCategory, StateDef, StateSnapshot,
};
pub use crate::context::{Context, Extensions, MdContextExt};
pub use crate::hooks::{AppHooks, HookEvent, HookFn};
pub use crate::launch::{LaunchConfig, Mode, run_plugin};
pub use crate::md_protocol::MdClient;
pub use crate::plugin::Plugin;
pub use deck_core::{
    ActionTarget, Adapter, AdapterControl, AdapterError, AdapterHandle, AdapterResult,
    AdapterStatic, AdapterTarget, Bus, BusTyped, ErasedTopic, StartPolicy, TopicId, init,
    init_with,
};

pub mod prelude {
    pub use crate::actions::{
        Action, ActionDefinition, ActionError, ActionParams, ActionResult, ActionStatic,
        CancelToken, CatalogItemKind, ExecuteRequest, IconContent, IconSnapshot, OptionsRequest,
        OptionsResult, Param, RiskCategory, StateDef, StateSnapshot,
    };
    pub use crate::context::{Context, Extensions, MdContextExt};
    pub use crate::hooks::{AppHooks, HookEvent};
    pub use crate::launch::run_plugin;
    pub use crate::md_protocol::MdClient;
    pub use crate::plugin::Plugin;
    pub use deck_core::settings::{ActionSettings, Settings};
    pub use deck_core::{
        Adapter, AdapterError, AdapterHandle, AdapterResult, AdapterStatic, Bus, BusTyped,
        ErasedTopic, StartPolicy, TopicId, init, init_with,
    };
}
