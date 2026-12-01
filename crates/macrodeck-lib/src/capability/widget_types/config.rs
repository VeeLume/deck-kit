// capability/widget_types/config.rs — a widget type's configuration form: the `config`
// surface (`widget-config` entry point) built from the same parameters an action form uses.
//!
//! [`WidgetConfig`] holds the form: parameters (usually from `#[derive(ActionParams)]`), an
//! optional flows editor and an optional source for dynamic options. From it come the
//! type's `DataSchema` and default data ([`WidgetType::configured_by`]) and the view a
//! `config` session shows ([`WidgetConfig::view`]).
//!
//! Macro Deck owns the draft and saves it; the view only shows it. Its contract, which the
//! view keeps for the plugin: every input declares `change`; every change is written back
//! into the input's `value` (the editor rebuilds the draft from the tree on each revision,
//! so a value not echoed reverts); options are the provider's to compute and patch, when a
//! dynamic list opens, is filtered, or a field it may depend on changes.

use deck_core::Context;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::sync::Arc;

use super::TilePresses;
use super::WidgetType;
use super::ops::{ConfigNode, FLOWS_KEY, InputProps, InputUpdate, Schema, SchemaType};
use crate::capability::actions::ops::ChoiceOption;
use crate::capability::actions::{ActionParams, OptionsRequest, OptionsResult, Param};
use crate::capability::ui::{
    PatchOp, UiEvent, UiEventKind, UiNode, UiOrigin, UiSurface, UiUpdate, UiView,
};

/// The key the flows editor writes; Macro Deck runs a widget's flows only from there.
const FLOWS: &str = FLOWS_KEY;

type OptionsFn = dyn Fn(&Context, &OptionsRequest) -> OptionsResult + Send + Sync;

/// A widget type's configuration form. Cheap to clone; build it once and use it both for
/// the type ([`WidgetType::configured_by`]) and for every `config` session
/// ([`view`](Self::view)).
///
/// ```
/// # use macrodeck_lib::prelude::*;
/// #[derive(ActionSettings, ActionParams)]
/// struct TileSettings {
///     #[param(label = "Label")]
///     #[setting(default = "Hello")]
///     label: String,
/// }
/// let config = WidgetConfig::of::<TileSettings>().presses(TilePresses::flows());
/// let tile = WidgetType::new("tile", "Tile").configured_by(&config);
/// ```
#[derive(Clone)]
pub struct WidgetConfig {
    params: Arc<Vec<Param>>,
    presses: Option<TilePresses>,
    options: Option<Arc<OptionsFn>>,
}

impl WidgetConfig {
    /// The form a settings struct declares (`#[derive(ActionParams)]`): one input per field,
    /// with the same keys, defaults and editors as an action form.
    pub fn of<T: ActionParams>() -> Self {
        Self::new(T::params())
    }

    pub fn new(params: Vec<Param>) -> Self {
        Self {
            params: Arc::new(params),
            presses: None,
            options: None,
        }
    }

    /// Who handles the tile's presses: its tree, the user's flows, or the tree until the
    /// user binds a press flow ([`TilePresses`]). With flows the form shows Macro Deck's flow
    /// editor (the `flows` key) and the type supports flows; with the tree the type declares
    /// the mode's action as its default Short Press, so hardware decks send presses. Without
    /// a mode the tile handles no presses.
    pub fn presses(mut self, presses: TilePresses) -> Self {
        self.presses = Some(presses);
        self
    }

    /// Whether the tile's tree takes the presses of a widget with this data (its saved data,
    /// `surface.widget_data()`). Declare press events on the tile only when it does: a tree
    /// that declares one takes every press, and the user's flows never run.
    pub fn claims_presses(&self, data: &Map<String, Value>) -> bool {
        self.presses.as_ref().is_some_and(|p| p.claims(data))
    }

