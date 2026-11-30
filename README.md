<!-- Improved compatibility of back to top link -->

<a id="readme-top"></a>

<!-- PROJECT SHIELDS -->

[![Contributors][contributors-shield]][contributors-url]
[![Forks][forks-shield]][forks-url]
[![Stargazers][stars-shield]][stars-url]
[![Issues][issues-shield]][issues-url]
[![project\_license][license-shield]][license-url]

<div align="center">

<h3 align="center">deck-kit</h3>

  <p align="center">
    Rust libraries for building Elgato Stream Deck and Macro Deck 3 plugins
    <br />
    <a href="https://github.com/veelume/deck-kit/issues/new?labels=bug&template=bug-report---.md">Report Bug</a>
    &middot;
    <a href="https://github.com/veelume/deck-kit/issues/new?labels=enhancement&template=feature-request---.md">Request Feature</a>
  </p>
</div>

<details>
  <summary>Table of Contents</summary>
  <ol>
    <li><a href="#about-the-project">About the project</a></li>
    <li><a href="#getting-started">Getting started</a></li>
    <li><a href="#shared-and-platform-code">Shared and platform code</a></li>
    <li><a href="#examples">Examples</a></li>
    <li><a href="#shared-building-blocks">Shared building blocks</a></li>
    <li><a href="#stream-deck">Stream Deck</a></li>
    <li><a href="#macro-deck">Macro Deck</a></li>
    <li><a href="#one-plugin-both-platforms">One plugin, both platforms</a></li>
    <li><a href="#contributing">Contributing</a></li>
    <li><a href="#license">License</a></li>
  </ol>
</details>

## About the project

**deck-kit** is a Rust workspace for deck-controller plugins: a platform-neutral core
and one framework crate per host application.

| Crate | What it is |
|-------|-----------|
| `streamdeck-lib` | Elgato Stream Deck plugins over the Stream Deck WebSocket API |
| `macrodeck-lib` | Macro Deck 3 plugins over the out-of-process `macrodeck.plugin.v1` protocol: actions (execute, dynamic options, button state and icon), variables, events, setup flows and their stored config, the plugin icon, hardware devices and their layouts, logs forwarded to the host. Passes the official `macrodeck-plugin test` conformance suite |
| `deck-core` | Platform-neutral: topics, the bus, adapters, extensions, the shared `Context`, typed settings, the shared runtime core, logging |
| `deck-input` | Keyboard and mouse input simulation (Windows `SendInput`) and its adapter |
| `deck-macros`, `macrodeck-macros`, `streamdeck-views-macros` | Proc macros behind `#[derive(ActionSettings)]`, `#[derive(ActionParams)]` and the Stream Deck protocol views |

Plain threads throughout, no async runtime. Windows only: plugins run as child processes
of the Stream Deck or Macro Deck application on Windows.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## Getting started

### Prerequisites

