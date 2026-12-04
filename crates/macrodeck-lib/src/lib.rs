// lib.rs
//! Macro Deck 3 plugin framework over the out-of-process protocol (`macrodeck.plugin.v1`).
//!
//! Same shape as `streamdeck-lib`: a [`Plugin`] builder of actions, adapters, extensions
//! and hooks; `deck-core`'s shared [`Context`], bus and topics; Macro Deck access through
//! [`MdContextExt`] (`cx.md()`); and [`run_plugin`] as the entry point. Adapters and
//! extensions written against `deck-core` run here unchanged.
//!
//! Capability kinds: `actions` (execute, dynamic options, button state and icon),
//! `variables` ([`VariableProvider`]), `events` ([`EventProvider`]), `config-flow`
//! ([`SetupFlow`], with the stored entries read through [`MdClient`]), `icons` (the
//! manifest's icon), `layout-provider` ([`Layout`]) and `device-provider`
//! ([`DeviceProvider`]: hardware decks, with surfaces, key images and presses) and `ui`
//! ([`UiProvider`]: the dialogs an action opens). [`init`] also forwards the plugin's
//! `tracing` output to the host's log. Passes the official `macrodeck-plugin test` conformance suite.

mod bus;
mod capability;
mod context;
mod health;
mod hooks;
mod host_log;
mod host_watch;
mod icon_packs;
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
pub use crate::capability::actions::{
    Action, ActionDefinition, ActionError, ActionParams, ActionResult, ActionStatic, CancelToken,
    CatalogItemKind, ExecuteRequest, IconContent, IconRef, IconSnapshot, Interactions,
    OptionsRequest, OptionsResult, Param, ParamType, RiskCategory, StateDef, StateSnapshot,
};
pub use crate::capability::devices::{
    Device, DeviceIcon, DeviceInteraction, DevicePresence, DeviceProvider, DeviceRegistration,
    DeviceSession, DeviceSurface, InteractionKind, InteractionResult, KeyImage, SurfaceAppearance,
    SurfaceFolder, SurfaceLabel, SurfaceLayout, SurfaceProfile, SurfaceWidget,
    reasons as interaction_reasons,
};
pub use crate::capability::events::{EventDefinition, EventProvider};
pub use crate::capability::layouts::{
    KeyImageEncoding, KeyImageFormat, Layout, LayoutGrid, LayoutRegion, LayoutRegistration,
    LayoutVisuals,
};
pub use crate::capability::setup::{
    ConfigEntry, FlowContext, FlowInput, FlowResult, FlowStep, FlowValue, SetupFlow,
    SetupFlowProvider,
};
/// The sizes and colours of the default-styled nodes (`UiNode::choice`, `::heading`, …).
pub use crate::capability::ui::style as ui_style;
pub use crate::capability::ui::{
    Align, ConfigEntryPoint, Direction, Justify, Length, Modal, ModalOutcome, PatchOp, SessionMode,
    SurfaceKind, TextRole, TextWeight, UiEvent, UiEventKind, UiNode, UiOrigin, UiProvider,
    UiResource, UiSurface, UiSurfaceKind, UiUpdate, UiView,
};
pub use crate::capability::variables::{
    VariableDefinition, VariableProvider, VariableReading, VariableType, VariableValue,
    WriteResult, semantic_kind,
};
pub use crate::capability::widget_types::{
    StoredWidget, TilePresses, WidgetConfig, WidgetType, WidgetTypeRegistration,
};
pub use crate::context::{Context, Extensions, MdContextExt};
pub use crate::hooks::{AppHooks, HookEvent, HookFn};
pub use crate::host_log::{HostLogLayer, host_log_layer, init, init_with};
pub use crate::icon_packs::bundled_icon_pack_path;
pub use crate::launch::{LaunchConfig, Mode, plugin_dir, run_plugin};
pub use crate::md_protocol::MdClient;
pub use crate::plugin::Plugin;
pub use deck_core::{
    ActionTarget, Adapter, AdapterControl, AdapterError, AdapterHandle, AdapterResult,
    AdapterStatic, AdapterTarget, Bus, BusTyped, ErasedTopic, StartPolicy, TopicId,
};

pub mod prelude {
    pub use crate::capability::actions::{
        Action, ActionDefinition, ActionError, ActionParams, ActionResult, ActionStatic,
        CancelToken, CatalogItemKind, ExecuteRequest, IconContent, IconRef, IconSnapshot,
        OptionsRequest, OptionsResult, Param, RiskCategory, StateDef, StateSnapshot,
    };
    pub use crate::capability::devices::{
        Device, DeviceIcon, DeviceInteraction, DevicePresence, DeviceProvider, DeviceSession,
        DeviceSurface, InteractionKind, InteractionResult, KeyImage, SurfaceWidget,
    };
    pub use crate::capability::events::{EventDefinition, EventProvider};
    pub use crate::capability::layouts::{
        KeyImageEncoding, KeyImageFormat, Layout, LayoutGrid, LayoutRegion, LayoutVisuals,
    };
    pub use crate::capability::setup::{
        ConfigEntry, FlowContext, FlowInput, FlowResult, FlowStep, FlowValue, SetupFlow,
        SetupFlowProvider,
    };
    pub use crate::capability::ui::{
        Align, Direction, Justify, Length, Modal, ModalOutcome, PatchOp, SessionMode, SurfaceKind,
        TextRole, TextWeight, UiEvent, UiEventKind, UiNode, UiOrigin, UiProvider, UiResource,
        UiSurface, UiSurfaceKind, UiUpdate, UiView,
    };
    pub use crate::capability::variables::{
        VariableDefinition, VariableProvider, VariableReading, VariableType, VariableValue,
        WriteResult, semantic_kind,
    };
    pub use crate::capability::widget_types::{TilePresses, WidgetConfig, WidgetType};
    pub use crate::context::{Context, Extensions, MdContextExt};
    pub use crate::hooks::{AppHooks, HookEvent};
    pub use crate::host_log::{init, init_with};
    pub use crate::launch::run_plugin;
    pub use crate::md_protocol::MdClient;
    pub use crate::plugin::Plugin;
    pub use deck_core::settings::{ActionSettings, Settings};
    pub use deck_core::{
        Adapter, AdapterError, AdapterHandle, AdapterResult, AdapterStatic, Bus, BusTyped,
        ErasedTopic, StartPolicy, TopicId,
    };
}
