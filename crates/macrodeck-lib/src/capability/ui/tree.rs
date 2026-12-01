// capability/ui/tree.rs — the Macro Deck UI model: a tree of JSON nodes and the patches
// that change it.
//!
//! Mirrors `MacroDeck.Ui.Model` (`UiNode`, `UiTree`, `UiPatch`, `UiPatchOperation`). A node
//! is `{ id, type, requiredComponentVersion?, properties, children, fallback? }`; the type
//! vocabulary (`ui.stack`, `ui.button`, …) and the properties are open, so the builders
//! here cover what a dialog needs and [`UiNode::prop`] reaches everything else.
//!
//! A node is written with a *key*; its id is the dot-joined path of keys from the root
//! (`picker.devices.dev-7`), composed when the tree is sent. Patches name nodes by that id.

use serde::Serialize;
use serde_json::{Map, Value};

use super::vocab::UiEventKind;
use std::collections::HashSet;

/// One element of a view. Build it with the constructors and chain the setters:
///
/// ```
/// # use macrodeck_lib::{UiNode, Length};
/// let row = UiNode::button("kitchen")
///     .answer("kitchen")
///     .child(UiNode::text("name", "Kitchen").size(Length::basis(0.04)));
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct UiNode {
    key: String,
    node_type: String,
    required_component_version: Option<u32>,
    properties: Map<String, Value>,
    /// The events the node raises, in the order declared (`properties.events` on the wire).
    events: Vec<UiEventKind>,
    children: Vec<UiNode>,
    fallback: Option<Box<UiNode>>,
    /// A configuration input: its id is its bare key, the data key it writes, wherever it
    /// sits (only object and array inputs open a scope, which this crate does not build).
    input: bool,
}

