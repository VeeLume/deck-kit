//! Wire types for the Macro Deck 3 plugin protocol (family `macrodeck.plugin.v1`).
//! Only the subset this crate uses; the authoritative shapes are the host's
//! asyncapi.yaml / openapi.yaml.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;

pub const SUBPROTOCOL: &str = "macrodeck.plugin.v1";
pub const MIN_VERSION: i32 = 1;
pub const MAX_VERSION: i32 = 3;

pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// The types that keep flowing while the peer has sent `flow.pause`: they drain its queue
/// instead of growing it. `host.invoke` and `host.cancel` are among them because a handler
/// blocked on a `host.result` would otherwise live-lock.
const EXEMPT_WHILE_PAUSED: &[&str] = &[
    "capability.result",
    "capability.declare.ack",
    "asset.ack",
    "host.asset.ack",
    "host.result",
    "session.ping",
    "session.pong",
    "session.goodbye",
    "flow.pause",
    "flow.resume",
    "capability.cancel",
    "protocol.error",
    "host.invoke",
    "host.cancel",
];

pub fn exempt_while_paused(ty: &str) -> bool {
    EXEMPT_WHILE_PAUSED.contains(&ty)
}

/// One serialized message on its way to the host, with what backpressure needs to know.
#[derive(Debug, Clone)]
pub struct Frame {
    pub text: String,
    /// Sent even while the host has paused the plugin.
    pub exempt: bool,
}

/// The limits and timeouts the session response advertises (`limits`, `timeouts`). The
/// defaults are the documented values, used for anything the host leaves out.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    pub max_message_bytes: usize,
    pub max_asset_bytes: usize,
    /// Chunk size before base64 encoding.
    pub max_asset_chunk_bytes: usize,
    /// Pending invocations at which the plugin asks the host to `flow.pause`.
    pub queue_high_watermark: usize,
    /// ...and at which it lifts that pause again.
    pub queue_low_watermark: usize,
    pub max_idempotency_key_length: usize,
    pub max_error_message_length: usize,
    pub handshake: Duration,
    pub default_request: Duration,
    pub capability_invoke: Duration,
    pub asset_upload: Duration,
    pub keep_alive_interval: Duration,
    pub keep_alive_timeout: Duration,
    pub session_resume_window: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_message_bytes: 256 * 1024,
            max_asset_bytes: 8 * 1024 * 1024,
            max_asset_chunk_bytes: 64 * 1024,
            queue_high_watermark: 192,
            queue_low_watermark: 64,
            max_idempotency_key_length: 128,
            max_error_message_length: 256,
            handshake: Duration::from_secs(10),
            default_request: Duration::from_secs(30),
            capability_invoke: Duration::from_secs(30),
            asset_upload: Duration::from_secs(60),
            keep_alive_interval: Duration::from_secs(20),
            keep_alive_timeout: Duration::from_secs(60),
            session_resume_window: Duration::from_secs(60),
        }
    }
}

impl Limits {
    /// Read the session response's `limits` (integers) and `timeouts` (.NET TimeSpans).
    /// A missing, zero or unreadable value keeps its default.
    pub fn from_response(limits: &Value, timeouts: &Value) -> Self {
        let d = Self::default();
        let size = |key: &str, default: usize| {
            limits[key]
                .as_u64()
                .filter(|&n| n > 0)
                .map_or(default, |n| n as usize)
        };
        let any_time = |key: &str| timeouts[key].as_str().and_then(parse_timespan);
        let time = |key: &str, default: Duration| {
            any_time(key).filter(|t| !t.is_zero()).unwrap_or(default)
        };
        let high = size("queueHighWatermark", d.queue_high_watermark);
        Self {
            max_message_bytes: size("maxMessageBytes", d.max_message_bytes),
            max_asset_bytes: size("maxAssetBytes", d.max_asset_bytes),
            max_asset_chunk_bytes: size("maxAssetChunkBytes", d.max_asset_chunk_bytes),
            queue_high_watermark: high,
            queue_low_watermark: size("queueLowWatermark", d.queue_low_watermark).min(high),
            max_idempotency_key_length: size(
                "maxIdempotencyKeyLength",
                d.max_idempotency_key_length,
            ),
            max_error_message_length: size("maxErrorMessageLength", d.max_error_message_length),
            handshake: time("handshake", d.handshake),
            default_request: time("defaultRequest", d.default_request),
            capability_invoke: time("capabilityInvoke", d.capability_invoke),
            asset_upload: time("assetUpload", d.asset_upload),
            keep_alive_interval: time("keepAliveInterval", d.keep_alive_interval),
            keep_alive_timeout: time("keepAliveTimeout", d.keep_alive_timeout),
            // Zero is meaningful here: the host does not resume, so every drop starts over.
            session_resume_window: any_time("sessionResumeWindow")
                .unwrap_or(d.session_resume_window),
        }
    }
}

