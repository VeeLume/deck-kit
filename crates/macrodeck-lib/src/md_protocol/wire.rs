//! Wire types for the Macro Deck 3 plugin protocol (family `macrodeck.plugin.v1`).
//!
//! Only the subset this crate uses. The authoritative shapes are the host's
//! `asyncapi.yaml` (envelopes and payloads) and `openapi.yaml` (the HTTP bootstrap); a copy
//! of both lives in `spec/`, and the drift tests (`wire/drift_tests.rs`) check these
//! types against them, as the host's own protocol project does for its C# contracts.
//!
//! Every message is an [`Envelope`] around a typed message: [`PluginMessage`] for what the
//! plugin sends, [`HostMessage`] for what it receives. serde maps the `type` string to a
//! variant and the `payload` to that variant's struct, so no code outside these types reads
//! message types or payload fields by name.

mod messages;

#[cfg(test)]
mod drift_tests;

pub use messages::*;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;

pub const SUBPROTOCOL: &str = "macrodeck.plugin.v1";
pub const MIN_VERSION: i32 = 1;
pub const MAX_VERSION: i32 = 3;

pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// The content hash an asset travels under (`AssetContentHash`): `sha256:` and the
/// lowercase hex digest. The receiving side recomputes it on commit and compares the text.
pub fn content_hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut out = String::from("sha256:");
    for b in Sha256::digest(bytes) {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// One serialized message on its way to the host, with what backpressure needs to know.
#[derive(Debug, Clone)]
pub struct Frame {
    pub text: String,
    /// Sent even while the host has paused the plugin.
    pub exempt: bool,
}

// ---------------------------------------------------------------------------
// Envelope
// ---------------------------------------------------------------------------

/// The protocol envelope (`ProtocolEnvelope`) around one message. `M` carries `type` and
/// `payload`: [`PluginMessage`] outbound, [`HostMessage`] inbound.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope<M> {
    #[serde(flatten)]
    pub message: M,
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
    pub error: Option<ProtocolError>,
}

impl Envelope<PluginMessage> {
    pub fn new(message: PluginMessage) -> Self {
        Self {
            message,
            id: new_id(),
            correlation_id: None,
            protocol_version: None,
            deadline_ms: None,
            idempotency_key: None,
            error: None,
        }
    }

    pub fn reply(message: PluginMessage, to: &str) -> Self {
        let mut e = Self::new(message);
        e.correlation_id = Some(to.to_string());
        e
    }

    pub fn error_reply(message: PluginMessage, to: Option<&str>, err: ProtocolError) -> Self {
        let mut e = Self::new(message);
        e.correlation_id = to.map(str::to_string);
        e.error = Some(err);
        e
    }

    // ---- what the plugin sends ------------------------------------------

    pub fn hello(session_id: &str, version: i32, resume: bool, instance_id: Option<&str>) -> Self {
        let mut e = Self::new(PluginMessage::SessionHello {
            payload: SessionHelloPayload {
                protocol_version: version,
                session_id: session_id.to_string(),
                resume_session_id: resume.then(|| session_id.to_string()),
                instance_id: instance_id.map(str::to_string),
            },
        });
        e.protocol_version = Some(version);
        e
    }

    pub fn ping() -> Self {
        Self::new(PluginMessage::SessionPing)
    }

    pub fn pong(to: &str) -> Self {
        Self::reply(PluginMessage::SessionPong, to)
    }

    pub fn goodbye(reason: &str) -> Self {
        Self::new(PluginMessage::SessionGoodbye {
            payload: ReasonPayload::new(reason),
        })
    }

    /// Ask the host to stop sending non-exempt types (its invocations) for now.
    pub fn flow_pause(reason: &str) -> Self {
        Self::new(PluginMessage::FlowPause {
            payload: BackpressurePayload::new(reason),
        })
    }

