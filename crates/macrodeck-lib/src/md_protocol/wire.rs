//! Wire types for the Macro Deck 3 plugin protocol (family `macrodeck.plugin.v1`).
//! Only the subset this crate uses; the authoritative shapes are the host's
//! asyncapi.yaml / openapi.yaml.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

pub const SUBPROTOCOL: &str = "macrodeck.plugin.v1";
pub const MIN_VERSION: i32 = 1;
pub const MAX_VERSION: i32 = 3;

pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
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

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("envelope serializes")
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