    /// Fill the form's [`Param::dynamic_choice`] lists: called when one opens, when the user
    /// types into a searchable one, and when another field changes (so a list may depend on
    /// it: `req.parameters` is the whole draft). Runs while the session is held: answer from
    /// state the plugin already has.
    pub fn options(
        mut self,
        f: impl Fn(&Context, &OptionsRequest) -> OptionsResult + Send + Sync + 'static,
    ) -> Self {
        self.options = Some(Arc::new(f));
        self
    }

    /// The JSON Schema Macro Deck checks every save against: an object whose declared keys
    /// have the parameters' types. Other keys (the border, flows) stay allowed.
    pub fn schema(&self) -> Value {
        serde_json::to_value(self.data_schema()).expect("a schema serializes")
    }

    pub(crate) fn data_schema(&self) -> Schema {
        let mut schema = Schema::of(SchemaType::Object);
        for p in self.params.iter() {
            schema.properties.insert(p.name().to_string(), p.schema());
        }
        if self.has_flows() {
            schema
                .properties
                .insert(FLOWS.into(), Schema::of(SchemaType::Array));
        }
        schema
    }

    /// What a new widget starts with: every parameter's default.
    pub fn default_data(&self) -> Value {
        let data: Map<String, Value> = self
            .params
            .iter()
            .filter_map(|p| Some((p.name().to_string(), p.default()?.clone())))
            .collect();
        Value::Object(data)
    }

    pub(crate) fn has_flows(&self) -> bool {
        self.presses.as_ref().is_some_and(TilePresses::uses_flows)
    }

    /// The view for one `config` session, editing the draft the surface carries.
    pub fn view(&self, surface: &UiSurface) -> Box<dyn UiView> {
        Box::new(ConfigView {
            config: self.clone(),
            draft: surface.widget_data(),
            options: HashMap::new(),
        })
    }
}

impl WidgetType {
    /// Configure the type with `config`: its schema, its default data, the `config`
    /// surface, and what its [`TilePresses`] needs (flows, a default Short Press action).
    /// Serve the form from the [`UiProvider`](crate::UiProvider) for
    /// [`UiSurface::is_widget_config_of`](crate::UiSurface::is_widget_config_of).
    pub fn configured_by(self, config: &WidgetConfig) -> Self {
        let mut t = self
            .default_data(config.default_data())
            .data_schema(config.schema())
            .configurable();
        if config.has_flows() {
            t = t.supports_flows();
        }
        if let Some(action) = config
            .presses
            .as_ref()
            .and_then(TilePresses::default_action)
        {
            t = t.default_short_press(action);
        }
        t
    }
}

/// One open configuration form.
struct ConfigView {
    config: WidgetConfig,
    /// The draft as the form shows it.
    draft: Map<String, Value>,
    /// The last options answered per dynamic list.
    options: HashMap<String, Vec<ChoiceOption>>,
}

impl ConfigView {
    fn param(&self, key: &str) -> Option<&Param> {
        self.config.params.iter().find(|p| p.name() == key)
    }

    /// Ask the plugin for one dynamic list; `None` without a source.
    fn fetch(&self, cx: &Context, key: &str, filter: Option<String>) -> Option<Vec<ChoiceOption>> {
        let source = self.config.options.as_ref()?;
        let req = OptionsRequest {
            parameter: key.to_string(),
            filter,
            parameters: self.draft.clone(),
        };
        let answer = source(cx, &req);
        Some(
            answer
                .options
                .into_iter()
                .map(|(value, label)| ChoiceOption { value, label })
                .collect(),
        )
    }

    /// Refresh one dynamic list; a patch when it changed.
    fn refresh(&mut self, cx: &Context, key: &str, filter: Option<String>) -> Option<PatchOp> {
        let fresh = self.fetch(cx, key, filter)?;
        let changed = self
            .options
            .get(key)
            .is_none_or(|old| options_differ(old, &fresh));
        self.options.insert(key.to_string(), fresh.clone());
        let update = InputUpdate {
            options: Some(fresh),
            ..InputUpdate::default()
        };
        changed.then(|| PatchOp::update(key, &update))
    }

