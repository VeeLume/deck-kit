//! The Macro Deck half of the hello plugin.
//!
//! **Shared** (`examples/hello-shared`, used unchanged by the Stream Deck example in
//! `crates/streamdeck-lib/examples/hello_streamdeck.rs`): the heartbeat topic and its adapter,
//! the `Stats` and `Lights` extensions, and the typed `GreetSettings`.
//!
//! **Macro Deck only** (this file): actions the host asks (`definition`, `execute`,
//! `options`, `state`, `icon`) with forms declared through `Param` and `ActionParams`, one
//! that asks the pressing client to pick something, one that asks in a dialog the plugin
//! serves itself (the `ui` kind), variables (one of them writable), an
//! event raised when a light is toggled, a setup flow whose stored entry a hook reads, logs
//! forwarded to the host, and a device: a pad without hardware, with a layout that asks for
//! key images. `examples/bundle/` holds its manifest and icon.
//!
//! Run it against the scripted mock host:
//!   cargo run -p macrodeck-lib --example mock_host -- target/debug/examples/hello_plugin.exe

// shared: the platform-neutral half
use hello_shared::{
    GreetSettings, HEARTBEAT, Heartbeat, HeartbeatAdapter, KNOWN_LIGHTS, Lights, Stats,
};
// Macro Deck only
use macrodeck_lib::prelude::*;
use serde_json::{Map, Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PLUGIN_ID: &str = "com.example.hello-rust";

/// The shared list of lights, answered as Macro Deck dynamic options.
fn light_options() -> OptionsResult {
    OptionsResult::new(
        KNOWN_LIGHTS
            .iter()
            .map(|(id, label)| (id.to_string(), label.to_string())),
    )
}

// ---- actions -------------------------------------------------------------

#[derive(Default)]
pub struct SayHello;

impl ActionStatic for SayHello {
    const ID: &'static str = "say-hello";
}

impl Action for SayHello {
    fn id(&self) -> &str {
        Self::ID
    }

    // Declaring the form is Macro Deck's (the host renders it); the key matches the shared
    // `GreetSettings` field that reads the value back in `execute`.
    fn definition(&self) -> ActionDefinition {
        ActionDefinition::new("Say hello")
            .description("Shows a greeting notification")
            .param(
                Param::text("name", "Name")
                    .required()
                    .default_value("world"),
            )
    }

    fn topics(&self) -> &'static [&'static str] {
        &[HEARTBEAT.name]
    }

    fn on_notify(&self, cx: &Context, event: &ErasedTopic) {
        if let Some(Heartbeat(n)) = event.downcast(HEARTBEAT)
            && let Some(stats) = cx.try_ext::<Stats>()
        {
            stats.set_beats(*n);
        }
    }

    fn execute(&self, cx: &Context, req: &ExecuteRequest) -> ActionResult {
        let s: GreetSettings = req.settings().parse();
        if let Some(stats) = cx.try_ext::<Stats>() {
            stats.greet();
        }
        // Reaches the host's log viewer too (see `main`).
        tracing::info!(name = %s.name, "saying hello");
        // Plugin → host call from inside the handler (blocking; we are on a worker thread).
        cx.md().notify("Hello", s.greeting()).into()
    }
}

#[derive(Default)]
pub struct Wait;

impl ActionStatic for Wait {
    const ID: &'static str = "wait";
}

impl Action for Wait {
    fn id(&self) -> &str {
        Self::ID
    }

    fn definition(&self) -> ActionDefinition {
        ActionDefinition::new("Wait")
            .param(Param::slider("seconds", "Seconds", 0.0, 60.0).default_value(1))
    }

    fn execute(&self, _cx: &Context, req: &ExecuteRequest) -> ActionResult {
        let secs = req.f64_param("seconds").unwrap_or(1.0);
        if req.cancel.wait(Duration::from_secs_f64(secs)) {
            ActionResult::failed("cancelled")
        } else {
            ActionResult::Success
        }
    }
}

/// Asks the client that pressed to pick a track of a music player.
#[derive(Default)]
pub struct PickTrack;

impl ActionStatic for PickTrack {
    const ID: &'static str = "pick-track";
}