    pub fn flow_resume(reason: &str) -> Self {
        Self::new(PluginMessage::FlowResume {
            payload: BackpressurePayload::new(reason),
        })
    }

    /// A complete declaration (it replaces what the session knows; not a delta).
    pub fn declare(capabilities: &[DeclaredCapability]) -> Self {
        Self::new(PluginMessage::CapabilityDeclare {
            payload: CapabilityDeclarePayload {
                capabilities: capabilities.to_vec(),
            },
        })
    }

    /// The answer to a `capability.invoke`: its data, or the error on the envelope.
    pub fn capability_result(
        to: &str,
        protocol_version: Option<i32>,
        outcome: Result<Value, ProtocolError>,
    ) -> Self {
        match outcome {
            Ok(data) => {
                let mut e = Self::reply(
                    PluginMessage::CapabilityResult {
                        payload: Some(DataPayload { data }),
                    },
                    to,
                );
                e.protocol_version = protocol_version;
                e
            }
            Err(err) => Self::error_reply(
                PluginMessage::CapabilityResult { payload: None },
                Some(to),
                err,
            ),
        }
    }

    /// The answer to one `host.asset.*` step.
    pub fn host_asset_ack(to: &str, asset_id: &str, index: Option<u64>, accepted: bool) -> Self {
        Self::reply(
            PluginMessage::HostAssetAck {
                payload: HostAssetAckPayload {
                    asset_id: asset_id.to_string(),
                    index,
                    accepted,
                },
            },
            to,
        )
    }

    pub fn unknown_type(to: &str) -> Self {
        Self::error_reply(
            PluginMessage::ProtocolError,
            Some(to),
            ProtocolError::new(
                codes::UNKNOWN_MESSAGE_TYPE,
                "The message type is not recognised.",
            ),
        )
    }

    pub fn malformed(detail: &str) -> Self {
        Self::error_reply(
            PluginMessage::ProtocolError,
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
            exempt: self.message.exempt_while_paused(),
        }
    }
}

// ---------------------------------------------------------------------------
// Errors and protocol constants
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// The protocol's error codes this crate sends or reacts to (`x-macrodeck-error-codes`).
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
    pub const PLUGIN_ICON_NOT_FOUND: &str = "PLUGIN_ICON_NOT_FOUND";
    pub const ICON_NOT_FOUND: &str = "ICON_NOT_FOUND";
    pub const RATE_LIMITED: &str = "RATE_LIMITED";

    #[cfg(test)]
    pub(crate) const ALL: &[&str] = &[
        UNKNOWN_MESSAGE_TYPE,
        MALFORMED_ENVELOPE,
        INVALID_PAYLOAD,
        SESSION_NOT_RESUMABLE,
        CAPABILITY_UNSUPPORTED,
        CAPABILITY_UNAVAILABLE,
        TIMEOUT,
        CANCELLED,
        INTERNAL_ERROR,
        ASSET_TOO_LARGE,
        PAYLOAD_TOO_LARGE,
        DUPLICATE_IDEMPOTENCY_KEY,
        PLUGIN_ICON_NOT_FOUND,
        ICON_NOT_FOUND,
        RATE_LIMITED,
    ];
}

/// WebSocket close codes the protocol reserves (`x-macrodeck-close-codes`), and what a
/// plugin does on each.
pub mod close {
    pub const QUEUE_OVERFLOW: u16 = 1013; // reconnect
    pub const SESSION_REPLACED: u16 = 4000; // stop
    pub const VERSION_UNSUPPORTED: u16 = 4001; // stop
    pub const SESSION_EXPIRED: u16 = 4002; // new session
    pub const AUTH_FAILED: u16 = 4003; // new session (bounded)
    pub const SUPERVISOR_STOP: u16 = 4004; // stop, nothing failed
    pub const CAPABILITIES_REJECTED: u16 = 4005; // stop, terminal
}

// ---------------------------------------------------------------------------
// HTTP bootstrap (openapi.yaml)
// ---------------------------------------------------------------------------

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