    /// One parameter's input, showing the draft's value and the list last answered.
    fn input(&self, p: &Param) -> UiNode {
        let props = InputProps {
            value: self.draft.get(p.name()).cloned(),
            options: self
                .options
                .get(p.name())
                .cloned()
                .or_else(|| p.input_props().options),
            ..p.input_props()
        };
        UiNode::input(p.config_node().as_str(), p.name())
            .props(&props)
            .on_all(p.input_events())
    }

    /// Macro Deck's flow editor, bound to `flows`.
    fn flows_editor(&self) -> UiNode {
        let props = InputProps {
            value: Some(
                self.draft
                    .get(FLOWS)
                    .cloned()
                    .unwrap_or_else(|| Value::Array(vec![])),
            ),
            can_run: Some(true),
            ..InputProps::default()
        };
        UiNode::input(ConfigNode::ActionsListEditor.as_str(), FLOWS)
            .props(&props)
            .on(UiEventKind::Change)
    }

    fn dynamic_keys(&self) -> Vec<String> {
        self.config
            .params
            .iter()
            .filter(|p| p.has_dynamic_options())
            .map(|p| p.name().to_string())
            .collect()
    }
}

fn options_differ(a: &[ChoiceOption], b: &[ChoiceOption]) -> bool {
    a.len() != b.len()
        || a.iter()
            .zip(b)
            .any(|(x, y)| x.value != y.value || x.label != y.label)
}

impl UiView for ConfigView {
    fn tree(&mut self, cx: &Context) -> UiNode {
        // Every dynamic list starts filled, for the draft as it is.
        for key in self.dynamic_keys() {
            if !self.options.contains_key(&key)
                && let Some(fresh) = self.fetch(cx, &key, None)
            {
                self.options.insert(key, fresh);
            }
        }
        let inputs = self.config.params.iter().map(|p| self.input(p));
        let properties =
            UiNode::new(ConfigNode::WidgetProperties.as_str(), "properties").children(inputs);
        let mut root =
            UiNode::new(ConfigNode::WidgetConfiguration.as_str(), "root").child(properties);
        if self.config.has_flows() {
            root = root.child(
                UiNode::new(ConfigNode::WidgetEditor.as_str(), "editor").child(self.flows_editor()),
            );
        }
        root
    }

