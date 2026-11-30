//! The messages of `asyncapi.yaml`, typed: what the plugin sends ([`PluginMessage`]), what
//! it receives ([`HostMessage`]) and their payloads, named after the spec's schemas.
//!
//! Both enums are tagged by the envelope's `type`; a variant's `payload` field is the
//! envelope's `payload`. A variant without one ignores whatever payload the peer sent.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;

use super::{
    DeclaredCapability, Envelope, ProtocolError, checked, codes, missing_payload, or_default,
};

// ---------------------------------------------------------------------------
// Plugin → host
// ---------------------------------------------------------------------------

/// A message the plugin sends.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type")]
pub enum PluginMessage {
    #[serde(rename = "session.hello")]
    SessionHello { payload: SessionHelloPayload },
    #[serde(rename = "session.ping")]
    SessionPing,
    #[serde(rename = "session.pong")]
    SessionPong,
    #[serde(rename = "session.goodbye")]
    SessionGoodbye { payload: ReasonPayload },
    #[serde(rename = "flow.pause")]
    FlowPause { payload: BackpressurePayload },
    #[serde(rename = "flow.resume")]
    FlowResume { payload: BackpressurePayload },
    #[serde(rename = "capability.declare")]
    CapabilityDeclare { payload: CapabilityDeclarePayload },
    /// Without a payload when the envelope carries the error instead.
    #[serde(rename = "capability.result")]
    CapabilityResult {
        #[serde(skip_serializing_if = "Option::is_none")]
        payload: Option<DataPayload>,
    },
    #[serde(rename = "host.invoke")]
    HostInvoke { payload: HostInvokePayload },
    #[serde(rename = "host.cancel")]
    HostCancel { payload: ReasonPayload },
    #[serde(rename = "log.publish")]
    LogPublish { payload: LogPublishPayload },
    #[serde(rename = "event.publish")]
    EventPublish { payload: EventPublishPayload },
    #[serde(rename = "state.update")]
    StateUpdate { payload: StateUpdatePayload },
    #[serde(rename = "asset.begin")]
    AssetBegin { payload: AssetBeginPayload },
    #[serde(rename = "asset.chunk")]
    AssetChunk { payload: AssetChunkPayload },
    #[serde(rename = "asset.commit")]
    AssetCommit { payload: AssetCommitPayload },
    /// Acknowledges one step of a transfer the host sends (`host.asset.*`).
    #[serde(rename = "host.asset.ack")]
    HostAssetAck { payload: HostAssetAckPayload },
    /// The envelope carries the error.
    #[serde(rename = "protocol.error")]
    ProtocolError,
}

impl PluginMessage {
    /// Whether it keeps flowing while the host has sent `flow.pause`
    /// (`x-macrodeck-backpressure-exempt-types`): these drain the host's queue instead of
    /// growing it. `host.invoke` and `host.cancel` are among them because a handler blocked
    /// on a `host.result` would otherwise live-lock.
    pub fn exempt_while_paused(&self) -> bool {
        match self {
            Self::CapabilityResult { .. }
            | Self::HostInvoke { .. }
            | Self::HostCancel { .. }
            | Self::SessionPing
            | Self::SessionPong
            | Self::SessionGoodbye { .. }
            | Self::FlowPause { .. }
            | Self::FlowResume { .. }
            | Self::HostAssetAck { .. }
            | Self::ProtocolError => true,
            Self::SessionHello { .. }
            | Self::CapabilityDeclare { .. }
            | Self::LogPublish { .. }
            | Self::EventPublish { .. }
            | Self::StateUpdate { .. }
            | Self::AssetBegin { .. }
            | Self::AssetChunk { .. }
            | Self::AssetCommit { .. } => false,
        }
    }

    /// The `type` it goes out as, for messages about it.
    pub fn type_name(&self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|v| v.get("type")?.as_str().map(str::to_string))
            .unwrap_or_default()
    }
}

/// `SessionHelloPayload`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionHelloPayload {
    pub protocol_version: i32,
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance_id: Option<String>,
}

/// `SessionGoodbyePayload` and `HostCancelPayload`.
#[derive(Debug, Clone, Serialize)]
pub struct ReasonPayload {
    pub reason: String,
}

impl ReasonPayload {
    pub fn new(reason: &str) -> Self {
        Self {
            reason: reason.to_string(),
        }
    }
}

/// `BackpressurePayload`, of `flow.pause` and `flow.resume` in both directions.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BackpressurePayload {
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume_after_ms: Option<u64>,
}

impl BackpressurePayload {
    pub fn new(reason: &str) -> Self {
        Self {
            reason: reason.to_string(),
            resume_after_ms: None,
        }
    }
}