impl Action for PickTrack {
    fn id(&self) -> &str {
        Self::ID
    }

    fn definition(&self) -> ActionDefinition {
        ActionDefinition::new("Pick a track")
            .param(Param::text("player", "Music player").required())
    }

    fn execute(&self, _cx: &Context, req: &ExecuteRequest) -> ActionResult {
        let Some(player) = req.str_param("player").filter(|p| !p.is_empty()) else {
            return ActionResult::failed_with(ActionError::InvalidParameter, "No player selected");
        };
        // Blocks until the host took the request, so this execute is still live for it.
        match req.interactions.request_item_picker(
            player,
            CatalogItemKind::Track,
            Some("What should play?"),
        ) {
            Ok(()) => ActionResult::Success,
            Err(e) => ActionResult::failed_with(ActionError::Unavailable, e.message),
        }
    }
}

// ---- a dialog: asking the person in a view of the plugin's own ---------------

/// The dialog `PickLight` opens; `LightPicker` builds it.
const LIGHT_PICKER: &str = "light-picker";

/// Asks the client that pressed which light it means, in one of the plugin's dialogs.
#[derive(Default)]
pub struct PickLight;

impl ActionStatic for PickLight {
    const ID: &'static str = "pick-light";
}

impl Action for PickLight {
    fn id(&self) -> &str {
        Self::ID
    }

    fn definition(&self) -> ActionDefinition {
        ActionDefinition::new("Pick a light").description("Asks which light you mean")
    }

    fn execute(&self, cx: &Context, req: &ExecuteRequest) -> ActionResult {
        let modal = Modal::new(LIGHT_PICKER)
            .title("Which light?")
            .data("asked", "pick-light");
        // Blocks this execute until the person answers; its deadline bounds the wait.
        match req.interactions.show_modal_and_wait(&modal) {
            Ok(ModalOutcome::Completed(answer)) => {
                let light = answer.as_str().unwrap_or_default();
                let label = KNOWN_LIGHTS
                    .iter()
                    .find(|(id, _)| *id == light)
                    .map_or(light, |(_, label)| label);
                cx.md()
                    .notify("Light", format!("You picked {label}"))
                    .into()
            }
            // Dismissed, or nobody to ask (a run without a client): nothing to do.
            Ok(_) => ActionResult::Success,
            Err(e) => ActionResult::failed_with(ActionError::Unavailable, e.message),
        }
    }
}

/// Serves the plugin's views: the light picker dialog and the tiles of the `hello-tile`
/// widget type.
struct HelloUi;

impl UiProvider for HelloUi {
    fn surfaces(&self) -> Vec<UiSurfaceKind> {
        vec![
            UiSurfaceKind::dialog(),
            UiSurfaceKind::widget(),
            UiSurfaceKind::preview(),
            UiSurfaceKind::config(),
        ]
    }

    fn open(&self, cx: &Context, surface: &UiSurface) -> Option<Box<dyn UiView>> {
        let tile = cx.md().widget_type_id(HELLO_TILE);
        if surface.is_widget_of(&tile) {
            return Some(Box::new(HelloTile::new(cx, surface)));
        }
        // Editing a tile: the form the settings struct declares, ready-made.
        if surface.is_widget_config_of(&tile) {
            return Some(tile_config().view(surface));
        }
        // Decline anything else this plugin does not have rather than guess.
        (surface.is_dialog() && surface.view_id() == Some(LIGHT_PICKER))
            .then(|| Box::new(LightPickerView { hinted: false }) as Box<dyn UiView>)
    }
}

struct LightPickerView {
    hinted: bool,
}

impl LightPickerView {
    fn hint(&self) -> &'static str {
        if self.hinted {
            "Add lights in the bridge setup."
        } else {
            "Not listed?"
        }
    }
}

impl UiView for LightPickerView {
    fn tree(&mut self, cx: &Context) -> UiNode {
        let lights = cx.try_ext::<Lights>();
        // The default-styled nodes: one choice per light, which settles the dialog with the
        // light's id, and a quiet pressable line under them.
        let rows = KNOWN_LIGHTS.iter().map(|(id, label)| {
            let on = lights.as_ref().is_some_and(|l| l.is_on(id));
            UiNode::choice(*id, *label).detail(if on { "On" } else { "Off" })
        });
        UiNode::dialog("picker")
            .child(UiNode::choices("lights").children(rows))
            .child(UiNode::link("hint", self.hint()))
    }

