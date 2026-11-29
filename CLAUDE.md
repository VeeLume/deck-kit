# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) and other coding agents when working with this repository.

## Project Overview

**deck-kit** is a Rust workspace for building deck-controller plugins. It holds a platform-neutral core and one framework crate per host application:

- **`streamdeck-lib`** — Elgato Stream Deck plugins over the Stream Deck WebSocket API. A plugin runs as a **child process of the Stream Deck application** on **Windows**, communicating over a local WebSocket.
- **`macrodeck-lib`** — Macro Deck 3 plugins over the out-of-process `macrodeck.plugin.v1` protocol (HTTP bootstrap + WebSocket). Built on `deck-core` like `streamdeck-lib`; `actions` kind so far; passes the official `macrodeck-plugin test` conformance suite.

This file documents two things:

- **Working *on* the framework** — the workspace layout and public surface (the next section).
- **Building a plugin *with* the framework** — the Stream Deck plugin-author guide ("Building a plugin" onward) and the Macro Deck differences ("Building a Macro Deck plugin"). Plugins built on this lib pull these conventions in via a `CLAUDE.local.md` `@import`, so this is the single source of truth for how a plugin is structured.

---

## Workspace layout

| Crate | Role | Depends on |
|-------|------|-----------|
| `crates/deck-core` | Platform-neutral: `TopicId`/`ErasedTopic`, targeting (`ActionTarget`, `AdapterTarget`, `AdapterControl`), `Bus`/`BusTyped`, `Adapter`/`AdapterHandle`/`StartPolicy` + `AdapterManager`, `Extensions`, the shared `Context`, `ActionStatic`, logging (`init`, `init_with`) | — |
| `crates/deck-input` | Keyboard/mouse simulation (`InputCombo`, `Key`, `Modifiers`, parser, Windows executor) + `InputAdapter` / `InputBusExt`. `build.rs` generates the `Key` enum (scan codes). | `deck-core` |
| `crates/streamdeck-lib` | Stream Deck protocol (`SdClient`, `incoming`/`outgoing`), per-key `Action` trait + `ActionFactory`, action manager, threaded runtime, launch args, PI datasource helpers, `GlobalSettings`, hooks | `deck-core`, `deck-input`, `streamdeck-views-macros` |
| `crates/streamdeck-views-macros` | Proc macros (`simple_action_factory!`, `#[view]` for protocol enums) | — |
| `crates/macrodeck-lib` | Macro Deck 3: `Action` trait (`actions` kind), `Plugin` builder, `MdClient` (`host.invoke`), `MdContextExt`, hooks, runtime thread + tokio session (bootstrap, WebSocket, reconnect/resume, health routes, host-process watch). Examples: `hello_plugin` + scripted `mock_host`. | `deck-core`, `deck-input` |

**Rules for the split:**

- `deck-core` must not know any platform: no Stream Deck or Macro Deck types. Platform access goes through the type-erased handle on `Context` (`cx.platform::<P>()`), wrapped by a platform extension trait.
- `Context` is one concrete type (`deck_core::Context`) everywhere, so an adapter that only uses `cx.try_ext`, `cx.bus()` and topics runs on both platforms unchanged.
- Stream Deck access is the `SdContextExt` trait (`cx.sd()`, `cx.globals()`, `cx.sdpi()`), in the `streamdeck_lib` prelude. Code that imports the prelude glob needs no change; code that names `Context` without the prelude must also import `SdContextExt`.
- `Bus` has no platform-output method. Stream Deck output goes through `SdClient` (`cx.sd()`).
- Target enums are `#[non_exhaustive]`: platform crates match them with a fallback arm; `AdapterManager::control` applies `AdapterControl` for every runtime.

**Public surface of `streamdeck-lib` (from `prelude`):**

| Group | Items |
|-------|-------|
| Actions | `Action`, `ActionStatic`, `ActionFactory` (+ `simple_action_factory!` macro) |
| Adapters | `Adapter`, `AdapterStatic`, `AdapterHandle`, `AdapterResult`, `AdapterError`, `StartPolicy` |
| Bus / events | `Bus`, `BusTyped`, `TopicId`, `ErasedTopic` |
| Context | `Context`, `Extensions`, `GlobalSettings`, `SdContextExt` |
| Hooks | `AppHooks`, `HookEvent` |
| Entry | `Plugin`, `run_plugin`, `run_with_defaults`, `parse_launch_args` |
| Logging | `init`, `init_with` |
| Protocol | `SdClient`, `incoming`, `outgoing` |
| Property Inspector | `DataSourceRequest`, `DataSourceItem`, `DataSourceGroup`, `DataSourceResult`, `DataSourceResultItem` |