/// `PluginSessionRequest`.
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
    pub sdk: Option<SdkUsage>,
}

/// `PluginSdkUsage`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SdkUsage {
    pub sdk_version: String,
    pub deprecated_apis: Vec<String>,
}

/// `PluginSessionResponse`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionResponse {
    pub session_id: String,
    pub session_token: String,
    pub negotiated_version: i32,
    #[serde(default)]
    pub capabilities: Vec<CapabilityNegotiationResult>,
    #[serde(default, deserialize_with = "or_default")]
    pub limits: LimitsDescriptor,
    #[serde(default, deserialize_with = "or_default")]
    pub timeouts: TimeoutsDescriptor,
}

/// `PluginProtocolDescriptor` (`GET /api/plugins/protocol`), the part a self-registering
/// plugin reads before it holds a credential.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ProtocolDescriptor {
    /// Absent: the host does not support interactive pairing.
    pub pairing: Option<PairingDescriptor>,
}

/// `PluginPairingDescriptor`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PairingDescriptor {
    pub supported: bool,
    pub request_lifetime_seconds: u64,
    pub poll_interval_seconds: u64,
    /// Whether a request would be accepted right now. Absent means not reported, not off.
    pub developer_mode_enabled: Option<bool>,
}

/// `PluginPairingRequest`: the PKCE challenge the user approves in the desktop app.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingRequest {
    pub plugin_id: String,
    pub display_name: String,
    pub code_challenge: String,
    pub code_challenge_method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<PairingClientInfo>,
}

/// `PluginPairingClientInfo`: self-reported, shown in the prompt as unverified.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingClientInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub executable_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sdk_version: Option<String>,
}

/// `PluginPairingResponse`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PairingResponse {
    pub request_id: String,
    pub poll_interval_seconds: u64,
}

/// `PluginPairingStatusResponse`.
#[derive(Debug, Clone, Deserialize)]
pub struct PairingStatusResponse {
    pub status: PairingStatus,
}

/// `PluginPairingStatuses`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PairingStatus {
    Pending,
    Approved,
    Rejected,
    Expired,
    #[serde(other)]
    Unknown,
}

/// `PluginPairingRedemptionRequest`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingRedemptionRequest {
    pub code_verifier: String,
}

/// `PluginRegistrationRequest`: headless enrolment with a Developer token.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistrationRequest {
    pub plugin_id: String,
    pub display_name: String,
}

/// `PluginRegistrationResponse`, of enrolment and of a pairing redemption. The secret is
/// shown exactly once.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistrationResponse {
    pub plugin_secret: String,
}

/// `PluginProtocolLimitsDescriptor`, the fields this crate uses. All optional: a host may
/// leave one out, and a missing or zero value keeps the documented default.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LimitsDescriptor {
    pub max_message_bytes: Option<u64>,
    pub max_asset_bytes: Option<u64>,
    pub max_asset_chunk_bytes: Option<u64>,
    pub queue_high_watermark: Option<u64>,
    pub queue_low_watermark: Option<u64>,
    pub max_idempotency_key_length: Option<u64>,
    pub max_error_message_length: Option<u64>,
}