    fn event(&mut self, _cx: &Context, event: &UiEvent, _origin: &UiOrigin) -> UiUpdate {
        // Only the hint reacts here: a light's press settles the dialog on the client.
        if event.node_id != "picker.hint" || self.hinted {
            return UiUpdate::None;
        }
        self.hinted = true;
        UiUpdate::Patch(vec![PatchOp::set("picker.hint.text", "text", self.hint())])
    }
}

// ---- a widget type: a tile the plugin draws -------------------------------------

/// The widget type's local id: what every placed tile stores (qualified by the host).
const HELLO_TILE: &str = "hello-tile";
/// The tile's picture, registered as a UI resource under one name for every tile.
const TILE_PNG: &[u8] = include_bytes!("bundle/tile.png");
const TILE_ART: &str = "hello-tile";

/// One struct for a tile's data: its keys and defaults (`ActionSettings`, to read it), the
/// configuration form and the data schema (`ActionParams`, through `WidgetConfig`).
#[derive(ActionSettings, ActionParams)]
pub struct TileSettings {
    #[param(label = "Label", description = "Shown under the picture")]
    #[setting(default = "Hello")]
    label: String,
    #[param(label = "Show the picture", toggle)]
    #[setting(default = true)]
    picture: bool,
    #[param(label = "Room", choices("kitchen" = "Kitchen", "office" = "Office"))]
    #[setting(default = "kitchen")]
    room: String,
    /// Its list depends on the room: the form asks again when the room changes.
    #[param(label = "Light", dynamic, searchable)]
    light: String,
}

/// The tile's configuration form. Presses are dynamic: the tile counts them until the
/// user binds a press flow in the flow editor, then the flows run them.
fn tile_config() -> WidgetConfig {
    WidgetConfig::of::<TileSettings>()
        .presses(TilePresses::dynamic(SayHello::ID))
        .options(|_cx, req| match req.parameter.as_str() {
            "light" => {
                let room = req.parameters.get("room").and_then(Value::as_str);
                let lights: &[(&str, &str)] = match room {
                    Some("office") => &[("desk", "Desk lamp")],
                    _ => &[("kitchen", "Kitchen")],
                };
                let filter = req.filter.as_deref().unwrap_or_default().to_lowercase();
                OptionsResult::new(
                    lights
                        .iter()
                        .filter(|(_, label)| label.to_lowercase().contains(&filter))
                        .map(|(id, label)| (id.to_string(), label.to_string())),
                )
            }
            _ => OptionsResult::default(),
        })
}

fn hello_tile_type() -> WidgetType {
    WidgetType::new(HELLO_TILE, "Hello tile")
        .description("A bulb and a label that count presses")
        // Schema, defaults, the config surface, flows and the default Short Press (which
        // makes hardware decks send presses while the tile counts them), from the form.
        .configured_by(&tile_config())
}

/// What each placed tile shows, by widget id. A widget has a view per viewer (the app, a
/// web client, the renderer of a hardware deck's keys), so its state lives here, not in
/// the view, and a change rebuilds every view of the widget.
#[derive(Default)]
pub struct TileStates(Mutex<std::collections::HashMap<String, TileState>>);

#[derive(Default, Clone, Copy)]
struct TileState {
    presses: u32,
    held: bool,
}

impl TileStates {
    fn get(&self, widget: &str) -> TileState {
        self.0
            .lock()
            .unwrap()
            .get(widget)
            .copied()
            .unwrap_or_default()
    }

    fn update(&self, widget: &str, f: impl FnOnce(&mut TileState)) {
        f(self
            .0
            .lock()
            .unwrap()
            .entry(widget.to_string())
            .or_default());
    }
}