* [Rust](https://www.rust-lang.org/tools/install) (edition 2024)
* Windows

### Installation

The crates are git dependencies pinned to a tag. Depend on the platform crate only;
`deck-core` and `deck-input` come through its re-exports.

```toml
[dependencies]
# a Stream Deck plugin
streamdeck-lib = { git = "https://github.com/veelume/deck-kit", tag = "v0.7.0" }
# or a Macro Deck plugin
macrodeck-lib = { git = "https://github.com/veelume/deck-kit", tag = "v0.7.0" }
```

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## Shared and platform code

A plugin has the same four parts on both platforms. Three of them are `deck-core` and
identical on both; what differs is the **action** and how the plugin talks to its host.

| Part | Shared (`deck-core`) | Stream Deck (`streamdeck-lib`) | Macro Deck (`macrodeck-lib`) |
|------|----------------------|--------------------------------|------------------------------|
| Topics (pub/sub) | `TopicId`, `ErasedTopic`, `Bus`, `BusTyped` | | |
| Adapters (background threads) | `Adapter`, `AdapterHandle`, `StartPolicy` | `OnAppLaunch` starts on `ApplicationsToMonitor` | `OnAppLaunch` never starts by itself |
| State (extensions) | `Extensions`, `cx.try_ext::<T>()` | | |
| Typed settings (reading) | `Settings`, `#[derive(ActionSettings)]` | | |
| Input simulation | `deck-input`: `InputAdapter`, `InputBusExt` | | |
| Logging | `init`, `init_with` (log file) | | plus forwarding to the host's log |
| Hooks | `Hooks<K>` | `HookEvent`: devices, apps, deep links, global settings | `HookEvent`: sessions, config changes, host state |
| Actions | `ActionStatic` (the id) | `Action`: one instance per key, `&mut self`, draws on the key | `Action`: one shared object, `&self`, the host asks it |
| Configuration form | | Property inspector HTML (+ `sdpi` datasources) | `Param`, `#[derive(ActionParams)]` |
| Host access | | `cx.sd()`, `cx.globals()`, `cx.sdpi()` (`SdContextExt`) | `cx.md()` (`MdContextExt`) |
| Plugin-wide config | | Global settings | Setup flow + stored config entries |
| Only here | | Dials, touch strip, titles, images, states | Variables, events, devices and layouts, button state and icon providers |
| Entry | `Plugin` builder, `run_plugin` | launch arguments from Stream Deck | environment from the Macro Deck supervisor |

Every platform crate re-exports the shared items in its `prelude`, so a single-platform
plugin imports one prelude and never names `deck-core`.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## Examples

One plugin, "hello", written for both platforms. Its shared half is a crate of its own, so
the split is enforced by the compiler: it depends on `deck-core` only and cannot reach
either platform.

| Path | Half | What it shows |
|------|------|---------------|
| [`examples/hello-shared`](examples/hello-shared/src/lib.rs) | **shared** | A topic and the adapter that publishes it, two extensions, a typed settings struct |
| [`crates/streamdeck-lib/examples/hello_streamdeck.rs`](crates/streamdeck-lib/examples/hello_streamdeck.rs) | **Stream Deck** | Per-key actions drawing titles and states, a property inspector datasource, global settings, input simulation, hooks |
| [`crates/macrodeck-lib/examples/hello_plugin.rs`](crates/macrodeck-lib/examples/hello_plugin.rs) | **Macro Deck** | Actions with forms, dynamic options, button state and icon, an item picker, variables, events, a setup flow, a device with key images |
| [`crates/macrodeck-lib/examples/mock_host.rs`](crates/macrodeck-lib/examples/mock_host.rs) | test tool | A scripted Macro Deck host that drives the Macro Deck example through the protocol |

```bash
cargo test -p hello-shared
cargo build -p streamdeck-lib --examples      # runs only when Stream Deck launches it
cargo build -p macrodeck-lib --examples
cargo run -p macrodeck-lib --example mock_host -- target/debug/examples/hello_plugin.exe
```

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## Shared building blocks

Everything in this section is `deck-core` and runs unchanged on both platforms. The
snippets use `streamdeck_lib::prelude::*`; with `macrodeck_lib::prelude::*` (or
`deck_core::prelude::*` in a shared crate) they are the same.

### Topics

```rust
use streamdeck_lib::prelude::*;

#[derive(Debug, Clone)]
pub struct VolumeChanged { pub level: u8 }

pub const VOLUME_CHANGED: TopicId<VolumeChanged> = TopicId::new("audio.volume-changed");

fn publish(cx: &Context) {
    let bus = cx.bus();
    bus.publish_t(VOLUME_CHANGED, VolumeChanged { level: 75 });         // actions + adapters subscribed
    bus.action_notify_all_t(VOLUME_CHANGED, VolumeChanged { level: 75 }); // all actions
    bus.action_notify_id_t("com.example.audio.volume", VOLUME_CHANGED, VolumeChanged { level: 50 });
    bus.adapters_notify_all_t(VOLUME_CHANGED, VolumeChanged { level: 0 });
}
```

An action subscribes with `fn topics(&self) -> &'static [&'static str] { &[VOLUME_CHANGED.name] }`
and reads the event in `on_notify` with `event.downcast(VOLUME_CHANGED)`. Only the
`on_notify` signature differs per platform (Stream Deck passes the key's context id).
`bus.action_notify_context_t` targets one Stream Deck key; Macro Deck has no per-key
contexts.

### Adapters

```rust
use crossbeam_channel::{Receiver, bounded, select, tick};
use std::{sync::Arc, time::Duration};
use streamdeck_lib::prelude::*;

pub struct Heartbeat;

impl AdapterStatic for Heartbeat {
    const NAME: &'static str = "hello.heartbeat";
}

impl Adapter for Heartbeat {
    fn name(&self) -> &'static str { Self::NAME }
    fn policy(&self) -> StartPolicy { StartPolicy::Eager }   // or OnAppLaunch, Manual
    fn topics(&self) -> &'static [&'static str] { &[] }      // topics delivered to `inbox`

    fn start(&self, _cx: &Context, bus: Arc<dyn Bus>, inbox: Receiver<Arc<ErasedTopic>>) -> AdapterResult {
        let (stop_tx, stop_rx) = bounded::<()>(1);
        let join = std::thread::spawn(move || {
            let ticker = tick(Duration::from_secs(5));
            loop {
                select! {
                    recv(ticker) -> _ => bus.publish_t(VOLUME_CHANGED, VolumeChanged { level: 75 }),
                    recv(inbox) -> msg => if msg.is_err() { break },
                    recv(stop_rx) -> _ => break,
                }
            }
        });
        Ok(AdapterHandle::from_crossbeam(join, stop_tx))
    }
}
```

`StartPolicy::Manual` adapters (and, on Macro Deck, `OnAppLaunch` ones) are started and
stopped with `bus.adapter(AdapterControl::Start(..))` / `Stop(..)`.

### Extensions

```rust
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Lights(Mutex<Vec<String>>);

// register:  Plugin::new().add_extension(Arc::new(Lights::default()))
// use:       if let Some(lights) = cx.try_ext::<Lights>() { ... }
//            let lights = cx.exts().require::<Lights>();   // panics if not registered
```

For the backing type: `arc_swap::ArcSwap` for lock-free reads with rare replacements,
`parking_lot::RwLock` for frequent reads, `dashmap::DashMap` for per-key access.

### Typed settings

Both platforms hand an action the values the user configured as a JSON map (Stream Deck:
the key's settings, Macro Deck: the action's parameters). Read it into a struct:

```rust
use streamdeck_lib::prelude::*;

#[derive(ActionSettings, Default)]
struct MySettings {
    target: String,                 // key "target"
    #[setting(default = 400)]
    hold_threshold: u64,            // key "holdThreshold"
    #[setting(rename = "iconFile")]
    icon: Option<String>,
    #[setting(skip)]
    cached_label: Option<String>,   // not a setting
}

let s: MySettings = Settings::from(map).parse();
```

Keys are the camelCase field names; a missing or malformed value takes `default = ..`,
else `Default::default()`. Numbers and booleans sent as strings are accepted. Only
*reading* is shared: the form that produces the values is platform code.

### Input simulation

`deck-input` is re-exported as `streamdeck_lib::input` and `macrodeck_lib::input`.
Register the adapter, then publish combos on the bus:

```rust
use streamdeck_lib::input::{InputAdapter, InputBusExt, InputCombo, Key, Modifiers};

// Plugin::new().add_adapter(InputAdapter::new())

fn press(cx: &Context) {
    let bus = cx.bus();
    bus.execute(InputCombo::copy());                                   // Ctrl+C
    bus.execute(InputCombo::key(Key::KeyS).with(Modifiers::CONTROL | Modifiers::SHIFT));
    bus.execute_str("Ctrl+Alt+T");                                     // parsed
    bus.type_text("Hello");                                            // Unicode text
}
```

To run input directly instead of over the bus, use an executor
(`DefaultExecutor::new().execute(&combo)`, `RawInputExecutor` for key down/up and the
mouse) and `DefaultInputParser::new().parse_combo("Ctrl+C")`.

### Logging

`init(PLUGIN_ID)` writes a log file per run under `%APPDATA%\<plugin id>` and keeps
the last four runs; `init_with(id, prefix, keep)` customises it. Hold the returned guard until
the plugin exits. On Macro Deck, `macrodeck_lib::init` also forwards `tracing` output to
the host's log viewer. Use the `tracing` macros everywhere.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## Stream Deck

On Stream Deck each key is an instance of its action: it receives the key's events and
draws on the key.

### A minimal plugin

```rust
use streamdeck_lib::prelude::*;

const PLUGIN_ID: &str = "com.example.hello";

#[derive(Default)]
struct HelloAction { presses: u32 }

impl ActionStatic for HelloAction {
    const ID: &'static str = "com.example.hello.action";   // the manifest's action UUID
}

impl Action for HelloAction {
    fn id(&self) -> &str { Self::ID }

    fn key_down(&mut self, cx: &Context, ev: &incoming::KeyDown) {
        self.presses += 1;
        cx.sd().set_title_simple(ev.context, format!("#{}", self.presses));
        cx.sd().show_ok(ev.context);
    }
}

fn main() -> anyhow::Result<()> {
    let _guard = init(PLUGIN_ID);
    let plugin = Plugin::new().add_action(ActionFactory::default_of::<HelloAction>());
    run_plugin(plugin)
}
```

### Action lifecycle

| Method | When |
|--------|------|
| `init` / `teardown` | Instance created / destroyed |
| `will_appear` / `will_disappear` | Key becomes visible / leaves the deck |
| `key_down` / `key_up` | Key press / release |
| `dial_down` / `dial_up` / `dial_rotate` / `touch_tap` | Stream Deck + encoders and touch strip |
| `did_receive_settings` | The property inspector changed a setting |
| `property_inspector_did_appear` / `_did_disappear` | Property inspector opened / closed |
| `did_receive_sdpi_request` | sdpi-components datasource request |
| `did_receive_property_inspector_message` | Any other property inspector message |
| `on_global_event` | Every Stream Deck event, unfiltered |
| `on_notify` | A topic event |

Event views expose their payload fields directly: `ev.context`, `ev.settings`,
`ev.ticks` (dial), and so on.

### Talking to Stream Deck (`cx.sd()`)

```rust
let sd = cx.sd();
sd.set_title_simple(ctx, "Hello");
sd.set_title(ctx, Some("Multi".into()), Some(0), Some(outgoing::Target::Both));
sd.clear_title(ctx);
sd.set_image_b64(ctx, "data:image/png;base64,...");
sd.set_state(ctx, 1);
sd.set_settings(ctx, settings_map);
sd.get_settings(ctx);
sd.set_feedback(ctx, serde_json::json!({ "value": "75%", "indicator": { "value": 75 } }));
sd.set_feedback_layout(ctx, "$X1");
sd.set_trigger_description(ctx, Some("Long touch".into()), Some("Push".into()), Some("Rotate".into()), Some("Touch".into()));
sd.show_ok(ctx);
sd.show_alert(ctx);
sd.send_to_property_inspector(ctx, serde_json::json!({ "message": "hi" }));
sd.switch_to_profile(device, Some("Profile".into()), None);
sd.open_url("https://example.com");
sd.log_message("visible in the Stream Deck log");
```

### Global settings (`cx.globals()`)

Plugin-wide values, kept by Stream Deck and synced on every write:

```rust
let globals = cx.globals();
let value = globals.get("key");
let all = globals.snapshot();
globals.set("counter", serde_json::json!(42));
globals.set_many([("name", serde_json::json!("Ada")), ("enabled", serde_json::json!(true))]);
globals.delete("old_key");
globals.with_mut(|map| {                       // one push for several edits
    map.insert("a".into(), serde_json::json!(1));
    map.remove("b");
});
```

### Property inspector

Property inspectors are HTML in the `.sdPlugin` folder using sdpi-components (bundled
locally). A dynamic list asks the action:

```html
<sdpi-select setting="light" datasource="getLights" hot-reload></sdpi-select>
```

```rust
fn did_receive_sdpi_request(&mut self, cx: &Context, req: &DataSourceRequest<'_>) {
    if req.event == "getLights" {
        cx.sdpi().reply(req, [
            DataSourceResultItem::Item(DataSourceItem { disabled: None, label: Some("Kitchen".into()), value: "kitchen".into() }),
            DataSourceResultItem::Group(DataSourceGroup {
                label: Some("Office".into()),
                children: vec![DataSourceItem { disabled: None, label: Some("Desk".into()), value: "desk".into() }],
            }),
        ]);
    }
}
```

### Hooks

```rust
let hooks = AppHooks::new().append(|cx, ev| match ev {
    HookEvent::Init | HookEvent::Exit | HookEvent::Tick => {}
    HookEvent::ApplicationDidLaunch(app) => tracing::info!("launched: {app}"),
    HookEvent::DeviceDidConnect(id, info) => tracing::info!("{id}: {}x{}", info.size.columns, info.size.rows),
    HookEvent::DidReceiveGlobalSettings(settings) => tracing::debug!(?settings),
    HookEvent::DidReceiveDeepLink(url) => tracing::info!("deep link {url}"),
    HookEvent::Incoming(_) | HookEvent::Outgoing(_) => {}   // raw protocol traffic
    _ => {}
});
let plugin = Plugin::new().set_hooks(hooks);
```

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## Macro Deck

On Macro Deck the button belongs to the user: an action is a step in the button's flow,
there is one shared action object, and the host *asks* it, each time with the parameters
the user configured.

```rust
use macrodeck_lib::prelude::*;

const PLUGIN_ID: &str = "com.example.hello";

#[derive(ActionSettings, ActionParams)]
struct GreetSettings {
    #[param(label = "Name", required)]
    #[setting(default = "world")]
    name: String,
}

struct SayHello;

impl ActionStatic for SayHello {
    const ID: &'static str = "say-hello";   // local id; Macro Deck qualifies it with the plugin id
}

impl Action for SayHello {
    fn id(&self) -> &str { Self::ID }

    fn definition(&self) -> ActionDefinition {
        ActionDefinition::new("Say hello").params::<GreetSettings>()
    }

    fn execute(&self, cx: &Context, req: &ExecuteRequest) -> ActionResult {
        let s: GreetSettings = req.settings().parse();
        cx.md().notify("Hello", format!("Hello, {}!", s.name)).into()
    }
}

fn main() -> anyhow::Result<()> {
    let _guard = init(PLUGIN_ID);           // log file + forwarding to the host
    let plugin = Plugin::new()
        .identity("Hello", env!("CARGO_PKG_VERSION"))   // = manifest.json name/version
        .add_action(SayHello);
    run_plugin(plugin)
}
```

| `Action` method | When the host calls it |
|-----------------|------------------------|
| `definition` | On connect: name, parameters, what the action provides |
| `execute` | A flow reaches the action |
| `options` | A dynamic dropdown opens in the editor |
| `state` / `icon` / `icon_content` | Polled while a button follows the action |

Beyond actions, the `Plugin` builder takes `add_variables` (`VariableProvider`),
`add_events` (`EventProvider`), `setup_flow` (`SetupFlow`), `add_layout` and
`device_provider` (`DeviceProvider`). The Macro Deck example uses all of them, and
[`CLAUDE.md`](CLAUDE.md) ("Building a Macro Deck plugin") documents each with its rules.

The plugin is an executable named in `manifest.json` `entrypoints`. Started by hand
(`macrodeck-plugin run --executable <path>`, an IDE), it registers itself: it asks once to
be approved in Macro Deck (Developer Mode) and keeps the credential.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## One plugin, both platforms

Put the shared half in a crate of its own that depends on `deck-core` (and `deck-input`
if it simulates input) at **the same tag** as the platform crates, so cargo builds one
copy of it:

```toml
# shared/Cargo.toml
[dependencies]
deck-core = { git = "https://github.com/veelume/deck-kit", tag = "v0.7.0" }

# streamdeck/Cargo.toml                                  # macrodeck/Cargo.toml
[dependencies]                                           # [dependencies]
shared = { path = "../shared" }                          # shared = { path = "../shared" }
streamdeck-lib = { git = "...", tag = "v0.7.0" }         # macrodeck-lib = { git = "...", tag = "v0.7.0" }
```

The shared crate holds topics, adapters, extensions and settings structs; each platform
crate holds its actions, its configuration form and `main`, and registers the shared
adapters and extensions with its own `Plugin` builder. The [examples](#examples) are laid
out this way.

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## Contributing

Contributions are welcome: fork the repo, create a feature branch, and open a pull request.
Commits follow [Conventional Commits](https://www.conventionalcommits.org/) (the changelog is
generated from them). [`CLAUDE.md`](CLAUDE.md) describes the workspace layout and the rules
for each crate.

```bash
git config core.hooksPath .githooks      # fmt on commit, message check, checks before push
cargo test --workspace
cargo clippy --all-targets --all-features
```

<p align="right">(<a href="#readme-top">back to top</a>)</p>

## License

Distributed under the MIT OR Apache-2.0 License.
See [`LICENSE-MIT`](LICENSE-MIT) and [`LICENSE-APACHE`](LICENSE-APACHE).

`crates/macrodeck-lib/spec/` holds copies of Macro Deck's protocol specs under the Apache
License 2.0 (see its README).

## Acknowledgments

* [Elgato Stream Deck SDK](https://docs.elgato.com/streamdeck/sdk/references/websocket/plugin)
* [Macro Deck](https://github.com/Macro-Deck-App/Macro-Deck)

<p align="right">(<a href="#readme-top">back to top</a>)</p>

[contributors-shield]: https://img.shields.io/github/contributors/veelume/deck-kit.svg?style=for-the-badge
[contributors-url]: https://github.com/veelume/deck-kit/graphs/contributors
[forks-shield]: https://img.shields.io/github/forks/veelume/deck-kit.svg?style=for-the-badge
[forks-url]: https://github.com/veelume/deck-kit/network/members
[stars-shield]: https://img.shields.io/github/stars/veelume/deck-kit.svg?style=for-the-badge
[stars-url]: https://github.com/veelume/deck-kit/stargazers
[issues-shield]: https://img.shields.io/github/issues/veelume/deck-kit.svg?style=for-the-badge
[issues-url]: https://github.com/veelume/deck-kit/issues
[license-shield]: https://img.shields.io/github/license/veelume/deck-kit.svg?style=for-the-badge
[license-url]: https://github.com/veelume/deck-kit/blob/main/LICENSE-MIT