`streamdeck_lib::input` is a re-export of `deck-input`, so `streamdeck_lib::input::{InputCombo, InputBusExt, …}` paths are unchanged. The crate root additionally re-exports `ActionTarget`, `AdapterTarget`, `AdapterControl`, `HookFn`, `Sdpi`, `LaunchArgs`, `parse_from`.

**streamdeck-lib internal modules:** `plugin` (builder), `actions`, `action_manager` (per-key instances), `bus` (`Emitter` + `RuntimeMsg`, the Stream Deck `Bus` impl), `context` (`GlobalSettings`, `SdContextExt`, `Sdpi`), `hooks`, `sd_protocol`, `sdpi`, `launch`, `runtime`.

---

## macrodeck-lib architecture

Same shape as `streamdeck-lib`, so the two read alike:

| streamdeck-lib | macrodeck-lib | Notes |
|---|---|---|
| `Plugin` | `Plugin` (+ `.identity(name, version)`) | same builder methods: `add_action`, `add_adapter`, `add_extension`, `set_hooks` |
| `Action` (per-key instance, `&mut self`) | `Action` (one shared object per type, `&self`, `Send + Sync`) | no per-key instances on Macro Deck: `definition()` + `execute(cx, req) -> ActionResult` |
| `action_manager` | `action_registry` (internal) | declare / describe / lookup / topic fan-out |
| `SdClient`, `sd_protocol::{incoming, outgoing}` | `MdClient`, `md_protocol::wire` | `MdClient::invoke(api, op, args)` covers every host API; typed helpers on top (`notify`, `desktop_notification`) |
| `SdContextExt` (`cx.sd()`, `cx.globals()`, `cx.sdpi()`) | `MdContextExt` (`cx.md()`, `cx.data_dir()`, `cx.is_managed()`) | both on the shared `deck_core::Context` |
| PI HTML + `sdpi` datasources | `ActionDefinition` + `Param` builders | the host renders the configuration form |
| `bus` (`Emitter`, `RuntimeMsg`) | `bus` (`Emitter`, `RuntimeMsg`) | Macro Deck's `RuntimeMsg` carries session events and `host.state` pushes instead of SD in/out events |
| `hooks` (`AppHooks`, SD `HookEvent`) | `hooks` (`AppHooks`, MD `HookEvent`) | `Init`, `Exit`, `SessionOpened`, `SessionLost`, `HostState { api, data }`, runtime mirrors |
| `launch::run_plugin` (CLI args) | `launch::run_plugin` (supervisor env vars) | both block until the plugin should stop |
| `runtime` (one thread + WebSocket reader) | `runtime` (runtime thread) + `session` (tokio) | see threading below |

**Threading.** The *runtime thread* owns hooks, action notify fan-out and the `AdapterManager`, draining the single `RuntimeMsg` channel the bus writes to. That's exactly the streamdeck-lib model, so hooks and `on_notify` never race each other. The *session* runs on a private tokio runtime: HTTP bootstrap, the WebSocket, reconnect/resume, the `/_macrodeck/*` routes and capability dispatch. Each `execute` runs on tokio's blocking pool (at most 32 at once), so handlers are plain blocking code and can call `cx.md().invoke(..)` synchronously. *Adapters* run on their own threads, as on Stream Deck. Plugin code never sees `async`.

**Rules:**

- `MdClient` calls block. Call them from action handlers, hooks or adapter threads, never from inside an async task.
- Honour `req.cancel` in long handlers: `req.cancel.wait(dur)` sleeps and wakes early on cancel; `is_cancelled()` polls. The runtime answers `CANCELLED`/`TIMEOUT` itself, and a handler's late result is discarded.
- `StartPolicy::OnAppLaunch` adapters do not auto-start (Macro Deck has no monitored-application signal); start them with `bus.adapter(AdapterControl::Start(..))`.
- `ActionTarget::Context` is unsupported (no per-key contexts); use `All` or `Id`.
- Keep `.identity(..)` equal to `manifest.json` `name`/`version`: the conformance suite compares them with `/_macrodeck/info`.
- New capability kinds go in `session::invoke` (dispatch by `kind`/`operation`) with their public trait next to `actions`, never as ad-hoc JSON in plugin code.