/// Parses a .NET TimeSpan in its "c" format: `[-][d.]hh:mm:ss[.fffffff]`.
pub(crate) fn parse_timespan(s: &str) -> Option<Duration> {
    let s = s.trim_start_matches('-');
    let (days, rest) = match s.split_once('.') {
        Some((d, r)) if r.contains(':') && !d.contains(':') => (d.parse::<u64>().ok()?, r),
        _ => (0, s),
    };
    let mut parts = rest.split(':');
    let h: u64 = parts.next()?.parse().ok()?;
    let m: u64 = parts.next()?.parse().ok()?;
    let sec: f64 = parts.next()?.parse().ok()?;
    Some(Duration::from_secs(days * 86_400 + h * 3600 + m * 60) + Duration::from_secs_f64(sec))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    #[serde(rename = "type")]
    pub ty: String,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub correlation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol_version: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ProtocolError>,
}

impl Envelope {
    pub fn new(ty: &str, payload: Option<Value>) -> Self {
        Self {
            ty: ty.to_string(),
            id: new_id(),
            correlation_id: None,
            protocol_version: None,
            deadline_ms: None,
            idempotency_key: None,
            payload,
            error: None,
        }
    }

    pub fn reply(ty: &str, to: &str, payload: Option<Value>) -> Self {
        let mut e = Self::new(ty, payload);
        e.correlation_id = Some(to.to_string());
        e
    }

    pub fn error_reply(ty: &str, to: Option<&str>, err: ProtocolError) -> Self {
        let mut e = Self::new(ty, None);
        e.correlation_id = to.map(str::to_string);
        e.error = Some(err);
        e
    }

    // ---- what the plugin sends ------------------------------------------

    pub fn hello(session_id: &str, version: i32, resume: bool, instance_id: Option<&str>) -> Self {
        let mut payload = json!({ "protocolVersion": version, "sessionId": session_id });
        if resume {
            payload["resumeSessionId"] = json!(session_id);
        }
        if let Some(i) = instance_id {
            payload["instanceId"] = json!(i);
        }
        let mut e = Self::new("session.hello", Some(payload));
        e.protocol_version = Some(version);
        e
    }

    pub fn ping() -> Self {
        Self::new("session.ping", None)
    }

    pub fn pong(to: &str) -> Self {
        Self::reply("session.pong", to, None)
    }

    pub fn goodbye(reason: &str) -> Self {
        Self::new("session.goodbye", Some(json!({ "reason": reason })))
    }

    /// Ask the host to stop sending non-exempt types (its invocations) for now.
    pub fn flow_pause(reason: &str) -> Self {
        Self::new("flow.pause", Some(json!({ "reason": reason })))
    }

    pub fn flow_resume(reason: &str) -> Self {
        Self::new("flow.resume", Some(json!({ "reason": reason })))
    }

    /// A complete declaration (it replaces what the session knows; not a delta).
    pub fn declare(capabilities: &[DeclaredCapability]) -> Self {
        Self::new(
            "capability.declare",
            Some(json!({ "capabilities": capabilities })),
        )
    }

