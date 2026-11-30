// capability/events/client.rs — raising events (`event.publish`) and announcing a changed
// set of events.

use serde::Serialize;
use serde_json::Value;

use crate::md_protocol::MdClient;
use crate::md_protocol::wire::{Envelope, EventPublishPayload, PluginMessage};

impl MdClient {
    /// Raise the declared event `event_id` with its payload values: anything that
    /// serializes to an object keyed like the event's payload parameters (a
    /// `serde_json::Map`, `json!({..})`, or a struct with `#[serde(rename_all =
    /// "camelCase")]`), or `()` for none. Fire-and-forget: it never blocks, and an
    /// occurrence while no session is open is dropped, never replayed. Returns whether it
    /// was queued. Non-finite numbers have no JSON form and go out as `null`.
    pub fn publish_event(&self, event_id: &str, parameters: impl Serialize) -> bool {
        let parameters = match serde_json::to_value(parameters) {
            Ok(Value::Null) => None,
            Ok(v @ Value::Object(_)) => Some(v),
            Ok(_) | Err(_) => {
                tracing::warn!(event_id, "event parameters are not an object; dropped");
                return false;
            }
        };
        let publish = PluginMessage::EventPublish {
            payload: EventPublishPayload {
                event_id: event_id.to_string(),
                parameters,
            },
        };
        self.send(Envelope::new(publish).to_frame())
    }

    /// Tell the host that the set of events changed (a provider's `events()` now answers
    /// differently), so it describes them again (`state.update` for `events`). Does not
    /// block; held back while paused.
    pub fn events_changed(&self) {
        self.state_update(crate::capability::events::ops::KIND, None);
    }
}