**Testing a Macro Deck plugin:**

```bash
cargo build -p macrodeck-lib --examples
cargo run -p macrodeck-lib --example mock_host -- target/debug/examples/hello_plugin.exe   # scripted host, 24 checks
# official suite (needs `dotnet tool install --global MacroDeck.Plugin.Cli`); manifest.json next to the exe:
macrodeck-plugin test --executable <absolute path to hello_plugin.exe>
```

---

## Building a plugin

### Core concepts

A plugin is built on four pillars:

1. **Actions** — Per-key logic. Each Stream Deck key using an action gets its own instance. Lives in `src/actions/`.
2. **Adapters** — Background workers (threads) for I/O, polling, or long-running tasks. Lives in `src/adapters/` (create when needed).
3. **State (Extensions)** — Shared state stores registered at startup, accessed anywhere via `cx.try_ext::<T>()`. Lives in `src/state/`.
4. **Topics (Pub/Sub)** — Typed event channels that decouple components. Defined in `src/topics.rs`.

```
┌─────────────┐     publish_t()     ┌──────────┐
│   Adapter    │ ──────────────────► │  Topics  │
│  (bg thread) │                     │ (pub/sub)│
└─────────────┘                     └────┬─────┘
                                         │ on_notify()
┌─────────────┐     publish_t()     ┌────▼─────┐
│   Action     │ ◄──────────────── │  Action   │
│  (per key)   │ ──────────────────► │ (per key) │
└──────┬──────┘                     └──────────┘
       │ cx.try_ext::<T>()
┌──────▼──────┐
│    State     │
│ (Extensions) │
└─────────────┘
```

### Plugin entrypoint (`src/main.rs`)

```rust
use streamdeck_lib::prelude::*;
use std::sync::Arc;

const PLUGIN_ID: &str = "com.example.myplugin";

fn main() -> anyhow::Result<()> {
    let _guard = init(PLUGIN_ID);                  // tracing setup
    let plugin = Plugin::new()
        .add_action(ActionFactory::default_of::<MyAction>())
        .add_adapter(MyAdapter::new())             // optional
        .add_extension(Arc::new(MyStore::new()));  // optional
    run_plugin(plugin)
}
```

### Actions

One file per action in `src/actions/`, registered in `src/actions/mod.rs`.

```rust
use constcat::concat;
use streamdeck_lib::prelude::*;
use crate::PLUGIN_ID;

#[derive(Default)]
pub struct MyAction { /* per-instance state */ }

impl ActionStatic for MyAction {
    const ID: &'static str = concat!(PLUGIN_ID, ".my-action");
}

impl Action for MyAction {
    fn id(&self) -> &str { Self::ID }

    fn topics(&self) -> &'static [&'static str] {
        &[/* crate::topics::MY_TOPIC.name */]
    }

    fn will_appear(&mut self, cx: &Context, ev: &WillAppear) { /* init key */ }
    fn did_receive_settings(&mut self, cx: &Context, ev: &DidReceiveSettings) { /* settings changed */ }
    fn key_down(&mut self, cx: &Context, ev: &KeyDown) { /* press */ }
    fn key_up(&mut self, cx: &Context, ev: &KeyUp) { /* release */ }

    fn on_notify(&mut self, cx: &Context, ctx_id: &str, event: &ErasedTopic) {
        if let Some(payload) = event.downcast(crate::topics::MY_TOPIC) {
            // react
        }
    }
}
```

**Lifecycle methods:**

| Method | When called |
|--------|-----------|
| `will_appear` | Key becomes visible on the deck |
| `will_disappear` | Key leaves the deck |
| `key_down` / `key_up` | Physical key press/release |
| `dial_down` / `dial_up` / `dial_rotate` | Stream Deck+ encoder |
| `touch_tap` | Stream Deck+ touch strip |
| `did_receive_settings` | PI changed a setting |
| `property_inspector_did_appear` | PI opened |
| `did_receive_sdpi_request` | PI datasource request |
| `did_receive_property_inspector_message` | Raw PI → plugin message |
| `on_notify` | Topic event received |
| `init` / `teardown` | Instance created/destroyed |