/// `CapabilityDeclarePayload`.
#[derive(Debug, Clone, Serialize)]
pub struct CapabilityDeclarePayload {
    pub capabilities: Vec<DeclaredCapability>,
}

/// `CapabilityResultPayload` and `HostResultPayload`: an operation's return value.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DataPayload {
    pub data: Value,
}

/// `HostInvokePayload`: one host API call (`x-macrodeck-host-operations`).
#[derive(Debug, Clone, Serialize)]
pub struct HostInvokePayload {
    pub api: String,
    pub operation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Value>,
}

/// `LogPublishPayload`.
#[derive(Debug, Clone, Serialize)]
pub struct LogPublishPayload {
    pub events: Vec<LogEventDto>,
    /// Events lost on the plugin's side since the last batch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dropped: Option<u64>,
}

/// `LogEventDto`: one log event, within the host's ingestion limits.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEventDto {
    /// UTC, RFC 3339.
    pub timestamp: String,
    pub level: LogLevel,
    pub message_template: String,
    pub rendered_message: String,
    pub source_context: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub properties: BTreeMap<String, String>,
}

/// `LogLevel`, Serilog's names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Verbose,
    Debug,
    Information,
    Warning,
    Error,
    Fatal,
}

/// `EventPublishPayload`: one occurrence of a declared event. Fire-and-forget: the host
/// sends no reply.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventPublishPayload {
    /// The event's declared id; the host qualifies it with the plugin's.
    pub event_id: String,
    /// The values, keyed as the event's payload parameters are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameters: Option<Value>,
}

/// `StateUpdatePayload`: something a capability reports changed; the host reads again.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StateUpdatePayload {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_id: Option<String>,
}

/// `AssetBeginPayload`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetBeginPayload {
    pub asset_id: String,
    pub kind: String,
    pub mime_type: String,
    pub total_bytes: usize,
    pub content_hash: String,
}

/// `AssetChunkPayload`: `data` is base64.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetChunkPayload {
    pub asset_id: String,
    pub index: usize,
    pub data: String,
}

/// `AssetCommitPayload`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetCommitPayload {
    pub asset_id: String,
}

/// `HostAssetAckPayload`: `index` only when a chunk is acknowledged.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostAssetAckPayload {
    pub asset_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<u64>,
    pub accepted: bool,
}

// ---------------------------------------------------------------------------
// Host → plugin
// ---------------------------------------------------------------------------

/// A message the host sends. A type this crate does not know parses as
/// [`Unknown`](Self::Unknown) and is answered with `UNKNOWN_MESSAGE_TYPE`.
#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
pub enum HostMessage {
    #[serde(rename = "session.welcome")]
    SessionWelcome {
        #[serde(default, deserialize_with = "or_default")]
        payload: SessionWelcomePayload,
    },
    #[serde(rename = "session.ping")]
    SessionPing,
    #[serde(rename = "session.pong")]
    SessionPong,
    #[serde(rename = "session.goodbye")]
    SessionGoodbye,
    #[serde(rename = "flow.pause")]
    FlowPause {
        #[serde(default, deserialize_with = "or_default")]
        payload: BackpressurePayload,
    },
    #[serde(rename = "flow.resume")]
    FlowResume,
    #[serde(rename = "capability.declare.ack")]
    CapabilityDeclareAck {
        #[serde(default, deserialize_with = "or_default")]
        payload: CapabilityDeclareAckPayload,
    },
    /// An unreadable payload is kept as the error to answer the invocation with.
    #[serde(rename = "capability.invoke")]
    CapabilityInvoke {
        #[serde(default = "missing_payload", deserialize_with = "checked")]
        payload: Result<CapabilityInvoke, ProtocolError>,
    },
    /// Cancels the invocation its `correlationId` names.
    #[serde(rename = "capability.cancel")]
    CapabilityCancel,
    #[serde(rename = "host.result")]
    HostResult {
        #[serde(default, deserialize_with = "or_default")]
        payload: DataPayload,
    },
    #[serde(rename = "host.state")]
    HostState {
        #[serde(default, deserialize_with = "or_default")]
        payload: HostStatePayload,
    },
    #[serde(rename = "asset.ack")]
    AssetAck {
        #[serde(default, deserialize_with = "or_default")]
        payload: AssetAckPayload,
    },
    /// Bytes the host sends the plugin (an icon, a key image), announced by the result of
    /// the host call that asked for them.
    #[serde(rename = "host.asset.begin")]
    HostAssetBegin {
        #[serde(default, deserialize_with = "or_default")]
        payload: HostAssetBeginPayload,
    },
    #[serde(rename = "host.asset.chunk")]
    HostAssetChunk {
        #[serde(default, deserialize_with = "or_default")]
        payload: HostAssetChunkPayload,
    },
    #[serde(rename = "host.asset.commit")]
    HostAssetCommit {
        #[serde(default, deserialize_with = "or_default")]
        payload: HostAssetCommitPayload,
    },
    /// The envelope carries the error.
    #[serde(rename = "protocol.error")]
    ProtocolError,
    #[serde(other)]
    Unknown,
}