    fn event(&mut self, cx: &Context, event: &UiEvent, _origin: &UiOrigin) -> UiUpdate {
        let key = event.node_id.as_str();
        let known = key == FLOWS && self.config.has_flows() || self.param(key).is_some();
        if !known {
            return UiUpdate::None;
        }
        let mut ops = vec![];
        match event.kind {
            UiEventKind::Change => {
                let value = event.data.clone().unwrap_or(Value::Null);
                if value.is_null() {
                    self.draft.remove(key);
                } else {
                    self.draft.insert(key.to_string(), value.clone());
                }
                // Echo it: the editor rebuilds the draft from the tree's values.
                let echo = InputUpdate {
                    value: Some(value),
                    ..InputUpdate::default()
                };
                ops.push(PatchOp::update(key, &echo));
                // Another list may depend on this field.
                for other in self.dynamic_keys().into_iter().filter(|k| k != key) {
                    ops.extend(self.refresh(cx, &other, None));
                }
            }
            UiEventKind::Open | UiEventKind::Reload => ops.extend(self.refresh(cx, key, None)),
            UiEventKind::Filter => {
                let text = event
                    .data
                    .as_ref()
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty())
                    .map(str::to_string);
                ops.extend(self.refresh(cx, key, text));
            }
            _ => {}
        }
        if ops.is_empty() {
            UiUpdate::None
        } else {
            UiUpdate::Patch(ops)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::test_cx;
    use crate::capability::ui::{SessionMode, SurfaceKind};
    use serde_json::json;

    fn params() -> Vec<Param> {
        vec![
            Param::text("label", "Label").default_value("Hello"),
            Param::slider("size", "Size", 0.0, 100.0).default_value(40),
            Param::choice("category", "Category", &[("a", "A"), ("b", "B")]),
            Param::dynamic_choice("action", "Action").searchable(),
            Param::toggle("hold", "Hold").only_when("category", &["b"]),
        ]
    }

    fn surface(data: Value) -> UiSurface {
        UiSurface::new(
            "c1".into(),
            SurfaceKind::Config,
            SessionMode::Exclusive,
            serde_json::from_value(json!({
                "entryPoint": "widget-config", "widgetType": "p::tile", "widgetId": "w1",
                "widgetData": data
            }))
            .unwrap(),
            4,
        )
    }

    fn config() -> WidgetConfig {
        WidgetConfig::new(params())
            .presses(TilePresses::dynamic("act"))
            .options(|_cx, req| {
                let category = req
                    .parameters
                    .get("category")
                    .and_then(Value::as_str)
                    .unwrap_or("-");
                let filter = req.filter.clone().unwrap_or_default();
                OptionsResult::new(
                    [format!("{category}-one"), format!("{category}-two")]
                        .into_iter()
                        .filter(|v| v.contains(&filter))
                        .map(|v| (v.clone(), v.to_uppercase())),
                )
            })
    }

    fn event(kind: UiEventKind, node: &str, data: Value) -> UiEvent {
        UiEvent {
            node_id: node.into(),
            kind,
            data: Some(data),
            revision: None,
        }
    }

    #[test]
    fn the_type_gets_a_schema_defaults_and_flows() {
        let t = WidgetType::new("tile", "Tile").configured_by(&config());
        let wire = serde_json::to_value(&t).unwrap();
        assert_eq!(wire["hasConfiguration"], true);
        assert_eq!(wire["supportsFlows"], true);
        assert_eq!(wire["defaultShortPressAction"]["actionId"], "act");
        let schema: Value = serde_json::from_str(wire["dataSchema"].as_str().unwrap()).unwrap();
        assert_eq!(
            schema["properties"]["size"],
            json!({ "type": "number", "minimum": 0.0, "maximum": 100.0 })
        );
        assert_eq!(schema["properties"]["hold"]["type"], "boolean");
        assert_eq!(schema["properties"]["flows"]["type"], "array");
        let defaults: Value = serde_json::from_str(wire["defaultData"].as_str().unwrap()).unwrap();
        assert_eq!(defaults, json!({ "label": "Hello", "size": 40 }));
    }

    #[test]
    fn the_form_shows_the_draft_with_both_regions() {
        let cx = test_cx();
        let mut view = config().view(&surface(json!({ "label": "Hi", "category": "b",
            "flows": [{ "trigger": "onShortPress" }] })));
        let tree = view.tree(&cx).to_wire(None).unwrap();
        assert_eq!(tree["type"], "widget-configuration");
        let inputs = &tree["children"][0]["children"];
        assert_eq!(tree["children"][0]["type"], "widget-properties");
        assert_eq!(inputs[0]["id"], "label");
        assert_eq!(inputs[0]["properties"]["value"], "Hi");
        assert_eq!(inputs[0]["properties"]["events"], json!(["change"]));
        assert_eq!(inputs[1]["properties"]["showSlider"], true);
        assert_eq!(
            inputs[2]["properties"]["options"][1],
            json!({ "value": "b", "label": "B" })
        );
        assert_eq!(inputs[3]["type"], "dynamic-choice");
        assert_eq!(
            inputs[3]["properties"]["events"],
            json!(["change", "open", "filter"])
        );
        assert_eq!(
            inputs[3]["properties"]["options"][0]["value"], "b-one",
            "filled from the draft"
        );
        assert_eq!(
            inputs[4]["properties"]["visibleWhen"],
            json!({ "parameterName": "category", "values": ["b"] })
        );
        let editor = &tree["children"][1];
        assert_eq!(editor["type"], "widget-editor");
        assert_eq!(editor["children"][0]["id"], "flows");
        assert_eq!(
            editor["children"][0]["properties"]["value"][0]["trigger"],
            "onShortPress"
        );
    }

    #[test]
    fn a_change_is_echoed_and_refreshes_dependent_lists() {
        let cx = test_cx();
        let mut view = config().view(&surface(json!({ "category": "a" })));
        view.tree(&cx);
        let origin = UiOrigin::new(crate::md_protocol::MdClient::new(), "c1".into(), None);
        let update = view.event(
            &cx,
            &event(UiEventKind::Change, "category", json!("b")),
            &origin,
        );
        let UiUpdate::Patch(ops) = update else {
            panic!("{update:?}")
        };
        assert_eq!(
            ops[0],
            PatchOp::update(
                "category",
                &InputUpdate {
                    value: Some(json!("b")),
                    ..Default::default()
                }
            )
        );
        let PatchOp::SetProperties {
            node_id,
            properties,
            ..
        } = &ops[1]
        else {
            panic!()
        };
        assert_eq!(node_id, "action");
        assert_eq!(properties["options"][0]["value"], "b-one");

        // A change that leaves the list as it was patches only the value.
        let update = view.event(
            &cx,
            &event(UiEventKind::Change, "label", json!("X")),
            &origin,
        );
        assert_eq!(
            update,
            UiUpdate::Patch(vec![PatchOp::update(
                "label",
                &InputUpdate {
                    value: Some(json!("X")),
                    ..Default::default()
                }
            )])
        );

        // Clearing a field drops the key and echoes null.
        let update = view.event(
            &cx,
            &event(UiEventKind::Change, "label", Value::Null),
            &origin,
        );
        assert_eq!(
            update,
            UiUpdate::Patch(vec![PatchOp::update(
                "label",
                &InputUpdate {
                    value: Some(Value::Null),
                    ..Default::default()
                }
            )])
        );
    }

    #[test]
    fn a_filter_narrows_the_list_and_unknown_nodes_are_ignored() {
        let cx = test_cx();
        let mut view = config().view(&surface(json!({ "category": "a" })));
        view.tree(&cx);
        let origin = UiOrigin::new(crate::md_protocol::MdClient::new(), "c1".into(), None);
        let update = view.event(
            &cx,
            &event(UiEventKind::Filter, "action", json!("two")),
            &origin,
        );
        let UiUpdate::Patch(ops) = update else {
            panic!("{update:?}")
        };
        let PatchOp::SetProperties { properties, .. } = &ops[0] else {
            panic!()
        };
        assert_eq!(
            properties["options"],
            json!([{ "value": "a-two", "label": "A-TWO" }])
        );
        assert_eq!(
            view.event(&cx, &event(UiEventKind::Change, "nope", json!(1)), &origin),
            UiUpdate::None
        );
    }

    #[test]
    fn a_flows_change_is_kept() {
        let cx = test_cx();
        let mut view = config().view(&surface(json!({})));
        view.tree(&cx);
        let origin = UiOrigin::new(crate::md_protocol::MdClient::new(), "c1".into(), None);
        let flows = json!([{ "trigger": "onLongPress" }]);
        let update = view.event(
            &cx,
            &event(UiEventKind::Change, "flows", flows.clone()),
            &origin,
        );
        let UiUpdate::Patch(ops) = update else {
            panic!("{update:?}")
        };
        assert_eq!(
            ops[0],
            PatchOp::update(
                "flows",
                &InputUpdate {
                    value: Some(flows),
                    ..Default::default()
                }
            )
        );
    }
}