/// One view of a tile: its picture, its label, and the presses it claims (`press-start`
/// and `press-end`, so the plugin can time a hold itself).
struct HelloTile {
    /// The placed widget; `None` for an editor preview or a picker card.
    widget: Option<String>,
    label: String,
    /// The light the user picked in the form, shown under the label.
    light: Option<String>,
    /// Whether the tile shows its picture (the form's toggle, and the picture registered).
    picture: bool,
    /// Whether the tile takes the presses (no press flow bound yet) or leaves them to the
    /// user's flows: a tree that declares a press event takes every press.
    claims: bool,
    /// The padding that keeps the content clear of the tile's rounded corner.
    safe_area: Length,
    /// A preview's own state: it has no widget to share it with.
    local: TileState,
}

impl HelloTile {
    fn new(cx: &Context, surface: &UiSurface) -> Self {
        // Blocks, on the worker that opens the session; bytes the host already holds are
        // not sent again, so every tile can ask. The client registers it again after a
        // reconnect, so the tree reads the current handle (`ui_resource`) instead of
        // keeping this one.
        let registered = match cx
            .md()
            .register_ui_resource(TILE_ART, TILE_PNG, "image/png")
        {
            Ok(_) => true,
            Err(e) => {
                tracing::warn!(error = %e, "tile picture not registered; drawing text only");
                false
            }
        };
        // The saved data, read through the same struct that declares the form; a reopened
        // session (after a save) brings the new data.
        let data = surface.widget_data();
        let settings: TileSettings = Settings::from(&data).parse();
        let claims = tile_config().claims_presses(&data);
        let picture = registered && settings.picture;
        let light = KNOWN_LIGHTS
            .iter()
            .find(|(id, _)| *id == settings.light)
            .map(|(_, name)| name.to_string());
        let widget = surface.widget_id().map(str::to_string);
        tracing::info!(
            widget = widget.as_deref().unwrap_or("-"),
            session = %surface.session_id,
            kind = %surface.kind,
            room = %settings.room,
            "tile session opened"
        );
        Self {
            widget,
            label: settings.label,
            light,
            picture,
            claims,
            safe_area: surface.safe_area(),
            local: TileState::default(),
        }
    }

    fn state(&self, cx: &Context) -> TileState {
        match (&self.widget, cx.try_ext::<TileStates>()) {
            (Some(widget), Some(states)) => states.get(widget),
            _ => self.local,
        }
    }

    fn caption(&self, cx: &Context) -> String {
        match self.state(cx) {
            TileState { held: true, .. } => "…".into(),
            TileState { presses: 0, .. } => self.label.clone(),
            TileState { presses: n, .. } => format!("{} ×{n}", self.label),
        }
    }
}

impl UiView for HelloTile {
    fn tree(&mut self, cx: &Context) -> UiNode {
        let mut tile = UiNode::button("tile")
            .justify(Justify::Center)
            .align(Align::Center)
            // Clear of the rounded corner; the content below fits inside it: 0.4 + 0.15 +
            // 0.1 + two gaps of 0.02, within the 0.8 the padding leaves.
            .padding(self.safe_area)
            .gap(Length::basis(0.02));
        if self.claims {
            tile = tile.on_all([UiEventKind::PressStart, UiEventKind::PressEnd]);
        }
        if let Some(art) = self
            .picture
            .then(|| cx.md().ui_resource(TILE_ART))
            .flatten()
        {
            tile = tile.child(UiNode::image("art", &art).size(Length::basis(0.4)));
        }
        tile = tile.child(UiNode::text("label", self.caption(cx)).size(Length::basis(0.15)));
        if let Some(light) = &self.light {
            tile = tile.child(
                UiNode::text("light", light.as_str())
                    .size(Length::basis(0.1))
                    .role(TextRole::Secondary),
            );
        }
        tile
    }

    fn event(&mut self, cx: &Context, event: &UiEvent, origin: &UiOrigin) -> UiUpdate {
        tracing::info!(
            widget = self.widget.as_deref().unwrap_or("-"),
            event = %event.kind,
            client = origin.client_id().unwrap_or("-"),
            "tile event"
        );
        let change = |s: &mut TileState| match event.kind {
            UiEventKind::PressStart => s.held = true,
            UiEventKind::PressEnd => {
                s.held = false;
                s.presses += 1;
            }
            _ => {}
        };
        match (&self.widget, cx.try_ext::<TileStates>()) {
            // Every view of the widget shows the change, this one included.
            (Some(widget), Some(states)) => {
                states.update(widget, change);
                cx.md().rebuild_widget(cx, widget);
                UiUpdate::None
            }
            _ => {
                change(&mut self.local);
                UiUpdate::Rebuild
            }
        }
    }

