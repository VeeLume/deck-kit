# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) and other coding agents when working with this repository.

## Project Overview

**deck-kit** is a Rust workspace for building deck-controller plugins. It holds a platform-neutral core and one framework crate per host application:

- **`streamdeck-lib`** — Elgato Stream Deck plugins over the Stream Deck WebSocket API. A plugin runs as a **child process of the Stream Deck application** on **Windows**, communicating over a local WebSocket.
- **`macrodeck-lib`** — Macro Deck 3 plugins over the out-of-process `macrodeck.plugin.v1` protocol (HTTP bootstrap + WebSocket). Built on `deck-core` like `streamdeck-lib`; `actions`, `variables` and `events` kinds, setup flows (`config-flow`) with their stored config, the plugin icon (`icons`), hardware devices and their layouts (`device-provider`, `layout-provider`), dialogs an action opens (`ui`), logs forwarded to the host; passes the official `macrodeck-plugin test` conformance suite.

This file documents two things:

- **Working *on* the framework** — the workspace layout and public surface (the next section).
- **Building a plugin *with* the framework** — the Stream Deck plugin-author guide ("Building a plugin" onward) and the Macro Deck differences ("Building a Macro Deck plugin"). Plugins built on this lib pull these conventions in via a `CLAUDE.local.md` `@import`, so this is the single source of truth for how a plugin is structured.

---

## Workspace layout