**Action ID convention:** always `constcat::concat!(PLUGIN_ID, ".action-name")` so the ID matches the manifest UUID.

### Adapters

Background workers. Create in `src/adapters/` when needed.

```rust
use crossbeam_channel::{Receiver, bounded, select};
use std::sync::Arc;
use streamdeck_lib::prelude::*;

pub struct MyAdapter;

impl AdapterStatic for MyAdapter {
    const NAME: &'static str = "myplugin.my-adapter";
}

impl Adapter for MyAdapter {
    fn name(&self) -> &'static str { Self::NAME }
    fn policy(&self) -> StartPolicy { StartPolicy::Eager }

    fn topics(&self) -> &'static [&'static str] {
        &[/* topics to receive */]
    }

    fn start(&self, cx: &Context, bus: Arc<dyn Bus>, inbox: Receiver<Arc<ErasedTopic>>) -> AdapterResult {
        let (stop_tx, stop_rx) = bounded::<()>(1);

        let join = std::thread::spawn(move || {
            loop {
                select! {
                    recv(inbox) -> msg => match msg {
                        Ok(ev) => { /* handle topic events */ }
                        Err(_) => break,
                    },
                    recv(stop_rx) -> _ => break,
                }
            }
        });

        Ok(AdapterHandle::from_crossbeam(join, stop_tx))
    }
}
```

**Start policies:**

| Policy | Behavior |
|--------|----------|
| `Eager` | Starts immediately when the plugin starts |
| `OnAppLaunch` | Starts when the monitored application launches (`ApplicationsToMonitor` in the manifest) |
| `Manual` | Started/stopped programmatically |

### State (Extensions)

Shared state stores registered at startup. Create in `src/state/`.

```rust
use arc_swap::ArcSwap;
use std::sync::Arc;

pub struct MyStore {
    inner: Arc<ArcSwap<MyData>>,
}

impl MyStore {
    pub fn new() -> Self {
        Self { inner: Arc::new(ArcSwap::from_pointee(MyData::default())) }
    }
    pub fn snapshot(&self) -> Arc<MyData> { self.inner.load_full() }
    pub fn replace(&self, data: MyData) { self.inner.store(Arc::new(data)); }
    pub fn clear(&self) { self.inner.store(Arc::new(MyData::default())); }
}
```

Register: `.add_extension(Arc::new(MyStore::new()))` · Use: `cx.try_ext::<MyStore>().expect("not registered")`

**Recommended backing types:**

| Type | Use when |
|------|----------|
| `arc_swap::ArcSwap<T>` | Lock-free reads, rare full replacements |
| `parking_lot::RwLock<T>` | Frequent reads, occasional writes |
| `dashmap::DashMap<K,V>` | Concurrent per-key map access |

### Topics (Pub/Sub)

Defined in `src/topics.rs`. Typed channels for decoupled communication.

```rust
use streamdeck_lib::prelude::*;

pub const MY_TOPIC: TopicId<MyPayload> = TopicId::new("myplugin.my-topic");

#[derive(Debug, Clone)]
pub struct MyPayload { pub value: String }
```

**Publish:** `cx.bus().publish_t(MY_TOPIC, payload);`

**Subscribe (action):**
```rust
fn topics(&self) -> &'static [&'static str] { &[MY_TOPIC.name] }
fn on_notify(&mut self, cx: &Context, ctx_id: &str, event: &ErasedTopic) {
    if let Some(p) = event.downcast(MY_TOPIC) { /* ... */ }
}
```

**Subscribe (adapter):** declare in `fn topics()`, received via the `inbox` channel.

**Targeting:**

| Method | Reaches |
|--------|---------|
| `bus.publish_t(topic, val)` | All actions + adapters subscribed to the topic |
| `bus.action_notify_all_t(topic, val)` | All action instances |
| `bus.action_notify_context_t(ctx, topic, val)` | A specific key instance |
| `bus.action_notify_id_t(action_id, topic, val)` | All instances of one action type |
| `bus.adapters_notify_all_t(topic, val)` | All adapters |

### Context (`cx: &Context`)

Available in all action methods and adapter `start`.

