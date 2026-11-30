// action_registry.rs — the plugin's action types: the `actions` capability (declare,
// describe, execute, options, state, icon) and the notify fan-out.
//! Counterpart of streamdeck-lib's `action_manager`, without per-key instances.

use deck_core::{ActionSink, ActionTarget, Context, ErasedTopic};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;

use crate::action_ops::{self, ActionOp, IconContentResult};
use crate::actions::{Action, CancelToken, icon_to_wire, state_to_wire};
use crate::capability::Capability;
use crate::context::MdContextExt;
use crate::md_protocol::wire::{
    CapabilityInvoke, DeclaredCapability, ProtocolError, VersionRange, codes,
};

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
                kind: action_ops::KIND.into(),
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
}

impl Capability for ActionRegistry {
    fn kind(&self) -> &'static str {
        action_ops::KIND
    }

    fn declared(&self) -> Vec<DeclaredCapability> {
        ActionRegistry::declared(self)
    }

    fn invoke(
        &self,
        cx: &Context,
        id: &str,
        call: &CapabilityInvoke,
        cancel: &CancelToken,
    ) -> Result<Value, ProtocolError> {
        let op = ActionOp::parse(call)?;
        let action = || {
            self.get(&call.local_id)
                .ok_or_else(|| ProtocolError::new(codes::INVALID_PAYLOAD, "unknown action"))
        };

        Ok(match op {
            // The whole catalogue, whichever local id was asked.
            ActionOp::Describe => self.describe(),
            ActionOp::Execute(args) => {
                let req = args.into_request(cancel.clone(), cx.md().clone(), id);
                action()?.execute(cx, &req).into_outcome()?
            }
            ActionOp::Options(args) => action()?.options(cx, &args.into()).to_wire(),
            ActionOp::State(instance) => {
                state_to_wire(action()?.state(cx, &instance.parameters).as_ref())
            }
            ActionOp::Icon(instance) => {
                icon_to_wire(action()?.icon(cx, &instance.parameters).as_ref())
            }
            ActionOp::IconContent(args) => {
                let result = match action()?.icon_content(cx, &args.parameters, &args.version) {
                    None => IconContentResult::moved_on(),
                    // Bytes travel over the asset pipeline, never inside the reply.
                    Some(content) => {
                        let hash = cx.md().upload_asset(
                            "action-icon",
                            &content.media_type,
                            &content.bytes,
                        )?;
                        IconContentResult::uploaded(hash, content.media_type)
                    }
                };
                serde_json::to_value(result).expect("icon content result serializes")
            }
        })
    }
}

/// Macro Deck actions are shared (`&self`), so the sink is a plain reference.
impl ActionSink for &ActionRegistry {
    fn notify_topic(&mut self, cx: &Context, event: &Arc<ErasedTopic>) {
        if let Some(ix) = self.by_topic.get(event.name()) {
            for &i in ix {
                self.actions[i].on_notify(cx, event);
            }
        }
    }

    fn notify_target(&mut self, cx: &Context, target: ActionTarget, event: &Arc<ErasedTopic>) {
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