/// `HostAssetBeginPayload`: `asset_id` is the `transferId` of the host call's result.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HostAssetBeginPayload {
    pub asset_id: String,
    pub kind: String,
    pub mime_type: String,
    pub total_bytes: u64,
    pub content_hash: String,
}

/// `HostAssetChunkPayload`: `data` is base64.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HostAssetChunkPayload {
    pub asset_id: String,
    pub index: u64,
    pub data: String,
}

/// `HostAssetCommitPayload`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HostAssetCommitPayload {
    pub asset_id: String,
}

/// One step of a host → plugin transfer.
#[derive(Debug)]
pub enum HostAssetStep {
    Begin(HostAssetBeginPayload),
    Chunk(HostAssetChunkPayload),
    Commit(HostAssetCommitPayload),
}

/// `SessionWelcomePayload`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionWelcomePayload {
    pub session_id: String,
    pub resumed: bool,
}

/// `CapabilityDeclareAckPayload`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct CapabilityDeclareAckPayload {
    pub capabilities: Vec<CapabilityNegotiationResult>,
}

/// `CapabilityNegotiationResult`: the host's verdict on one declared capability.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CapabilityNegotiationResult {
    pub kind: String,
    pub accepted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub negotiated_version: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rejection_reason: Option<String>,
}

/// `CapabilityInvokePayload`. `arguments` are shaped by the kind and operation; each kind
/// reads them into its own operation enum (`capability/<kind>/ops.rs`).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityInvoke {
    pub kind: String,
    pub local_id: String,
    pub operation: String,
    #[serde(default)]
    pub arguments: Option<Value>,
}

/// `HostStatePayload`: a host API pushing its state.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct HostStatePayload {
    pub api: String,
    pub data: Value,
}

/// `AssetAckPayload`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AssetAckPayload {
    pub asset_id: String,
    pub index: Option<u64>,
    pub accepted: bool,
}

// ---------------------------------------------------------------------------
// Routing what the host sent
// ---------------------------------------------------------------------------

/// A `capability.invoke`, with the envelope fields its answer needs.
pub struct Invocation {
    pub id: String,
    pub protocol_version: Option<i32>,
    /// From the envelope's `deadlineMs`; `None` takes the session's `capabilityInvoke`.
    pub timeout: Option<Duration>,
    /// From the envelope: a retry of an earlier invocation carries the same key.
    pub idempotency_key: Option<String>,
    /// The payload, or why it could not be read.
    pub call: Result<CapabilityInvoke, ProtocolError>,
}

/// A host message with what its envelope says about it, as the session acts on it.
pub enum Incoming {
    Ping {
        id: String,
    },
    /// Understood, nothing to do (`session.pong`, a late `session.welcome`).
    Noted(HostMessage),
    Goodbye,
    /// The host's queue is filling: hold back non-exempt types, until `flow.resume` or
    /// `resume_after` has passed (which makes a lost `flow.resume` cost a delay, not a hang).
    FlowPause {
        resume_after: Option<Duration>,
    },
    FlowResume,
    DeclareAck {
        accepted: usize,
    },
    /// A `host.state` push for one host API.
    HostState {
        api: String,
        data: Value,
    },
    /// The answer to something the plugin sent: `host.result`, `asset.ack`, or a
    /// `protocol.error` correlated to it.
    Reply {
        to: String,
        result: Result<Value, ProtocolError>,
    },
    /// A `protocol.error` not tied to a request.
    HostError(ProtocolError),
    /// `capability.cancel` for the invocation `target`.
    Cancel {
        target: String,
    },
    Invoke(Invocation),
    /// One step of a `host.asset.*` transfer; `id` is what its ack answers.
    HostAsset {
        id: String,
        step: HostAssetStep,
    },
    Unknown {
        id: String,
    },
}