    fn closed(&mut self, _cx: &Context, reason: Option<&str>) {
        tracing::info!(
            widget = self.widget.as_deref().unwrap_or("-"),
            reason = reason.unwrap_or("-"),
            "tile session closed"
        );
    }
}

// ---- a device: a 2x3 pad without hardware -----------------------------------

/// The pad's serial number: what a device is registered under.
const PAD: &str = "DEMO-PAD-1";
/// Its layout's local id; Macro Deck knows it as `com.example.hello-rust::demo-pad`.
const PAD_LAYOUT: &str = "demo-pad";

/// What the pad would show. A real plugin keeps its open HID handles in such an extension.
#[derive(Default)]
pub struct PadKeys(Mutex<std::collections::HashMap<(u32, u32), Vec<u8>>>);

fn pad_layout() -> Layout {
    Layout::new(PAD_LAYOUT, "Demo pad")
        .grid(
            LayoutGrid::new(2, 3)
                .key_size(72, 72)
                .max_widget_size(1, 1)
                .key_images(KeyImageFormat::jpeg().rotated(180)),
        )
        .visuals(LayoutVisuals::new().static_icons().screen_savers(false))
}

/// Renders the pad's sessions. With key images there is nothing to draw: each picture
/// arrives finished, in the size and encoding the hardware takes.
struct PadProvider;

impl DeviceProvider for PadProvider {
    fn session_opened(&self, _cx: &Context, session: &DeviceSession) -> Result<(), String> {
        if session.provider_device_id != PAD {
            return Err("No such pad.".into());
        }
        tracing::info!(
            key_images = session.key_images.is_some(),
            "pad session opened"
        );
        Ok(())
    }

    fn surface_changed(&self, _cx: &Context, _session: &DeviceSession, surface: &DeviceSurface) {
        tracing::info!(
            revision = surface.revision,
            widgets = surface.widgets.len(),
            "pad surface"
        );
    }

    fn key_image_changed(&self, cx: &Context, _session: &DeviceSession, image: &KeyImage) {
        // Here a hardware plugin writes the bytes to the key.
        tracing::info!(
            bytes = image.bytes.len(),
            "pad key {},{} r{}",
            image.row,
            image.column,
            image.revision
        );
        if let Some(keys) = cx.try_ext::<PadKeys>() {
            let mut keys = keys.0.lock().unwrap();
            keys.insert((image.row, image.column), image.bytes.clone());
        }
    }

    fn session_closed(&self, cx: &Context, _session: &DeviceSession, reason: Option<&str>) {
        tracing::info!(reason = reason.unwrap_or("-"), "pad session closed");
        if let Some(keys) = cx.try_ext::<PadKeys>() {
            keys.0.lock().unwrap().clear();
        }
    }
}

/// Presses a key of the pad, as its hardware would report one.
#[derive(Default)]
pub struct PressPadKey;

impl ActionStatic for PressPadKey {
    const ID: &'static str = "press-pad-key";
}

impl Action for PressPadKey {
    fn id(&self) -> &str {
        Self::ID
    }

    fn definition(&self) -> ActionDefinition {
        ActionDefinition::new("Press a pad key")
            .param(Param::number("row", "Row").default_value(0))
            .param(Param::number("column", "Column").default_value(0))
    }

