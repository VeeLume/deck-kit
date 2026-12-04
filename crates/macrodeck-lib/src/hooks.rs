// hooks.rs — what a Macro Deck plugin's hooks can observe.

use deck_core::{AdapterControl, AdapterTarget, ErasedTopic, HookKind};
use serde_json::Value;

/// Everything a hook can observe. All hooks run on the runtime thread, in order.
#[non_exhaustive]
pub enum HookEvent<'a> {
    // Lifecycle
    Init,
    Exit,

    // Session
    /// A session is open (`resumed`: the previous one was resumed, state kept).
    SessionOpened {
        resumed: bool,
        negotiated_version: i32,
    },
    /// The session dropped; the runtime is reconnecting.
    SessionLost,
    /// A `host.state` push: `api` names the host API (`config`, `deck`, `http`, …);
    /// `data` is its snapshot (`Null` for pure invalidations such as `config`).
    HostState {
        api: &'a str,
        data: &'a Value,
    },
    /// The user saved or removed a config entry (the setup flow's result): read the
    /// entries again with `cx.md().config_entries()`. Fired before the `HostState` for
    /// `config`. The handler runs on the runtime thread, so hand the (blocking) reads to a
    /// thread of their own.
    ConfigChanged,
    /// The plugin's bundled icon packs can be looked up for this connection
    /// (`cx.md().plugin_icon_resource(..)`). Fired once after every `SessionOpened`: at once
    /// for an installed plugin, whose packs came with its package, and in a development run
    /// once the runtime's `icon-packs/sync-bundled` is through (`changed`: the host added,
    /// replaced or removed a pack; a run with `watch` fires it again after each re-sync).
    /// A sync that failed fires it too, with the reason logged, so lookups may still answer
    /// `None`. Runs on the runtime thread: hand host calls to a thread of their own.
    IconPacksReady {
        changed: bool,
    },

    // Runtime mirrors
    ActionNotify(&'a ErasedTopic),
    AdapterNotify(&'a AdapterTarget, &'a ErasedTopic),
    AdapterControl(&'a AdapterControl),
}

/// Marker naming [`HookEvent`] as the Macro Deck hook event type.
#[doc(hidden)]
pub enum MacroDeck {}

impl HookKind for MacroDeck {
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
pub type AppHooks = deck_core::Hooks<MacroDeck>;

pub type HookFn = deck_core::HookFn<MacroDeck>;
