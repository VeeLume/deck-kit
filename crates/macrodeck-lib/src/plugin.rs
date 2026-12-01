// plugin.rs — the `Plugin` builder, mirroring streamdeck-lib's.

use deck_core::{Adapter, Extensions};
use std::sync::Arc;

use crate::capability::actions::Action;
use crate::capability::devices::DeviceProvider;
use crate::capability::events::EventProvider;
use crate::capability::layouts::Layout;
use crate::capability::setup::SetupFlowProvider;
use crate::capability::ui::UiProvider;
use crate::capability::variables::VariableProvider;
use crate::capability::widget_types::WidgetType;
use crate::hooks::AppHooks;

/// The assembled plugin: actions, variables, adapters, hooks, and extensions.
pub struct Plugin {
    pub(crate) name: Option<String>,
    pub(crate) version: String,
    pub(crate) actions: Vec<Arc<dyn Action>>,
    pub(crate) variables: Vec<Arc<dyn VariableProvider>>,
    pub(crate) events: Vec<Arc<dyn EventProvider>>,
    pub(crate) setup: Option<SetupFlowProvider>,
    pub(crate) layouts: Vec<Layout>,
    pub(crate) devices: Option<Arc<dyn DeviceProvider>>,
    pub(crate) ui: Option<Arc<dyn UiProvider>>,
    pub(crate) widget_types: Vec<WidgetType>,
    pub(crate) adapters: Vec<Arc<dyn Adapter + Send + Sync>>,
    pub(crate) exts: Extensions,
    pub(crate) hooks: AppHooks,
}

impl Default for Plugin {
    fn default() -> Self {
        Self {
            name: None,
            version: "0.0.0".into(),
            actions: vec![],
            variables: vec![],
            events: vec![],
            setup: None,
            layouts: vec![],
            devices: None,
            ui: None,
            widget_types: vec![],
            adapters: vec![],
            exts: Extensions::new(),
            hooks: AppHooks::new(),
        }
    }
}

impl Plugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// Name and version the plugin reports to the host and on `/_macrodeck/info`. Keep them
    /// equal to `manifest.json` (`env!("CARGO_PKG_VERSION")` for the version).
    pub fn identity(mut self, name: impl Into<String>, version: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self.version = version.into();
        self
    }

    /// Add an action type (chainable).
    pub fn add_action<A: Action>(mut self, a: A) -> Self {
        self.actions.push(Arc::new(a));
        self
    }

    /// Add an action you already hold in an Arc (chainable).
    pub fn add_action_arc(mut self, a: Arc<dyn Action>) -> Self {
        self.actions.push(a);
        self
    }

    /// Add a variable provider (chainable). Several may be added; their variables are
    /// offered together.
    pub fn add_variables<P: VariableProvider>(mut self, provider: P) -> Self {
        self.variables.push(Arc::new(provider));
        self
    }

    /// Add a variable provider you already hold in an Arc (chainable).
    pub fn add_variables_arc(mut self, provider: Arc<dyn VariableProvider>) -> Self {
        self.variables.push(provider);
        self
    }

    /// Declare events the plugin raises (the `events` kind); see [`EventProvider`].
    pub fn add_events<P: EventProvider>(mut self, provider: P) -> Self {
        self.events.push(Arc::new(provider));
        self
    }

    pub fn add_events_arc(mut self, provider: Arc<dyn EventProvider>) -> Self {
        self.events.push(provider);
        self
    }

    /// The plugin's setup flow (the `config-flow` kind): what the user fills in once,
    /// stored as config entries. A plugin has at most one; a later call replaces it.
    pub fn setup_flow(mut self, provider: SetupFlowProvider) -> Self {
        self.setup = Some(provider);
        self
    }

    /// Offer a layout (the `layout-provider` kind): what one hardware model's surface is.
    /// The runtime registers it with every session; a device names it with
    /// [`Device::layout`](crate::Device::layout). A layout only known later goes through
    /// `cx.md().register_layout(..)`, in a plugin that has a device provider or at least
    /// one layout here (without either the kind is not declared).
    pub fn add_layout(mut self, layout: Layout) -> Self {
        self.layouts.push(layout);
        self
    }

    /// Bring devices into Macro Deck (the `device-provider` kind): the provider renders
    /// the sessions the host opens for the devices the plugin registers with
    /// `cx.md().register_device(..)`. Pass `()` to register devices and render nothing.
    /// A plugin has at most one; a later call replaces it.
    pub fn device_provider<P: DeviceProvider>(mut self, provider: P) -> Self {
        self.devices = Some(Arc::new(provider));
        self
    }

    /// Serve views Macro Deck renders (the `ui` kind): the dialogs an action opens with
    /// [`Interactions::show_modal`](crate::Interactions::show_modal). A plugin has at most
    /// one; a later call replaces it.
    pub fn ui_provider<P: UiProvider>(mut self, provider: P) -> Self {
        self.ui = Some(Arc::new(provider));
        self
    }

    /// Offer a kind of deck tile (the `widget-type-provider` kind). The runtime registers
    /// it with every session; the tiles are drawn by the [`ui_provider`](Self::ui_provider),
    /// which declares the `widget` surface and builds a view for each widget. A type only
    /// known later goes through `cx.md().register_widget_type(..)`, in a plugin that has
    /// at least one here (without one the kind is not declared).
    pub fn add_widget_type(mut self, widget_type: WidgetType) -> Self {
        self.widget_types.push(widget_type);
        self
    }

    /// Add an adapter by value (chainable).
    pub fn add_adapter<A>(mut self, a: A) -> Self
    where
        A: Adapter + Send + Sync + 'static,
    {
        self.adapters.push(Arc::new(a));
        self
    }

    /// Add an adapter you already have in an Arc (chainable).
    pub fn add_adapter_arc(mut self, a: Arc<dyn Adapter + Send + Sync>) -> Self {
        self.adapters.push(a);
        self
    }

    /// Register a typed extension (chainable).
    pub fn add_extension<T>(self, value: Arc<T>) -> Self
    where
        T: Send + Sync + 'static,
    {
        self.exts.provide::<T>(value);
        self
    }

    /// Replace the entire Extensions set (chainable).
    pub fn set_extensions(mut self, exts: Extensions) -> Self {
        self.exts = exts;
        self
    }

    /// Provide configured hooks (chainable).
    pub fn set_hooks(mut self, hooks: AppHooks) -> Self {
        self.hooks = hooks;
        self
    }
}