impl UiNode {
    /// A node of any component type (`"ui.slider"`, `"macrodeck.progress-bar"`, …).
    pub fn new(node_type: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            node_type: node_type.into(),
            required_component_version: None,
            properties: Map::new(),
            events: Vec::new(),
            children: Vec::new(),
            fallback: None,
            input: false,
        }
    }

    /// A configuration input (`"string"`, `"number"`, `"dynamic-choice"`, …) whose id is
    /// `key` itself: the data key it edits, which patches and events name.
    pub fn input(node_type: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            input: true,
            ..Self::new(node_type, key)
        }
    }

    /// `ui.stack`: lays its children out along one axis.
    pub fn stack(key: impl Into<String>) -> Self {
        Self::new("ui.stack", key)
    }

    /// `ui.list`: a scrolling stack.
    pub fn list(key: impl Into<String>) -> Self {
        Self::new("ui.list", key)
    }

    /// `ui.button`: a pressable container with a face.
    pub fn button(key: impl Into<String>) -> Self {
        Self::new("ui.button", key)
    }

    /// `ui.image`: a registered picture, fitted into a square box of `size`.
    pub fn image(key: impl Into<String>, source: &super::UiResource) -> Self {
        Self::new("ui.image", key).prop("source", source)
    }

    /// A button's backdrop: artwork drawn across its whole box behind the children.
    pub fn source(self, source: &super::UiResource) -> Self {
        self.prop("source", source)
    }

    /// `ui.text`: one run of text.
    pub fn text(key: impl Into<String>, text: impl Into<String>) -> Self {
        Self::new("ui.text", key).prop("text", text.into())
    }

    // ---- generic ------------------------------------------------------------

    /// Set any property. A value set to `Value::Null` is sent as `null`, which is not the
    /// same as leaving it out.
    pub fn prop(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.properties.insert(name.into(), value.into());
        self
    }

    pub fn child(mut self, child: UiNode) -> Self {
        self.children.push(child);
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = UiNode>) -> Self {
        self.children.extend(children);
        self
    }

    /// What a reader draws instead when it does not know this node's type or version.
    pub fn fallback(mut self, fallback: UiNode) -> Self {
        self.fallback = Some(Box::new(fallback));
        self
    }

    /// The component version the node needs (absent means 1).
    pub fn component_version(mut self, version: u32) -> Self {
        self.required_component_version = Some(version);
        self
    }

    /// React to a component event: the host sends it to the view's
    /// [`event`](super::UiView::event).
    pub fn on(mut self, event: UiEventKind) -> Self {
        if !self.events.contains(&event) {
            self.events.push(event);
        }
        self
    }

    /// [`on`](Self::on) for several events.
    pub fn on_all(self, events: impl IntoIterator<Item = UiEventKind>) -> Self {
        events.into_iter().fold(self, Self::on)
    }

    /// Set every property a typed struct carries (its serialized fields, camelCase on the
    /// wire), for a component this crate has no setters for. A field the struct leaves out
    /// (`skip_serializing_if`) is left as it was. Events are declared with [`on`](Self::on).
    pub fn props(mut self, properties: &impl Serialize) -> Self {
        if let Ok(Value::Object(map)) = serde_json::to_value(properties) {
            self.properties.extend(map);
        }
        self
    }

    // ---- common properties --------------------------------------------------

    /// On a dialog: pressing this container settles the dialog with `value`. The client
    /// settles it itself, so the view never sees that press. An identifier, not a payload.
    pub fn answer(self, value: impl Into<String>) -> Self {
        self.prop("answer", value.into()).on(UiEventKind::Press)
    }

    pub fn direction(self, direction: Direction) -> Self {
        self.prop("direction", direction.as_str())
    }

    /// How free space is shared along the main axis of a stack or button.
    pub fn justify(self, justify: Justify) -> Self {
        self.prop("justify", justify.as_str())
    }

    /// How children sit on the cross axis of a stack or button, or a text run in its box.
    pub fn align(self, align: Align) -> Self {
        self.prop("align", align.as_str())
    }

    pub fn gap(self, gap: Length) -> Self {
        self.prop("gap", gap)
    }

    pub fn padding(self, padding: Length) -> Self {
        self.prop("padding", padding)
    }

    /// `#rrggbb` or `transparent`.
    pub fn background(self, color: impl Into<String>) -> Self {
        self.prop("background", color.into())
    }

    /// Take the parent's leftover space on its main axis.
    pub fn fill(self) -> Self {
        self.prop("fill", true)
    }

    /// A text run's font size.
    pub fn size(self, size: Length) -> Self {
        self.prop("size", size)
    }

    pub fn role(self, role: TextRole) -> Self {
        self.prop("role", role.as_str())
    }

    pub fn weight(self, weight: TextWeight) -> Self {
        self.prop("weight", weight.as_str())
    }

    /// Let a text run break across lines.
    pub fn wrap(self) -> Self {
        self.prop("wrap", true)
    }

    /// Turn off the legibility shadow a reader draws behind text on a button (meant for
    /// text over a deck tile's artwork; on a plain face it only blurs the text).
    pub fn no_shadow(self) -> Self {
        self.prop("shadow", false)
    }

    // ---- reading ------------------------------------------------------------

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn node_type(&self) -> &str {
        &self.node_type
    }

    pub fn properties(&self) -> &Map<String, Value> {
        &self.properties
    }

    /// The events the node raises.
    pub fn events(&self) -> &[UiEventKind] {
        &self.events
    }

    /// The id this node has under `parent` (`None` at the root): the dot-joined path of
    /// keys, or an input's own key.
    pub(crate) fn id_under(&self, parent: Option<&str>) -> String {
        match parent {
            Some(parent) if !self.input => format!("{parent}.{}", self.key),
            _ => self.key.clone(),
        }
    }

    pub fn child_nodes(&self) -> &[UiNode] {
        &self.children
    }

    /// The node as it goes on the wire, its id composed under `parent` (`None` at the root).
    pub(crate) fn to_wire(&self, parent: Option<&str>) -> Result<Value, String> {
        let mut seen = HashSet::new();
        self.wire(parent, &mut seen)
    }

    fn wire(&self, parent: Option<&str>, seen: &mut HashSet<String>) -> Result<Value, String> {
        if !is_key(&self.key) {
            return Err(format!(
                "'{}' is not a usable key: use letters, digits, '-' and '_'",
                self.key
            ));
        }
        let id = self.id_under(parent);
        if !seen.insert(id.clone()) {
            return Err(format!("the id '{id}' occurs twice in the tree"));
        }
        let children = self
            .children
            .iter()
            .map(|c| c.wire(Some(&id), seen))
            .collect::<Result<Vec<_>, _>>()?;
        let fallback = match &self.fallback {
            Some(f) => Some(f.wire(parent, seen)?),
            None => None,
        };
        Ok(serde_json::to_value(WireNode {
            id: &id,
            node_type: &self.node_type,
            required_component_version: self.required_component_version,
            properties: WireProperties {
                events: &self.events,
                rest: &self.properties,
            },
            children,
            fallback,
        })
        .expect("a node serializes"))
    }
}

/// `UiNode` on the wire (member order as `MacroDeck.Ui.Model` writes it).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WireNode<'a> {
    id: &'a str,
    #[serde(rename = "type")]
    node_type: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    required_component_version: Option<u32>,
    properties: WireProperties<'a>,
    children: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fallback: Option<Value>,
}

