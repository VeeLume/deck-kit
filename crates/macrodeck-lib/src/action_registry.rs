// action_registry.rs — the plugin's action types: declaration, describe, lookup, notify fan-out.
//! Counterpart of streamdeck-lib's `action_manager`, without per-key instances.

use deck_core::{ActionTarget, Context, ErasedTopic};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

use crate::actions::Action;
use crate::md_protocol::wire::{DeclaredCapability, VersionRange};

pub(crate) struct ActionRegistry {
    actions: Vec<Arc<dyn Action>>,
    by_id: HashMap<String, usize>,
    by_topic: HashMap<&'static str, Vec<usize>>,
}

impl ActionRegistry {
    pub(crate) fn new(actions: Vec<Arc<dyn Action>>) -> Self {
        let mut by_id = HashMap::new();
        let mut by_topic: HashMap<&'static str, Vec<usize>> = HashMap::new();
        for (i, a) in actions.iter().enumerate() {
            if by_id.insert(a.id().to_string(), i).is_some() {
                tracing::warn!(id = a.id(), "duplicate action id; the later one wins");
            }
            for t in a.topics() {
                by_topic.entry(t).or_default().push(i);
            }
        }
        Self {
            actions,
            by_id,
            by_topic,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.actions.len()
    }

    /// One `actions` capability per action type, keyed by its id (like the .NET SDK).
    pub(crate) fn declared(&self) -> Vec<DeclaredCapability> {
        self.actions
            .iter()
            .map(|a| DeclaredCapability {
                kind: "actions".into(),
                local_id: a.id().to_string(),
                version_range: VersionRange {
                    minimum: 1,
                    maximum: 1,
                },
                display_name: Some(a.definition().name().to_string()),
            })
            .collect()
    }

    /// `actions/describe`: the whole catalogue, whichever local id was asked.
    pub(crate) fn describe(&self) -> Value {
        json!({
            "actions": self.actions.iter().map(|a| a.definition().to_wire(a.id())).collect::<Vec<_>>()
        })
    }

    pub(crate) fn get(&self, id: &str) -> Option<Arc<dyn Action>> {
        self.by_id.get(id).map(|&i| Arc::clone(&self.actions[i]))
    }

    pub(crate) fn init_all(&self, cx: &Context) {
        for a in &self.actions {
            a.init(cx);
        }
    }

    pub(crate) fn notify_topic(&self, cx: &Context, topic: &str, event: &ErasedTopic) {
        if let Some(ix) = self.by_topic.get(topic) {
            for &i in ix {
                self.actions[i].on_notify(cx, event);
            }
        }
    }

    pub(crate) fn notify_target(&self, cx: &Context, target: ActionTarget, event: &ErasedTopic) {
        match target {
            ActionTarget::All => self.actions.iter().for_each(|a| a.on_notify(cx, event)),
            ActionTarget::Id(id) => {
                if let Some(a) = self.get(id) {
                    a.on_notify(cx, event);
                }
            }
            // Macro Deck has no per-key instance contexts.
            other => tracing::warn!(
                ?other,
                "ActionTarget not supported on Macro Deck; notify dropped"
            ),
        }
    }
}
