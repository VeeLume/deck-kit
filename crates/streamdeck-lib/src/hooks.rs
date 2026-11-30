// hooks.rs — what a Stream Deck plugin's hooks can observe.
use deck_core::{AdapterControl, AdapterTarget, ErasedTopic, HookKind};

use crate::{
    incoming::{DeviceInfo, IncomingEvent},
    outgoing::OutgoingEvent,
};

/// Everything that can be observed.
#[non_exhaustive]
#[derive(Debug)]
pub enum HookEvent<'a> {
    // SD lifecycle/raw
    Incoming(&'a IncomingEvent),
    ApplicationDidLaunch(&'a str),
    ApplicationDidTerminate(&'a str),
    DeviceDidConnect(&'a str, &'a DeviceInfo),
    DeviceDidDisconnect(&'a str),
    DeviceDidChange(&'a str, &'a DeviceInfo),
    DidReceiveDeepLink(&'a str),
    DidReceiveGlobalSettings(&'a serde_json::Map<String, serde_json::Value>),

    // Runtime mirrors
    Outgoing(&'a OutgoingEvent),
    ActionNotify(&'a ErasedTopic),
    AdapterNotify(&'a AdapterTarget, &'a ErasedTopic),
    AdapterControl(&'a AdapterControl),

    // Lifecycle
    Init,
    Exit,
    Tick,
}

/// Marker naming [`HookEvent`] as the Stream Deck hook event type.
#[doc(hidden)]
pub enum StreamDeck {}

impl HookKind for StreamDeck {
    type Event<'a> = HookEvent<'a>;

    fn init<'a>() -> HookEvent<'a> {
        HookEvent::Init
    }
    fn exit<'a>() -> HookEvent<'a> {
        HookEvent::Exit
    }
    fn action_notify<'a>(event: &'a ErasedTopic) -> HookEvent<'a> {
        HookEvent::ActionNotify(event)
    }
    fn adapter_notify<'a>(target: &'a AdapterTarget, event: &'a ErasedTopic) -> HookEvent<'a> {
        HookEvent::AdapterNotify(target, event)
    }
    fn adapter_control<'a>(ctl: &'a AdapterControl) -> HookEvent<'a> {
        HookEvent::AdapterControl(ctl)
    }
}

/// A tiny bus of closures: `AppHooks::new().append(|cx, ev| match ev { .. })`.
pub type AppHooks = deck_core::Hooks<StreamDeck>;

pub type HookFn = deck_core::HookFn<StreamDeck>;