| Method | Returns | Purpose |
|--------|---------|---------|
| `cx.sd()` | `&SdClient` | Send commands to Stream Deck |
| `cx.bus()` | `Arc<dyn Bus>` | Publish topics, notify actions/adapters |
| `cx.globals()` | `GlobalSettings` | Read/write plugin-wide settings |
| `cx.try_ext::<T>()` | `Option<Arc<T>>` | Access registered extensions |
| `cx.sdpi()` | `Sdpi` | Reply to PI datasource requests |

**SdClient methods:**
```rust
cx.sd().set_title(ctx_id, Some("Title".into()), None, None);
cx.sd().set_image(ctx_id, Some("imgs/icon".into()), None, None);
cx.sd().set_image_b64(ctx_id, base64_string);
cx.sd().show_ok(ctx_id);
cx.sd().show_alert(ctx_id);
cx.sd().set_settings(ctx_id, settings_map);
cx.sd().set_global_settings(settings_map);
cx.sd().send_to_property_inspector(ctx_id, payload);
cx.sd().open_url("https://example.com");
```

**Global settings:**
```rust
let globals = cx.globals();
globals.set("key", serde_json::Value::String("value".into()));
let val = globals.get("key");
globals.with_mut(|map| { map.insert("k".into(), json!("v")); });
```

### Property Inspector (SDPI)

HTML files in `<plugin>.sdPlugin/pi/`. Uses sdpi-components v4 (bundled local JS file, no CDN).

```html
<!DOCTYPE html>
<html>
<head>
    <meta charset="utf-8" />
    <script src="sdpi-components.js"></script>
</head>
<body>
    <sdpi-item label="My Setting">
        <sdpi-textfield setting="mySetting" placeholder="Enter value"></sdpi-textfield>
    </sdpi-item>
</body>
</html>
```

**Dynamic datasource** — PI side:
```html
<sdpi-select setting="actionId" datasource="getActions" hot-reload></sdpi-select>
```

Rust side:
```rust
fn did_receive_sdpi_request(&mut self, cx: &Context, req: &DataSourceRequest<'_>) {
    if req.event == "getActions" {
        cx.sdpi().reply(req, vec![
            DataSourceResultItem::Item(DataSourceItem {
                disabled: None,
                label: Some("Action A".into()),
                value: "a".into(),
            }),
        ]);
    }
}
```

### Manifest (`manifest.json`)

Located at `<plugin>.sdPlugin/manifest.json`.

| Field | Must |
|-------|------|
| `UUID` | Match `PLUGIN_ID` in `main.rs` |
| `CodePath` | Point to the exe inside the bundle (e.g. `bin/com.example.myplugin.exe`) |
| `Actions[].UUID` | Match each action's `ActionStatic::ID` |
| `Actions[].PropertyInspectorPath` | Point to the PI HTML |
| `ApplicationsToMonitor.windows[]` | List the process to watch (drives `StartPolicy::OnAppLaunch`) — optional |

**Adding a new action:** (1) create the action in `src/actions/`, (2) register in `mod.rs` + `main.rs`, (3) add the entry to the manifest `Actions` array, (4) create the PI HTML in `pi/`.

### Icons & dynamic rendering

| Type | Size | Format | Color |
|------|------|--------|-------|
| Plugin icon | 256×256 / 512×512 | PNG | Full color |
| Category icon | 28×28 / 56×56 | SVG | Mono white `#FFF` |
| Action icon | 20×20 / 40×40 | SVG | Mono white `#FFF` |
| Key icon | 72×72 / 144×144 | SVG/PNG | Any |

For build-time assets see **Plugin asset generation** below. For icons that change at **runtime** (custom fonts, dynamic text), use the companion `streamdeck-render` crate:

```rust
let mut canvas = Canvas::key_icon(); // 144×144
let lines = wrap_text(&font, 28.0, "Label", &WrapOptions::default());
canvas.draw_text(&lines, &TextOptions::new(font, 28.0).color(Color::WHITE))?;
cx.sd().set_image_b64(ctx_id, canvas.finish().to_base64()?);
```

### Crates a plugin typically depends on

| Crate | Purpose |
|-------|---------|
| `streamdeck-lib` | This framework (SD protocol, actions, adapters, bus, input) |
| `streamdeck-render` | Runtime PNG icon rendering with custom fonts (optional) |
| `arc-swap` | Lock-free state stores |
| `crossbeam-channel` | Channels for adapters |
| `constcat` | Compile-time string concat for action IDs |
| `anyhow` | Error handling in the binary |
| `serde` / `serde_json` | Settings serialization |
| `tracing` | Structured logging |
| `base64` | Data-URL encoding for rendered icons |