    /// The answer to a `capability.invoke`: its data, or the error on the envelope.
    pub fn capability_result(
        to: &str,
        protocol_version: Option<i32>,
        outcome: Result<Value, ProtocolError>,
    ) -> Self {
        match outcome {
            Ok(data) => {
                let mut e = Self::reply("capability.result", to, Some(json!({ "data": data })));
                e.protocol_version = protocol_version;
                e
            }
            Err(err) => Self::error_reply("capability.result", Some(to), err),
        }
    }

    pub fn unknown_type(to: &str) -> Self {
        Self::error_reply(
            "protocol.error",
            Some(to),
            ProtocolError::new(
                codes::UNKNOWN_MESSAGE_TYPE,
                "The message type is not recognised.",
            ),
        )
    }

    pub fn malformed(detail: &str) -> Self {
        Self::error_reply(
            "protocol.error",
            None,
            ProtocolError::new(
                codes::MALFORMED_ENVELOPE,
                &format!("The message envelope could not be parsed. ({detail})"),
            ),
        )
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("envelope serializes")
    }

    pub fn to_frame(&self) -> Frame {
        Frame {
            text: self.to_json(),
            exempt: exempt_while_paused(&self.ty),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProtocolError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<HashMap<String, String>>,
    #[serde(default)]
    pub retryable: bool,
}

impl ProtocolError {
    pub fn new(code: &str, message: &str) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            details: None,
            retryable: false,
        }
    }

    /// Cut the message to `max` characters (`maxErrorMessageLength`), on a char boundary.
    pub(crate) fn truncate_message(&mut self, max: usize) {
        if let Some((at, _)) = self.message.char_indices().nth(max) {
            self.message.truncate(at);
        }
    }
}

impl ProtocolError {
    /// No capability serves this kind, or the kind has no such operation.
    pub fn unsupported(kind: &str, operation: &str) -> Self {
        Self {
            code: codes::CAPABILITY_UNSUPPORTED.into(),
            message: "The capability kind is not supported.".into(),
            details: Some(HashMap::from([
                ("kind".into(), kind.to_string()),
                ("operation".into(), operation.to_string()),
            ])),
            retryable: false,
        }
    }
}

impl std::fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for ProtocolError {}

pub mod codes {
    pub const UNKNOWN_MESSAGE_TYPE: &str = "UNKNOWN_MESSAGE_TYPE";
    pub const MALFORMED_ENVELOPE: &str = "MALFORMED_ENVELOPE";
    pub const INVALID_PAYLOAD: &str = "INVALID_PAYLOAD";
    pub const SESSION_NOT_RESUMABLE: &str = "SESSION_NOT_RESUMABLE";
    pub const CAPABILITY_UNSUPPORTED: &str = "CAPABILITY_UNSUPPORTED";
    pub const CAPABILITY_UNAVAILABLE: &str = "CAPABILITY_UNAVAILABLE";
    pub const TIMEOUT: &str = "TIMEOUT";
    pub const CANCELLED: &str = "CANCELLED";
    pub const INTERNAL_ERROR: &str = "INTERNAL_ERROR";
    pub const ASSET_TOO_LARGE: &str = "ASSET_TOO_LARGE";
    pub const PAYLOAD_TOO_LARGE: &str = "PAYLOAD_TOO_LARGE";
    pub const DUPLICATE_IDEMPOTENCY_KEY: &str = "DUPLICATE_IDEMPOTENCY_KEY";
}