/// A node's `properties`: the declared events next to everything else.
#[derive(Serialize)]
struct WireProperties<'a> {
    #[serde(skip_serializing_if = "<[UiEventKind]>::is_empty")]
    events: &'a [UiEventKind],
    #[serde(flatten)]
    rest: &'a Map<String, Value>,
}

fn is_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A length, as a fraction of the view's basis (the smaller side of its box): `UiSize` on
/// the wire.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Length {
    basis: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_of_cross: Option<f64>,
    /// A cap in cells (`UiLength.Cell`, 120 reference pixels): a length that stops growing
    /// with the tile, such as the clearance of its corner.
    #[serde(skip_serializing_if = "Option::is_none")]
    max_of_cell: Option<f64>,
}

/// The reference pixels of one cell (`UiLength.Cell`): what a 1x1 tile measures.
pub const CELL: f64 = 120.0;

/// The corner radius Macro Deck draws a tile with when the surface states none
/// (`UiWidgetSafeArea.DefaultCornerRadius`), in reference pixels.
pub const DEFAULT_CORNER_RADIUS: i32 = 22;

/// The inset a tile keeps whatever its corner (`UiWidgetSafeArea.BreathingRoom`): the
/// default gap between two tiles, in reference pixels.
pub const BREATHING_ROOM: f64 = 12.0;

impl Length {
    /// `fraction` × the basis.
    pub const fn basis(fraction: f64) -> Self {
        Self {
            basis: fraction,
            max_of_cross: None,
            max_of_cell: None,
        }
    }

    /// `fraction` × the basis, but at most `reference_pixels` (a cell is [`CELL`]): a length
    /// that grows with a small tile and stops on a large one (`UiLength.Capped`).
    pub fn capped(fraction: f64, reference_pixels: f64) -> Self {
        Self {
            max_of_cell: Some(reference_pixels / CELL),
            ..Self::basis(fraction)
        }
    }

    /// The inset a tile drawn with `corner_radius` reference pixels keeps between its content
    /// and its edge (`UiWidgetSafeArea.LengthFor`): what the rounded corner cuts off on its
    /// diagonal, `r (1 - 1/sqrt 2)`, but never less than [`BREATHING_ROOM`]. Use it as the
    /// padding of a tile's root; [`UiSurface::safe_area`](super::UiSurface::safe_area) reads
    /// the radius from the surface.
    pub fn widget_safe_area(corner_radius: i32) -> Self {
        let clearance = 1.0 - 1.0 / std::f64::consts::SQRT_2;
        let inset = BREATHING_ROOM.max(clearance * f64::from(corner_radius.max(0)));
        Self::capped(inset / CELL, inset)
    }

    /// `fraction` × the basis, but at most `max` × the containing stack's cross extent.
    pub const fn basis_capped_by_cross(fraction: f64, max: f64) -> Self {
        Self {
            basis: fraction,
            max_of_cross: Some(max),
            max_of_cell: None,
        }
    }
}

impl From<Length> for Value {
    fn from(l: Length) -> Self {
        serde_json::to_value(l).expect("a length serializes")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Vertical,
    Horizontal,
}

impl Direction {
    fn as_str(self) -> &'static str {
        match self {
            Self::Vertical => "vertical",
            Self::Horizontal => "horizontal",
        }
    }
}

/// How free space is shared along a stack's main axis (`UiComponentJustify`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Justify {
    Start,
    Center,
    End,
    SpaceBetween,
}

impl Justify {
    fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Center => "center",
            Self::End => "end",
            Self::SpaceBetween => "space-between",
        }
    }
}

/// Cross-axis alignment (`UiComponentAlignments`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
    Baseline,
}

impl Align {
    fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Center => "center",
            Self::End => "end",
            Self::Stretch => "stretch",
            Self::Baseline => "baseline",
        }
    }
}

/// The semantic colour of a text run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextRole {
    Primary,
    Secondary,
    Muted,
}

impl TextRole {
    fn as_str(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Secondary => "secondary",
            Self::Muted => "muted",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextWeight {
    Regular,
    Medium,
    Semibold,
    Bold,
}

impl TextWeight {
    fn as_str(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Medium => "medium",
            Self::Semibold => "semibold",
            Self::Bold => "bold",
        }
    }
}

/// One change to a tree that the client already shows. Nodes are named by their composed
/// id (`picker.devices.dev-7`).
#[derive(Debug, Clone, PartialEq)]
pub enum PatchOp {
    /// Set properties of a node, and remove others (`removed`).
    SetProperties {
        node_id: String,
        properties: Map<String, Value>,
        removed: Vec<String>,
    },
    /// Insert `node` as the `index`th child of `parent_id`.
    Insert {
        parent_id: String,
        index: usize,
        node: UiNode,
    },
    Remove {
        node_id: String,
    },
    /// Replace a node; the new one keeps the old one's id.
    Replace {
        node_id: String,
        node: UiNode,
    },
    /// Move a node to be the `index`th child of `parent_id`.
    Move {
        node_id: String,
        parent_id: String,
        index: usize,
    },
}

impl PatchOp {
    /// Set one property of a node.
    pub fn set(
        node_id: impl Into<String>,
        name: impl Into<String>,
        value: impl Into<Value>,
    ) -> Self {
        let mut properties = Map::new();
        properties.insert(name.into(), value.into());
        Self::SetProperties {
            node_id: node_id.into(),
            properties,
            removed: vec![],
        }
    }

