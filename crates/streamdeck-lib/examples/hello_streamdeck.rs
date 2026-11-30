//! The Stream Deck half of the hello plugin.
//!
//! **Shared** (`examples/hello-shared`, used unchanged by the Macro Deck example in
//! `crates/macrodeck-lib/examples/hello_plugin.rs`): the heartbeat topic and its adapter,
//! the `Stats` and `Lights` extensions, and the typed `GreetSettings`. The input adapter
//! from `streamdeck_lib::input` (`deck-input`) is shared too: it is a `deck-core` adapter.
//!
//! **Stream Deck only** (this file): per-key actions (one instance per key, `&mut self`)
//! that draw on their key through `cx.sd()`, a property inspector datasource, global
//! settings, and Stream Deck hooks. The property inspector HTML and `manifest.json` live in
//! the plugin's `.sdPlugin` folder (not part of this example); the keys used here are
//! `name` and `light` (`<sdpi-textfield setting="name">`,
//! `<sdpi-select setting="light" datasource="getLights">`).
//!
//! It builds with `cargo build -p streamdeck-lib --examples`; it runs only when the Stream
//! Deck application launches it with its arguments (`-port`, `-pluginUUID`, ...).

// shared: the platform-neutral half
use hello_shared::{
    GreetSettings, HEARTBEAT, Heartbeat, HeartbeatAdapter, KNOWN_LIGHTS, Lights, Stats,
};
// Stream Deck only
use serde_json::json;
use std::sync::Arc;
use streamdeck_lib::input::{InputAdapter, InputBusExt, InputCombo};
use streamdeck_lib::prelude::*;

const PLUGIN_ID: &str = "com.example.hello-rust";

/// Stream Deck action UUIDs are the plugin id plus a suffix, as in `manifest.json`.
/// (A plugin crate writes `constcat::concat!(PLUGIN_ID, ".say-hello")`.)
const SAY_HELLO: &str = "com.example.hello-rust.say-hello";
const TOGGLE_LIGHT: &str = "com.example.hello-rust.toggle-light";
const COPY: &str = "com.example.hello-rust.copy";

/// A light was switched: every toggle key shows its light again. A topic can live on one
/// platform's side too; Macro Deck has no keys to repaint, its host polls `state`.
#[derive(Debug, Clone)]
pub struct LightSwitched;
pub const LIGHT_SWITCHED: TopicId<LightSwitched> = TopicId::new("hello.light-switched");

// ---- say hello -------------------------------------------------------------

/// Counts greetings on the key's title. One instance per key.
#[derive(Default)]
pub struct SayHello {
    settings: Option<GreetSettings>,
}

impl ActionStatic for SayHello {
    const ID: &'static str = SAY_HELLO;
}

impl Action for SayHello {
    fn id(&self) -> &str {
        Self::ID
    }

    fn topics(&self) -> &'static [&'static str] {
        &[HEARTBEAT.name]
    }

    fn will_appear(&mut self, cx: &Context, ev: &incoming::WillAppear) {
        // The key's settings map read into the shared settings struct.
        self.settings = Some(Settings::from(ev.settings).parse());
        cx.sd().set_title_simple(ev.context, "Hello");
    }

    fn did_receive_settings(&mut self, _cx: &Context, ev: &incoming::DidReceiveSettings) {
        self.settings = Some(Settings::from(ev.settings).parse());
    }

    fn key_down(&mut self, cx: &Context, ev: &incoming::KeyDown) {
        let greeting = self.settings.as_ref().map(GreetSettings::greeting);
        let n = cx.try_ext::<Stats>().map_or(0, |s| s.greet());
        tracing::info!(n, greeting = greeting.as_deref().unwrap_or("-"), "hello");
        // Stream Deck draws on the key itself...
        cx.sd().set_title_simple(ev.context, format!("#{n}"));
        cx.sd().show_ok(ev.context);
        // ...and keeps plugin-wide values in global settings (Macro Deck: a setup flow).
        cx.globals().set("greetings", json!(n));
    }

    fn on_notify(&mut self, cx: &Context, _ctx_id: &str, event: &ErasedTopic) {
        if let Some(Heartbeat(n)) = event.downcast(HEARTBEAT)
            && let Some(stats) = cx.try_ext::<Stats>()
        {
            stats.set_beats(*n);
        }
    }
}

// ---- toggle light ----------------------------------------------------------