impl From<Envelope<HostMessage>> for Incoming {
    fn from(env: Envelope<HostMessage>) -> Self {
        let Envelope {
            message,
            id,
            correlation_id,
            protocol_version,
            deadline_ms,
            idempotency_key,
            error,
        } = env;
        let error_or = |ok: Value| error.clone().map_or(Ok(ok), Err);

        match (message, correlation_id) {
            (HostMessage::SessionPing, _) => Self::Ping { id },
            (m @ (HostMessage::SessionPong | HostMessage::SessionWelcome { .. }), _) => {
                Self::Noted(m)
            }
            (HostMessage::SessionGoodbye, _) => Self::Goodbye,
            (HostMessage::FlowPause { payload }, _) => Self::FlowPause {
                resume_after: payload
                    .resume_after_ms
                    .filter(|&ms| ms > 0)
                    .map(Duration::from_millis),
            },
            (HostMessage::FlowResume, _) => Self::FlowResume,
            (HostMessage::CapabilityDeclareAck { payload }, _) => Self::DeclareAck {
                accepted: payload.capabilities.iter().filter(|c| c.accepted).count(),
            },
            (HostMessage::HostState { payload }, _) => Self::HostState {
                api: payload.api,
                data: payload.data,
            },
            (HostMessage::HostResult { payload }, Some(to)) => Self::Reply {
                to,
                result: error_or(payload.data),
            },
            (HostMessage::AssetAck { payload }, Some(to)) => Self::Reply {
                to,
                result: match error_or(Value::Null) {
                    Ok(_) if !payload.accepted => Err(ProtocolError::new(
                        codes::INTERNAL_ERROR,
                        "The host refused the asset upload step.",
                    )),
                    other => other,
                },
            },
            (HostMessage::ProtocolError, Some(to)) => Self::Reply {
                to,
                result: Err(error.unwrap_or_else(no_detail)),
            },
            (HostMessage::ProtocolError, None) => Self::HostError(error.unwrap_or_else(no_detail)),
            (HostMessage::CapabilityCancel, Some(target)) => Self::Cancel { target },
            (m @ HostMessage::CapabilityCancel, None) => Self::Noted(m),
            (HostMessage::CapabilityInvoke { payload }, _) => Self::Invoke(Invocation {
                id,
                protocol_version,
                timeout: deadline_ms.map(Duration::from_millis),
                idempotency_key,
                call: payload,
            }),
            (HostMessage::HostAssetBegin { payload }, _) => Self::HostAsset {
                id,
                step: HostAssetStep::Begin(payload),
            },
            (HostMessage::HostAssetChunk { payload }, _) => Self::HostAsset {
                id,
                step: HostAssetStep::Chunk(payload),
            },
            (HostMessage::HostAssetCommit { payload }, _) => Self::HostAsset {
                id,
                step: HostAssetStep::Commit(payload),
            },
            // A reply that names nothing to reply to.
            (
                HostMessage::HostResult { .. }
                | HostMessage::AssetAck { .. }
                | HostMessage::Unknown,
                _,
            ) => Self::Unknown { id },
        }
    }
}