---

## Building a Macro Deck plugin

Same layout as a Stream Deck plugin (`src/actions/`, `src/adapters/`, `src/state/`, `src/topics.rs`); adapters, state and topics are written exactly as above and work on both platforms. What differs is the action and the entry point:

```rust
use macrodeck_lib::prelude::*;
use std::sync::Arc;

const PLUGIN_ID: &str = "com.example.myplugin";

#[derive(Default)]
pub struct Toggle;

impl ActionStatic for Toggle {
    const ID: &'static str = "toggle";          // local id; Macro Deck qualifies it with the plugin id
}

impl Action for Toggle {
    fn id(&self) -> &str { Self::ID }

    fn definition(&self) -> ActionDefinition {
        ActionDefinition::new("Toggle light")
            .param(Param::text("light", "Light").required())
            .param(Param::slider("brightness", "Brightness", 0.0, 100.0).default_value(100))
    }

    fn execute(&self, cx: &Context, req: &ExecuteRequest) -> ActionResult {
        let Some(light) = req.str_param("light") else {
            return ActionResult::failed("No light selected");
        };
        // ... do the work; call the host if needed:
        cx.md().notify("Light", format!("Toggled {light}")).into()
    }
}

fn main() -> anyhow::Result<()> {
    let _guard = init(PLUGIN_ID);
    let plugin = Plugin::new()
        .identity("My plugin", env!("CARGO_PKG_VERSION"))
        .add_action(Toggle)
        .add_extension(Arc::new(MyStore::new()));
    run_plugin(plugin)
}
```

The plugin is an executable named in `manifest.json` `entrypoints` (self-contained, no `runtime` field); the host injects `MACRO_DECK_PLUGIN_*` variables when it launches it. Action local ids are plain ids (`toggle`), not `PLUGIN_ID`-prefixed.

---

## Conventions

- **Commits:** Conventional Commits (enforced by hook; required because `git-cliff` groups the changelog by type).
- **Error handling:** `anyhow` for the plugin binary; `thiserror` if extracting a library crate.
- **Logging:** `tracing` macros (`info!`, `debug!`, `warn!`, `error!`).
- **Action IDs:** `constcat::concat!(PLUGIN_ID, ".action-name")`.
- **Adapter names:** `"pluginname.adapter-name"`.
- **Topic names:** `"pluginname.topic-name"`.
- **Settings keys:** camelCase (matches the JS convention in the PI).

---

## Plugin dev & release workflow

```bash
cargo build --release                                # Build
cargo fmt --all                                      # Format
cargo clippy --all-targets --all-features            # Lint
streamdeck link com.example.myplugin.sdPlugin        # Link for dev (once)
streamdeck restart com.example.myplugin              # Restart plugin
streamdeck validate com.example.myplugin.sdPlugin    # Validate manifest
```

**Git hooks** (`git config core.hooksPath .githooks`):
- **pre-commit:** `cargo fmt --all` + stage changes
- **commit-msg:** enforces Conventional Commits
- **pre-push:** fmt check, clippy, cargo check, `streamdeck validate`

**Release** (plugins use `cargo-release` + `git-cliff`):
```bash
cargo install cargo-release git-cliff   # one-time
cargo release patch                     # or: minor, major
```
1. `cargo-release` bumps the version in `Cargo.toml`.
2. `git-cliff` regenerates `CHANGELOG.md` (via the `pre-release-hook` in `release.toml`).
3. A `chore(release): <version>` commit is created and tagged `v<version>`.
4. The tag is pushed → CI builds, packs, and creates the release.

**Do not** edit `CHANGELOG.md` by hand — it is overwritten each release.

> Note: the framework crates are consumed by plugins as **git dependencies pinned to a tag**. Cargo picks the package by name out of the workspace repo, e.g. `streamdeck-lib = { git = "https://github.com/veelume/deck-kit", tag = "v0.6.0" }`. All crates share one version and one `v<version>` tag (`release.toml`: `shared-version`, `consolidate-commits`). Cutting a release is what lets a plugin bump to new framework features. Depend only on the platform crate (`streamdeck-lib` / `macrodeck-lib`); use `deck-core` items through its re-exports so the tree never contains two copies of `deck-core`.