    /// Set every property a typed struct carries (its serialized fields): the structured
    /// way to change several properties of a node, `None` fields left out.
    pub fn update(node_id: impl Into<String>, properties: &impl Serialize) -> Self {
        let properties = match serde_json::to_value(properties) {
            Ok(Value::Object(map)) => map,
            _ => Map::new(),
        };
        Self::SetProperties {
            node_id: node_id.into(),
            properties,
            removed: vec![],
        }
    }

    /// `UiPatchOperation` on the wire.
    pub(crate) fn to_wire(&self) -> Result<WireOp, String> {
        let op = match self {
            Self::SetProperties {
                node_id,
                properties,
                removed,
            } => WireOp {
                properties: Some(properties.clone()),
                removed_properties: (!removed.is_empty()).then(|| removed.clone()),
                ..WireOp::new(PatchKind::SetProperties, node_id)
            },
            Self::Insert {
                parent_id,
                index,
                node,
            } => {
                let id = node.id_under(Some(parent_id));
                let node = node.to_wire(Some(parent_id))?;
                WireOp {
                    parent_id: Some(parent_id.clone()),
                    index: Some(*index),
                    node: Some(node),
                    ..WireOp::new(PatchKind::InsertNode, &id)
                }
            }
            Self::Remove { node_id } => WireOp::new(PatchKind::RemoveNode, node_id),
            Self::Replace { node_id, node } => {
                let parent = node_id.rsplit_once('.').map(|(p, _)| p);
                let key = node_id.rsplit('.').next().unwrap_or(node_id);
                let mut node = node.clone();
                node.key = key.to_string();
                WireOp {
                    node: Some(node.to_wire(parent)?),
                    ..WireOp::new(PatchKind::ReplaceNode, node_id)
                }
            }
            Self::Move {
                node_id,
                parent_id,
                index,
            } => WireOp {
                parent_id: Some(parent_id.clone()),
                index: Some(*index),
                ..WireOp::new(PatchKind::MoveNode, node_id)
            },
        };
        Ok(op)
    }
}

/// `UiPatchOperations`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum PatchKind {
    SetProperties,
    InsertNode,
    RemoveNode,
    ReplaceNode,
    MoveNode,
}

/// `UiPatchOperation` (member order as `MacroDeck.Ui.Model` writes it).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireOp {
    op: PatchKind,
    node_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    properties: Option<Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    removed_properties: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    node: Option<Value>,
}

impl WireOp {
    fn new(op: PatchKind, node_id: &str) -> Self {
        Self {
            op,
            node_id: node_id.to_string(),
            parent_id: None,
            index: None,
            properties: None,
            removed_properties: None,
            node: None,
        }
    }
}

/// `UiPatch`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WirePatch {
    from_revision: i64,
    to_revision: i64,
    operations: Vec<WireOp>,
}

/// `UiTree`: a whole tree at a revision, with the surface it is drawn on.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireTree {
    revision: i64,
    surface: WireSurface,
    /// The root, as [`UiNode::to_wire`] wrote it.
    root: Value,
}

/// `UiSurface` (member order as `MacroDeck.Ui.Model` writes it).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct WireSurface {
    kind: super::SurfaceKind,
    session_mode: super::SessionMode,
    attributes: Map<String, Value>,
}

impl WireTree {
    pub(crate) fn new(revision: i64, surface: &super::UiSurface, root: Value) -> Self {
        Self {
            revision,
            surface: WireSurface {
                kind: surface.kind.clone(),
                session_mode: surface.session_mode.clone(),
                attributes: surface.attributes.clone(),
            },
            root,
        }
    }
}