/// The light this key switches: read like any settings struct. Its property inspector
/// is HTML; on Macro Deck the same key is declared with `#[derive(ActionParams)]`.
#[derive(ActionSettings, Default)]
struct LightSettings {
    light: String,
}

/// Switches a light and shows it as the key's state (0 off, 1 on).
#[derive(Default)]
pub struct ToggleLight {
    context: String,
    settings: LightSettings,
}

impl ActionStatic for ToggleLight {
    const ID: &'static str = TOGGLE_LIGHT;
}

impl ToggleLight {
    fn show(&self, cx: &Context) {
        if self.settings.light.is_empty() {
            return;
        }
        let on = cx
            .try_ext::<Lights>()
            .is_some_and(|l| l.is_on(&self.settings.light));
        cx.sd().set_state(&self.context, u8::from(on));
    }
}

impl Action for ToggleLight {
    fn id(&self) -> &str {
        Self::ID
    }

    fn topics(&self) -> &'static [&'static str] {
        &[LIGHT_SWITCHED.name]
    }

    fn will_appear(&mut self, cx: &Context, ev: &incoming::WillAppear) {
        self.context = ev.context.to_owned();
        self.settings = Settings::from(ev.settings).parse();
        self.show(cx);
    }

    fn did_receive_settings(&mut self, cx: &Context, ev: &incoming::DidReceiveSettings) {
        self.settings = Settings::from(ev.settings).parse();
        self.show(cx);
    }

    fn key_down(&mut self, cx: &Context, ev: &incoming::KeyDown) {
        let Some(lights) = cx.try_ext::<Lights>() else {
            return;
        };
        if self.settings.light.is_empty() {
            cx.sd().show_alert(ev.context);
            return;
        }
        let now_on = lights.toggle(&self.settings.light);
        tracing::info!(light = %self.settings.light, now_on, "toggled");
        // Every toggle key (this one included) shows its light again.
        cx.bus()
            .action_notify_id_t(Self::ID, LIGHT_SWITCHED, LightSwitched);
    }

    fn on_notify(&mut self, cx: &Context, _ctx_id: &str, event: &ErasedTopic) {
        if event.downcast(LIGHT_SWITCHED).is_some() {
            self.show(cx);
        }
    }

    /// The property inspector's `<sdpi-select datasource="getLights">` asks here.
    fn did_receive_sdpi_request(&mut self, cx: &Context, req: &DataSourceRequest<'_>) {
        if req.event == "getLights" {
            cx.sdpi().reply(
                req,
                KNOWN_LIGHTS.iter().map(|(id, label)| {
                    DataSourceResultItem::Item(DataSourceItem {
                        disabled: None,
                        label: Some(label.to_string()),
                        value: id.to_string(),
                    })
                }),
            );
        }
    }
}

// ---- copy ------------------------------------------------------------------

/// Presses Ctrl+C. Input goes over the bus to the (shared) `InputAdapter`.
#[derive(Default)]
pub struct Copy;

impl ActionStatic for Copy {
    const ID: &'static str = COPY;
}

impl Action for Copy {
    fn id(&self) -> &str {
        Self::ID
    }

    fn key_down(&mut self, cx: &Context, _ev: &incoming::KeyDown) {
        cx.bus().execute(InputCombo::copy());
    }
}

// ---- entry -----------------------------------------------------------------

fn main() -> anyhow::Result<()> {
    // A log file per run under %APPDATA%\<plugin id> (the last four are kept).
    let _guard = init(PLUGIN_ID);

    let hooks = AppHooks::new().append(|_cx, ev| match ev {
        HookEvent::Init => tracing::info!("plugin started"),
        HookEvent::DeviceDidConnect(id, info) => {
            tracing::info!(device = id, columns = info.size.columns, "deck connected");
        }
        HookEvent::DidReceiveGlobalSettings(settings) => {
            tracing::debug!(?settings, "global settings");
        }
        _ => {}
    });

    let plugin = Plugin::new()
        // shared: the same adapters and extensions the Macro Deck example registers
        .add_adapter(HeartbeatAdapter)
        .add_adapter(InputAdapter::new())
        .add_extension(Arc::new(Stats::default()))
        .add_extension(Arc::new(Lights::default()))
        // Stream Deck only
        .add_action(ActionFactory::default_of::<SayHello>())
        .add_action(ActionFactory::default_of::<ToggleLight>())
        .add_action(ActionFactory::default_of::<Copy>())
        .set_hooks(hooks);
    run_plugin(plugin)
}