/// WebSocket close codes the protocol reserves, and what a plugin does on each.
pub mod close {
    pub const QUEUE_OVERFLOW: u16 = 1013; // reconnect
    pub const SESSION_REPLACED: u16 = 4000; // stop
    pub const VERSION_UNSUPPORTED: u16 = 4001; // stop
    pub const SESSION_EXPIRED: u16 = 4002; // new session
    pub const AUTH_FAILED: u16 = 4003; // new session (bounded)
    pub const SUPERVISOR_STOP: u16 = 4004; // stop, nothing failed
    pub const CAPABILITIES_REJECTED: u16 = 4005; // stop, terminal
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionRange {
    pub minimum: i32,
    pub maximum: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeclaredCapability {
    pub kind: String,
    pub local_id: String,
    pub version_range: VersionRange,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRequest {
    pub requested_version: VersionRange,
    pub capabilities: Vec<DeclaredCapability>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declared_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdk: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionResponse {
    pub session_id: String,
    pub session_token: String,
    pub negotiated_version: i32,
    #[serde(default)]
    pub capabilities: Vec<Value>,
    #[serde(default)]
    pub limits: Value,
    #[serde(default)]
    pub timeouts: Value,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityInvoke {
    pub kind: String,
    pub local_id: String,
    pub operation: String,
    #[serde(default)]
    pub arguments: Option<Value>,
}

// ---------------------------------------------------------------------------
// What the host sends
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

/// A host → plugin message, classified. The session routes on this instead of on type
/// strings and raw JSON.
pub enum Incoming {
    Ping {
        id: String,
    },
    /// Understood, nothing to do (`session.pong`, a late `session.welcome`).
    Noted {
        ty: String,
    },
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
    Unknown {
        id: String,
    },
}

impl From<Envelope> for Incoming {
    fn from(env: Envelope) -> Self {
        let Envelope {
            ty,
            id,
            correlation_id,
            protocol_version,
            deadline_ms,
            idempotency_key,
            payload,
            error,
        } = env;
        let payload = payload.unwrap_or(Value::Null);
        let take = |mut v: Value, key: &str| v.get_mut(key).map(Value::take).unwrap_or(Value::Null);

        match (ty.as_str(), correlation_id) {
            ("session.ping", _) => Self::Ping { id },
            ("session.pong" | "session.welcome", _) => Self::Noted { ty },
            ("flow.pause", _) => Self::FlowPause {
                resume_after: payload["resumeAfterMs"]
                    .as_u64()
                    .filter(|&ms| ms > 0)
                    .map(Duration::from_millis),
            },
            ("flow.resume", _) => Self::FlowResume,
            ("session.goodbye", _) => Self::Goodbye,
            ("capability.declare.ack", _) => Self::DeclareAck {
                accepted: payload["capabilities"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter(|c| c["accepted"].as_bool() == Some(true))
                            .count()
                    })
                    .unwrap_or(0),
            },
            ("host.state", _) => Self::HostState {
                api: payload["api"].as_str().unwrap_or_default().to_string(),
                data: take(payload, "data"),
            },
            ("host.result" | "protocol.error", Some(to)) => Self::Reply {
                to,
                result: match error {
                    Some(e) => Err(e),
                    None => Ok(take(payload, "data")),
                },
            },
            ("asset.ack", Some(to)) => Self::Reply {
                to,
                result: match error {
                    Some(e) => Err(e),
                    None => Ok(payload),
                },
            },
            ("protocol.error", None) => Self::HostError(
                error.unwrap_or_else(|| ProtocolError::new(codes::INTERNAL_ERROR, "no detail")),
            ),
            ("capability.cancel", Some(target)) => Self::Cancel { target },
            ("capability.cancel", None) => Self::Noted { ty },
            ("capability.invoke", _) => Self::Invoke(Invocation {
                id,
                protocol_version,
                timeout: deadline_ms.map(Duration::from_millis),
                idempotency_key,
                call: if payload.is_null() {
                    Err(ProtocolError::new(
                        codes::INVALID_PAYLOAD,
                        "missing payload",
                    ))
                } else {
                    serde_json::from_value(payload)
                        .map_err(|e| ProtocolError::new(codes::INVALID_PAYLOAD, &e.to_string()))
                },
            }),
            _ => Self::Unknown { id },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn incoming(v: Value) -> Incoming {
        Incoming::from(serde_json::from_value::<Envelope>(v).unwrap())
    }

    #[test]
    fn classifies_replies_by_correlation() {
        let r = incoming(
            json!({"type":"host.result","id":"1","correlationId":"c","payload":{"data":{"x":1}}}),
        );
        assert!(matches!(r, Incoming::Reply { to, result: Ok(v) } if to == "c" && v["x"] == 1));

        // An ack carries its fields on the payload itself.
        let r = incoming(
            json!({"type":"asset.ack","id":"1","correlationId":"c","payload":{"accepted":true}}),
        );
        assert!(matches!(r, Incoming::Reply { result: Ok(v), .. } if v["accepted"] == true));

        let e = json!({"code":"TIMEOUT","message":"m"});
        let r = incoming(json!({"type":"protocol.error","id":"1","correlationId":"c","error":e}));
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

        let r = incoming(json!({"type":"capability.invoke","id":"i","payload":{"kind":"actions"}}));
        assert!(
            matches!(r, Incoming::Invoke(Invocation { call: Err(e), .. }) if e.code == "INVALID_PAYLOAD")
        );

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
        let r = incoming(json!({"type":"flow.resume","id":"1","payload":{"reason":"ok"}}));
        assert!(matches!(r, Incoming::FlowResume));

        assert!(Envelope::new("capability.result", None).to_frame().exempt);
        assert!(Envelope::new("host.invoke", None).to_frame().exempt);
        assert!(!Envelope::new("state.update", None).to_frame().exempt);
        assert!(!Envelope::new("asset.chunk", None).to_frame().exempt);
    }

    #[test]
    fn limits_from_the_session_response() {
        let l = Limits::from_response(
            &json!({"maxAssetBytes": 1024, "queueHighWatermark": 10, "queueLowWatermark": 50, "maxMessageBytes": 0}),
            &json!({"keepAliveInterval": "00:00:05", "assetUpload": "nope",
                    "keepAliveTimeout": "00:00:00", "sessionResumeWindow": "00:00:00"}),
        );
        assert_eq!(
            l.keep_alive_timeout,
            Limits::default().keep_alive_timeout,
            "a zero keep-alive keeps its default"
        );
        assert_eq!(
            l.session_resume_window,
            Duration::ZERO,
            "a zero resume window means: never resume"
        );
        assert_eq!(l.max_asset_bytes, 1024);
        assert_eq!(l.queue_high_watermark, 10);
        assert_eq!(l.queue_low_watermark, 10, "low is clamped to high");
        assert_eq!(l.max_message_bytes, Limits::default().max_message_bytes);
        assert_eq!(l.keep_alive_interval, Duration::from_secs(5));
        assert_eq!(l.asset_upload, Limits::default().asset_upload);
        assert_eq!(
            Limits::from_response(&Value::Null, &Value::Null),
            Limits::default()
        );
    }

    #[test]
    fn timespan_c_format() {
        assert_eq!(parse_timespan("00:01:00"), Some(Duration::from_secs(60)));
        assert_eq!(parse_timespan("00:00:00"), Some(Duration::ZERO));
        assert_eq!(
            parse_timespan("1.02:00:00"),
            Some(Duration::from_secs(93_600))
        );
        assert_eq!(
            parse_timespan("00:00:01.5000000"),
            Some(Duration::from_millis(1500))
        );
        assert_eq!(parse_timespan("nope"), None);
    }

    #[test]
    fn error_messages_are_cut_on_a_char_boundary() {
        let mut e = ProtocolError::new("X", "äöü-long");
        e.truncate_message(3);
        assert_eq!(e.message, "äöü");
        let mut e = ProtocolError::new("X", "ok");
        e.truncate_message(3);
        assert_eq!(e.message, "ok");
    }

    #[test]
    fn unknown_types_keep_their_id() {
        assert!(
            matches!(incoming(json!({"type":"bogus.thing","id":"b"})), Incoming::Unknown { id } if id == "b")
        );
        let r = incoming(
            json!({"type":"capability.declare.ack","id":"1","payload":{"capabilities":[{"accepted":true},{"accepted":false}]}}),
        );
        assert!(matches!(r, Incoming::DeclareAck { accepted: 1 }));
    }
}