/// `UiPatch` on the wire: one revision on from `from`.
pub(crate) fn patch_to_wire(from: i64, ops: &[PatchOp]) -> Result<WirePatch, String> {
    let operations = ops
        .iter()
        .map(PatchOp::to_wire)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(WirePatch {
        from_revision: from,
        to_revision: from + 1,
        operations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ids_are_composed_from_keys() {
        // The tree from the host's "The UI model" page.
        let root = UiNode::stack("volume")
            .gap(Length::basis(0.04))
            .child(UiNode::text("readout", "40%"))
            .child(
                UiNode::new("ui.slider", "level")
                    .on(UiEventKind::Change)
                    .prop("level", 0.4),
            );
        assert_eq!(
            root.to_wire(None).unwrap(),
            json!({
                "id": "volume", "type": "ui.stack", "properties": { "gap": { "basis": 0.04 } },
                "children": [
                    { "id": "volume.readout", "type": "ui.text", "properties": { "text": "40%" }, "children": [] },
                    { "id": "volume.level", "type": "ui.slider",
                      "properties": { "events": ["change"], "level": 0.4 }, "children": [] }
                ]
            })
        );
    }

    #[test]
    fn the_safe_area_follows_the_corner_with_a_floor() {
        // A square or small corner keeps the breathing room: 12 of 120.
        let square = serde_json::to_value(Length::widget_safe_area(0)).unwrap();
        assert_eq!(square, json!({ "basis": 0.1, "maxOfCell": 0.1 }));
        assert_eq!(Length::widget_safe_area(-5), Length::widget_safe_area(0));
        // A large corner intrudes more: 60 * (1 - 1/sqrt 2) = 17.57.
        let round = serde_json::to_value(Length::widget_safe_area(60)).unwrap();
        let basis = round["basis"].as_f64().unwrap();
        assert!((basis - 17.573593 / 120.0).abs() < 1e-6, "{basis}");
        assert_eq!(round["maxOfCell"], round["basis"]);
    }

    #[test]
    fn an_input_is_named_by_its_own_key() {
        let root = UiNode::new("widget-configuration", "root").child(
            UiNode::new("widget-properties", "properties")
                .child(UiNode::input("string", "label").prop("value", "Hi")),
        );
        let wire = root.to_wire(None).unwrap();
        assert_eq!(wire["children"][0]["id"], "root.properties");
        assert_eq!(wire["children"][0]["children"][0]["id"], "label");
        // Inputs share one namespace: the same key twice is refused.
        let twice = UiNode::stack("r")
            .child(UiNode::input("string", "a"))
            .child(UiNode::stack("s").child(UiNode::input("string", "a")));
        assert!(twice.to_wire(None).is_err());
    }

    #[test]
    fn a_fallback_and_a_version_are_written() {
        let node = UiNode::new("ui.slider", "level")
            .component_version(2)
            .fallback(UiNode::text("level-text", "40%"));
        let wire = node.to_wire(Some("volume")).unwrap();
        assert_eq!(wire["id"], "volume.level");
        assert_eq!(wire["requiredComponentVersion"], 2);
        assert_eq!(wire["fallback"]["id"], "volume.level-text");
    }

    #[test]
    fn an_answer_declares_the_press() {
        let b = UiNode::button("b").on(UiEventKind::Press).answer("x");
        assert_eq!(b.properties()["answer"], "x");
        assert_eq!(b.events(), [UiEventKind::Press]);
    }

    #[test]
    fn bad_and_repeated_keys_are_refused() {
        assert!(UiNode::stack("a.b").to_wire(None).is_err());
        assert!(UiNode::stack("").to_wire(None).is_err());
        let twice = UiNode::stack("r")
            .child(UiNode::text("t", "1"))
            .child(UiNode::text("t", "2"));
        assert!(twice.to_wire(None).unwrap_err().contains("r.t"));
    }

    #[test]
    fn patches_name_nodes_by_id() {
        let patch = serde_json::to_value(
            patch_to_wire(
                3,
                &[
                    PatchOp::set("volume.readout", "text", "55%"),
                    PatchOp::Insert {
                        parent_id: "volume".into(),
                        index: 1,
                        node: UiNode::text("hint", "Drag"),
                    },
                    PatchOp::Replace {
                        node_id: "volume.level".into(),
                        node: UiNode::text("whatever", "gone"),
                    },
                ],
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(patch["fromRevision"], 3);
        assert_eq!(patch["toRevision"], 4);
        let ops = &patch["operations"];
        assert_eq!(
            ops[0],
            json!({ "op": "set-properties", "nodeId": "volume.readout", "properties": { "text": "55%" } })
        );
        assert_eq!(ops[1]["nodeId"], "volume.hint");
        assert_eq!(ops[1]["node"]["id"], "volume.hint");
        assert_eq!(
            ops[2]["node"]["id"], "volume.level",
            "a replacement keeps the id"
        );
    }
}