/// `PluginProtocolTimeoutsDescriptor`: .NET TimeSpans in their "c" format.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TimeoutsDescriptor {
    pub handshake: Option<String>,
    pub default_request: Option<String>,
    pub capability_invoke: Option<String>,
    pub asset_upload: Option<String>,
    pub keep_alive_interval: Option<String>,
    pub keep_alive_timeout: Option<String>,
    pub session_resume_window: Option<String>,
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
    /// The session response's limits and timeouts over the defaults. A missing, zero or
    /// unreadable value keeps its default.
    pub fn from_response(limits: &LimitsDescriptor, timeouts: &TimeoutsDescriptor) -> Self {
        let d = Self::default();
        let size =
            |v: Option<u64>, default: usize| v.filter(|&n| n > 0).map_or(default, |n| n as usize);
        let any_time = |v: &Option<String>| v.as_deref().and_then(parse_timespan);
        let time = |v: &Option<String>, default: Duration| {
            any_time(v).filter(|t| !t.is_zero()).unwrap_or(default)
        };
        let high = size(limits.queue_high_watermark, d.queue_high_watermark);
        Self {
            max_message_bytes: size(limits.max_message_bytes, d.max_message_bytes),
            max_asset_bytes: size(limits.max_asset_bytes, d.max_asset_bytes),
            max_asset_chunk_bytes: size(limits.max_asset_chunk_bytes, d.max_asset_chunk_bytes),
            queue_high_watermark: high,
            queue_low_watermark: size(limits.queue_low_watermark, d.queue_low_watermark).min(high),
            max_idempotency_key_length: size(
                limits.max_idempotency_key_length,
                d.max_idempotency_key_length,
            ),
            max_error_message_length: size(
                limits.max_error_message_length,
                d.max_error_message_length,
            ),
            handshake: time(&timeouts.handshake, d.handshake),
            default_request: time(&timeouts.default_request, d.default_request),
            capability_invoke: time(&timeouts.capability_invoke, d.capability_invoke),
            asset_upload: time(&timeouts.asset_upload, d.asset_upload),
            keep_alive_interval: time(&timeouts.keep_alive_interval, d.keep_alive_interval),
            keep_alive_timeout: time(&timeouts.keep_alive_timeout, d.keep_alive_timeout),
            // Zero is meaningful here: the host does not resume, so every drop starts over.
            session_resume_window: any_time(&timeouts.session_resume_window)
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

// ---------------------------------------------------------------------------
// serde helpers for payloads
// ---------------------------------------------------------------------------

/// A field that may be absent, `null` or a value: the first two read as the default.
/// Use with `#[serde(default, deserialize_with = "or_default")]`.
pub(crate) fn or_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// A field whose shape errors belong to the message rather than to the envelope: an
/// unreadable value becomes an `INVALID_PAYLOAD` error the handler answers with, instead
/// of failing the whole envelope.
pub(crate) fn checked<'de, D, T>(d: D) -> Result<Result<T, ProtocolError>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let v = Value::deserialize(d)?;
    if v.is_null() {
        return Ok(missing_payload());
    }
    Ok(serde_json::from_value(v)
        .map_err(|e| ProtocolError::new(codes::INVALID_PAYLOAD, &e.to_string())))
}

/// The default of a [`checked`] field the message left out.
pub(crate) fn missing_payload<T>() -> Result<T, ProtocolError> {
    Err(ProtocolError::new(
        codes::INVALID_PAYLOAD,
        "missing payload",
    ))
}

/// Serialize a result DTO into the `data` of a capability result.
pub(crate) fn to_data<T: Serialize>(dto: &T) -> Value {
    serde_json::to_value(dto).expect("wire DTOs serialize")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn limits(l: Value, t: Value) -> Limits {
        Limits::from_response(
            &serde_json::from_value(l).unwrap(),
            &serde_json::from_value(t).unwrap(),
        )
    }

    #[test]
    fn limits_from_the_session_response() {
        let l = limits(
            json!({"maxAssetBytes": 1024, "queueHighWatermark": 10, "queueLowWatermark": 50, "maxMessageBytes": 0}),
            json!({"keepAliveInterval": "00:00:05", "assetUpload": "nope",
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
        assert_eq!(limits(json!({}), json!({})), Limits::default());

        // A response without limits or timeouts reads as all defaults.
        let r: SessionResponse = serde_json::from_value(json!({
            "sessionId": "s", "sessionToken": "t", "negotiatedVersion": 3, "limits": null,
        }))
        .unwrap();
        assert_eq!(
            Limits::from_response(&r.limits, &r.timeouts),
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
}
