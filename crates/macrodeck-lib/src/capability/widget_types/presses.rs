// capability/widget_types/presses.rs — who handles a tile's presses: its own tree, the
// user's flows, or the tree until the user binds a flow.
//!
//! Macro Deck gives a press to the tile's tree first: when a node of the tree declares a
//! press event (`press`, `long-press`, `press-start`, `press-end`), the tree takes the whole
//! press and no flow runs. A tile therefore decides per press who handles it, and
//! [`TilePresses`] names the three ways, together with what the widget type has to declare
//! for each (the flow editor, `supportsFlows`, and the default Short Press action that makes
//! Macro Deck advertise presses to hardware decks for a tile without press flows).

use serde::Deserialize;
use serde_json::{Map, Value};

use super::ops::{FLOWS_KEY, StoredFlow};

/// Who handles a tile's presses. Set it with
/// [`WidgetConfig::presses`](crate::WidgetConfig::presses); the tile's view asks
/// [`WidgetConfig::claims_presses`](crate::WidgetConfig::claims_presses) before it declares
/// press events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TilePresses {
    /// The tile's tree takes every press (the plugin times holds, double presses, …
    /// itself); no flow editor.
    Tree {
        /// One of the plugin's own actions (local id), declared as the type's default Short
        /// Press: it makes Macro Deck advertise presses, so hardware decks send them, and it
        /// never runs while the tree claims the press.
        action: String,
    },
    /// The user's flows run every press; the tree claims none. The form shows Macro Deck's
    /// flow editor.
    Flows,
    /// The tree takes presses while the widget has no runnable press flow; once the user
    /// binds one (Short Press, Long Press, Touch Start or Touch End with an enabled action),
    /// presses run the flows. The form shows the flow editor.
    Dynamic {
        /// As for [`Tree`](Self::Tree): what hardware decks are offered while there is no
        /// press flow.
        action: String,
    },
}

impl TilePresses {
    /// The tree takes every press; `action` is the type's default Short Press.
    pub fn tree(action: impl Into<String>) -> Self {
        Self::Tree {
            action: action.into(),
        }
    }

    /// The user's flows run every press.
    pub fn flows() -> Self {
        Self::Flows
    }

    /// The tree until the user binds a press flow; `action` is the type's default Short
    /// Press.
    pub fn dynamic(action: impl Into<String>) -> Self {
        Self::Dynamic {
            action: action.into(),
        }
    }

    /// Whether the tile's tree takes the presses of a widget with this data.
    pub fn claims(&self, data: &Map<String, Value>) -> bool {
        match self {
            Self::Tree { .. } => true,
            Self::Flows => false,
            Self::Dynamic { .. } => !has_runnable_press_flow(data),
        }
    }

    /// Whether the form shows the flow editor and the type supports flows.
    pub(crate) fn uses_flows(&self) -> bool {
        matches!(self, Self::Flows | Self::Dynamic { .. })
    }

    /// The type's default Short Press action.
    pub(crate) fn default_action(&self) -> Option<&str> {
        match self {
            Self::Tree { action } | Self::Dynamic { action } => Some(action),
            Self::Flows => None,
        }
    }
}

/// Whether the widget has a press flow Macro Deck would run (`WidgetFlowsJson.HasRunnableFlow`
/// for a press trigger): a flow on Short Press, Long Press, Touch Start or Touch End with at
/// least one enabled block.
fn has_runnable_press_flow(data: &Map<String, Value>) -> bool {
    let Some(Value::Array(flows)) = data.get(FLOWS_KEY) else {
        return false;
    };
    // Each flow on its own: a malformed one is skipped, the rest still count.
    flows
        .iter()
        .filter_map(|flow| StoredFlow::deserialize(flow).ok())
        .any(|flow| flow.trigger().is_press() && flow.has_enabled_block())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn data(flows: Value) -> Map<String, Value> {
        serde_json::from_value(json!({ "flows": flows })).unwrap()
    }

    #[test]
    fn tree_and_flows_are_fixed() {
        let empty = Map::new();
        assert!(TilePresses::tree("a").claims(&empty));
        assert!(!TilePresses::flows().claims(&empty));
        assert_eq!(TilePresses::tree("a").default_action(), Some("a"));
        assert!(!TilePresses::tree("a").uses_flows());
        assert!(TilePresses::flows().uses_flows());
        assert_eq!(TilePresses::flows().default_action(), None);
    }

    #[test]
    fn dynamic_hands_over_once_a_press_flow_can_run() {
        let dynamic = TilePresses::dynamic("a");
        assert!(dynamic.claims(&Map::new()), "no flows");
        assert!(dynamic.claims(&data(json!([]))));
        // An event flow is not a press flow.
        assert!(dynamic.claims(&data(json!([
            { "triggerType": "onEvent", "children": [{ "type": "x" }] }
        ]))));
        // A press flow whose blocks are all disabled runs nothing.
        assert!(dynamic.claims(&data(json!([
            { "triggerType": "onShortPress", "children": [{ "disabled": true }] }
        ]))));
        assert!(!dynamic.claims(&data(json!([
            { "triggerType": "OnLongPress", "children": [{ "disabled": true }, { "type": "x" }] }
        ]))), "trigger names compare without case");
        // Unreadable flows read as none.
        assert!(dynamic.claims(&data(json!("nonsense"))));
    }
}