fn no_detail() -> ProtocolError {
    ProtocolError::new(codes::INTERNAL_ERROR, "no detail")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn incoming(v: Value) -> Incoming {
        Incoming::from(serde_json::from_value::<Envelope<HostMessage>>(v).unwrap())
    }

    #[test]
    fn classifies_replies_by_correlation() {
        let r = incoming(
            json!({"type":"host.result","id":"1","correlationId":"c","payload":{"data":{"x":1}}}),
        );
        assert!(matches!(r, Incoming::Reply { to, result: Ok(v) } if to == "c" && v["x"] == 1));

        let r = incoming(
            json!({"type":"asset.ack","id":"1","correlationId":"c","payload":{"assetId":"a","accepted":true}}),
        );
        assert!(matches!(r, Incoming::Reply { result: Ok(_), .. }));
        let r = incoming(
            json!({"type":"asset.ack","id":"1","correlationId":"c","payload":{"assetId":"a","accepted":false}}),
        );
        assert!(matches!(r, Incoming::Reply { result: Err(_), .. }));

        let e = json!({"code":"TIMEOUT","message":"m","retryable":false});
        let r = incoming(json!({"type":"protocol.error","id":"1","correlationId":"c","error":e}));
        assert!(matches!(r, Incoming::Reply { result: Err(e), .. } if e.code == "TIMEOUT"));
        let r = incoming(json!({"type":"host.result","id":"1","correlationId":"c","error":e}));
        assert!(matches!(r, Incoming::Reply { result: Err(e), .. } if e.code == "TIMEOUT"));
        let r = incoming(json!({"type":"protocol.error","id":"1","error":e}));
        assert!(matches!(r, Incoming::HostError(e) if e.code == "TIMEOUT"));
    }

    #[test]
    fn reads_an_invocation_with_its_deadline() {
        let r = incoming(json!({
            "type":"capability.invoke","id":"i","protocolVersion":3,"deadlineMs":300,
            "payload":{"kind":"actions","localId":"wait","operation":"execute","arguments":{"parameters":{}}}
        }));
        let Incoming::Invoke(inv) = r else {
            panic!("an invocation")
        };
        assert_eq!((inv.id.as_str(), inv.protocol_version), ("i", Some(3)));
        assert_eq!(inv.timeout, Some(Duration::from_millis(300)));
        assert!(inv.idempotency_key.is_none());
        let call = inv.call.unwrap();
        assert_eq!(
            (call.kind.as_str(), call.operation.as_str()),
            ("actions", "execute")
        );

        // A bad or missing payload is the invocation's error, not a malformed envelope.
        for bad in [
            json!({"type":"capability.invoke","id":"i","payload":{"kind":"actions"}}),
            json!({"type":"capability.invoke","id":"i"}),
            json!({"type":"capability.invoke","id":"i","payload":null}),
        ] {
            assert!(
                matches!(incoming(bad), Incoming::Invoke(Invocation { id, call: Err(e), .. }) if id == "i" && e.code == "INVALID_PAYLOAD")
            );
        }

        let r = incoming(json!({
            "type":"capability.invoke","id":"i","idempotencyKey":"k1",
            "payload":{"kind":"actions","localId":"a","operation":"execute"}
        }));
        assert!(
            matches!(r, Incoming::Invoke(Invocation { idempotency_key: Some(k), timeout: None, .. }) if k == "k1")
        );
    }

    #[test]
    fn flow_control() {
        let r = incoming(
            json!({"type":"flow.pause","id":"1","payload":{"reason":"full","resumeAfterMs":500}}),
        );
        assert!(
            matches!(r, Incoming::FlowPause { resume_after: Some(d) } if d == Duration::from_millis(500))
        );
        let r = incoming(json!({"type":"flow.pause","id":"1","payload":{"reason":"full"}}));
        assert!(matches!(r, Incoming::FlowPause { resume_after: None }));
        let r = incoming(json!({"type":"flow.pause","id":"1"}));
        assert!(matches!(r, Incoming::FlowPause { resume_after: None }));
        let r = incoming(json!({"type":"flow.resume","id":"1","payload":{"reason":"ok"}}));
        assert!(matches!(r, Incoming::FlowResume));

        let result = Envelope::capability_result("x", None, Ok(Value::Null));
        assert!(result.to_frame().exempt);
        let update = Envelope::new(PluginMessage::StateUpdate {
            payload: StateUpdatePayload {
                kind: "actions".into(),
                local_id: None,
            },
        });
        assert!(!update.to_frame().exempt);
    }

    #[test]
    fn unknown_types_keep_their_id() {
        assert!(
            matches!(incoming(json!({"type":"bogus.thing","id":"b","payload":{"x":[1]}})), Incoming::Unknown { id } if id == "b")
        );
        assert!(matches!(
            incoming(json!({"type":"host.asset.begin","id":"h","payload":{"assetId":"t","totalBytes":3}})),
            Incoming::HostAsset { id, step: HostAssetStep::Begin(b) } if id == "h" && b.asset_id == "t" && b.total_bytes == 3
        ));
        let r = incoming(
            json!({"type":"capability.declare.ack","id":"1","payload":{"capabilities":[{"kind":"actions","accepted":true},{"kind":"actions","accepted":false}]}}),
        );
        assert!(matches!(r, Incoming::DeclareAck { accepted: 1 }));
    }

    #[test]
    fn outgoing_envelopes() {
        let hello = serde_json::to_value(Envelope::hello("s1", 3, true, None)).unwrap();
        assert_eq!(hello["type"], "session.hello");
        assert_eq!(hello["protocolVersion"], 3);
        assert_eq!(
            hello["payload"],
            json!({ "protocolVersion": 3, "sessionId": "s1", "resumeSessionId": "s1" })
        );

        let ping = serde_json::to_value(Envelope::ping()).unwrap();
        assert!(ping.get("payload").is_none());

        let failed = Envelope::capability_result(
            "inv",
            Some(3),
            Err(ProtocolError::new(codes::TIMEOUT, "late")),
        );
        let failed = serde_json::to_value(failed).unwrap();
        assert_eq!(
            (&failed["type"], &failed["correlationId"]),
            (&json!("capability.result"), &json!("inv"))
        );
        assert!(failed.get("payload").is_none());
        assert_eq!(failed["error"]["code"], "TIMEOUT");
        assert_eq!(PluginMessage::SessionPing.type_name(), "session.ping");
    }
}