| Crate | Role | Depends on |
|-------|------|-----------|
| `crates/deck-core` | Platform-neutral: `TopicId`/`ErasedTopic`, targeting (`ActionTarget`, `AdapterTarget`, `AdapterControl`), `Bus`/`BusTyped`, `Adapter`/`AdapterHandle`/`StartPolicy` + `AdapterManager`, `Extensions`, the shared `Context`, `ActionStatic`, typed settings (`Settings`, `ActionSettings`), the shared runtime core (`Hooks`, `ChannelBus`, `CoreMsg`, `CoreRuntime`, `ActionSink`), logging (`init`, `init_with`, `init_layered` for a platform's own extra layer) | `deck-macros` |
| `crates/deck-macros` | Proc macro `#[derive(ActionSettings)]` (read a struct from a button's settings) | — |
| `crates/deck-input` | Keyboard/mouse simulation (`InputCombo`, `Key`, `Modifiers`, parser, Windows executor) + `InputAdapter` / `InputBusExt`. `build.rs` generates the `Key` enum (scan codes). | `deck-core` |
| `crates/streamdeck-lib` | Stream Deck protocol (`SdClient`, `incoming`/`outgoing`), per-key `Action` trait + `ActionFactory`, action manager, threaded runtime, launch args, PI datasource helpers, `GlobalSettings`, hooks. Example: `hello_streamdeck` (the Stream Deck half). | `deck-core`, `deck-input`, `streamdeck-views-macros` |
| `crates/streamdeck-views-macros` | Proc macros (`simple_action_factory!`, `#[view]` for protocol enums) | — |
| `crates/macrodeck-lib` | Macro Deck 3: `Action` trait (`actions` kind: execute, dynamic options, button state, button icon), `VariableProvider` (`variables` kind), `EventProvider` (`events` kind), `SetupFlow` (`config-flow` kind) + config entries, the manifest icon (`icons` kind), `DeviceProvider` + `Device` (`device-provider` kind: sessions, surfaces, key images, presses), `Layout` (`layout-provider` kind), `UiProvider` + `UiView` (`ui` kind: dialog sessions, trees and patches, modals with their answers), log forwarding (`init`, `host_log_layer`), `Plugin` builder, `MdClient` (`host.invoke`), `MdContextExt`, hooks, runtime thread + threaded session (bootstrap, WebSocket, reconnect/resume, health routes, host-process watch). No async runtime. Examples: `hello_plugin` (the Macro Deck half) + scripted `mock_host`. | `deck-core`, `deck-input`, `macrodeck-macros` |
| `crates/macrodeck-macros` | Proc macro `#[derive(ActionParams)]` (declare a Macro Deck action's form from its settings struct) | — |
| `examples/hello-shared` | The shared half of the hello example: topic + adapter, extensions, typed settings. Depends on `deck-core` only, so the compiler keeps it platform-neutral; both hello examples use it (dev-dependency). Not published. | `deck-core` |

**Examples.** The hello plugin is written once per platform on a shared crate: `examples/hello-shared` (shared), `crates/streamdeck-lib/examples/hello_streamdeck.rs` (Stream Deck; not `hello_plugin`, which would overwrite the Macro Deck one in `target/debug/examples/`), `crates/macrodeck-lib/examples/hello_plugin.rs` (Macro Deck, the one `mock_host` drives). Code both platforms can run goes into `hello-shared`; each file's header and `main` mark what is shared and what is platform code. Keep it that way when adding to them.

**Rules for the split:**

- `deck-core` must not know any platform: no Stream Deck or Macro Deck types. Platform access goes through the type-erased handle on `Context` (`cx.platform::<P>()`), wrapped by a platform extension trait.
- `Context` is one concrete type (`deck_core::Context`) everywhere, so an adapter that only uses `cx.try_ext`, `cx.bus()` and topics runs on both platforms unchanged.
- Stream Deck access is the `SdContextExt` trait (`cx.sd()`, `cx.globals()`, `cx.sdpi()`), in the `streamdeck_lib` prelude. Code that imports the prelude glob needs no change; code that names `Context` without the prelude must also import `SdContextExt`.
- `Bus` has no platform-output method. Stream Deck output goes through `SdClient` (`cx.sd()`).
- Target enums are `#[non_exhaustive]`: platform crates match them with a fallback arm; `AdapterManager::control` applies `AdapterControl` for every runtime.
- What both runtimes do the same way lives in `deck-core` once: `Hooks<K>` (each platform's `AppHooks` is an alias with its own `HookEvent`), `ChannelBus` + `CoreMsg` (the `Bus` plugin code gets), and `CoreRuntime` (init/exit hooks, eager adapters, dispatch of publish / notify / adapter control). A platform's `RuntimeMsg` wraps `CoreMsg` in one variant and its loop only handles platform traffic. `CoreRuntime::handle` contains a panic in a hook or `on_notify`, so one faulty handler cannot stop the bus.
- `deck_core::settings` only *reads* values (`Settings`, `#[derive(ActionSettings)]`). Declaring a configuration form is a platform matter and stays out of `deck-core`: property inspector HTML on Stream Deck, `#[derive(ActionParams)]` in `macrodeck-lib`.

**Public surface of `streamdeck-lib` (from `prelude`):**

| Group | Items |
|-------|-------|
| Actions | `Action`, `ActionStatic`, `ActionFactory` (+ `simple_action_factory!` macro) |
| Adapters | `Adapter`, `AdapterStatic`, `AdapterHandle`, `AdapterResult`, `AdapterError`, `StartPolicy` |
| Bus / events | `Bus`, `BusTyped`, `TopicId`, `ErasedTopic` |
| Context | `Context`, `Extensions`, `GlobalSettings`, `SdContextExt` |
| Settings | `Settings`, `ActionSettings` (trait + derive) |
| Hooks | `AppHooks`, `HookEvent` |
| Entry | `Plugin`, `run_plugin`, `run_with_defaults`, `parse_launch_args` |
| Logging | `init`, `init_with` |
| Protocol | `SdClient`, `incoming`, `outgoing` |
| Property Inspector | `DataSourceRequest`, `DataSourceItem`, `DataSourceGroup`, `DataSourceResult`, `DataSourceResultItem` |

`streamdeck_lib::input` is a re-export of `deck-input`, so `streamdeck_lib::input::{InputCombo, InputBusExt, …}` paths are unchanged. The crate root additionally re-exports `ActionTarget`, `AdapterTarget`, `AdapterControl`, `HookFn`, `Sdpi`, `LaunchArgs`, `parse_from`.

**streamdeck-lib internal modules:** `plugin` (builder), `actions`, `action_manager` (per-key instances; the `ActionSink`), `bus` (`RuntimeMsg`; `Emitter` is `ChannelBus<RuntimeMsg>`), `context` (`GlobalSettings`, `SdContextExt`, `Sdpi`), `hooks` (`HookEvent`; `AppHooks` is `Hooks<StreamDeck>`), `sd_protocol`, `sdpi`, `launch`, `runtime` (WebSocket + Stream Deck events; bus traffic goes to `CoreRuntime`).

---

## macrodeck-lib architecture

Same shape as `streamdeck-lib`, so the two read alike:

| streamdeck-lib | macrodeck-lib | Notes |
|---|---|---|
| `Plugin` | `Plugin` (+ `.identity(name, version)`, `.add_variables(provider)`, `.add_events(provider)`, `.setup_flow(provider)`, `.add_layout(layout)`, `.device_provider(provider)`, `.ui_provider(provider)`) | same builder methods: `add_action`, `add_adapter`, `add_extension`, `set_hooks` |
| `Action` (per-key instance, `&mut self`) | `Action` (one shared object per type, `&self`, `Send + Sync`) | no per-key instances on Macro Deck: `definition()` + `execute(cx, req) -> ActionResult` |
| `action_manager` | `capability/actions/` (`registry`, `ops`) | the `actions` capability: declare, describe, execute, options, state, icon; topic fan-out. `ops` holds the typed operation enum `ActionOp` and the result DTOs |
| `SdClient`, `sd_protocol::{incoming, outgoing}` | `MdClient` (`md_protocol/`), `md_protocol::wire` | `md_protocol/mod.rs` is the generic client (`invoke`, requests, the outbound queue); `catalog.rs` the protocol names it uses (host operations, host APIs, asset kinds); `assets.rs` (uploads over `asset.*`, and receiving what the host sends over `host.asset.*`) and `notifications.rs` helpers that belong to no kind. `wire`: `Envelope<M>` around `PluginMessage` (sent) / `HostMessage` (received), serde-tagged by `type`, payloads named after the spec's schemas. `MdClient::invoke(api, op, args)` covers every host API; typed helpers on top (`notify`, `desktop_notification`, `publish_event`, `config_entries` / `config_string` / `config_secret` / `set_config_*`) |
| `SdContextExt` (`cx.sd()`, `cx.globals()`, `cx.sdpi()`) | `MdContextExt` (`cx.md()`, `cx.data_dir()`, `cx.is_managed()`) | both on the shared `deck_core::Context` |
| PI HTML + `sdpi` datasources | `ActionDefinition` + `Param` builders | the host renders the configuration form |
| `bus` (`RuntimeMsg`) | `bus` (`RuntimeMsg`) | both wrap `deck_core::CoreMsg`; Macro Deck's adds session events and `host.state` pushes instead of SD in/out events |
| `hooks` (`AppHooks`, SD `HookEvent`) | `hooks` (`AppHooks`, MD `HookEvent`) | `Init`, `Exit`, `SessionOpened`, `SessionLost`, `HostState { api, data }`, `ConfigChanged`, `IconPacksReady { changed }`, runtime mirrors |
| `launch::run_plugin` (CLI args) | `launch::run_plugin` (supervisor env vars) | both block until the plugin should stop |
| `runtime` (one thread + WebSocket reader) | `runtime` (runtime thread) + `session/` | see threading below |
| — | `capability/variables/` | the `variables` capability: `VariableProvider` and its types; one declared capability per variable; `describe`, `get`, `set` (catalog operations answer empty) |
| — | `capability/events/` | the `events` capability at local id `provider`: `describe` (merged catalogue), `options`; occurrences go out as `event.publish` (`cx.md().publish_event`) |
| global settings + PI | `capability/setup/` | the `config-flow` capability at local id `provider`: one `SetupFlow` per host session (`flow.start` / `flow.submit` / `flow.abandon`); the stored entries are read through the `config` host API |
| — | `capability/icon.rs` | the `icons` capability at local id `icon`: the manifest's icon, described and uploaded as an `icon` asset on every connect |
| — (the plugin *is* on the device) | `capability/layouts/` | the `layout-provider` capability at local id `provider`: `describe`, `layouts` answer the catalogue the runtime keeps (`catalog.rs`); registering goes out through the `layouts` host API |
| — | `capability/devices/` | the `device-provider` capability at local id `provider`, versions 1 to 3: `describe`, `devices` answer the devices the runtime keeps; `session.open` / `session.surface` / `session.key-images` / `session.close` drive the sessions in `hub.rs` and reach the plugin's `DeviceProvider`; registration, presence, interactions, icons and key-image fetches go out through the `devices` host API |
| — | `capability/ui/` | the `ui` capability at local id `provider`, version 1, UI model 3 to 4: `describe` answers the provider's surfaces (dialogs by default); `session.open` / `session.snapshot` / `session.event` / `session.flush` / `session.close` drive the sessions in `hub.rs` (one lock and one ordered sender thread per session) and reach the plugin's `UiView`; `modal.result` wakes the opener. Trees (`tree.rs`), patches and faults go out through the `ui` host API, a modal through `action-interactions/show-modal` or `ui/origin.show-modal` |
| `deck_core::init` (log file) | `host_log` (`init`, `init_with`, `host_log_layer`) | the log file plus a `tracing` layer that forwards to the host as `log.publish` batches |
| — | `icon_packs.rs` (internal) | development sync of `manifest.json` `bundledIconPacks` over `icon-packs/sync-bundled` (see "Bundled icon packs") |
| — | `capability/mod.rs` (internal) | the trait one capability kind implements and `parse_op`; the session dispatches by `kind` and knows nothing else about it |

**Source layout.** One folder per capability kind under `src/capability/<kind>/`: `mod.rs` the public API (the trait a plugin implements and its types), `ops.rs` the typed operations and wire DTOs, `registry.rs` the `Capability` implementation, `client.rs` the kind's `impl MdClient` helpers (`publish_event`, `config_*`, `refresh_variables`, …) with their argument structs. A kind's code, its host calls included, stays in its folder; `md_protocol/` grows only with protocol-level messages and names, never with a kind's helpers. A single-file kind (`icon.rs`) is fine while it stays small. State a kind keeps across invocations and shares with its client helpers (the layout catalogue, the devices and their sessions) is a type in the kind's folder (`catalog.rs`, `hub.rs`) held by `MdClient`. Everything public is re-exported from the crate root and the prelude, so paths plugins use do not depend on this layout.

**Threading.** Plain threads, no async runtime.

- The *runtime thread* drains the single `RuntimeMsg` channel. Bus traffic goes to `deck_core::CoreRuntime` (hooks, action notify fan-out, the `AdapterManager`), exactly as on Stream Deck, so hooks and `on_notify` never race each other. Session events become hook events here.
- The *session thread* is the one `run_plugin` blocks on: HTTP bootstrap, then one loop that owns the WebSocket. Reads use a 10 ms timeout so the same loop also writes the outbound queue, pings and expires invocation deadlines. Only this thread touches the socket; everything else (`MdClient`, workers) queues text for it.
- A *worker pool* (grows on demand to 32 threads) runs capability handlers, so `execute`, `options`, `state` and `icon` are plain blocking code and can call `cx.md().invoke(..)`.
- *Health* (`/_macrodeck/*`) and the *host-process watch* have one small thread each. *Adapters* run on their own threads, as on Stream Deck.

**Session layout** (`src/session/`): `mod.rs` is the lifecycle (create a session, run a connection, then stop / resume / start over); `bootstrap.rs` the HTTP exchange; `enrollment.rs` how a self-registering plugin gets its credential (the stored one, a Developer token, or interactive pairing); `connection.rs` connect, handshake, the socket loop and routing; `invocations.rs` running invocations with deadlines, cancellation and the idempotency cache. A frame parses into `Envelope<HostMessage>` and becomes the `Incoming` the connection routes on; outgoing frames are `Envelope<PluginMessage>`, built by its constructors (`Envelope::hello`, `::capability_result`, …).

**Wire types, not JSON.** As in `streamdeck-lib`'s `sd_protocol`, serde does the matching: an enum tagged by the wire's discriminator (`#[serde(tag = "type")]` for messages, `tag = "operation"` for a kind's operations, `tag = "kind"` for a variable value) with a struct per payload. Results and payloads are `#[derive(Serialize)]` DTOs with `skip_serializing_if` for absent fields, sent with `wire::to_data(&dto)`. Never match on a message type, operation or field name string, read a field with `value["key"]`, or build a payload with `json!` outside these types. An optional payload or arguments field takes `#[serde(default, deserialize_with = "or_default")]` (absent and `null` both read as the default); an unknown tag lands in an `#[serde(other)]` variant. Host operations this crate calls are `md_protocol::host_ops` constants with typed argument structs.

**Specs and drift tests.** `crates/macrodeck-lib/spec/` holds a copy of the host's `asyncapi.yaml` and `openapi.yaml` (source commit in its README). `md_protocol/wire/drift_tests.rs` checks the wire types against them: everything the plugin sends is serialized and validated against its message schema (no unknown key, no required key missing), a payload generated from each host message schema must parse, every field the plugin reads must exist in the spec, and the message types, directions, backpressure exemptions, error and close codes, protocol versions and host operations must match the `x-macrodeck-*` lists. A new message or payload goes into the drift tests' lists too. To follow a protocol change, replace the two files and fix what the tests name. Capability payloads are not in the specs (`arguments`/`data` are open); their DTOs follow the protocol's C# contracts (`protocol/src/MacroDeck.Plugin.Protocol/`).

**Rules:**

- `MdClient` calls block. Call them from action handlers and adapter threads. A hook runs on the runtime thread, which also delivers every topic event, so a slow host call from a hook holds those up: hand it to a thread.
- Honour `req.cancel` in long handlers: `req.cancel.wait(dur)` sleeps and wakes early on cancel; `is_cancelled()` polls. The runtime answers `CANCELLED`/`TIMEOUT` itself and discards the handler's late result, but the handler keeps its worker until it returns.
- `state`, `icon` and `options` are polled or called while the user edits, with half-filled parameters. Answer from state the plugin already holds (an extension an adapter keeps current); never connect or do I/O there, and treat a missing value as "nothing to report" (`None`), not an error.
- `execute` returns a claim. `ActionResult::Success` / `expecting(id)` mean it happened; `accepted(msg)` means taken but unconfirmable (never a stand-in for success); `failed_with(ActionError::NotConnected, msg)` (or `failed(msg)`, a `ProviderError`) did not happen and reaches the host as the invocation's error, with the message shown to the user as-is (cut to `maxErrorMessageLength`).
- Declare `ActionDefinition::risk(RiskCategory::..)` for an action that runs code or programs, simulates input, reaches an address from its parameters, touches files or power: Macro Deck asks before an AI client runs it. `.role(..)` only for an SDK `ActionRoles` job. Poll intervals do not cross the protocol; the host picks them.
- Pickers (`req.interactions.request_item_picker` / `request_device_picker`) only work while the execute runs: call them from `execute` before returning (they block until the host took the request). The same holds for a modal: `req.interactions.show_modal(&Modal::new(view_id))` or `show_modal_and_wait(..)` from `execute`.
- A modal is one of the plugin's own views: `Plugin::ui_provider(..)` serves it, `UiProvider::open` builds a `UiView` for the `view_id` (decline one it does not serve with `None`). `show_modal_and_wait` blocks the execute until the person answers, and the execute's deadline (`req.cancel`) bounds the wait, as in the .NET SDK. Everything but an answer is `ModalOutcome::Cancelled`; `NotShown` when there was nobody to ask (a run without a client), which is not a failure. A pressed node with `.answer(id)` settles the dialog on the client, so the view never sees that press.
- A `UiView`'s methods never overlap; `event` runs while the session is held, so never wait on a modal or call slow I/O there: hand it to a thread with the `UiOrigin` (it is `Clone + Send`). Return `UiUpdate::Patch(..)` (nodes named by composed id: `parent.child`) or `Rebuild`; `tree()` must describe the state every sent patch reached. A panic faults the session. `cx.md().rebuild_ui(cx, session_id)` resends a tree when data changed outside an event. Keys are stable identifiers, never indexes.
- UI sessions are never resumed: a lost connection closes them (`closed`) and cancels every modal being waited on. Dialogs, and `widget`/`preview`/`config` surfaces for the plugin's own widget types, have been tried; action and integration configuration views and pages are not implemented. Surface kinds, session modes, event kinds and configuration entry points are typed (`SurfaceKind`, `SessionMode`, `UiEventKind`, `ConfigEntryPoint`, each with `Other(String)` for a value this crate does not know): match on them, never on text; `UiSurface`'s accessors read its attributes once, typed.
- Widget types (the `widget-type-provider` kind, `capability/widget_types/`): `Plugin::add_widget_type(WidgetType::new(id, name).configured_by(&config))`; the runtime registers them on every connect. The `UiProvider` declares `UiSurfaceKind::widget()` (and `preview()`, `config()`) and serves each widget: `surface.is_widget_of(&cx.md().widget_type_id("tile"))`, `surface.widget_id()`, `surface.widget_data()` (read it with `Settings::from(&data).parse::<T>()`). Pad a tile's root with `surface.safe_area()` (Macro Deck's `UiWidgetSafeArea`: max(12, r (1 - 1/sqrt 2)) reference pixels for the tile's corner radius `surface.corner_radius()`) and keep the content's sizes inside what is left: a tile or an icon drawn to its edge is clipped by the rounded corner. A text run's `size` is also its line height. Macro Deck opens one session per widget per viewer (the app, each web client, the renderer of a hardware deck's keys), so keep a widget's state outside the view, keyed by widget id, and call `cx.md().rebuild_widget(cx, widget_id)` when it changes. Images: `cx.md().register_ui_resource(name, bytes, "image/png")` (PNG, JPEG, WebP or GIF; no SVG; at most 2 MiB) gives a handle for `UiNode::image` / `.source`. Macro Deck drops a plugin's resources with its session; the client keeps the bytes (until `remove_ui_resource`), registers them again on every session and rebuilds the open views when a handle changed, so a view reads the current handle with `cx.md().ui_resource(name)` in `tree()` rather than keeping one. Hardware decks press a plugin's tile only when Macro Deck advertises presses for it, which it does when the widget's flows have a press trigger or the type declares `.default_short_press(own_action_id)`: a tile whose tree handles presses itself declares one (a press the tree claims never runs it).
- A tile's tree has priority over the user's flows: a node that declares `press`, `long-press`, `press-start` or `press-end` takes the whole press and no flow runs (`UiActivationClaim`). So a tile picks per press who handles it, with `WidgetConfig::presses`: `TilePresses::tree(action)` (the tree takes every press, no flow editor), `TilePresses::flows()` (the user's flows run every press; the tree declares no press event), `TilePresses::dynamic(action)` (the tree until the user binds a runnable press flow, then the flows). `configured_by` declares what the mode needs: the flow editor and `supportsFlows`, and `action` (one of the plugin's own) as the default Short Press so hardware decks send presses. The tile's view declares press events only when `config.claims_presses(&surface.widget_data())` is true; a save that binds a flow reopens the widget's sessions with the new data. Macro Deck then gives the tree the press in a session of its own, as `press-start`/`press-end`/`press` or `long-press` (never `double-press`), so the state-by-widget rule above is what makes the press show on every view. That event has no client id (its `UiOrigin` reaches nobody), and on a quick tap `press-start` and `press-end` can arrive together: `press-start` waits for the claim session's tree. Confirmed with a Stream Deck XL on Macro Deck 3.1.0-beta.5.
- A widget type's configuration is a `WidgetConfig`: `WidgetConfig::of::<T>()` from a `#[derive(ActionSettings, ActionParams)]` struct (one input per field, same keys, defaults, editors and `only_when` as an action form), `.presses(TilePresses::..)` for who handles the tile's presses (see below), `.options(|cx, req| ..)` for its dynamic lists (`req.parameters` is the whole draft, so a list may depend on another field). `only_when` compares the field's value as text, case-insensitively, so a field shown under a toggle is `only_when("holdEnabled", "true")`. `WidgetType::configured_by(&config)` takes the schema, default data and flags from it; the provider serves `config.view(surface)` when `surface.is_widget_config_of(&id)`. The view keeps the editor's contract: every input raises `change` and the value is echoed into the input (the editor rebuilds its draft from the tree, so an unechoed value reverts), lists are recomputed on open, filter and every other change. Macro Deck owns the draft and saves it; a saved change reopens the widget's sessions with the new data. `cx.md().widget_data(widget_id)` reads a widget's saved data (`widgets/get-data`; `None` when unknown).
- The session honours backpressure and the advertised limits for you: frames other than results and host calls wait while the host has sent `flow.pause`, the plugin pauses the host past `queueHighWatermark` pending invocations, and sizes and timeouts come from the session response (`cx.md().limits()`). An `idempotencyKey` on an invocation is answered from the per-session cache; `cx.md().invoke_idempotent(.., key)` sends one.
- Host calls keep to Macro Deck's callback rate by themselves (`md_protocol/pacing.rs`): every `host.invoke` but the `ui` api's tree traffic is charged to one bucket per plugin (20 at once, 10 per second, not advertised), so a call waits for its turn and a `RATE_LIMITED` answer is sent again while the call's timeout lasts. A burst of lookups therefore takes time rather than failing; never write a retry loop for it.
- A plugin cannot push a button's state or icon: the host polls. To shorten the lag, return `ActionResult::expecting(state_id)` from `execute`, and call `cx.md().state_changed(local_id)` / `cx.md().invalidate_icon(local_id)` when the underlying data changes (both are per action type, not per button).
- `StartPolicy::OnAppLaunch` adapters do not auto-start (Macro Deck has no monitored-application signal); start them with `bus.adapter(AdapterControl::Start(..))`.
- `ActionTarget::Context` is unsupported (no per-key contexts); use `All` or `Id`.
- Keep `.identity(..)` equal to `manifest.json` `name`/`version`: the conformance suite compares them with `/_macrodeck/info`.
- Variables are polled: the host calls `read` at each variable's refresh interval, on a worker thread, often. Answer from state the plugin already holds, as for `state`. `cx.md().refresh_variables(&ids)` asks for a read on the next poll (empty: all of them); `cx.md().variables_changed()` makes the host describe them again after the set itself changed. Push is for the catalog only, which is not implemented yet (`supportsCatalog: false`).
- A variable's `id` is its declared local id and what profiles keep: stable lowercase kebab-case, never renamed. Its `name` is the template name (`^[a-z][a-z0-9_]*$`, prefixed with the plugin). Declare `.writable()` only on a variable whose writes `write` applies (conformance MDC0314); the runtime answers `NotWritable` and `NotFound` itself. At most 256 variables across the plugin; a repeated id is dropped.
- Use `macrodeck_lib::init` (prelude), not `deck_core::init`: it adds `host_log_layer(INFO)` next to the log file, so `tracing` output reaches the host's log viewer. With a custom subscriber, add `host_log_layer(level)` to it. Logging never blocks: events wait in a bounded queue (warnings and errors in their own lane) and go out every 2 s within the host's rate and size limits; `log.publish` is not replayed, so a line logged just before exit may never arrive. Never log secrets.
- Events are fire-and-forget: `cx.md().publish_event(id, values)` never blocks and returns whether it was queued; an occurrence while no session is open is dropped, never replayed (conformance MDC0804). Publish the keys the event declares with `.payload(..)`; non-finite numbers go out as `null`. An event `id` is persisted in triggers: stable lowercase kebab-case, never renamed. `cx.md().events_changed()` after the set of events changed. Only pushed events: the host-scheduled kind is not offered.
- A setup flow gets one `SetupFlow` instance per dialog session (made by `SetupFlowProvider::new(factory)`), so per-session state lives in its fields; a session ends on `Complete`, abandon, or 15 idle minutes. Expected failures are `FlowResult::error(step, msg).field_error(..)`, not panics. `input` holds secrets as plaintext: never log them or echo them in an error. `.single_entry()` when a second entry makes no sense, `.optional()` when the plugin runs without one.
- Read the stored config with `cx.md().config_entries()`, `config_string(&entry.id, key)` and, for `Param::secret` / `Param::password` fields, `config_secret` (these block). Read it at `HookEvent::SessionOpened` and again at `HookEvent::ConfigChanged` (the user saved or removed an entry), on a thread of its own. The `config-entries` kind (taking part in storing an entry) is not implemented; the host then stores entries as the flow completed them.
- The plugin icon is the file `manifest.json` names in `icon` (svg, png, jpg or webp, at most 8 MiB, a path inside the plugin directory); the manifest sits next to the executable. Without a usable one the `icons` kind is not declared.
- `Param` types are the SDK's `ActionParameterType` names (`String`, `Number`, `Boolean`, `Secret`, `Password`, `Url`, `Choice`, `DynamicChoice`, `Color`, `File`, `Folder`, `Icon`, `Image`); a slider is a `Number` with `showSlider`.
- An `Icon` parameter (`Param::icon`) opens Macro Deck's icon browser. Read it with `req.icon_param(name)` / `IconRef::param(&map, name)`: the action editor stores the bare library id (an `icon-pack` `IconRef`), a widget configuration form an `{type, reference}` object; both read the same. `IconSnapshot::reference(version, &icon)` shows it as the button's icon. `.default_plugin_icon(key, name)` preselects an icon of the plugin's own bundled pack, which Macro Deck translates in UI trees (widget configuration forms) only: its action editor neither translates it nor shows an object, so an action's form leaves that default out and the plugin reads an empty value as its own default.
- Devices: register a device once when the hardware appears (`cx.md().register_device(Device::new(serial, ..))`) and report `set_device_presence(serial, Offline)` when it goes; the runtime keeps the catalogue, offers it again with every session (also while none is open: `Ok(None)`), and answers the host's `devices`. A device `id` is its identity: a serial number, never an index or a handle. Nothing a plugin does deletes a device.
- `DeviceProvider` methods run on worker threads and may block. For one session they never overlap and arrive in order (a surface or key picture not newer than the last delivered is dropped), because the session delivers under a lock: never call `paint_device_keys` from `surface_changed` or `key_image_changed`. Device sessions are never resumed: a lost connection closes them (`session_closed`) and the host opens new ones.
- Key images: a layout whose grid has `.key_size(..)` and `.key_images(KeyImageFormat::..)` makes Macro Deck render every key into a finished picture in the hardware's size, encoding, rotation and mirroring; the provider only writes `image.bytes` to the key. The runtime fetches all keys right after `session_opened` when the device uses one of the plugin's own layouts. Without key images the provider draws the `DeviceSurface` itself and fetches icons with `device_icon` / `device_widget_icon`.
- The host fixes a session's key-image format when it opens the session, from the layout it has resolved for the device by then, and it reads the plugin's devices the moment the plugin connects. A session that arrives without key images although the device's own layout asks for them is therefore reopened by the runtime, once per connection: it registers the layout, unregisters the device and registers it again (`reopen_for_key_images`). The provider sees that first session open and close.
- Key images need `device-provider` version 3, which Macro Deck serves from 3.1; 3.0.x agrees to version 2 and sends surfaces only (`session.key_images` is `None`, the runtime logs why and does not reopen). `cx.md().capability_version("device-provider")` tells which it is. `spec/` follows the host's main branch, which can be ahead of the Macro Deck a user has installed.
- Report keys with `cx.md().device_key_down(&session.id, row, column)` / `device_key_up(..)`: the runtime finds the widget on the current surface, sends what it reacts to (`Press` then `Release`, or `ShortPress`), and releases the widget the key went down on. Widget ids always come from the current surface. A rejected interaction is normal (nothing ran, the session stays open).
- A layout's `id` is a model, not a device: stable, never a serial. `Device::layout(local_id)` names one of the plugin's own; the runtime sends the qualified id the host answered. Declare `.max_widget_size(1, 1)` and `screen_savers(false)` for hardware made of separate key displays, and leave `custom_folder_views` unset on a grid with key images.
- Macro Deck's docs ask a device plugin to list `host:devices` and `host:layouts` in `manifest.json` `permissions` (declared, not enforced).
- Capabilities are declared in the session request only. Never send `capability.declare` after the welcome: on the socket it is a re-declaration, the host unregisters and registers the plugin for it, and right after connecting that collides with the first registration and stalls the session for a minute (seen against Macro Deck 3 on 2026-11-30).
- Asset content hashes are `sha256:` plus the lowercase hex digest (`wire::content_hash`), in both directions; the host compares the text on commit.
- A new capability kind gets its own `capability/<kind>/` folder (see Source layout), implements `capability::Capability` in its `registry.rs`, reads its operations with `capability::parse_op` into a serde-tagged enum like `capability::actions::ops::ActionOp` (with an `#[serde(other)] Unsupported` variant it answers with `ProtocolError::unsupported`), answers with `Serialize` DTOs, and is added to the `capabilities` list in `runtime::run`. A kind that must act when a session opens or drops overrides `Capability::session_opened` / `session_lost` (both run on the session thread: hand host calls to a thread). The session needs no change. Never handle a kind as ad-hoc JSON in plugin code.

**Testing a Macro Deck plugin:**

```bash
cargo test -p macrodeck-lib                                  # unit tests, including the spec drift tests
cargo build -p macrodeck-lib --examples
cargo run -p macrodeck-lib --example mock_host -- target/debug/examples/hello_plugin.exe   # scripted host, 110 checks
# official suite (needs `dotnet tool install --global MacroDeck.Plugin.Cli`). The mock host copies
# examples/bundle/ (manifest.json, icon.svg) next to the exe; against the bare executable:
macrodeck-plugin test --executable <absolute path to hello_plugin.exe>
# the manifest checks (MDC0104-0107) need a packed artifact: a folder with the exe, manifest.json and icon.svg
macrodeck-plugin pack --source <that folder> --output hello.macroDeckPlugin
macrodeck-plugin test --artifact <absolute path to hello.macroDeckPlugin>
```

---

## Building a plugin

### Core concepts

A plugin is built on four pillars:

1. **Actions** — Per-key logic. Each Stream Deck key using an action gets its own instance. Lives in `src/actions/`. *Platform code.*
2. **Adapters** — Background workers (threads) for I/O, polling, or long-running tasks. Lives in `src/adapters/` (create when needed). *Shared: runs on both platforms.*
3. **State (Extensions)** — Shared state stores registered at startup, accessed anywhere via `cx.try_ext::<T>()`. Lives in `src/state/`. *Shared.*
4. **Topics (Pub/Sub)** — Typed event channels that decouple components. Defined in `src/topics.rs`. *Shared.*

### Shared and platform code

| Shared (`deck-core`, `deck-input`; same on both) | Stream Deck only | Macro Deck only |
|---|---|---|
| Topics, `Bus`/`BusTyped`, adapters, extensions, `cx.bus()`, `cx.try_ext()`, `#[derive(ActionSettings)]` / `Settings` (reading values), input simulation (`InputAdapter`, `InputBusExt`), `init` logging, `ActionStatic` | `Action` per key (`&mut self`), `cx.sd()`, `cx.globals()`, `cx.sdpi()`, property inspector HTML, SD `HookEvent`, `manifest.json` in `.sdPlugin` | `Action` shared (`&self`, `definition`/`execute`/…), `cx.md()`, `Param` / `#[derive(ActionParams)]`, variables, events, setup flows, devices, layouts, dialogs (`UiProvider`), MD `HookEvent` |

A plugin for both platforms puts the shared column in a crate of its own that depends on `deck-core` (and `deck-input`) at the **same git tag** as the platform crates, so the tree holds one copy; each platform crate holds its actions, forms and `main` and registers the shared adapters and extensions. `examples/hello-shared` with the two hello examples is the reference.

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

    fn will_appear(&mut self, cx: &Context, ev: &incoming::WillAppear) { /* init key */ }
    fn did_receive_settings(&mut self, cx: &Context, ev: &incoming::DidReceiveSettings) { /* settings changed */ }
    fn key_down(&mut self, cx: &Context, ev: &incoming::KeyDown) { /* press */ }
    fn key_up(&mut self, cx: &Context, ev: &incoming::KeyUp) { /* release */ }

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
| `on_global_event` | Every Stream Deck event, unfiltered |
| `on_notify` | Topic event received |
| `init` / `teardown` | Instance created/destroyed |

Event views (`incoming::KeyDown`, …) expose their payload fields directly as references: `ev.context`, `ev.settings`, `*ev.ticks`.

**Action ID convention:** always `constcat::concat!(PLUGIN_ID, ".action-name")` so the ID matches the manifest UUID.

**Typed settings.** Instead of picking values out of the settings map by hand, derive `ActionSettings` on a struct and parse it. Keys are the camelCase field names (the PI's `setting=".."`); a missing or malformed value takes `default = ..`, else `Default::default()`. Numbers and booleans a PI sends as strings are accepted.

```rust
#[derive(ActionSettings, Default)]
struct MySettings {
    target: String,                 // "target"
    #[setting(default = 400)]
    hold_threshold: u64,            // "holdThreshold"
    #[setting(rename = "iconFile")]
    icon: Option<String>,
    #[setting(skip)]
    cached_label: Option<String>,   // not a setting
}

fn will_appear(&mut self, cx: &Context, ev: &incoming::WillAppear) {
    self.settings = Settings::from(ev.settings).parse();
}
```

Field types: `String`, `bool`, integers, `f64`, `PathBuf`, and `Option` of them; a string literal default converts into the field type (`default = "on"`). The derive is shared: the same struct reads a Macro Deck action's parameters, so settings structs can live in code shared by both (`hello-shared`'s `GreetSettings`). Declaring the form is not: a PI on Stream Deck, `#[derive(ActionParams)]` on Macro Deck.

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
| `OnAppLaunch` | Stream Deck: starts when the monitored application launches (`ApplicationsToMonitor` in the manifest). Macro Deck: never by itself |
| `Manual` | Started/stopped programmatically (`bus.adapter(AdapterControl::Start(..))`) |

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
| `bus.action_notify_context_t(ctx, topic, val)` | A specific key instance (Stream Deck only) |
| `bus.action_notify_id_t(action_id, topic, val)` | All instances of one action type |
| `bus.adapters_notify_all_t(topic, val)` | All adapters |

### Context (`cx: &Context`)

Available in all action methods and adapter `start`. One concrete type on both platforms; the platform methods come from an extension trait in the prelude.

| Method | Returns | Purpose | Where |
|--------|---------|---------|-------|
| `cx.bus()` | `Arc<dyn Bus>` | Publish topics, notify actions/adapters | shared |
| `cx.try_ext::<T>()` | `Option<Arc<T>>` | Access registered extensions | shared |
| `cx.sd()` | `&SdClient` | Send commands to Stream Deck | Stream Deck (`SdContextExt`) |
| `cx.globals()` | `GlobalSettings` | Read/write plugin-wide settings | Stream Deck |
| `cx.sdpi()` | `Sdpi` | Reply to PI datasource requests | Stream Deck |
| `cx.md()` | `&MdClient` | Call the Macro Deck host | Macro Deck (`MdContextExt`) |

**SdClient methods:**
```rust
cx.sd().set_title(ctx_id, Some("Title".into()), None, None);
cx.sd().set_title_simple(ctx_id, "Title");
cx.sd().set_state(ctx_id, 1);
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

Same layout as a Stream Deck plugin (`src/actions/`, `src/adapters/`, `src/state/`, `src/topics.rs`); adapters, state, topics and typed settings are written exactly as above and work on both platforms (see "Shared and platform code"). What differs is the action and the entry point:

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

The plugin is an executable named in `manifest.json` `entrypoints` (self-contained, no `runtime` field); the host injects `MACRO_DECK_PLUGIN_*` variables when it launches it.

The plugin's directory is where its `manifest.json` is: next to the executable, or two folders above it in the `runtimes/<rid>/` layout that `macrodeck-plugin build` requires for a package (`launch::plugin_dir`). The plugin id for self-registration and the plugin icon are read from there.

Started by hand instead (`macrodeck-plugin run --executable <path>`, an IDE), the plugin registers itself: it reads its id from that `manifest.json`, asks the user once to approve it in Macro Deck (Developer Mode must be on), and keeps the credential in `%LOCALAPPDATA%\MacroDeck\plugins\<id>\credentials.json` (or `MACRO_DECK_PLUGIN_STATE_DIRECTORY`). `MACRO_DECK_PLUGIN_ENROLLMENT_TOKEN` enrols with a Developer token without a prompt; `MACRO_DECK_PLUGIN_PAIRING=false` forbids the prompt. A rejected or expired prompt is fatal for that run: restart the plugin to be asked again. Action local ids are plain ids (`toggle`), not `PLUGIN_ID`-prefixed.

### How a Macro Deck action differs

On Stream Deck the action *is* the key and pushes its image and state. On Macro Deck the button belongs to the user: an action is a step in the button's flow, there are no per-button instances, and the host *asks* the plugin, each time with the parameters the user configured.

| Method | When the host calls it | Return |
|--------|------------------------|--------|
| `definition` | on connect | name, description, parameters, what the action provides |
| `execute` | a flow reaches the action | `ActionResult` |
| `options` | a dynamic dropdown opens in the editor | the list for `req.parameter`, given the draft |
| `state` | polled while a button follows the action | the state set and the active id |
| `icon` | polled likewise | an identity (version) for the current icon |
| `icon_content` | only when that version changed | the image bytes |

`state` and `icon` only take effect on buttons where the user adopted the action as state or icon provider.

### Parameters from a settings struct, options, state and icon

One struct carries the typed values (`ActionSettings`, from `deck-core`) and the form the host renders (`ActionParams`). Both derives agree on key names and defaults.

```rust
#[derive(ActionSettings, ActionParams)]
struct LightSettings {
    #[param(label = "Light", dynamic, searchable, required)]
    light: String,
    #[param(label = "Brightness", slider(min = 0, max = 100))]
    #[setting(default = 100)]
    brightness: u32,
    #[param(label = "Mode", choices("on" = "On", "off" = "Off"), only_when("light", "desk"))]
    #[setting(default = "on")]
    mode: String,
}

impl Action for ToggleLight {
    fn id(&self) -> &str { Self::ID }

    fn definition(&self) -> ActionDefinition {
        ActionDefinition::new("Toggle light")
            .params::<LightSettings>()
            .provides_state()
            .provides_icon()
    }

    fn execute(&self, cx: &Context, req: &ExecuteRequest) -> ActionResult {
        let s: LightSettings = req.settings().parse();
        let now_on = /* toggle s.light */ true;
        ActionResult::expecting(if now_on { "on" } else { "off" })   // the state `state` reports next
    }

    fn options(&self, cx: &Context, req: &OptionsRequest) -> OptionsResult {
        match req.parameter.as_str() {
            "light" => OptionsResult::new([("kitchen".into(), "Kitchen".into())]),
            _ => OptionsResult::default(),
        }
    }

    fn state(&self, cx: &Context, parameters: &Map<String, Value>) -> Option<StateSnapshot> {
        let s: LightSettings = Settings::from(parameters).parse();
        if s.light.is_empty() { return None; }                      // unfinished draft
        Some(StateSnapshot::new(
            vec![StateDef::new("off", "Off"), StateDef::new("on", "On")],
            Some("on"),
        ))
    }

    fn icon(&self, cx: &Context, parameters: &Map<String, Value>) -> Option<IconSnapshot> {
        Some(IconSnapshot::content("kitchen-on", "image/png"))      // identity only, cheap
    }

    fn icon_content(&self, cx: &Context, parameters: &Map<String, Value>, version: &str) -> Option<IconContent> {
        Some(IconContent::png(render_png()))                        // None if `version` moved on
    }
}
```

`#[param(..)]` options: `label`, `description`, `placeholder`, `required`, `searchable`, `only_when("parameter", "value", ..)` and one editor: `text`, `multiline`, `number`, `toggle`, `dynamic`, `color`, `file`, `folder`, `icon`, `image`, `slider(min = .., max = ..)`, `choices("value" = "Label", ..)`. Without an editor the field type picks one. State ids are persisted in the user's profile: stable lowercase kebab-case, never renamed. Icon bytes are uploaded over the protocol's asset pipeline by the runtime; `icon_content` just returns them.

`crates/macrodeck-lib/examples/hello_plugin.rs` has a complete action using all of this.

### Variables

A `VariableProvider` lists definitions and answers reads; register it with `Plugin::add_variables`. The user gets `{{ vars.<name> }}`.

```rust
struct HelloVariables;

impl VariableProvider for HelloVariables {
    fn variables(&self, _cx: &Context) -> Vec<VariableDefinition> {
        vec![
            VariableDefinition::new("greetings", "hello_greetings", VariableType::Numeric),
            VariableDefinition::new("brightness", "hello_brightness", VariableType::Numeric)
                .unit("%")
                .semantic_kind(semantic_kind::PERCENTAGE)
                .writable(),                                       // a Slider can bind to it
        ]
    }

    fn read(&self, cx: &Context, id: &str) -> VariableReading {
        match id {
            "greetings" => VariableReading::of(cx.try_ext::<Stats>().map(|s| s.count())),
            "brightness" => VariableReading::of(dimmer(cx)).range(0.0, 100.0, 1.0),
            _ => VariableReading::unavailable(),                   // "no value right now"
        }
    }

    fn write(&self, cx: &Context, _id: &str, value: VariableValue) -> WriteResult {
        match value.as_f64() {
            Some(v) => { set_dimmer(cx, v.clamp(0.0, 100.0)); WriteResult::Applied }  // next read is the truth
            None => WriteResult::InvalidValue("Expected a number".into()),
        }
    }
}
```

Types: `Text`, `Numeric`, `Boolean`, `Color` (text, `#rrggbb`). A value is `VariableValue` (`From` a string, number, bool, or `Option` of them, `None` being unavailable). Definition options: `display_name`, `description`, `icon`, `unit`, `semantic_kind`, `decimal_places`, `refresh_every`, `attribute`, `writable` / `commit_on_release`, `not_shareable`, `configuration`. Override `declared_variables` (shown before configuration) and `depends_on_configuration` when the set changes with configuration.

### Events

An `EventProvider` declares the events the plugin raises; the user starts a flow from one with a trigger. Register it with `Plugin::add_events` and publish occurrences from anywhere (usually an adapter):

```rust
struct StudioEvents;

impl EventProvider for StudioEvents {
    fn events(&self, _cx: &Context) -> Vec<EventDefinition> {
        vec![
            EventDefinition::new("scene-changed", "Scene changed")
                .category("Scenes")
                .param(Param::dynamic_choice("sceneId", "Scene").placeholder("Any scene"))  // narrows the trigger
                .payload(Param::text("sceneId", "Scene id"))                               // what an occurrence carries
                .payload(Param::text("sceneName", "Scene")),
        ]
    }

    fn options(&self, _cx: &Context, _event_id: &str, req: &OptionsRequest) -> OptionsResult {
        OptionsResult::new([("intro".into(), "Intro".into())])   // fills the dynamic choice
    }
}

// in an adapter thread:
cx.md().publish_event("scene-changed", json!({ "sceneId": id, "sceneName": name }));
```

### Setup flows and stored config

What a Stream Deck plugin keeps in global settings, a Macro Deck plugin asks for once in a setup flow; Macro Deck renders the dialog and stores the answers as a config entry (secret fields encrypted).

```rust
#[derive(Default)]
struct BridgeSetup;

impl SetupFlow for BridgeSetup {
    fn start(&mut self, _cx: &Context, _flow: &FlowContext) -> FlowResult {
        FlowResult::step(step())
    }

    fn submit(&mut self, _cx: &Context, _step: &str, input: &FlowInput, _flow: &FlowContext) -> FlowResult {
        let s: BridgeSettings = input.settings().parse();        // same typed settings as actions
        if !can_connect(&s.host, input.str("token").unwrap_or_default()) {
            return FlowResult::error(step(), "Cannot reach the bridge.").field_error("host", "Check the address.");
        }
        FlowResult::complete("Light bridge")                     // every field is stored
    }
}

fn step() -> FlowStep {
    FlowStep::new("bridge")
        .title("Connect the light bridge")
        .instruction("Press the link button on the bridge.")
        .field(Param::url("host", "Address").required())
        .field(Param::secret("token", "API token").required())
}

Plugin::new().setup_flow(SetupFlowProvider::new(BridgeSetup::default).single_entry())
```

Read the entry where the plugin needs it, on a thread (the calls block), at `SessionOpened` and again at `ConfigChanged`:

```rust
let entry = cx.md().config_entries()?.into_iter().next();       // None until the user completed setup
let host = cx.md().config_string(&entry.id, "host")?;
let token = cx.md().config_secret(&entry.id, "token")?;          // never log it
```

`FlowResult` also has `external(url, resume_step_id)` (OAuth: `FlowContext` carries `redirect_uri`, `state` and, on the resumed step, `authorization_code`), `complete(..).with_value(key, FlowValue::Secret(token))` for values the user never typed, and `complete_without_entry()`. `FlowStep` has `description`, `copy_value`, `instruction_with_values`, `link`, `fields::<T: ActionParams>()` and `advanced(..)`.

### Devices and layouts

A device plugin brings hardware into Macro Deck: a layout says what a model's surface is, a device is one unit of it, and a `DeviceProvider` shows what Macro Deck tells it to. Macro Deck owns the rest (names, startup profiles, device settings) and runs the actions.

```rust
fn pad_layout() -> Layout {
    Layout::new("pad-3x5", "Pad")                              // a model, not a device
        .grid(
            LayoutGrid::new(3, 5)
                .key_size(72, 72)
                .max_widget_size(1, 1)                         // separate key displays
                .key_images(KeyImageFormat::jpeg().rotated(180)),   // what the hardware takes
        )
        .visuals(LayoutVisuals::new().static_icons().animated_icons().borders().screen_savers(false))
}

struct Pads;

impl DeviceProvider for Pads {
    fn key_image_changed(&self, cx: &Context, session: &DeviceSession, image: &KeyImage) {
        // A finished picture for one key, already in the hardware's format.
        if let Some(pad) = pads(cx).get(&session.provider_device_id) {
            pad.write_key(image.row, image.column, &image.bytes);
        }
    }

    fn session_closed(&self, cx: &Context, session: &DeviceSession, _reason: Option<&str>) {
        if let Some(pad) = pads(cx).get(&session.provider_device_id) { pad.clear(); }
    }
}

Plugin::new().add_layout(pad_layout()).device_provider(Pads)

// in the adapter that watches the hardware:
cx.md().register_device(Device::new(serial, "Pad").layout("pad-3x5").keys(15).supports_images())?;   // attached
cx.md().set_device_presence(serial, DevicePresence::Offline)?;                                        // unplugged

// on a key event:
if let Some(session) = cx.md().device_session(serial) {
    if down { cx.md().device_key_down(&session.id, row, column)?; }
    else    { cx.md().device_key_up(&session.id, row, column)?; }
}
```

| `DeviceProvider` method | When |
|--------|------|
| `session_opened` | the host opened a session for a registered device; `Err(reason)` refuses it. With key images and one of the plugin's own layouts the runtime paints every key right after |
| `surface_changed` | what the device shows changed: the complete `DeviceSurface` (profile, folder, layout, widgets with resolved labels and colours) |
| `key_image_changed` | the picture of one key changed (sessions with key images only) |
| `session_closed` | closed by the host, replaced by a new session, or the connection dropped |

Hardware that cannot take finished pictures leaves `key_images` out and draws `surface_changed` itself: `surface.widgets` carry position, size, `appearance` (label, colours, `icon_id`) and `supported_interactions`; `cx.md().device_icon(&session.id, icon_id, Some(72), known_etag)` fetches an icon. `cx.md().device_interaction(..)` reports anything other than a grid key (the host runs only the four press kinds today; dials and touch are answered `NotSupported`). `crates/macrodeck-lib/examples/hello_plugin.rs` has a pad without hardware that uses all of this.

### Dialogs

An action can ask the person who pressed in a dialog of the plugin's own: Macro Deck draws the frame and the title, the plugin serves the content as a tree of nodes. Build it from the default-styled nodes, which look right in a dialog and follow the light and dark theme:

| Node | What it is |
|------|-----------|
| `UiNode::dialog(key)` | the root: its parts one under the other, spaced |
| `UiNode::heading(key, text)` / `body(..)` / `caption(..)` | semibold heading, wrapping paragraph, grey detail |
| `UiNode::choices(key)` | a scrolling list of choices |
| `UiNode::choice(key, title)` + `.detail(text)` | a padded row with a quiet face; pressing it settles the dialog with `key` |
| `UiNode::link(key, text)` | pressable grey text without a face; its press reaches `event` |

They are ordinary nodes, so any setter still changes them; `ui_style` holds their sizes and the choice face (a translucent grey, since a button's face must be a literal colour and an omitted one is the accent). Below them are the plain `stack`, `list`, `button`, `text` and, for any other component, `UiNode::new(type, key)` with `.prop(..)`. Text takes theme roles (`TextRole::Secondary`); send a literal colour only where the colour is data.

```rust
const PICKER: &str = "light-picker";

impl Action for PickLight {
    // id, definition …
    fn execute(&self, cx: &Context, req: &ExecuteRequest) -> ActionResult {
        match req.interactions.show_modal_and_wait(&Modal::new(PICKER).title("Which light?")) {
            Ok(ModalOutcome::Completed(answer)) => toggle(cx, answer.as_str().unwrap_or_default()),
            Ok(_) => ActionResult::Success,                    // dismissed, or nobody to ask
            Err(e) => ActionResult::failed_with(ActionError::Unavailable, e.message),
        }
    }
}

struct Dialogs;

impl UiProvider for Dialogs {
    fn open(&self, _cx: &Context, surface: &UiSurface) -> Option<Box<dyn UiView>> {
        (surface.view_id() == Some(PICKER)).then(|| Box::new(Picker) as Box<dyn UiView>)
    }
}

struct Picker;

impl UiView for Picker {
    fn tree(&mut self, _cx: &Context) -> UiNode {
        UiNode::dialog("picker")
            .child(UiNode::choices("lights").children([
                UiNode::choice("kitchen", "Kitchen").detail("Off"),
                UiNode::choice("desk", "Desk lamp").detail("On"),
            ]))
            .child(UiNode::link("hint", "Not listed?"))
    }
}

Plugin::new().add_action(PickLight).ui_provider(Dialogs)
```

| `UiView` method | When |
|--------|------|
| `tree` | a client attaches, the host resynchronises, or the view asked for `UiUpdate::Rebuild` |
| `event` | a client acted on a node that declared the event with `.on(UiEventKind::Press)` (not a press on an `answer` node); returns `UiUpdate::None`, `Rebuild` or `Patch(vec![PatchOp::set("picker.hint.text", "text", "…")])` |
| `closed` | the host ended the session (answered, dismissed, client gone) or the connection dropped |

`Modal::new(view_id).title(..).data(key, value)`: the data reaches `open` as `surface.data()`, next to `culture()` and `hour_cycle()`. `show_modal` (without waiting) returns whether it opened. From a view's event, `origin.show_modal(..)`, `origin.report_failure(msg)` and `origin.open_url(url)` act on the client that pressed. Lengths are fractions of the dialog's basis (`Length::basis(0.05)`); a tree taller than the dialog scrolls.

### Plugin icon

Name the icon in `manifest.json` (`"icon": "icon.svg"`, next to the executable); the runtime declares the `icons` kind and uploads it on every connect. Nothing to write in code.

### Bundled icon packs

Declare them in `manifest.json` (`"bundledIconPacks": [{"key": "sck3", "path": "icon-packs/sck3.macroDeckIconPack"}]`, path relative to the manifest, `/` separators). An installed plugin needs nothing more: the host imports the packs from the package. A plugin started by hand has no package, so in a development run the runtime syncs them itself (`icon_packs.rs`, like the .NET SDK's `BundledIconPackSync`): on every connect, off the session thread, it reads every pack, calls `icon-packs/sync-bundled` with key, content hash and length, uploads the archives the host answers in `uploadRequired` (asset kind `icon-pack`), syncs again, and rebuilds the open UI views when the host answers `changed`.

- On only when `MACRO_DECK_PLUGIN_BUNDLED_ICON_PACKS` is `sync` or `watch`; `macrodeck-plugin run` sets it for a self-registering run. `watch` also syncs again 300 ms after the manifest or a pack file changed (polled).
- The packs are read below `MACRO_DECK_PLUGIN_BUNDLED_ICON_PACKS_ROOT` if set (the CLI sets it only with `--project`), else in the plugin's directory: the folder of the executable or up to two above it that holds `manifest.json`. A Rust plugin with the exe in `bundle/out/win-x64/` and the manifest in `bundle/` is found that way.
- A key missing, an unsafe path or one pack unreadable skips the whole sync (with a warning): the host removes a key the set leaves out. A pack over 8 MiB cannot be synced; install the built plugin instead.
- In a development run the host knows the plugin's packs only after the sync, so `plugin_icon_resource` answers `None` until then. Look icons up at `HookEvent::IconPacksReady { changed }` (fired once after every `SessionOpened`: at once for an installed plugin, after the sync in a development run, again after each `watch` re-sync), on a thread of its own, not at `SessionOpened`.
- `macrodeck_lib::plugin_dir()` is the folder that holds `manifest.json` (see above), and `macrodeck_lib::bundled_icon_pack_path(key)` the file of one declared pack (`None` if undeclared or missing), for a plugin that reads its own pack's pictures.
- Show a pack's icon without uploading it: `cx.md().plugin_icon_resource(key, name)` (`icon-packs/get-icon-resource`) and, for any library icon by id, `cx.md().icon_resource(id)` (`get-icon`) answer a `UiResource` for `UiNode::image` (`None` when unknown). Neither gives the bytes. `UiResource::icon_id()` reads the library id out of such a handle (`app.macro-deck.plugin-icon.<id>[.a]`, the host's current format, documented as opaque), so a plugin can map a picked `IconRef` back to an icon of its own pack (ask once per name, keep the map) and read the pixels from its pack file.
- `CAPABILITY_UNSUPPORTED` turns the sync off for the run; any other refusal (`ICON_PACK_SYNC_NOT_ALLOWED` for a managed session, `ICON_PACK_INVALID`) is logged and tried again on the next connect.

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

> Note: the framework crates are consumed by plugins as **git dependencies pinned to a tag**. Cargo picks the package by name out of the workspace repo, e.g. `streamdeck-lib = { git = "https://github.com/veelume/deck-kit", tag = "v0.7.0" }`. All crates share one version and one `v<version>` tag (`release.toml`: `shared-version`, `consolidate-commits`). Cutting a release is what lets a plugin bump to new framework features. Depend only on the platform crate (`streamdeck-lib` / `macrodeck-lib`); use `deck-core` items through its re-exports so the tree never contains two copies of `deck-core`. The one exception is a crate shared by a Stream Deck and a Macro Deck plugin: it depends on `deck-core` directly, at the same tag as the platform crates.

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
