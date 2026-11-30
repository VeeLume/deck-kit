// capability/events/ops.rs — the operations of the `events` capability kind and their wire DTOs.
//!
//! Mirrors the protocol's `EventDtos` (C#; the AsyncAPI spec leaves capability payloads
//! open). Publishing an occurrence is not an operation but the `event.publish` message
//! (`wire::EventPublishPayload`).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::capability::actions::{OptionsRequest, Param};
use crate::md_protocol::wire::or_default;

pub(crate) const KIND: &str = "events";

/// The capability version this runtime serves (the .NET SDK's, too).
pub(crate) const VERSION: i32 = 1;

/// One `events/<operation>` call.
#[derive(Debug, Deserialize)]
#[serde(tag = "operation", rename_all = "lowercase")]
pub(crate) enum EventOp {
    /// The whole catalogue, whichever local id was asked.
    Describe,
    Options {
        #[serde(default, deserialize_with = "or_default")]
        arguments: OptionsArgs,
    },
    #[serde(other)]
    Unsupported,
}

/// `EventOptionsArguments`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct OptionsArgs {
    pub event_id: String,
    pub parameter_name: String,
    pub filter: Option<String>,
    pub current_parameters: Map<String, Value>,
}

impl OptionsArgs {
    /// The event id and the request an [`EventProvider`](crate::EventProvider) answers.
    pub(crate) fn into_request(self) -> (String, OptionsRequest) {
        let request = OptionsRequest {
            parameter: self.parameter_name,
            filter: self.filter,
            parameters: self.current_parameters,
        };
        (self.event_id, request)
    }
}

/// `EventCatalogPayload`, the result of `describe`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EventCatalog {
    pub provider_name: String,
    pub events: Vec<EventDescriptor>,
    /// Some event's configuration fills a choice through `options`.
    pub has_dynamic_event_options: bool,
}

/// `EventDescriptorDto`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EventDescriptor {
    pub local_id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_name: Option<String>,
    pub delivery_kind: DeliveryKind,
    pub configuration_parameters: Vec<Param>,
    pub payload_parameters: Vec<Param>,
}

/// `EventDeliveryKind`: a pushed event is raised by the plugin. (`Scheduled`, an event the
/// host raises on a schedule its configuration defines, is not offered here.)
#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) enum DeliveryKind {
    Push,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::events::EventDefinition;
    use crate::capability::parse_op;
    use crate::md_protocol::wire::{CapabilityInvoke, to_data};
    use serde_json::json;

    #[test]
    fn operations_and_descriptor() {
        let call: CapabilityInvoke = serde_json::from_value(json!({
            "kind": KIND, "localId": "provider", "operation": "options",
            "arguments": { "eventId": "scene-changed", "parameterName": "sceneId", "currentParameters": { "a": 1 } },
        }))
        .unwrap();
        let Ok(EventOp::Options { arguments }) = parse_op(KIND, &call) else {
            panic!("an options call")
        };
        let (event, req) = arguments.into_request();
        assert_eq!(
            (event.as_str(), req.parameter.as_str()),
            ("scene-changed", "sceneId")
        );
        assert_eq!(req.parameters["a"], 1);

        let d = EventDefinition::new("scene-changed", "Scene changed")
            .category("Scenes")
            .param(Param::dynamic_choice("sceneId", "Scene"))
            .payload(Param::text("sceneName", "Scene"));
        assert!(d.has_dynamic_options());
        let w = to_data(&d.descriptor());
        assert_eq!(w["localId"], "scene-changed");
        assert_eq!(w["deliveryKind"], "Push");
        assert_eq!(w["category"], "Scenes");
        assert!(w.get("description").is_none());
        assert_eq!(w["configurationParameters"][0]["type"], "DynamicChoice");
        assert_eq!(w["payloadParameters"][0]["name"], "sceneName");
    }
}