    fn execute(&self, cx: &Context, req: &ExecuteRequest) -> ActionResult {
        let cell = |name: &str| {
            req.parameters
                .get(name)
                .and_then(Value::as_u64)
                .unwrap_or(0) as u32
        };
        let (row, column) = (cell("row"), cell("column"));
        let Some(session) = cx.md().device_session(PAD) else {
            return ActionResult::failed_with(ActionError::NotConnected, "The pad has no session.");
        };
        // An adapter reading the hardware does exactly this on key down and key up.
        let pressed = cx.md().device_key_down(&session.id, row, column);
        let released = cx.md().device_key_up(&session.id, row, column);
        match (pressed, released) {
            (Err(e), _) | (_, Err(e)) => ActionResult::failed(e.message),
            (Ok(Some(InteractionResult::Accepted)), _) => ActionResult::Success,
            (Ok(None), _) => ActionResult::failed("Nothing on that key reacts to a press."),
            (Ok(Some(refused)), _) => ActionResult::failed(format!("Refused: {refused:?}")),
        }
    }
}

// ---- action with dynamic options, button state and icon --------------------

/// One struct is the typed parameters (`ActionSettings`) and the form the host renders
/// (`ActionParams`).
#[derive(ActionSettings, ActionParams)]
struct LightSettings {
    #[param(label = "Light", dynamic, required)]
    light: String,
    #[param(label = "Brightness", slider(min = 0, max = 100))]
    #[setting(default = 100)]
    brightness: u32,
}

#[derive(Default)]
pub struct ToggleLight;

impl ActionStatic for ToggleLight {
    const ID: &'static str = "toggle-light";
}

impl ToggleLight {
    /// "on"/"off" for a selected light. Half-typed drafts arrive at `state` and `icon`
    /// too: nothing selected is "nothing to report", not an error.
    fn status(cx: &Context, parameters: &Map<String, Value>) -> Option<(String, &'static str)> {
        let s: LightSettings = Settings::from(parameters).parse();
        if s.light.is_empty() {
            return None;
        }
        let on = cx.try_ext::<Lights>().is_some_and(|l| l.is_on(&s.light));
        Some((s.light, if on { "on" } else { "off" }))
    }
}

impl Action for ToggleLight {
    fn id(&self) -> &str {
        Self::ID
    }

    fn definition(&self) -> ActionDefinition {
        ActionDefinition::new("Toggle light")
            .description("Switches a light and shows whether it is on")
            .params::<LightSettings>()
            .provides_state()
            .provides_icon()
    }

    fn execute(&self, cx: &Context, req: &ExecuteRequest) -> ActionResult {
        let s: LightSettings = req.settings().parse();
        if s.light.is_empty() {
            return ActionResult::failed_with(ActionError::InvalidParameter, "No light selected");
        }
        let Some(lights) = cx.try_ext::<Lights>() else {
            return ActionResult::failed("Lights are not available");
        };
        let now_on = lights.toggle(&s.light);
        tracing::info!(light = %s.light, brightness = s.brightness, now_on, "toggled");
        // A trigger on "Light toggled" (narrowed to this light, or any) runs its flow.
        cx.md()
            .publish_event(LIGHT_TOGGLED, json!({ "light": s.light, "on": now_on }));
        // Other buttons following this light should read their state again now.
        cx.md().state_changed(Self::ID);
        // Name the state `state` will report next, so the button follows at once.
        ActionResult::expecting(if now_on { "on" } else { "off" })
    }

    fn options(&self, _cx: &Context, req: &OptionsRequest) -> OptionsResult {
        match req.parameter.as_str() {
            "light" => light_options(),
            _ => OptionsResult::default(),
        }
    }

    fn state(&self, cx: &Context, parameters: &Map<String, Value>) -> Option<StateSnapshot> {
        let (_, active) = Self::status(cx, parameters)?;
        Some(StateSnapshot::new(
            vec![StateDef::new("off", "Off"), StateDef::new("on", "On")],
            Some(active),
        ))
    }

    fn icon(&self, cx: &Context, parameters: &Map<String, Value>) -> Option<IconSnapshot> {
        let (light, status) = Self::status(cx, parameters)?;
        Some(IconSnapshot::content(
            format!("{light}-{status}"),
            "image/png",
        ))
    }

    fn icon_content(
        &self,
        cx: &Context,
        parameters: &Map<String, Value>,
        version: &str,
    ) -> Option<IconContent> {
        // Only serve the version that is still current; otherwise the host keeps its image.
        let (light, status) = Self::status(cx, parameters)?;
        if format!("{light}-{status}") != version {
            return None;
        }
        // A placeholder pixel; a real plugin renders the icon here.
        use base64::{Engine, engine::general_purpose::STANDARD};
        const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
        STANDARD.decode(PIXEL).ok().map(IconContent::png)
    }
}

