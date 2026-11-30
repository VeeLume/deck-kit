// capability/actions/registry.rs — the plugin's action types: the `actions` capability (declare,
// describe, execute, options, state, icon) and the notify fan-out.
//! Counterpart of streamdeck-lib's `action_manager`, without per-key instances.

use deck_core::{ActionSink, ActionTarget, Context, ErasedTopic};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

use crate::capability::actions::ops::{
    self as action_ops, ActionOp, DescribeResult, IconContentResult, IconResult, OptionsResultDto,
    StateResult,
};
use crate::capability::actions::{Action, CancelToken};
use crate::capability::{Capability, parse_op};
use crate::context::MdContextExt;
use crate::md_protocol::wire::{
    CapabilityInvoke, DeclaredCapability, ProtocolError, VersionRange, codes, to_data,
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
    pub(crate) fn describe(&self) -> DescribeResult {
        DescribeResult {
            actions: self
                .actions
                .iter()
                .map(|a| a.definition().descriptor(a.id()))
                .collect(),
        }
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

    fn declared(&self, _cx: &Context) -> Vec<DeclaredCapability> {
        ActionRegistry::declared(self)
    }

    fn invoke(
        &self,
        cx: &Context,
        id: &str,
        call: &CapabilityInvoke,
        cancel: &CancelToken,
    ) -> Result<Value, ProtocolError> {
        let action = || {
            self.get(&call.local_id)
                .ok_or_else(|| ProtocolError::new(codes::INVALID_PAYLOAD, "unknown action"))
        };

        Ok(match parse_op(action_ops::KIND, call)? {
            // The whole catalogue, whichever local id was asked.
            ActionOp::Describe => to_data(&self.describe()),
            ActionOp::Execute { arguments } => {
                let req = arguments.into_request(cancel.clone(), cx.md().clone(), id);
                action()?.execute(cx, &req).into_outcome()?
            }
            ActionOp::Options { arguments } => {
                let result = action()?.options(cx, &arguments.into());
                to_data(&OptionsResultDto::from(&result))
            }
            ActionOp::State { arguments } => {
                let state = action()?.state(cx, &arguments.parameters);
                to_data(&StateResult::from(state.as_ref()))
            }
            ActionOp::Icon { arguments } => {
                let icon = action()?.icon(cx, &arguments.parameters);
                to_data(&IconResult::from(icon.as_ref()))
            }
            ActionOp::IconContent { arguments: args } => {
                let result = match action()?.icon_content(cx, &args.parameters, &args.version) {
                    None => IconContentResult::moved_on(),
                    // Bytes travel over the asset pipeline, never inside the reply.
                    Some(content) => {
                        let hash = cx.md().upload_asset(
                            crate::md_protocol::asset_kinds::ACTION_ICON,
                            &content.media_type,
                            &content.bytes,
                        )?;
                        IconContentResult::uploaded(hash, content.media_type)
                    }
                };
                to_data(&result)
            }
            ActionOp::Unsupported => {
                return Err(ProtocolError::unsupported(
                    action_ops::KIND,
                    &call.operation,
                ));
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
