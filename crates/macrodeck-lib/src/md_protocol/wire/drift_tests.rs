//! Drift tests: the wire types against the host's specs in `spec/` (see its README).
//!
//! What the plugin sends is serialized and checked against the schema of its message:
//! every key must be one the schema defines, every required key present. What the plugin
//! receives is checked the other way: a payload generated from the schema must parse, and
//! every field the plugin reads must be one the schema defines. The protocol constants
//! (message types, directions, backpressure exemptions, error and close codes, versions,
//! host operations) must match the spec's `x-macrodeck-*` lists.
//!
//! Capability payloads (`actions`, `variables`) are not in the specs, which leave
//! `arguments` and `data` open; their DTOs follow the protocol's C# contracts and are
//! covered by unit tests and the conformance suite instead.

use serde::de::{self, DeserializeOwned, Visitor};
use serde::{Deserializer, Serialize, forward_to_deserialize_any};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::LazyLock;

use super::*;
use crate::capability::variables::client::VariablesRefreshArguments;
use crate::md_protocol::notifications::NotificationArguments;
use crate::md_protocol::{asset_kinds, host_ops, received_asset_kinds};

static ASYNCAPI: LazyLock<Value> = LazyLock::new(|| load("asyncapi.yaml"));
static OPENAPI: LazyLock<Value> = LazyLock::new(|| load("openapi.yaml"));

fn load(name: &str) -> Value {
    let path = format!("{}/spec/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_saphyr::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn schema<'a>(doc: &'a Value, name: &str) -> &'a Value {
    let s = &doc["components"]["schemas"][name];
    assert!(s.is_object(), "the spec has no schema {name}");
    s
}

/// A schema, following a `$ref` to the components.
fn resolve<'a>(doc: &'a Value, s: &'a Value) -> &'a Value {
    match s.get("$ref").and_then(Value::as_str) {
        Some(r) => schema(doc, r.rsplit('/').next().unwrap()),
        None => s,
    }
}

fn names(v: &Value) -> BTreeSet<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| n.as_str().map(str::to_string))
        .collect()
}

/// One message of the spec: its type, direction and payload schema, if it has one.
struct SpecMessage {
    ty: String,
    direction: String,
    payload: Option<Value>,
}

fn spec_messages() -> Vec<SpecMessage> {
    let messages = ASYNCAPI["components"]["messages"].as_object().unwrap();
    messages
        .values()
        .map(|m| SpecMessage {
            ty: m["x-macrodeck-message-type"].as_str().unwrap().to_string(),
            direction: m["x-macrodeck-direction"].as_str().unwrap().to_string(),
            payload: m.get("payload").map(|p| resolve(&ASYNCAPI, p).clone()),
        })
        .collect()
}

fn spec_message(ty: &str) -> SpecMessage {
    spec_messages()
        .into_iter()
        .find(|m| m.ty == ty)
        .unwrap_or_else(|| panic!("the spec has no message type {ty}"))
}

/// Check a value the plugin sends against `schema`, recursively: no key the schema does
/// not define, no required key missing. Free-form properties (no `type`, no `$ref`) are
/// not looked into.
fn check(doc: &Value, value: &Value, schema: &Value, path: &str, errors: &mut Vec<String>) {
    let schema = resolve(doc, schema);
    match value {
        Value::Object(map) if schema.get("properties").is_some() => {
            let props = schema["properties"].as_object().unwrap();
            for (key, v) in map {
                match props.get(key) {
                    None => errors.push(format!("{path}.{key}: not in the spec")),
                    Some(p) => check(doc, v, p, &format!("{path}.{key}"), errors),
                }
            }
            for key in names(&schema["required"]) {
                if !map.contains_key(&key) {
                    errors.push(format!("{path}.{key}: required, not sent"));
                }
            }
        }
        Value::Array(items) => {
            if let Some(item) = schema.get("items") {
                for (i, v) in items.iter().enumerate() {
                    check(doc, v, item, &format!("{path}[{i}]"), errors);
                }
            }
        }
        _ => {}
    }
}

/// A value of `schema` with every property set, as a host would send it.
fn sample(doc: &Value, schema: &Value) -> Value {
    let schema = resolve(doc, schema);
    if let Some(first) = schema["enum"].as_array().and_then(|e| e.first()) {
        return first.clone();
    }
    if let Some(c) = schema.get("const") {
        return c.clone();
    }
    match schema["type"].as_str() {
        Some("object") | None if schema.get("properties").is_some() => Value::Object(
            schema["properties"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, p)| (k.clone(), sample(doc, p)))
                .collect(),
        ),
        Some("object") => json!({}),
        Some("array") => json!([sample(doc, &schema["items"])]),
        Some("string") if schema["format"] == "date-time" => json!("2026-01-01T00:00:00Z"),
        Some("string") => json!("x"),
        Some("integer") => json!(1),
        Some("number") => json!(1.5),
        Some("boolean") => json!(true),
        _ => json!({}),
    }
}