// ---- events ----------------------------------------------------------------

const LIGHT_TOGGLED: &str = "light-toggled";

/// "Light toggled", raised by `ToggleLight`. The user can narrow a trigger to one light
/// (a dynamic choice) and use `light` and `on` in the flow it runs.
pub struct HelloEvents;

impl EventProvider for HelloEvents {
    fn events(&self, _cx: &Context) -> Vec<EventDefinition> {
        vec![
            EventDefinition::new(LIGHT_TOGGLED, "Light toggled")
                .category("Lights")
                .param(Param::dynamic_choice("light", "Light").placeholder("Any light"))
                .payload(Param::text("light", "Light"))
                .payload(Param::toggle("on", "On")),
        ]
    }

    fn options(&self, _cx: &Context, _event_id: &str, req: &OptionsRequest) -> OptionsResult {
        match req.parameter.as_str() {
            "light" => light_options(),
            _ => OptionsResult::default(),
        }
    }
}

// ---- setup flow --------------------------------------------------------------

/// The one-time setup: where the light bridge is and its API token. Macro Deck renders
/// the form and stores the answers (the token encrypted) as a config entry.
#[derive(Default)]
pub struct BridgeSetup {
    /// Failed attempts in this dialog: per-session state lives in the flow.
    attempts: u32,
}

#[derive(ActionSettings, ActionParams)]
struct BridgeSettings {
    #[param(
        label = "Bridge address",
        placeholder = "http://192.168.1.20",
        required
    )]
    host: String,
}

impl BridgeSetup {
    fn step() -> FlowStep {
        FlowStep::new("bridge")
            .title("Connect the light bridge")
            .instruction("Press the link button on the bridge.")
            .fields::<BridgeSettings>()
            .field(Param::secret("token", "API token").required())
    }
}

impl SetupFlow for BridgeSetup {
    fn start(&mut self, _cx: &Context, _flow: &FlowContext) -> FlowResult {
        FlowResult::step(Self::step())
    }

    fn submit(
        &mut self,
        _cx: &Context,
        _step: &str,
        input: &FlowInput,
        _flow: &FlowContext,
    ) -> FlowResult {
        let s: BridgeSettings = input.settings().parse();
        if !s.host.starts_with("http://") && !s.host.starts_with("https://") {
            self.attempts += 1;
            return FlowResult::error(Self::step(), format!("Attempt {} failed.", self.attempts))
                .field_error("host", "Enter an http:// or https:// address.");
        }
        // Both fields are stored; `token` encrypted, because it is a secret field.
        FlowResult::complete("Light bridge")
    }
}

/// Read the stored setup (at connect and whenever it changes). The reads block on the
/// host, so they run on a thread of their own, never on the hook's runtime thread.
fn load_bridge(cx: &Context) {
    let cx = cx.clone();
    std::thread::spawn(move || {
        let read = || -> anyhow::Result<()> {
            let md = cx.md();
            let Some(entry) = md.config_entries()?.into_iter().next() else {
                tracing::info!("bridge not set up yet");
                return Ok(());
            };
            let host = md.config_string(&entry.id, "host")?;
            // Never log a secret; whether there is one is fine.
            let has_token = md.config_secret(&entry.id, "token")?.is_some();
            tracing::info!(title = %entry.title, host = ?host, has_token, "bridge configured");
            Ok(())
        };
        if let Err(e) = read() {
            tracing::warn!("reading the bridge setup: {e}");
        }
    });
}

// ---- variables -------------------------------------------------------------

/// A dimmer level the `hello_brightness` variable reads and writes.
pub struct Dimmer(Mutex<f64>);

/// `{{ vars.hello_greetings }}`, `{{ vars.hello_lights_on }}` and a writable
/// `{{ vars.hello_brightness }}` a Slider widget can bind to. Answers from the extensions
/// the actions keep current; the host polls.
pub struct HelloVariables;

