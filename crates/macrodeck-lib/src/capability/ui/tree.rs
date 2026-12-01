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
use serde_json::{Map, Value, json};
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
    children: Vec<UiNode>,
    fallback: Option<Box<UiNode>>,
}

impl UiNode {
    /// A node of any component type (`"ui.slider"`, `"macrodeck.progress-bar"`, …).
    pub fn new(node_type: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            node_type: node_type.into(),
            required_component_version: None,
            properties: Map::new(),
            children: Vec::new(),
            fallback: None,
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

    /// React to a component event (`press`, `change`, …): the host sends it to the view's
    /// [`event`](super::UiView::event).
    pub fn on(mut self, event: &str) -> Self {
        let events = self
            .properties
            .entry("events")
            .or_insert_with(|| Value::Array(vec![]));
        if let Value::Array(list) = events
            && !list.iter().any(|e| e == event)
        {
            list.push(Value::String(event.to_string()));
        }
        self
    }

    // ---- common properties --------------------------------------------------

    /// On a dialog: pressing this container settles the dialog with `value`. The client
    /// settles it itself, so the view never sees that press. An identifier, not a payload.
    pub fn answer(self, value: impl Into<String>) -> Self {
        self.prop("answer", value.into()).on("press")
    }

    pub fn direction(self, direction: Direction) -> Self {
        self.prop("direction", direction.as_str())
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
        let id = match parent {
            Some(parent) => format!("{parent}.{}", self.key),
            None => self.key.clone(),
        };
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
            properties: &self.properties,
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
    properties: &'a Map<String, Value>,
    children: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fallback: Option<Value>,
}

fn is_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A length, as a fraction of the view's basis (the smaller side of its box).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Length {
    basis: f64,
    max_of_cross: Option<f64>,
}

impl Length {
    /// `fraction` × the basis.
    pub const fn basis(fraction: f64) -> Self {
        Self {
            basis: fraction,
            max_of_cross: None,
        }
    }

    /// `fraction` × the basis, but at most `max` × the containing stack's cross extent.
    pub const fn basis_capped_by_cross(fraction: f64, max: f64) -> Self {
        Self {
            basis: fraction,
            max_of_cross: Some(max),
        }
    }
}

impl From<Length> for Value {
    fn from(l: Length) -> Self {
        match l.max_of_cross {
            Some(max) => json!({ "basis": l.basis, "maxOfCross": max }),
            None => json!({ "basis": l.basis }),
        }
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

    /// `UiPatchOperation` on the wire.
    pub(crate) fn to_wire(&self) -> Result<Value, String> {
        let op = match self {
            Self::SetProperties {
                node_id,
                properties,
                removed,
            } => {
                let mut op =
                    json!({ "op": "set-properties", "nodeId": node_id, "properties": properties });
                if !removed.is_empty() {
                    op["removedProperties"] = json!(removed);
                }
                op
            }
            Self::Insert {
                parent_id,
                index,
                node,
            } => {
                let node = node.to_wire(Some(parent_id))?;
                json!({ "op": "insert-node", "nodeId": node["id"], "parentId": parent_id,
                        "index": index, "node": node })
            }
            Self::Remove { node_id } => json!({ "op": "remove-node", "nodeId": node_id }),
            Self::Replace { node_id, node } => {
                let parent = node_id.rsplit_once('.').map(|(p, _)| p);
                let key = node_id.rsplit('.').next().unwrap_or(node_id);
                let mut node = node.clone();
                node.key = key.to_string();
                let node = node.to_wire(parent)?;
                json!({ "op": "replace-node", "nodeId": node_id, "node": node })
            }
            Self::Move {
                node_id,
                parent_id,
                index,
            } => {
                json!({ "op": "move-node", "nodeId": node_id, "parentId": parent_id, "index": index })
            }
        };
        Ok(op)
    }
}

/// `UiPatch` on the wire.
pub(crate) fn patch_to_wire(from: i64, ops: &[PatchOp]) -> Result<Value, String> {
    let operations = ops
        .iter()
        .map(PatchOp::to_wire)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({ "fromRevision": from, "toRevision": from + 1, "operations": operations }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_composed_from_keys() {
        // The tree from the host's "The UI model" page.
        let root = UiNode::stack("volume")
            .gap(Length::basis(0.04))
            .child(UiNode::text("readout", "40%"))
            .child(
                UiNode::new("ui.slider", "level")
                    .on("change")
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
        let b = UiNode::button("b").on("press").answer("x");
        assert_eq!(b.properties()["answer"], "x");
        assert_eq!(b.properties()["events"], json!(["press"]));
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
        let patch = patch_to_wire(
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