/// The (serialized) field names of a struct that derives `Deserialize`.
fn field_names<T: DeserializeOwned>() -> BTreeSet<String> {
    struct Fields<'a>(&'a mut Vec<&'static str>);

    impl<'de> Deserializer<'de> for Fields<'_> {
        type Error = de::value::Error;

        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
            Err(de::Error::custom("not a struct"))
        }

        fn deserialize_struct<V: Visitor<'de>>(
            self,
            _name: &'static str,
            fields: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Self::Error> {
            self.0.extend(fields);
            Err(de::Error::custom("fields read"))
        }

        forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes
            byte_buf option unit unit_struct newtype_struct seq tuple tuple_struct map enum
            identifier ignored_any
        }
    }

    let mut fields = Vec::new();
    let _ = T::deserialize(Fields(&mut fields));
    assert!(
        !fields.is_empty(),
        "{} is not a struct",
        std::any::type_name::<T>()
    );
    fields.into_iter().map(str::to_string).collect()
}

/// Every field `T` reads is one the schema defines.
fn reads_only_spec_fields<T: DeserializeOwned>(doc: &Value, schema_name: &str) {
    let props: BTreeSet<String> = schema(doc, schema_name)["properties"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let extra: Vec<_> = field_names::<T>().difference(&props).cloned().collect();
    assert!(
        extra.is_empty(),
        "{} reads {extra:?}, which {schema_name} does not define",
        std::any::type_name::<T>()
    );
}

fn errors_of<T: Serialize>(doc: &Value, value: &T, schema_name: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let v = serde_json::to_value(value).unwrap();
    check(doc, &v, schema(doc, schema_name), schema_name, &mut errors);
    errors
}

// ---------------------------------------------------------------------------
// Plugin → host
// ---------------------------------------------------------------------------

/// One of every message the plugin sends, every optional field set.
fn plugin_messages() -> Vec<PluginMessage> {
    let messages = vec![
        PluginMessage::SessionHello {
            payload: SessionHelloPayload {
                protocol_version: 3,
                session_id: "s".into(),
                resume_session_id: Some("s".into()),
                instance_id: Some("i".into()),
            },
        },
        PluginMessage::SessionPing,
        PluginMessage::SessionPong,
        PluginMessage::SessionGoodbye {
            payload: ReasonPayload::new("bye"),
        },
        PluginMessage::FlowPause {
            payload: BackpressurePayload {
                reason: "full".into(),
                resume_after_ms: Some(10),
            },
        },
        PluginMessage::FlowResume {
            payload: BackpressurePayload::new("ok"),
        },
        PluginMessage::CapabilityDeclare {
            payload: CapabilityDeclarePayload {
                capabilities: vec![DeclaredCapability {
                    kind: "actions".into(),
                    local_id: "a".into(),
                    version_range: VersionRange {
                        minimum: 1,
                        maximum: 1,
                    },
                    display_name: Some("A".into()),
                }],
            },
        },
        PluginMessage::CapabilityResult {
            payload: Some(DataPayload { data: json!({}) }),
        },
        PluginMessage::HostInvoke {
            payload: HostInvokePayload {
                api: "notifications".into(),
                operation: "notify".into(),
                arguments: Some(json!({})),
            },
        },
        PluginMessage::HostCancel {
            payload: ReasonPayload::new("timeout"),
        },
        PluginMessage::LogPublish {
            payload: LogPublishPayload {
                events: vec![LogEventDto {
                    timestamp: "2026-01-01T00:00:00.000Z".into(),
                    level: LogLevel::Information,
                    message_template: "m".into(),
                    rendered_message: "m".into(),
                    source_context: "t".into(),
                    properties: [("k".to_string(), "v".to_string())].into(),
                }],
                dropped: Some(1),
            },
        },
        PluginMessage::StateUpdate {
            payload: StateUpdatePayload {
                kind: "actions".into(),
                local_id: Some("a".into()),
            },
        },
        PluginMessage::EventPublish {
            payload: EventPublishPayload {
                event_id: "e".into(),
                parameters: Some(json!({ "k": 1 })),
            },
        },
        PluginMessage::AssetBegin {
            payload: AssetBeginPayload {
                asset_id: "a".into(),
                kind: "action-icon".into(),
                mime_type: "image/png".into(),
                total_bytes: 1,
                content_hash: "h".into(),
            },
        },
        PluginMessage::AssetChunk {
            payload: AssetChunkPayload {
                asset_id: "a".into(),
                index: 0,
                data: "AA==".into(),
            },
        },
        PluginMessage::AssetCommit {
            payload: AssetCommitPayload {
                asset_id: "a".into(),
            },
        },
        PluginMessage::HostAssetAck {
            payload: HostAssetAckPayload {
                asset_id: "a".into(),
                index: Some(0),
                accepted: true,
            },
        },
        PluginMessage::ProtocolError,
    ];
    // Adding a variant fails to compile here until it is in the list above too.
    for m in &messages {
        match m {
            PluginMessage::SessionHello { .. }
            | PluginMessage::SessionPing
            | PluginMessage::SessionPong
            | PluginMessage::SessionGoodbye { .. }
            | PluginMessage::FlowPause { .. }
            | PluginMessage::FlowResume { .. }
            | PluginMessage::CapabilityDeclare { .. }
            | PluginMessage::CapabilityResult { .. }
            | PluginMessage::HostInvoke { .. }
            | PluginMessage::HostCancel { .. }
            | PluginMessage::LogPublish { .. }
            | PluginMessage::EventPublish { .. }
            | PluginMessage::StateUpdate { .. }
            | PluginMessage::AssetBegin { .. }
            | PluginMessage::AssetChunk { .. }
            | PluginMessage::AssetCommit { .. }
            | PluginMessage::HostAssetAck { .. }
            | PluginMessage::ProtocolError => {}
        }
    }
    messages
}

#[test]
fn what_the_plugin_sends_matches_the_spec() {
    let exempt = names(&ASYNCAPI["x-macrodeck-backpressure-exempt-types"]);
    let mut errors = Vec::new();
    for message in plugin_messages() {
        let exempt_here = message.exempt_while_paused();
        let mut env = Envelope::new(message);
        env.correlation_id = Some("c".into());
        let v = serde_json::to_value(&env).unwrap();
        let ty = v["type"].as_str().unwrap().to_string();

        let spec = spec_message(&ty);
        if !matches!(spec.direction.as_str(), "pluginToHost" | "bidirectional") {
            errors.push(format!("{ty}: the spec has it {}", spec.direction));
        }
        if exempt_here != exempt.contains(&ty) {
            errors.push(format!(
                "{ty}: exempt from flow.pause here: {exempt_here}, in the spec: {}",
                !exempt_here
            ));
        }
        let mut envelope = v.clone();
        envelope["payload"] = json!({});
        check(
            &ASYNCAPI,
            &envelope,
            schema(&ASYNCAPI, "ProtocolEnvelope"),
            &ty,
            &mut errors,
        );
        match (v.get("payload"), &spec.payload) {
            (Some(payload), Some(s)) => check(&ASYNCAPI, payload, s, &ty, &mut errors),
            (Some(_), None) => errors.push(format!("{ty}: sends a payload the spec has not")),
            (None, Some(s)) if !names(&s["required"]).is_empty() => {
                errors.push(format!("{ty}: the spec requires a payload"))
            }
            _ => {}
        }
    }

    let error = ProtocolError::new(codes::TIMEOUT, "m");
    errors.extend(errors_of(&ASYNCAPI, &error, "ProtocolError"));
    assert!(
        errors.is_empty(),
        "drift from asyncapi.yaml:\n{}",
        errors.join("\n")
    );
}

#[test]
fn host_api_calls_match_the_spec() {
    let catalogue = &ASYNCAPI["x-macrodeck-host-operations"];
    assert!(
        catalogue
            .get(crate::md_protocol::host_apis::CONFIG)
            .is_some(),
        "config is not a host API of the spec"
    );
    for op in host_ops::ALL {
        assert!(
            names(&catalogue[op.api]).contains(op.operation),
            "{}/{} is not a host operation of the spec",
            op.api,
            op.operation
        );
    }

    let refresh = VariablesRefreshArguments {
        definition_ids: &["a"],
    };
    let notification = NotificationArguments {
        title: "t".into(),
        message: "m".into(),
    };
    let mut errors = errors_of(&ASYNCAPI, &refresh, "VariablesRefreshArguments");
    errors.extend(errors_of(
        &ASYNCAPI,
        &notification,
        "DesktopNotificationShowArguments",
    ));
    assert!(
        errors.is_empty(),
        "drift from asyncapi.yaml:\n{}",
        errors.join("\n")
    );
}

// ---------------------------------------------------------------------------
// Host → plugin
// ---------------------------------------------------------------------------

/// Host messages this crate does not handle; they are answered `UNKNOWN_MESSAGE_TYPE`.
const NOT_HANDLED: &[&str] = &[];

#[test]
fn what_the_host_sends_parses() {
    for m in spec_messages() {
        if !matches!(m.direction.as_str(), "hostToPlugin" | "bidirectional") {
            continue;
        }
        let mut env = json!({ "type": m.ty, "id": "x", "correlationId": "c" });
        if let Some(s) = &m.payload {
            env["payload"] = sample(&ASYNCAPI, s);
        }
        if m.ty == "protocol.error" {
            env["error"] = sample(&ASYNCAPI, schema(&ASYNCAPI, "ProtocolError"));
        }
        let parsed: Envelope<HostMessage> = serde_json::from_value(env.clone())
            .unwrap_or_else(|e| panic!("{}: {e}\n{env:#}", m.ty));

        let handled = !matches!(parsed.message, HostMessage::Unknown);
        let expected = !NOT_HANDLED.contains(&m.ty.as_str());
        assert_eq!(
            handled, expected,
            "{}: handled here: {handled}; add it to HostMessage or NOT_HANDLED",
            m.ty
        );
        if let HostMessage::CapabilityInvoke { payload } = parsed.message {
            payload.unwrap_or_else(|e| panic!("capability.invoke: {e}"));
        }
    }
}

#[test]
fn what_the_plugin_reads_is_in_the_spec() {
    let a = &*ASYNCAPI;
    reads_only_spec_fields::<SessionWelcomePayload>(a, "SessionWelcomePayload");
    reads_only_spec_fields::<BackpressurePayload>(a, "BackpressurePayload");
    reads_only_spec_fields::<CapabilityDeclareAckPayload>(a, "CapabilityDeclareAckPayload");
    reads_only_spec_fields::<CapabilityNegotiationResult>(a, "CapabilityNegotiationResult");
    reads_only_spec_fields::<CapabilityInvoke>(a, "CapabilityInvokePayload");
    reads_only_spec_fields::<DataPayload>(a, "HostResultPayload");
    reads_only_spec_fields::<HostStatePayload>(a, "HostStatePayload");
    reads_only_spec_fields::<AssetAckPayload>(a, "AssetAckPayload");
    reads_only_spec_fields::<HostAssetBeginPayload>(a, "HostAssetBeginPayload");
    reads_only_spec_fields::<HostAssetChunkPayload>(a, "HostAssetChunkPayload");
    reads_only_spec_fields::<HostAssetCommitPayload>(a, "HostAssetCommitPayload");
    reads_only_spec_fields::<ProtocolError>(a, "ProtocolError");

    let envelope: BTreeSet<String> = schema(a, "ProtocolEnvelope")["properties"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let ours = [
        "id",
        "correlationId",
        "protocolVersion",
        "deadlineMs",
        "idempotencyKey",
        "error",
    ];
    for key in ours {
        assert!(envelope.contains(key), "ProtocolEnvelope has no {key}");
    }
}

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

#[test]
fn constants_match_the_spec() {
    let versions = &ASYNCAPI["x-macrodeck-protocol-versions"];
    assert_eq!(versions["minimum"], MIN_VERSION, "lowest protocol version");
    assert_eq!(versions["current"], MAX_VERSION, "current protocol version");

    let spec_codes = names(&ASYNCAPI["x-macrodeck-error-codes"]);
    for code in codes::ALL {
        assert!(
            spec_codes.contains(*code),
            "{code} is not an error code of the spec"
        );
    }

    let close_codes = &ASYNCAPI["x-macrodeck-close-codes"];
    for (name, ours) in [
        ("queueOverflow", close::QUEUE_OVERFLOW),
        ("sessionReplaced", close::SESSION_REPLACED),
        ("protocolVersionUnsupported", close::VERSION_UNSUPPORTED),
        ("sessionExpired", close::SESSION_EXPIRED),
        ("authenticationFailed", close::AUTH_FAILED),
        ("supervisorShutdown", close::SUPERVISOR_STOP),
        ("registrationRejected", close::CAPABILITIES_REJECTED),
    ] {
        assert_eq!(close_codes[name], ours, "close code {name}");
    }

    let spec_assets = names(&ASYNCAPI["x-macrodeck-asset-kinds"]);
    for kind in asset_kinds::ALL.iter().chain(received_asset_kinds::ALL) {
        assert!(
            spec_assets.contains(*kind),
            "{kind} is not an asset kind of the spec"
        );
    }

    let channels = serde_json::to_string(&ASYNCAPI["channels"]).unwrap();
    assert!(channels.contains(SUBPROTOCOL), "subprotocol {SUBPROTOCOL}");
}

// ---------------------------------------------------------------------------
// HTTP bootstrap (openapi.yaml)
// ---------------------------------------------------------------------------

#[test]
fn the_session_exchange_matches_openapi() {
    let o = &*OPENAPI;
    let request = SessionRequest {
        requested_version: VersionRange {
            minimum: MIN_VERSION,
            maximum: MAX_VERSION,
        },
        capabilities: vec![DeclaredCapability {
            kind: "actions".into(),
            local_id: "a".into(),
            version_range: VersionRange {
                minimum: 1,
                maximum: 1,
            },
            display_name: Some("A".into()),
        }],
        declared_name: Some("n".into()),
        declared_version: Some("1.0.0".into()),
        sdk: Some(SdkUsage {
            sdk_version: "3.0.0".into(),
            deprecated_apis: vec![],
        }),
    };
    let errors = errors_of(o, &request, "PluginSessionRequest");
    assert!(
        errors.is_empty(),
        "drift from openapi.yaml:\n{}",
        errors.join("\n")
    );

    reads_only_spec_fields::<SessionResponse>(o, "PluginSessionResponse");
    reads_only_spec_fields::<LimitsDescriptor>(o, "PluginProtocolLimitsDescriptor");
    reads_only_spec_fields::<TimeoutsDescriptor>(o, "PluginProtocolTimeoutsDescriptor");

    // Enrolment: what a self-registering plugin sends and reads before it has a session.
    let pairing = PairingRequest {
        plugin_id: "com.example.a".into(),
        display_name: "A".into(),
        code_challenge: "c".into(),
        code_challenge_method: "S256".into(),
        client: Some(PairingClientInfo {
            executable_path: Some("a.exe".into()),
            process_id: Some(1),
            sdk_version: Some("1".into()),
        }),
    };
    let redemption = PairingRedemptionRequest {
        code_verifier: "v".into(),
    };
    let registration = RegistrationRequest {
        plugin_id: "com.example.a".into(),
        display_name: "A".into(),
    };
    let mut errors = errors_of(o, &pairing, "PluginPairingRequest");
    errors.extend(errors_of(o, &redemption, "PluginPairingRedemptionRequest"));
    errors.extend(errors_of(o, &registration, "PluginRegistrationRequest"));
    assert!(
        errors.is_empty(),
        "drift from openapi.yaml:\n{}",
        errors.join("\n")
    );
    reads_only_spec_fields::<ProtocolDescriptor>(o, "PluginProtocolDescriptor");
    reads_only_spec_fields::<PairingDescriptor>(o, "PluginPairingDescriptor");
    reads_only_spec_fields::<PairingResponse>(o, "PluginPairingResponse");
    reads_only_spec_fields::<PairingStatusResponse>(o, "PluginPairingStatusResponse");
    reads_only_spec_fields::<RegistrationResponse>(o, "PluginRegistrationResponse");
    for name in [
        "PluginProtocolDescriptor",
        "PluginPairingResponse",
        "PluginRegistrationResponse",
    ] {
        let value = sample(o, schema(o, name));
        match name {
            "PluginProtocolDescriptor" => {
                let d: ProtocolDescriptor = serde_json::from_value(value).unwrap();
                assert!(d.pairing.is_some());
            }
            "PluginPairingResponse" => {
                drop(serde_json::from_value::<PairingResponse>(value).unwrap())
            }
            _ => drop(serde_json::from_value::<RegistrationResponse>(value).unwrap()),
        }
    }
    let statuses = names(&schema(o, "PluginPairingStatusResponse")["properties"]["status"]["enum"]);
    for status in &statuses {
        let read: PairingStatus = serde_json::from_value(json!(status)).unwrap();
        assert_ne!(
            read,
            PairingStatus::Unknown,
            "{status} is not a status this crate knows"
        );
    }
    assert_eq!(statuses.len(), 4);

    let response = sample(o, schema(o, "PluginSessionResponse"));
    let parsed: SessionResponse = serde_json::from_value(response.clone())
        .unwrap_or_else(|e| panic!("PluginSessionResponse: {e}\n{response:#}"));
    assert_eq!(parsed.limits.max_message_bytes, Some(1));
}