impl VariableProvider for HelloVariables {
    fn variables(&self, _cx: &Context) -> Vec<VariableDefinition> {
        vec![
            VariableDefinition::new("greetings", "hello_greetings", VariableType::Numeric)
                .display_name("Greetings sent")
                .decimal_places(0),
            VariableDefinition::new("lights-on", "hello_lights_on", VariableType::Numeric)
                .display_name("Lights on"),
            VariableDefinition::new("brightness", "hello_brightness", VariableType::Numeric)
                .display_name("Brightness")
                .unit("%")
                .semantic_kind(semantic_kind::PERCENTAGE)
                .writable(),
        ]
    }

    fn read(&self, cx: &Context, id: &str) -> VariableReading {
        match id {
            "greetings" => VariableReading::of(cx.try_ext::<Stats>().map(|s| s.greetings())),
            "lights-on" => VariableReading::of(cx.try_ext::<Lights>().map(|l| l.count())),
            "brightness" => match cx.try_ext::<Dimmer>() {
                Some(d) => VariableReading::of(*d.0.lock().unwrap()).range(0.0, 100.0, 1.0),
                None => VariableReading::unavailable(),
            },
            _ => VariableReading::unavailable(),
        }
    }

    fn write(&self, cx: &Context, _id: &str, value: VariableValue) -> WriteResult {
        // Only `brightness` declares `writable`, so only it gets here.
        let (Some(level), Some(dimmer)) = (value.as_f64(), cx.try_ext::<Dimmer>()) else {
            return WriteResult::InvalidValue("Brightness is a number from 0 to 100".into());
        };
        *dimmer.0.lock().unwrap() = level.clamp(0.0, 100.0);
        tracing::info!(level, "brightness set");
        WriteResult::Applied
    }
}

// ---- entry ---------------------------------------------------------------

fn main() -> anyhow::Result<()> {
    // Log to stderr and to the host for the example. A real plugin calls
    // `let _guard = init(PLUGIN_ID);`, which writes a log file and forwards to the host.
    use tracing_subscriber::prelude::*;
    let stderr = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_filter(tracing_subscriber::EnvFilter::new(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into()),
        ));
    tracing_subscriber::registry()
        .with(stderr)
        .with(macrodeck_lib::host_log_layer(tracing::Level::INFO))
        .init();
    tracing::info!(plugin = PLUGIN_ID, "starting");

    let hooks = AppHooks::new().append(|cx, ev| match ev {
        // Once, when the hardware is found: the runtime offers the device to every session.
        // Nothing is connected yet, so this only records it and does not block.
        HookEvent::Init => {
            let pad = Device::new(PAD, "Demo pad")
                .model("Pad 2x3")
                .manufacturer("Example")
                .layout(PAD_LAYOUT)
                .keys(6)
                .supports_images();
            if let Err(e) = cx.md().register_device(pad) {
                tracing::warn!("pad not registered: {e}");
            }
        }
        HookEvent::SessionOpened { resumed, .. } => {
            tracing::info!(resumed, "hook: session opened");
            load_bridge(cx);
        }
        HookEvent::ConfigChanged => load_bridge(cx),
        _ => {}
    });

    let plugin = Plugin::new()
        .identity("Hello Rust", "0.1.0")
        .add_action(SayHello)
        .add_action(Wait)
        .add_action(ToggleLight)
        .add_action(PickTrack)
        .add_action(PickLight)
        .ui_provider(HelloUi)
        .add_widget_type(hello_tile_type())
        .add_action(PressPadKey)
        .add_layout(pad_layout())
        .device_provider(PadProvider)
        .add_variables(HelloVariables)
        .add_events(HelloEvents)
        .setup_flow(SetupFlowProvider::new(BridgeSetup::default).single_entry())
        // shared: the same adapter and extensions the Stream Deck example registers
        .add_adapter(HeartbeatAdapter)
        .add_extension(Arc::new(Stats::default()))
        .add_extension(Arc::new(Lights::default()))
        // Macro Deck only
        .add_extension(Arc::new(Dimmer(Mutex::new(80.0))))
        .add_extension(Arc::new(PadKeys::default()))
        .add_extension(Arc::new(TileStates::default()))
        .set_hooks(hooks);
    run_plugin(plugin)
}