---

## Plugin asset generation (for coding agents)

How to create SVG and PNG icons for a plugin. **Read this before generating any images.**

### SVG vs PNG

| Need | Use |
|------|-----|
| Category icon (28×28) | SVG — write by hand |
| Action icon (20×20) | SVG — write by hand |
| Key icon (72×72 / 144×144) | SVG preferred, PNG if raster needed |
| Plugin icon (256×256 / 512×512) | PNG (the only type that must be PNG) |
| Runtime dynamic icon | `streamdeck-render` (Rust, at runtime) |

### Option 1: Write SVG directly (preferred for icons)

Category & action icons must be monochrome white (`#FFFFFF`) on transparent background:

```xml
<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 20 20">
  <circle cx="10" cy="10" r="7" fill="none" stroke="#FFFFFF" stroke-width="1.5"/>
  <line x1="10" y1="6" x2="10" y2="14" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round"/>
  <line x1="6" y1="10" x2="14" y2="10" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round"/>
</svg>
```

Key icons can use full color:

```xml
<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144">
  <rect width="144" height="144" rx="12" fill="#1a1a2e"/>
  <text x="72" y="80" text-anchor="middle" fill="#FFFFFF"
        font-family="Arial" font-size="24" font-weight="bold">LABEL</text>
</svg>
```

**SVG tips:** always include `xmlns`; set `width`/`height`/`viewBox` to the target size; `stroke-linecap="round"` for clean endings; keep shapes simple (they render tiny); min stroke 1.5px @20×20, 2px @28×28; test by opening in a browser zoomed to actual size.

### Option 2: Python + Pillow via uv (for PNG)

When you need raster PNGs (plugin icon, complex generated graphics), use Python with Pillow. **Always run via `uv`** — never `pip install`.

```bash
echo '
from PIL import Image, ImageDraw
img = Image.new("RGBA", (256, 256), (45, 45, 45, 255))
draw = ImageDraw.Draw(img)
draw.rounded_rectangle([8, 8, 248, 248], radius=24, outline=(96, 96, 96), width=4)
draw.line([(128, 80), (128, 176)], fill="white", width=12)
draw.line([(80, 128), (176, 128)], fill="white", width=12)
img.save("plugin.png")
print("Created plugin.png")
' | uv run --with pillow -
```

For script files: `uv run --with pillow generate_icon.py`. Multiple deps: `uv run --with pillow --with cairosvg my_script.py`.

Common Pillow patterns:
```python
from PIL import Image, ImageDraw, ImageFont

img = Image.new("RGBA", (40, 40), (0, 0, 0, 0))        # transparent (action/category)
img = Image.new("RGBA", (144, 144), (26, 26, 46, 255)) # solid (key icon)
draw = ImageDraw.Draw(img)
draw.rounded_rectangle([4, 4, 140, 140], radius=12, fill=(30, 30, 50), outline=(100, 100, 255), width=3)
draw.text((72, 72), "Hi", fill="white", anchor="mm")   # centered
font = ImageFont.truetype("fonts/MyFont.ttf", 24)      # custom font (if available)
img.save("icon.png")
img.resize((512, 512), Image.LANCZOS).save("icon@2x.png")  # @2x variant
```

### Option 3: SVG → PNG conversion

```bash
echo '
import cairosvg
cairosvg.svg2png(url="images/plugin.svg", write_to="images/plugin.png", output_width=256, output_height=256)
cairosvg.svg2png(url="images/plugin.svg", write_to="images/plugin@2x.png", output_width=512, output_height=512)
print("Converted SVG to PNG")
' | uv run --with cairosvg -
```

### Option 4: streamdeck-render (Rust, runtime only)

For dynamic key icons rendered at runtime (icons that change with plugin state), use `streamdeck-render` — see the "Icons & dynamic rendering" section above and the crate's docs.

### What NOT to do

- **Do NOT** use `pip install` — always `uv run --with <package>`.
- **Do NOT** assume ImageMagick/Inkscape are installed — use `uv` + Python.
- **Do NOT** generate PNG for category/action icons — use SVG (scales perfectly).
- **Do NOT** use colored icons for category/action — must be monochrome white `#FFFFFF`.
- **Do NOT** forget `xmlns` in SVG — the file is invalid without it.
- **Do NOT** create overly complex SVGs — they render at 20–28px.
