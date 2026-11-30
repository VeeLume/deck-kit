// capability/events/mod.rs — events a plugin raises (the `events` capability kind).
//!
//! An [`EventProvider`] declares which events exist; `cx.md().publish_event(..)` says one
//! just happened. The user reacts with a trigger in Macro Deck, can narrow it with the
//! event's configuration parameters (which scene, which device) and use the values the
//! occurrence carries in the flow it runs.
//!
//! These events are for the user's automation. To tell other parts of the plugin that
//! something happened, publish a topic on the bus instead.
//!
//! ```
//! use macrodeck_lib::prelude::*;
//!
//! struct Studio;
//!
//! impl EventProvider for Studio {
//!     fn events(&self, _cx: &Context) -> Vec<EventDefinition> {
//!         vec![
//!             EventDefinition::new("scene-changed", "Scene changed")
//!                 .category("Scenes")
//!                 .param(Param::dynamic_choice("sceneId", "Scene").placeholder("Any scene"))
//!                 .payload(Param::text("sceneId", "Scene id"))
//!                 .payload(Param::text("sceneName", "Scene")),
//!         ]
//!     }
//!
//!     fn options(&self, _cx: &Context, _event_id: &str, req: &OptionsRequest) -> OptionsResult {
//!         match req.parameter.as_str() {
//!             "sceneId" => OptionsResult::new([("intro".into(), "Intro".into())]),
//!             _ => OptionsResult::default(),
//!         }
//!     }
//! }
//!
//! // Later, from an adapter that watches the studio:
//! // cx.md().publish_event("scene-changed", &json!({ "sceneId": "intro", "sceneName": "Intro" }));
//! ```

pub(crate) mod client;
pub(crate) mod ops;
pub(crate) mod registry;

use deck_core::Context;

use crate::capability::actions::{ActionParams, OptionsRequest, OptionsResult, Param};
use crate::capability::events::ops::EventDescriptor;

/// Supplies the plugin's events. Register with [`Plugin::add_events`](crate::Plugin::add_events);
/// several providers are merged into one catalogue.
pub trait EventProvider: Send + Sync + 'static {
    /// The events that exist. Read when a session opens and after
    /// `cx.md().events_changed()`; build it from state you already hold.
    fn events(&self, cx: &Context) -> Vec<EventDefinition>;

    /// The name the trigger editor groups these events under. The first provider that
    /// names one wins; without any, the plugin's name.
    fn provider_name(&self) -> Option<String> {
        None
    }

    /// Fill a [`Param::dynamic_choice`] configuration parameter of `event_id` while the
    /// user edits a trigger. `req.parameters` is the (possibly unfinished) draft; keep it
    /// cheap and answer from state you already hold.
    fn options(&self, _cx: &Context, _event_id: &str, _req: &OptionsRequest) -> OptionsResult {
        OptionsResult::default()
    }
}

/// One event a provider can raise (`EventDescriptorDto` on the wire).
#[derive(Debug, Clone)]
pub struct EventDefinition {
    id: String,
    name: String,
    description: Option<String>,
    category: Option<String>,
    icon_name: Option<String>,
    params: Vec<Param>,
    payload: Vec<Param>,
}

impl EventDefinition {
    /// `id` is persisted in every trigger that uses the event: stable lowercase
    /// kebab-case, never renamed, unique within the plugin.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            description: None,
            category: None,
            icon_name: None,
            params: Vec::new(),
            payload: Vec::new(),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    /// Groups events in the trigger editor's picker ("Recording", "Playback").
    pub fn category(mut self, text: impl Into<String>) -> Self {
        self.category = Some(text.into());
        self
    }

    /// The name of an icon Macro Deck already ships, shown next to the event.
    pub fn icon(mut self, name: impl Into<String>) -> Self {
        self.icon_name = Some(name.into());
        self
    }

    /// A configuration parameter: authored by the user on the trigger to narrow which
    /// occurrences it reacts to.
    pub fn param(mut self, p: Param) -> Self {
        self.params.push(p);
        self
    }

    /// Configuration parameters from a `#[derive(ActionParams)]` struct.
    pub fn params<T: ActionParams>(mut self) -> Self {
        self.params.extend(T::params());
        self
    }

    /// A value each occurrence carries, by the key `publish_event` uses for it. Never shown
    /// as an input: it is what the user can insert into the triggered flow.
    pub fn payload(mut self, p: Param) -> Self {
        self.payload.push(p);
        self
    }

    /// Payload values from a `#[derive(ActionParams)]` struct; publish an instance of the
    /// same struct (with `#[serde(rename_all = "camelCase")]`) so the keys agree.
    pub fn payload_params<T: ActionParams>(mut self) -> Self {
        self.payload.extend(T::params());
        self
    }

    pub(crate) fn has_dynamic_options(&self) -> bool {
        self.params.iter().any(Param::has_dynamic_options)
    }

    pub(crate) fn descriptor(&self) -> EventDescriptor {
        EventDescriptor {
            local_id: self.id.clone(),
            name: self.name.clone(),
            description: self.description.clone(),
            category: self.category.clone(),
            icon_name: self.icon_name.clone(),
            delivery_kind: crate::capability::events::ops::DeliveryKind::Push,
            configuration_parameters: self.params.clone(),
            payload_parameters: self.payload.clone(),
        }
    }
}
