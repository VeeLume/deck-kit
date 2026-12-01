//! A scripted stand-in for the Macro Deck supervisor + host, to exercise the spike end to end.
//! Usage: mock-host <path-to-plugin-exe>

use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const PLUGIN_ID: &str = "com.example.hello-rust";
const SECRET: &str = "launch-token-123";
const SESSION_ID: &str = "01a09528-bb8e-7eb4-a4f0-0aa018202b2b";
const TOKEN: &str = "session-token-abc";

#[derive(Clone)]
struct Shared {
    sockets: mpsc::UnboundedSender<WebSocket>,
    session_requests: Arc<Mutex<Vec<Value>>>,
}

struct Report {
    pass: usize,
    fail: usize,
}
impl Report {
    fn check(&mut self, name: &str, ok: bool, detail: impl std::fmt::Display) {
        if ok {
            self.pass += 1;
            println!("[PASS] {name}");
        } else {
            self.fail += 1;
            println!("[FAIL] {name}: {detail}");
        }
    }
}

/// `log.publish` batches the plugin sent; `recv` sets them aside so checks see the rest.
static LOGS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
/// `event.publish` frames, set aside like the logs: fire-and-forget, in no fixed order.
static EVENTS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
/// The plugin icon's `asset.*` frames. The plugin sends them on each connect, from a
/// thread of its own, so `recv` acknowledges them wherever they fall.
static ICON_UPLOADS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
/// The `config` host API: the stored entry (after the setup check saves one) and every
/// call the plugin made, answered from `recv` wherever they fall.
static CONFIG_ENTRY: Mutex<Option<Value>> = Mutex::new(None);
static CONFIG_CALLS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
/// The `layouts` and `devices` host APIs: every call the plugin made. It registers its
/// layout and device on each connect, from a thread of its own, so `recv` answers them
/// wherever they fall.
static DEVICE_CALLS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
/// The `widget-types` host API: the plugin registers its widget types on each connect,
/// from a thread of its own, so `recv` answers them wherever they fall.
static WIDGET_TYPE_CALLS: Mutex<Vec<Value>> = Mutex::new(Vec::new());

/// What the host answers a `layouts` or `devices` call with.
fn device_api_answer(api: &str, operation: &str, args: &Value) -> Value {
    use base64::{Engine, engine::general_purpose::STANDARD};
    match (api, operation) {
        ("layouts", "register") => json!({
            "layoutId": format!("{PLUGIN_ID}::{}", args["layout"]["id"].as_str().unwrap_or_default()),
            "providerId": PLUGIN_ID,
        }),
        ("devices", "register") => json!({
            "deviceId": "0195f0aa-0000-7000-8000-00000000d001",
            "providerDeviceId": args["device"]["id"],
        }),
        ("devices", "interaction") => json!({"accepted": true, "unsupported": false}),
        // Every key has a picture: two bytes that name the cell.
        ("devices", "key-image") => {
            let (row, column) = (
                args["row"].as_u64().unwrap_or(0),
                args["column"].as_u64().unwrap_or(0),
            );
            json!({"row": row, "column": column, "revision": 1, "contentType": "image/jpeg",
                   "content": STANDARD.encode([row as u8, column as u8])})
        }
        _ => Value::Null,
    }
}

fn id() -> String {
    uuid::Uuid::now_v7().to_string()
}

async fn sessions(
    State(s): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let ok = headers
        .get("X-MacroDeck-Plugin-Id")
        .and_then(|v| v.to_str().ok())
        == Some(PLUGIN_ID)
        && headers
            .get("X-MacroDeck-Plugin-Secret")
            .and_then(|v| v.to_str().ok())
            == Some(SECRET);
    if !ok {
        return (StatusCode::UNAUTHORIZED, Json(json!({"code":"UNAUTHENTICATED","message":"Authentication failed.","retryable":false}))).into_response();
    }
    s.session_requests.lock().unwrap().push(body.clone());
    let caps: Vec<Value> = body["capabilities"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|c| json!({"kind": c["kind"], "accepted": true, "negotiatedVersion": c["versionRange"]["maximum"]}))
        .collect();
    let max = body["requestedVersion"]["maximum"]
        .as_i64()
        .unwrap_or(1)
        .min(3);
    (
        StatusCode::CREATED,
        Json(json!({
            "sessionId": SESSION_ID, "sessionToken": TOKEN, "negotiatedVersion": max, "capabilities": caps,
            "limits": {"maxMessageBytes": 262144, "maxConcurrentInvocations": 32,
                       "queueHighWatermark": 3, "queueLowWatermark": 1},
            "timeouts": {"handshake": "00:00:10", "capabilityInvoke": "00:00:30",
                         "keepAliveInterval": "00:00:20", "keepAliveTimeout": "00:01:00",
                         "sessionResumeWindow": "00:01:00"}
        })),
    )
        .into_response()
}

async fn ws(State(s): State<Shared>, headers: HeaderMap, up: WebSocketUpgrade) -> Response {
    if headers.get("authorization").and_then(|v| v.to_str().ok())
        != Some(&format!("Bearer {TOKEN}"))
    {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let proto = headers
        .get("sec-websocket-protocol")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !proto.split(',').any(|p| p.trim() == "macrodeck.plugin.v1") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    up.protocols(["macrodeck.plugin.v1"])
        .on_upgrade(move |sock| async move {
            let _ = s.sockets.send(sock);
        })
}

/// Every envelope from the plugin within `within` (pings answered, not returned).
async fn collect(sock: &mut WebSocket, within: Duration) -> Vec<Value> {
    let deadline = Instant::now() + within;
    let mut all = vec![];
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match recv(sock, left).await {
            Some(v) => all.push(v),
            None => break,
        }
    }
    all
}

/// Next JSON envelope from the plugin, answering its pings on the way.
async fn recv(sock: &mut WebSocket, within: Duration) -> Option<Value> {
    let deadline = Instant::now() + within;
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        match tokio::time::timeout(left, sock.recv()).await {
            Ok(Some(Ok(Message::Text(t)))) => {
                let v: Value = serde_json::from_str(&t).ok()?;
                if v["type"] == "log.publish" {
                    LOGS.lock().unwrap().push(v);
                    continue;
                }
                if v["type"] == "event.publish" {
                    EVENTS.lock().unwrap().push(v);
                    continue;
                }
                let icon_frame = {
                    let uploads = ICON_UPLOADS.lock().unwrap();
                    (v["type"] == "asset.begin" && v["payload"]["kind"] == "icon")
                        || (matches!(v["type"].as_str(), Some("asset.chunk" | "asset.commit"))
                            && uploads
                                .iter()
                                .any(|b| b["payload"]["assetId"] == v["payload"]["assetId"]))
                };
                if v["type"] == "host.invoke" && v["payload"]["api"] == "config" {
                    let entry = CONFIG_ENTRY.lock().unwrap().clone();
                    let args = &v["payload"]["arguments"];
                    let data = match (v["payload"]["operation"].as_str(), &entry) {
                        (Some("entries"), None) => json!([]),
                        (Some("entries"), Some(e)) => json!([{"id": e["id"], "title": e["title"]}]),
                        (Some("get-string" | "get-secret"), Some(e))
                            if args["entryId"] == e["id"] =>
                        {
                            e["values"][args["key"].as_str().unwrap_or_default()].clone()
                        }
                        _ => Value::Null,
                    };
                    CONFIG_CALLS.lock().unwrap().push(v.clone());
                    let reply = json!({"type":"host.result","id":id(),"correlationId":v["id"],"payload":{"data":data}});
                    let _ = send(sock, reply).await;
                    continue;
                }
                let api = v["payload"]["api"].as_str().unwrap_or_default().to_string();
                if v["type"] == "host.invoke" && matches!(api.as_str(), "layouts" | "devices") {
                    let operation = v["payload"]["operation"].as_str().unwrap_or_default();
                    let data = device_api_answer(&api, operation, &v["payload"]["arguments"]);
                    DEVICE_CALLS.lock().unwrap().push(v.clone());
                    let reply = json!({"type":"host.result","id":id(),"correlationId":v["id"],"payload":{"data":data}});
                    let _ = send(sock, reply).await;
                    continue;
                }
                if v["type"] == "host.invoke" && api == "widget-types" {
                    let local = v["payload"]["arguments"]["widgetType"]["id"]
                        .as_str()
                        .unwrap_or_default();
                    let data = json!({"widgetTypeId": format!("{PLUGIN_ID}::{local}"), "providerId": PLUGIN_ID});
                    WIDGET_TYPE_CALLS.lock().unwrap().push(v.clone());
                    let reply = json!({"type":"host.result","id":id(),"correlationId":v["id"],"payload":{"data":data}});
                    let _ = send(sock, reply).await;
                    continue;
                }
                if icon_frame {
                    let ack = json!({"type":"asset.ack","id":id(),"correlationId":v["id"],
                        "payload":{"assetId":v["payload"]["assetId"],"accepted":true}});
                    ICON_UPLOADS.lock().unwrap().push(v);
                    let _ = send(sock, ack).await;
                    continue;
                }
                if v["type"] == "session.ping" {
                    let _ = send(
                        sock,
                        json!({"type":"session.pong","id":id(),"correlationId":v["id"]}),
                    )
                    .await;
                    continue;
                }
                return Some(v);
            }
            Ok(Some(Ok(_))) => continue,
            _ => return None,
        }
    }
}

async fn send(sock: &mut WebSocket, v: Value) -> anyhow::Result<()> {
    sock.send(Message::Text(v.to_string())).await?;
    Ok(())
}

fn invoke(kind: &str, local: &str, op: &str, args: Value) -> Value {
    json!({"type":"capability.invoke","id":id(),"protocolVersion":3,"deadlineMs":30000,
           "payload":{"kind":kind,"localId":local,"operation":op,"arguments":args}})
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let exe = std::env::args()
        .nth(1)
        .expect("usage: mock-host <plugin-exe>");
    let (tx, mut sockets) = mpsc::unbounded_channel();
    let shared = Shared {
        sockets: tx,
        session_requests: Arc::default(),
    };
    let app = Router::new()
        .route(
            "/api/plugins/protocol",
            get(|| async { Json(json!({"supportedVersions":{"minimum":1,"maximum":3}})) }),
        )
        .route("/api/plugins/sessions", post(sessions))
        .route("/plugins/ws", get(ws))
        .with_state(shared.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let host_url = format!("http://{}", listener.local_addr()?);
    tokio::spawn(async move { axum::serve(listener, app).await });

    let health_port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0")?;
        l.local_addr()?.port()
    };
    let health = format!("http://127.0.0.1:{health_port}");

    // The bundle's manifest (with its icon) goes next to the executable, as installed.
    let bundle = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/bundle");
    let exe_dir = Path::new(&exe).parent().expect("the plugin's directory");
    for file in ["manifest.json", "icon.svg"] {
        std::fs::copy(bundle.join(file), exe_dir.join(file))?;
    }

    let mut child = tokio::process::Command::new(&exe)
        .env("MACRO_DECK_PLUGIN_MODE", "Managed")
        .env("MACRO_DECK_PLUGIN_HOST_URL", &host_url)
        .env("MACRO_DECK_PLUGIN_ID", PLUGIN_ID)
        .env("MACRO_DECK_PLUGIN_SECRET", SECRET)
        .env("MACRO_DECK_PLUGIN_INSTANCE_ID", id())
        .env(
            "MACRO_DECK_PLUGIN_HOST_PROCESS_ID",
            std::process::id().to_string(),
        )
        .env("ASPNETCORE_URLS", &health)
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .spawn()?;

    let mut r = Report { pass: 0, fail: 0 };
    let t = Duration::from_secs(5);

    // --- registration and negotiation
    let mut sock = tokio::time::timeout(Duration::from_secs(15), sockets.recv())
        .await?
        .expect("plugin connected");
    {
        let reqs = shared.session_requests.lock().unwrap();
        let req = &reqs[0];
        r.check(
            "session request asks for versions 1..3",
            req["requestedVersion"] == json!({"minimum":1,"maximum":3}),
            req,
        );
        let caps = req["capabilities"].as_array().cloned().unwrap_or_default();
        let of = |kind: &str| caps.iter().filter(|c| c["kind"] == kind).count();
        r.check(
            "session request declares six actions, three variables, events, the icon, layouts, devices, ui and widget types",
            of("actions") == 6
                && of("variables") == 3
                && of("events") == 1
                && of("icons") == 1
                && of("config-flow") == 1
                && of("layout-provider") == 1
                && of("device-provider") == 1
                && of("ui") == 1
                && of("widget-type-provider") == 1
                && caps.len() == 16,
            req,
        );
        r.check(
            "the widget type provider is declared at `provider`, capability version 1",
            caps.iter().any(|c| {
                c["kind"] == "widget-type-provider"
                    && c["localId"] == "provider"
                    && c["versionRange"] == json!({"minimum":1,"maximum":1})
            }),
            req,
        );
        r.check(
            "the UI provider is declared at `provider`, capability version 1",
            caps.iter().any(|c| {
                c["kind"] == "ui"
                    && c["localId"] == "provider"
                    && c["versionRange"] == json!({"minimum":1,"maximum":1})
            }),
            req,
        );
        r.check(
            "the device provider is declared at `provider`, capability versions 1 to 3",
            caps.iter().any(|c| {
                c["kind"] == "device-provider"
                    && c["localId"] == "provider"
                    && c["versionRange"] == json!({"minimum":1,"maximum":3})
            }),
            req,
        );
        r.check(
            "the events provider is declared at `provider`, capability version 1",
            caps.iter().any(|c| {
                c["kind"] == "events"
                    && c["localId"] == "provider"
                    && c["versionRange"] == json!({"minimum":1,"maximum":1})
            }),
            req,
        );
        let brightness = caps
            .iter()
            .find(|c| c["kind"] == "variables" && c["localId"] == "brightness");
        r.check(
            "a variable is declared at its id, capability version 2, named by its name",
            brightness.is_some_and(|c| {
                c["versionRange"] == json!({"minimum":2,"maximum":2})
                    && c["displayName"] == "hello_brightness"
            }),
            req,
        );
    }
    let hello = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "first message is session.hello for the session",
        hello["type"] == "session.hello"
            && hello["payload"]["sessionId"] == SESSION_ID
            && hello["payload"]["protocolVersion"] == 3,
        &hello,
    );
    r.check(
        "fresh hello carries no resumeSessionId",
        hello["payload"].get("resumeSessionId").is_none(),
        &hello,
    );
    send(&mut sock, json!({"type":"session.welcome","id":id(),"correlationId":hello["id"],"payload":{"sessionId":SESSION_ID,"resumed":false}})).await?;
    // The session request declared the capabilities. Declaring them again on the socket
    // would make a real host unregister and register the plugin in the middle of its
    // first registration.
    let early = collect(&mut sock, Duration::from_millis(300)).await;
    r.check(
        "no capability.declare follows the welcome",
        early.iter().all(|m| m["type"] != "capability.declare"),
        format!("{early:?}"),
    );

    // --- capability serialization
    let inv = invoke("actions", "say-hello", "describe", json!({}));
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    let actions = res["payload"]["data"]["actions"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    r.check(
        "actions/describe returns the catalogue, correlated",
        res["type"] == "capability.result"
            && res["correlationId"] == inv["id"]
            && actions.len() == 6
            && actions[0]["parameters"][0]["type"] == "String",
        &res,
    );
    let light = actions
        .iter()
        .find(|a| a["localId"] == "toggle-light")
        .cloned()
        .unwrap_or_default();
    r.check(
        "an action describes its form and what it provides",
        light["parameters"][0]["type"] == "DynamicChoice"
            && light["parameters"][0]["dynamicOptions"] == true
            && light["parameters"][1]["type"] == "Number"
            && light["parameters"][1]["showSlider"] == true
            && light["parameters"][1]["defaultValue"] == 100
            && light["supportsDynamicOptions"] == true
            && light["providesState"] == true
            && light["providesIcon"] == true
            && actions[0]["providesState"] == false,
        &light,
    );

    let inv = invoke(
        "actions",
        "say-hello",
        "execute",
        json!({"parameters":{"name":"Rust"}}),
    );
    send(&mut sock, inv.clone()).await?;
    let call = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "execute calls host.invoke notifications/notify from inside the handler",
        call["type"] == "host.invoke"
            && call["payload"]["api"] == "notifications"
            && call["payload"]["arguments"]["message"] == "Hello, Rust!",
        &call,
    );
    send(
        &mut sock,
        json!({"type":"host.result","id":id(),"correlationId":call["id"],"payload":{"data":{}}}),
    )
    .await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "execute answers success after host.result, not 'accepted'",
        res["correlationId"] == inv["id"]
            && res["payload"]["data"].is_object()
            && res["payload"]["data"].get("accepted").is_none(),
        &res,
    );

    // --- variables
    let inv = invoke("variables", "", "describe", json!({}));
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    let vars = res["payload"]["data"]["variables"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let brightness = vars
        .iter()
        .find(|v| v["id"] == "brightness")
        .cloned()
        .unwrap_or_default();
    r.check(
        "variables/describe lists the variables, no catalog",
        res["correlationId"] == inv["id"]
            && vars.len() == 3
            && res["payload"]["data"]["declaredVariables"]
                .as_array()
                .map(Vec::len)
                == Some(3)
            && res["payload"]["data"]["supportsCatalog"] == false
            && brightness["name"] == "hello_brightness"
            && brightness["type"] == "Numeric"
            && brightness["unit"] == "%"
            && brightness["write"] == json!({"commitOnRelease": false})
            && vars[0].get("write").is_none(),
        &res,
    );

    let get = |local: &str| invoke("variables", local, "get", json!({}));
    let set =
        |local: &str, value: Value| invoke("variables", local, "set", json!({"value": value}));
    let inv = get("greetings");
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "variables/get reads the provider (one greeting sent so far)",
        res["correlationId"] == inv["id"]
            && res["payload"]["data"]["value"] == json!({"kind":"number","number":1.0}),
        &res,
    );

    send(
        &mut sock,
        set("brightness", json!({"kind":"number","number":250})),
    )
    .await?;
    let applied = recv(&mut sock, t).await.unwrap_or_default();
    send(&mut sock, get("brightness")).await?;
    let read = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "variables/set applies a write; the next get is the truth (clamped)",
        applied["payload"]["data"] == json!({"status":"Applied"})
            && read["payload"]["data"]["value"]["number"] == 100.0
            && read["payload"]["data"]["max"] == 100.0,
        format!("{applied} / {read}"),
    );

    send(
        &mut sock,
        set("brightness", json!({"kind":"text","text":"loud"})),
    )
    .await?;
    let invalid = recv(&mut sock, t).await.unwrap_or_default();
    send(
        &mut sock,
        set("greetings", json!({"kind":"number","number":5})),
    )
    .await?;
    let read_only = recv(&mut sock, t).await.unwrap_or_default();
    send(&mut sock, set("nope", json!({"kind":"number","number":5}))).await?;
    let missing = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "refused writes are statuses: InvalidValue, NotWritable, NotFound",
        invalid["payload"]["data"]["status"] == "InvalidValue"
            && invalid["payload"]["data"]["message"].is_string()
            && read_only["payload"]["data"]["status"] == "NotWritable"
            && missing["payload"]["data"]["status"] == "NotFound",
        format!("{invalid} / {read_only} / {missing}"),
    );

    let inv = get("nope");
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "variables/get of an unknown variable -> CAPABILITY_UNAVAILABLE",
        res["correlationId"] == inv["id"] && res["error"]["code"] == "CAPABILITY_UNAVAILABLE",
        &res,
    );

    // --- events
    let inv = invoke("events", "provider", "describe", json!({}));
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    let event = &res["payload"]["data"]["events"][0];
    r.check(
        "events/describe lists the event with its filter and payload",
        res["payload"]["data"]["providerName"] == "Hello Rust"
            && res["payload"]["data"]["hasDynamicEventOptions"] == true
            && event["localId"] == "light-toggled"
            && event["deliveryKind"] == "Push"
            && event["configurationParameters"][0]["type"] == "DynamicChoice"
            && event["payloadParameters"][1]["name"] == "on",
        &res,
    );
    let inv = invoke(
        "events",
        "provider",
        "options",
        json!({"eventId":"light-toggled","parameterName":"light","currentParameters":{}}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "events/options fills the event's dynamic choice",
        res["correlationId"] == inv["id"]
            && res["payload"]["data"]["options"][1] == json!({"value":"desk","label":"Desk lamp"}),
        &res,
    );

    // --- options, state and icon
    let params = json!({"light":"kitchen"});
    let inv = invoke(
        "actions",
        "toggle-light",
        "options",
        json!({"parameterName":"light","currentParameters":{}}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "actions/options lists the dynamic choices",
        res["correlationId"] == inv["id"]
            && res["payload"]["data"]["options"][0] == json!({"value":"kitchen","label":"Kitchen"})
            && res["payload"]["data"]["options"].as_array().map(Vec::len) == Some(2),
        &res,
    );

    let inv = invoke("actions", "toggle-light", "state", json!({"parameters":{}}));
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "actions/state on an unfinished draft reports nothing",
        res["correlationId"] == inv["id"] && res["payload"]["data"]["hasValue"] == false,
        &res,
    );

    let inv = invoke(
        "actions",
        "toggle-light",
        "execute",
        json!({"parameters":params}),
    );
    send(&mut sock, inv.clone()).await?;
    let update = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "the handler's state_changed sends state.update for its action",
        update["type"] == "state.update"
            && update["payload"] == json!({"kind":"actions","localId":"toggle-light"}),
        &update,
    );
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "execute names the state it expects next",
        res["correlationId"] == inv["id"]
            && res["payload"]["data"].get("accepted").is_none()
            && res["payload"]["data"]["expectedStateId"] == "on",
        &res,
    );

    let inv = invoke(
        "actions",
        "toggle-light",
        "state",
        json!({"parameters":params}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "actions/state reports the state set and the active state",
        res["payload"]["data"]["hasValue"] == true
            && res["payload"]["data"]["activeStateId"] == "on"
            && res["payload"]["data"]["states"][0] == json!({"id":"off","label":"Off"})
            && res["payload"]["data"]["states"].as_array().map(Vec::len) == Some(2),
        &res,
    );

    let inv = invoke(
        "actions",
        "toggle-light",
        "icon",
        json!({"parameters":params}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "actions/icon answers an identity, not bytes",
        res["payload"]["data"]["hasValue"] == true
            && res["payload"]["data"]["version"] == "kitchen-on"
            && res["payload"]["data"]["mediaType"] == "image/png",
        &res,
    );

    let inv = invoke(
        "actions",
        "toggle-light",
        "icon.content",
        json!({"parameters":params,"version":"kitchen-on"}),
    );
    send(&mut sock, inv.clone()).await?;
    let begin = recv(&mut sock, t).await.unwrap_or_default();
    let asset_id = begin["payload"]["assetId"].clone();
    r.check(
        "icon.content starts an action-icon asset upload",
        begin["type"] == "asset.begin"
            && begin["payload"]["kind"] == "action-icon"
            && begin["payload"]["mimeType"] == "image/png"
            && begin["payload"]["contentHash"]
                .as_str()
                .is_some_and(|h| h.len() == 71 && h.starts_with("sha256:")),
        &begin,
    );
    send(&mut sock, json!({"type":"asset.ack","id":id(),"correlationId":begin["id"],"payload":{"assetId":asset_id,"accepted":true}})).await?;
    let chunk = recv(&mut sock, t).await.unwrap_or_default();
    let bytes = {
        use base64::{Engine, engine::general_purpose::STANDARD};
        STANDARD
            .decode(chunk["payload"]["data"].as_str().unwrap_or_default())
            .unwrap_or_default()
    };
    r.check(
        "the bytes follow as one indexed base64 chunk, after the ack",
        chunk["type"] == "asset.chunk"
            && chunk["payload"]["index"] == 0
            && bytes.len() as u64 == begin["payload"]["totalBytes"].as_u64().unwrap_or(0)
            && bytes.starts_with(b"\x89PNG"),
        &chunk,
    );
    send(&mut sock, json!({"type":"asset.ack","id":id(),"correlationId":chunk["id"],"payload":{"assetId":asset_id,"index":0,"accepted":true}})).await?;
    let commit = recv(&mut sock, t).await.unwrap_or_default();
    send(&mut sock, json!({"type":"asset.ack","id":id(),"correlationId":commit["id"],"payload":{"assetId":asset_id,"accepted":true}})).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "icon.content answers the uploaded content hash after the commit",
        commit["type"] == "asset.commit"
            && res["correlationId"] == inv["id"]
            && res["payload"]["data"]["hasValue"] == true
            && res["payload"]["data"]["contentHash"] == begin["payload"]["contentHash"],
        &res,
    );

    let inv = invoke(
        "actions",
        "toggle-light",
        "icon.content",
        json!({"parameters":params,"version":"kitchen-off"}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "icon.content for a version that moved on uploads nothing",
        res["type"] == "capability.result" && res["payload"]["data"]["hasValue"] == false,
        &res,
    );

    // --- failures, pickers
    let inv = invoke(
        "actions",
        "toggle-light",
        "execute",
        json!({"parameters":{}}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "a failed execute is the invocation's error, with its code and message",
        res["correlationId"] == inv["id"]
            && res.get("payload").is_none()
            && res["error"]["code"] == "INVALID_PARAMETER"
            && res["error"]["message"] == "No light selected",
        &res,
    );

    let inv = invoke(
        "actions",
        "pick-track",
        "execute",
        json!({"parameters":{"player":"spotify::main"},"originClientId":"client-1"}),
    );
    send(&mut sock, inv.clone()).await?;
    let call = recv(&mut sock, t).await.unwrap_or_default();
    let a = &call["payload"]["arguments"];
    r.check(
        "a picker names the live execute and the client that pressed",
        call["type"] == "host.invoke"
            && call["payload"]["api"] == "action-interactions"
            && call["payload"]["operation"] == "request-item-picker"
            && a["executeCorrelationId"] == inv["id"]
            && a["originClientId"] == "client-1"
            && a["instanceId"] == "spotify::main"
            && a["kind"] == "Track"
            && a["prompt"] == "What should play?",
        &call,
    );
    let early = recv(&mut sock, Duration::from_millis(300)).await;
    r.check(
        "the execute is not answered before the host took the picker request",
        early.is_none(),
        format!("{early:?}"),
    );
    send(
        &mut sock,
        json!({"type":"host.result","id":id(),"correlationId":call["id"],"payload":{"data":{}}}),
    )
    .await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "then the execute answers",
        res["correlationId"] == inv["id"] && res["payload"]["data"].is_object(),
        &res,
    );

    // --- a dialog the plugin serves itself: the `ui` kind
    let res = {
        send(&mut sock, invoke("ui", "provider", "describe", json!({}))).await?;
        recv(&mut sock, t).await.unwrap_or_default()
    };
    r.check(
        "ui/describe offers dialogs, widgets, previews and configuration at UI model version 4",
        res["payload"]["data"]
            == json!({"surfaces":[{"kind":"dialog","sessionMode":"exclusive"},
                                  {"kind":"widget","sessionMode":"shared"},
                                  {"kind":"preview","sessionMode":"shared"},
                                  {"kind":"config","sessionMode":"exclusive"}],"uiModelVersion":4}),
        &res,
    );

    // --- a widget type: registered on connect, drawn through the `ui` kind
    let res = {
        send(
            &mut sock,
            invoke("widget-type-provider", "provider", "describe", json!({})),
        )
        .await?;
        recv(&mut sock, t).await.unwrap_or_default()
    };
    let tile = &res["payload"]["data"]["widgetTypes"][0];
    r.check(
        "widget-type-provider/describe answers the plugin's name and its type",
        res["payload"]["data"]["providerName"] == "Hello Rust" && tile["id"] == "hello-tile",
        &res,
    );
    let schema: Value =
        serde_json::from_str(tile["dataSchema"].as_str().unwrap_or("null")).unwrap_or_default();
    let defaults: Value =
        serde_json::from_str(tile["defaultData"].as_str().unwrap_or("null")).unwrap_or_default();
    r.check(
        "the type's schema and defaults come from its settings struct, with configuration and flows",
        tile["hasConfiguration"] == true
            && tile["supportsFlows"] == true
            && schema["properties"]["picture"]["type"] == "boolean"
            && schema["properties"]["light"]["type"] == "string"
            && schema["properties"]["flows"]["type"] == "array"
            && defaults == json!({"label": "Hello", "picture": true, "room": "kitchen"}),
        tile,
    );
    r.check(
        "the tile type declares a default Short Press action of the plugin's own, so hardware decks press it",
        tile["defaultShortPressAction"]
            == json!({"actionId": "say-hello"}),
        tile,
    );
    {
        let calls = WIDGET_TYPE_CALLS.lock().unwrap().clone();
        r.check(
            "on connect the plugin registers its widget type",
            calls.iter().any(|c| {
                c["payload"]["operation"] == "register"
                    && c["payload"]["arguments"]["widgetType"]["id"] == "hello-tile"
            }),
            format!("{calls:?}"),
        );
    }

    let open = invoke(
        "ui",
        "provider",
        "session.open",
        json!({"sessionId":"w-1","surfaceKind":"widget","sessionMode":"shared",
               "surfaceAttributes":{"widgetId":"widget-7","widgetType":format!("{PLUGIN_ID}::hello-tile"),
                                    "data":{"label":"Hi"},"cornerRadius":0.12},
               "uiModelVersion":4}),
    );
    send(&mut sock, open.clone()).await?;
    // The view registers its picture while opening: the host asks for the bytes first.
    let (mut registers, mut asset_kind, mut opened) = (vec![], String::new(), Value::Null);
    let deadline = Instant::now() + t;
    while opened.is_null() {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let Some(m) = recv(&mut sock, left).await else {
            break;
        };
        if m["correlationId"] == open["id"] {
            opened = m;
        } else if m["type"] == "host.invoke" && m["payload"]["operation"] == "register-resource" {
            let data = if registers.is_empty() {
                json!({"uploadRequired":true})
            } else {
                json!({"resource":{"resourceId":"res-1","contentHash":m["payload"]["arguments"]["contentHash"],
                                   "mediaType":"image/png","byteLength":600}})
            };
            registers.push(m.clone());
            send(&mut sock, json!({"type":"host.result","id":id(),"correlationId":m["id"],"payload":{"data":data}})).await?;
        } else if m["type"]
            .as_str()
            .is_some_and(|ty| ty.starts_with("asset."))
        {
            if m["type"] == "asset.begin" {
                asset_kind = m["payload"]["kind"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
            }
            let mut ack = json!({"type":"asset.ack","id":id(),"correlationId":m["id"],
                                 "payload":{"assetId":m["payload"]["assetId"],"accepted":true}});
            if m["type"] == "asset.chunk" {
                ack["payload"]["index"] = m["payload"]["index"].clone();
            }
            send(&mut sock, ack).await?;
        }
    }
    r.check(
        "a widget of the type opens; its picture is registered, uploaded as a ui-resource when asked, and registered again",
        opened["payload"]["data"]["accepted"] == true
            && registers.len() == 2
            && registers[0]["payload"]["arguments"]["name"] == "hello-tile"
            && registers[0]["payload"]["arguments"]["mediaType"] == "image/png"
            && registers[0]["payload"]["arguments"]["contentHash"]
                .as_str()
                .is_some_and(|h| h.starts_with("sha256:"))
            && asset_kind == "ui-resource",
        format!("{opened} {registers:?} {asset_kind}"),
    );

    send(
        &mut sock,
        invoke(
            "ui",
            "provider",
            "session.snapshot",
            json!({"sessionId":"w-1"}),
        ),
    )
    .await?;
    let got = collect(&mut sock, Duration::from_millis(500)).await;
    let tree_call = got
        .iter()
        .find(|m| m["type"] == "host.invoke" && m["payload"]["operation"] == "snapshot")
        .cloned()
        .unwrap_or_default();
    let root = &tree_call["payload"]["arguments"]["tree"]["root"];
    r.check(
        "the tile's tree claims press-start and press-end and shows the registered picture and its label",
        root["type"] == "ui.button"
            && root["properties"]["events"] == json!(["press-start", "press-end"])
            && root["children"][0]["type"] == "ui.image"
            && root["children"][0]["properties"]["source"]["resourceId"] == "res-1"
            && root["children"][1]["properties"]["text"] == "Hi",
        root,
    );
    send(&mut sock, json!({"type":"host.result","id":id(),"correlationId":tree_call["id"],"payload":{"data":{}}})).await?;

    let mut labels = vec![];
    for name in ["press-start", "press-end"] {
        let ev = invoke(
            "ui",
            "provider",
            "session.event",
            json!({"sessionId":"w-1","nodeId":"tile","name":name,"clientId":"deck-1"}),
        );
        send(&mut sock, ev).await?;
        let got = collect(&mut sock, Duration::from_millis(400)).await;
        // press-start patches the label; press-end sends the whole tree again.
        if let Some(m) = got.iter().find(|m| {
            m["type"] == "host.invoke"
                && matches!(
                    m["payload"]["operation"].as_str(),
                    Some("patch" | "snapshot")
                )
        }) {
            let args = &m["payload"]["arguments"];
            labels.push(match m["payload"]["operation"].as_str() {
                Some("patch") => json!([
                    "patch",
                    args["patch"]["operations"][0]["properties"]["text"],
                    args["patch"]["fromRevision"]
                ]),
                _ => json!([
                    "tree",
                    args["tree"]["root"]["children"][1]["properties"]["text"],
                    args["tree"]["revision"]
                ]),
            });
            send(&mut sock, json!({"type":"host.result","id":id(),"correlationId":m["id"],"payload":{"data":{}}})).await?;
        }
    }
    r.check(
        "press-start and press-end reach the tile, which sends every view of its widget a new tree",
        labels == [json!(["tree", "…", 1]), json!(["tree", "Hi ×1", 2])],
        format!("{labels:?}"),
    );
    send(
        &mut sock,
        invoke(
            "ui",
            "provider",
            "session.close",
            json!({"sessionId":"w-1"}),
        ),
    )
    .await?;
    let _ = recv(&mut sock, t).await;

    // A tile whose user bound a press flow leaves presses to the flows (dynamic presses).
    let open = invoke(
        "ui",
        "provider",
        "session.open",
        json!({"sessionId":"w-2","surfaceKind":"widget","sessionMode":"shared",
               "surfaceAttributes":{"widgetId":"widget-8","widgetType":format!("{PLUGIN_ID}::hello-tile"),
                                    "data":{"label":"Flows","flows":[
                                        {"triggerType":"onShortPress","children":[{"type":"block"}]}]}},
               "uiModelVersion":4}),
    );
    send(&mut sock, open.clone()).await?;
    // Its picture is already registered: the host answers with the resource at once.
    let mut opened = Value::Null;
    let deadline = Instant::now() + t;
    while opened.is_null() {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let Some(m) = recv(&mut sock, left).await else {
            break;
        };
        if m["correlationId"] == open["id"] {
            opened = m;
        } else if m["type"] == "host.invoke" && m["payload"]["operation"] == "register-resource" {
            let data = json!({"resource":{"resourceId":"res-1","contentHash":m["payload"]["arguments"]["contentHash"],
                                          "mediaType":"image/png","byteLength":600}});
            send(&mut sock, json!({"type":"host.result","id":id(),"correlationId":m["id"],"payload":{"data":data}})).await?;
        }
    }
    send(
        &mut sock,
        invoke(
            "ui",
            "provider",
            "session.snapshot",
            json!({"sessionId":"w-2"}),
        ),
    )
    .await?;
    let got = collect(&mut sock, Duration::from_millis(500)).await;
    let tree_call = got
        .iter()
        .find(|m| m["type"] == "host.invoke" && m["payload"]["operation"] == "snapshot")
        .cloned()
        .unwrap_or_default();
    let root = &tree_call["payload"]["arguments"]["tree"]["root"];
    r.check(
        "a tile with a press flow bound declares no press events, so its flows run",
        opened["payload"]["data"]["accepted"] == true
            && root["type"] == "ui.button"
            && root["properties"].get("events").is_none(),
        root,
    );
    send(
        &mut sock,
        json!({"type":"host.result","id":id(),"correlationId":tree_call["id"],"payload":{"data":{}}}),
    )
    .await?;
    send(
        &mut sock,
        invoke(
            "ui",
            "provider",
            "session.close",
            json!({"sessionId":"w-2"}),
        ),
    )
    .await?;
    let _ = recv(&mut sock, t).await;

    // --- the widget's configuration form (widget-config)
    let open = invoke(
        "ui",
        "provider",
        "session.open",
        json!({"sessionId":"cfg-1","surfaceKind":"config","sessionMode":"exclusive",
               "surfaceAttributes":{"entryPoint":"widget-config","widgetId":"widget-7",
                                    "widgetType":format!("{PLUGIN_ID}::hello-tile"),
                                    "widgetData":{"label":"Hi","room":"kitchen"},
                                    "widgetWidth":1,"widgetHeight":1},
               "uiModelVersion":4}),
    );
    send(&mut sock, open.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "the tile type's configuration surface opens",
        res["correlationId"] == open["id"] && res["payload"]["data"]["accepted"] == true,
        &res,
    );
    send(
        &mut sock,
        invoke(
            "ui",
            "provider",
            "session.snapshot",
            json!({"sessionId":"cfg-1"}),
        ),
    )
    .await?;
    let got = collect(&mut sock, Duration::from_millis(500)).await;
    let tree_call = got
        .iter()
        .find(|m| m["type"] == "host.invoke" && m["payload"]["operation"] == "snapshot")
        .cloned()
        .unwrap_or_default();
    let root = &tree_call["payload"]["arguments"]["tree"]["root"];
    let inputs = &root["children"][0]["children"];
    let input = |key: &str| {
        inputs
            .as_array()
            .and_then(|a| a.iter().find(|n| n["id"] == key))
            .cloned()
            .unwrap_or_default()
    };
    r.check(
        "the form is a widget configuration: inputs named by data key, showing the draft, and the flow editor",
        root["type"] == "widget-configuration"
            && root["children"][0]["type"] == "widget-properties"
            && input("label")["properties"]["value"] == "Hi"
            && input("label")["properties"]["events"] == json!(["change"])
            && input("picture")["type"] == "boolean"
            && input("room")["type"] == "choice"
            && input("light")["type"] == "dynamic-choice"
            && input("light")["properties"]["options"] == json!([{"value":"kitchen","label":"Kitchen"}])
            && root["children"][1]["children"][0]["type"] == "actions-list-editor"
            && root["children"][1]["children"][0]["id"] == "flows",
        root,
    );
    send(
        &mut sock,
        json!({"type":"host.result","id":id(),"correlationId":tree_call["id"],"payload":{"data":{}}}),
    )
    .await?;
    let change = invoke(
        "ui",
        "provider",
        "session.event",
        json!({"sessionId":"cfg-1","nodeId":"room","name":"change","data":"office","clientId":"client-1"}),
    );
    send(&mut sock, change).await?;
    let got = collect(&mut sock, Duration::from_millis(500)).await;
    let patch = got
        .iter()
        .find(|m| m["type"] == "host.invoke" && m["payload"]["operation"] == "patch")
        .cloned()
        .unwrap_or_default();
    let ops = &patch["payload"]["arguments"]["patch"]["operations"];
    r.check(
        "a change is echoed into the input's value and the list that depends on it is redone",
        ops[0] == json!({"op":"set-properties","nodeId":"room","properties":{"value":"office"}})
            && ops[1]["nodeId"] == "light"
            && ops[1]["properties"]["options"] == json!([{"value":"desk","label":"Desk lamp"}]),
        format!("{got:?}"),
    );
    send(
        &mut sock,
        json!({"type":"host.result","id":id(),"correlationId":patch["id"],"payload":{"data":{}}}),
    )
    .await?;
    send(
        &mut sock,
        invoke(
            "ui",
            "provider",
            "session.close",
            json!({"sessionId":"cfg-1"}),
        ),
    )
    .await?;
    let _ = recv(&mut sock, t).await;

    let inv = invoke(
        "actions",
        "pick-light",
        "execute",
        json!({"parameters":{},"originClientId":"client-1"}),
    );
    send(&mut sock, inv.clone()).await?;
    let call = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "a modal names the live execute, the client, the dialog and asks for the answer",
        call["type"] == "host.invoke"
            && call["payload"]["api"] == "action-interactions"
            && call["payload"]["operation"] == "show-modal"
            && call["payload"]["arguments"]
                == json!({"executeCorrelationId": inv["id"], "originClientId": "client-1",
                          "viewId": "light-picker", "title": "Which light?",
                          "data": {"asked": "pick-light"}, "awaitResult": true}),
        &call,
    );
    send(
        &mut sock,
        json!({"type":"host.result","id":id(),"correlationId":call["id"],
               "payload":{"data":{"opened":true,"modalId":"modal-1"}}}),
    )
    .await?;

    let dialog = |view: &str| {
        json!({"sessionId":"ui-1","surfaceKind":"dialog","sessionMode":"exclusive",
               "surfaceAttributes":{"modalId":"modal-1","viewId":view,"data":{"asked":"pick-light"},
                                    "culture":"de","hourCycle":"h23"},
               "uiModelVersion":4})
    };
    send(
        &mut sock,
        invoke("ui", "provider", "session.open", dialog("nope")),
    )
    .await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "a dialog the plugin does not serve is declined",
        res["payload"]["data"]["accepted"] == false,
        &res,
    );
    send(
        &mut sock,
        invoke("ui", "provider", "session.open", dialog("light-picker")),
    )
    .await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "the plugin's dialog opens at the host's model version",
        res["payload"]["data"] == json!({"accepted":true,"negotiatedUiModelVersion":4}),
        &res,
    );

    let snap = invoke(
        "ui",
        "provider",
        "session.snapshot",
        json!({"sessionId":"ui-1"}),
    );
    send(&mut sock, snap.clone()).await?;
    let got = collect(&mut sock, Duration::from_millis(500)).await;
    let answered = got.iter().any(|m| m["correlationId"] == snap["id"]);
    let tree_call = got
        .iter()
        .find(|m| m["type"] == "host.invoke" && m["payload"]["operation"] == "snapshot")
        .cloned()
        .unwrap_or_default();
    let tree = &tree_call["payload"]["arguments"]["tree"];
    let kitchen = &tree["root"]["children"][0]["children"][0];
    r.check(
        "session.snapshot is answered and the tree follows as ui/snapshot",
        answered
            && tree_call["payload"]["api"] == "ui"
            && tree_call["payload"]["arguments"]["sessionId"] == "ui-1"
            && tree["revision"] == 0
            && tree["surface"]["kind"] == "dialog"
            && tree["root"]["id"] == "picker",
        format!("{got:?}"),
    );
    r.check(
        "a light's row answers the dialog with its id",
        kitchen["id"] == "picker.lights.kitchen"
            && kitchen["type"] == "ui.button"
            && kitchen["properties"]["answer"] == "kitchen"
            && kitchen["properties"]["events"] == json!(["press"])
            && kitchen["children"][0]["properties"]["text"] == "Kitchen",
        kitchen,
    );
    send(
        &mut sock,
        json!({"type":"host.result","id":id(),"correlationId":tree_call["id"],"payload":{"data":{}}}),
    )
    .await?;

    let press = invoke(
        "ui",
        "provider",
        "session.event",
        json!({"sessionId":"ui-1","nodeId":"picker.hint","name":"press","revision":0,"clientId":"client-1"}),
    );
    send(&mut sock, press.clone()).await?;
    let got = collect(&mut sock, Duration::from_millis(500)).await;
    let patch_call = got
        .iter()
        .find(|m| m["type"] == "host.invoke" && m["payload"]["operation"] == "patch")
        .cloned()
        .unwrap_or_default();
    r.check(
        "an event's change goes out as ui/patch from the session's revision",
        got.iter().any(|m| m["correlationId"] == press["id"])
            && patch_call["payload"]["arguments"]["patch"]
                == json!({"fromRevision":0,"toRevision":1,"operations":[
                    {"op":"set-properties","nodeId":"picker.hint.text",
                     "properties":{"text":"Add lights in the bridge setup."}}]}),
        format!("{got:?}"),
    );
    send(
        &mut sock,
        json!({"type":"host.result","id":id(),"correlationId":patch_call["id"],"payload":{"data":{}}}),
    )
    .await?;
    let flush = invoke(
        "ui",
        "provider",
        "session.flush",
        json!({"sessionId":"ui-1"}),
    );
    send(&mut sock, flush.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "session.flush answers once the patch was sent",
        res["correlationId"] == flush["id"] && res["type"] == "capability.result",
        &res,
    );
    let early = recv(&mut sock, Duration::from_millis(200)).await;
    r.check(
        "the execute waits for the person",
        early.is_none(),
        format!("{early:?}"),
    );

    let answer = invoke(
        "ui",
        "provider",
        "modal.result",
        json!({"modalId":"modal-1","cancelled":false,"value":"kitchen"}),
    );
    send(&mut sock, answer.clone()).await?;
    let got = collect(&mut sock, Duration::from_millis(500)).await;
    let notify = got
        .iter()
        .find(|m| m["type"] == "host.invoke" && m["payload"]["api"] == "notifications")
        .cloned()
        .unwrap_or_default();
    r.check(
        "the answer reaches the waiting execute",
        got.iter().any(|m| m["correlationId"] == answer["id"])
            && notify["payload"]["arguments"]["message"] == "You picked Kitchen",
        format!("{got:?}"),
    );
    send(
        &mut sock,
        json!({"type":"host.result","id":id(),"correlationId":notify["id"],"payload":{"data":{}}}),
    )
    .await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "then the execute succeeds",
        res["correlationId"] == inv["id"] && res["payload"]["data"].is_object(),
        &res,
    );
    let close = invoke(
        "ui",
        "provider",
        "session.close",
        json!({"sessionId":"ui-1","reason":"answered"}),
    );
    send(&mut sock, close.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "session.close is answered",
        res["correlationId"] == close["id"],
        &res,
    );

    // Dismissed: the execute ends without asking anything more.
    let inv = invoke(
        "actions",
        "pick-light",
        "execute",
        json!({"parameters":{},"originClientId":"client-1"}),
    );
    send(&mut sock, inv.clone()).await?;
    let call = recv(&mut sock, t).await.unwrap_or_default();
    send(
        &mut sock,
        json!({"type":"host.result","id":id(),"correlationId":call["id"],
               "payload":{"data":{"opened":true,"modalId":"modal-2"}}}),
    )
    .await?;
    let dismissed = invoke(
        "ui",
        "provider",
        "modal.result",
        json!({"modalId":"modal-2","cancelled":true}),
    );
    send(&mut sock, dismissed).await?;
    let got = collect(&mut sock, Duration::from_millis(500)).await;
    r.check(
        "a dismissed dialog ends the execute, with nothing more asked",
        got.iter()
            .any(|m| m["correlationId"] == inv["id"] && m["payload"]["data"].is_object())
            && got.iter().all(|m| m["type"] != "host.invoke"),
        format!("{got:?}"),
    );

    // Nobody to show it to.
    let inv = invoke("actions", "pick-light", "execute", json!({"parameters":{}}));
    send(&mut sock, inv.clone()).await?;
    let call = recv(&mut sock, t).await.unwrap_or_default();
    send(
        &mut sock,
        json!({"type":"host.result","id":id(),"correlationId":call["id"],
               "payload":{"data":{"opened":false}}}),
    )
    .await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "a modal that did not open does not hold the execute",
        call["payload"]["arguments"].get("originClientId").is_none()
            && res["correlationId"] == inv["id"]
            && res["payload"]["data"].is_object(),
        &res,
    );

    // --- backpressure: the host pauses the plugin
    send(
        &mut sock,
        json!({"type":"flow.pause","id":id(),"payload":{"reason":"full"}}),
    )
    .await?;
    let inv = invoke(
        "actions",
        "toggle-light",
        "execute",
        json!({"parameters":params}),
    );
    send(&mut sock, inv.clone()).await?;
    let during = collect(&mut sock, Duration::from_millis(400)).await;
    r.check(
        "while paused, the capability.result flows and state.update is held back",
        during.len() == 1 && during[0]["correlationId"] == inv["id"],
        format!("{during:?}"),
    );
    send(
        &mut sock,
        json!({"type":"flow.resume","id":id(),"payload":{"reason":"drained"}}),
    )
    .await?;
    let held = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "flow.resume releases the held state.update",
        held["type"] == "state.update",
        &held,
    );

    send(
        &mut sock,
        json!({"type":"flow.pause","id":id(),"payload":{"reason":"full","resumeAfterMs":300}}),
    )
    .await?;
    let paused_at = Instant::now();
    let inv = invoke(
        "actions",
        "toggle-light",
        "execute",
        json!({"parameters":params}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    let held = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "a pause with resumeAfterMs lifts itself without flow.resume",
        res["correlationId"] == inv["id"]
            && held["type"] == "state.update"
            && paused_at.elapsed() >= Duration::from_millis(300),
        &held,
    );

    // --- backpressure: the plugin pauses the host (watermarks 3 / 1 from the session)
    let waits: Vec<Value> = (0..4)
        .map(|_| {
            invoke(
                "actions",
                "wait",
                "execute",
                json!({"parameters":{"seconds":0.5}}),
            )
        })
        .collect();
    for w in &waits {
        send(&mut sock, w.clone()).await?;
    }
    let got = collect(&mut sock, Duration::from_secs(2)).await;
    let pos = |ty: &str| got.iter().position(|v| v["type"] == ty);
    let results = got
        .iter()
        .filter(|v| v["type"] == "capability.result")
        .count();
    r.check(
        "past the high watermark the plugin sends flow.pause, and flow.resume once drained",
        matches!((pos("flow.pause"), pos("flow.resume")), (Some(p), Some(q)) if p < q)
            && results == 4,
        format!("{got:?}"),
    );

    // --- idempotency
    let mut inv = invoke(
        "actions",
        "say-hello",
        "execute",
        json!({"parameters":{"name":"Once"}}),
    );
    inv["idempotencyKey"] = json!("greet-once");
    send(&mut sock, inv.clone()).await?;
    let call = recv(&mut sock, t).await.unwrap_or_default();
    send(
        &mut sock,
        json!({"type":"host.result","id":id(),"correlationId":call["id"],"payload":{"data":{}}}),
    )
    .await?;
    let first = recv(&mut sock, t).await.unwrap_or_default();
    let mut retry = invoke(
        "actions",
        "say-hello",
        "execute",
        json!({"parameters":{"name":"Once"}}),
    );
    retry["idempotencyKey"] = json!("greet-once");
    send(&mut sock, retry.clone()).await?;
    let replay = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "a retry with a finished idempotency key replays the result without running again",
        first["correlationId"] == inv["id"]
            && replay["type"] == "capability.result"
            && replay["correlationId"] == retry["id"]
            && replay["payload"] == first["payload"],
        &replay,
    );

    let mut slow = invoke(
        "actions",
        "wait",
        "execute",
        json!({"parameters":{"seconds":0.5}}),
    );
    slow["idempotencyKey"] = json!("slow-once");
    let mut dup = slow.clone();
    dup["id"] = json!(id());
    send(&mut sock, slow.clone()).await?;
    send(&mut sock, dup.clone()).await?;
    let a = recv(&mut sock, t).await.unwrap_or_default();
    let b = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "a repeat while the key is in flight -> DUPLICATE_IDEMPOTENCY_KEY",
        a["correlationId"] == dup["id"]
            && a["error"]["code"] == "DUPLICATE_IDEMPOTENCY_KEY"
            && b["correlationId"] == slow["id"]
            && b["payload"]["data"].is_object(),
        format!("{a} / {b}"),
    );

    // --- protocol robustness
    let bogus = json!({"type":"bogus.thing","id":id()});
    send(&mut sock, bogus.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "unknown type -> UNKNOWN_MESSAGE_TYPE, socket stays open",
        res["error"]["code"] == "UNKNOWN_MESSAGE_TYPE" && res["correlationId"] == bogus["id"],
        &res,
    );

    sock.send(Message::Text("{not json".into())).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "malformed input -> MALFORMED_ENVELOPE",
        res["error"]["code"] == "MALFORMED_ENVELOPE",
        &res,
    );

    let inv = invoke("weather", "provider", "get", json!({}));
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "unserved kind -> CAPABILITY_UNSUPPORTED",
        res["correlationId"] == inv["id"] && res["error"]["code"] == "CAPABILITY_UNSUPPORTED",
        &res,
    );

    let ping = json!({"type":"session.ping","id":id()});
    send(&mut sock, ping.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "session.ping -> correlated session.pong",
        res["type"] == "session.pong" && res["correlationId"] == ping["id"],
        &res,
    );

    // --- timeout and cancellation
    let inv = invoke(
        "actions",
        "wait",
        "execute",
        json!({"parameters":{"seconds":30}}),
    );
    send(&mut sock, inv.clone()).await?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let started = Instant::now();
    send(&mut sock, json!({"type":"capability.cancel","id":id(),"correlationId":inv["id"],"payload":{"reason":"test"}})).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "capability.cancel -> CANCELLED promptly",
        res["correlationId"] == inv["id"]
            && res["error"]["code"] == "CANCELLED"
            && started.elapsed() < Duration::from_secs(2),
        &res,
    );

    let mut inv = invoke(
        "actions",
        "wait",
        "execute",
        json!({"parameters":{"seconds":30}}),
    );
    inv["deadlineMs"] = json!(300);
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "deadlineMs elapses -> TIMEOUT",
        res["correlationId"] == inv["id"] && res["error"]["code"] == "TIMEOUT",
        &res,
    );

    // --- the setup flow
    let inv = invoke("config-flow", "*", "describe", json!({}));
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "config-flow/describe: one entry, required, step forms",
        res["payload"]["data"]
            == json!({"allowsMultipleConfigurations":false,"servesConfigUiTree":false,"requiresConfiguration":true}),
        &res,
    );
    let oauth = json!({"redirectUri":"http://127.0.0.1/callback","state":"st"});
    let inv = invoke(
        "config-flow",
        "provider",
        "flow.start",
        json!({"sessionId":"setup-1","oAuth":oauth}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    let step = &res["payload"]["data"]["nextStep"];
    r.check(
        "flow.start shows the first step with its fields",
        res["payload"]["data"]["kind"] == "Step"
            && step["stepId"] == "bridge"
            && step["instructions"][0]["text"].is_string()
            && step["fields"][0]["name"] == "host"
            && step["fields"][1]
                == json!({"name":"token","type":"Secret","label":"API token","required":true}),
        &res,
    );
    let submit = |input: Value| {
        invoke(
            "config-flow",
            "provider",
            "flow.submit",
            json!({"sessionId":"setup-1","stepId":"bridge","input":input,"oAuth":oauth}),
        )
    };
    let inv = submit(json!({"host":"bridge.local","token":"secret-1"}));
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "flow.submit with a bad value shows the step again with a field error",
        res["payload"]["data"]["kind"] == "Error"
            && res["payload"]["data"]["errorMessage"] == "Attempt 1 failed."
            && res["payload"]["data"]["fieldErrors"]["host"].is_string(),
        &res,
    );
    let inv = submit(json!({"host":"http://bridge.local","token":"secret-1"}));
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "flow.submit completes the entry",
        res["payload"]["data"]["kind"] == "Complete"
            && res["payload"]["data"]["entryTitle"] == "Light bridge",
        &res,
    );
    let inv = submit(json!({"host":"http://bridge.local"}));
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "a completed setup session is gone",
        res["error"]["code"] == "CAPABILITY_UNAVAILABLE",
        &res,
    );

    // The host stores the entry and tells the plugin, which reads it back.
    *CONFIG_ENTRY.lock().unwrap() = Some(json!({
        "id": "0195f0aa-0000-7000-8000-000000000001", "title": "Light bridge",
        "values": {"host": "http://bridge.local", "token": "secret-1"},
    }));
    CONFIG_CALLS.lock().unwrap().clear();
    send(
        &mut sock,
        json!({"type":"host.state","id":id(),"payload":{"api":"config"}}),
    )
    .await?;
    let _ = collect(&mut sock, Duration::from_millis(800)).await;
    {
        let calls = CONFIG_CALLS.lock().unwrap().clone();
        let op = |name: &str, key: &str| {
            calls.iter().any(|c| {
                c["payload"]["operation"] == name
                    && (key.is_empty()
                        || c["payload"]["arguments"]
                            == json!({"entryId":"0195f0aa-0000-7000-8000-000000000001","key":key}))
            })
        };
        r.check(
            "host.state for config makes the plugin read its entries, a value and a secret",
            op("entries", "") && op("get-string", "host") && op("get-secret", "token"),
            format!("{calls:?}"),
        );
    }

    // --- the plugin icon
    let inv = invoke("icons", "*", "describe", json!({}));
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    let described = res["payload"]["data"].clone();
    let icon_svg = std::fs::read(bundle.join("icon.svg"))?;
    r.check(
        "icons/describe names the manifest icon: svg media type, its size and hash",
        described["mimeType"] == "image/svg+xml"
            && described["byteLength"] == icon_svg.len()
            && described["contentHash"]
                .as_str()
                .is_some_and(|h| h.len() == 71 && h.starts_with("sha256:")),
        &res,
    );
    {
        let uploads = ICON_UPLOADS.lock().unwrap().clone();
        let begin = uploads.iter().find(|f| f["type"] == "asset.begin");
        r.check(
            "the icon goes up as an `icon` asset at connect, under the described hash",
            begin.is_some_and(|b| {
                b["payload"]["contentHash"] == described["contentHash"]
                    && b["payload"]["mimeType"] == "image/svg+xml"
                    && b["payload"]["totalBytes"] == icon_svg.len()
            }) && uploads.iter().any(|f| f["type"] == "asset.commit"),
            format!("{uploads:?}"),
        );
    }

    // --- a device: registration, a session with key images, a press, a transferred picture
    {
        let calls = DEVICE_CALLS.lock().unwrap().clone();
        let at = |api: &str, op: &str| {
            calls
                .iter()
                .position(|c| c["payload"]["api"] == api && c["payload"]["operation"] == op)
        };
        let (layout, device) = (at("layouts", "register"), at("devices", "register"));
        let layout_args = layout.map(|i| calls[i]["payload"]["arguments"]["layout"].clone());
        let device_args = device.map(|i| calls[i]["payload"]["arguments"]["device"].clone());
        r.check(
            "on connect the plugin registers its layout: a fixed 2x3 grid that asks for key images",
            layout_args.as_ref().is_some_and(|l| {
                let grid = &l["regions"][0]["grid"];
                l["id"] == "demo-pad"
                    && l["regions"][0]["kind"] == "grid"
                    && grid["rows"] == 2
                    && grid["columns"] == 3
                    && grid["keySize"] == json!({"width":72,"height":72})
                    && grid["keyImages"]["encoding"] == "jpeg"
                    && grid["keyImages"]["rotation"] == 180
                    && l["capabilities"]["visuals"]["screenSavers"] == false
            }),
            format!("{layout_args:?}"),
        );
        r.check(
            "then its device, under the layout id the host answered",
            layout < device
                && device_args.as_ref().is_some_and(|d| {
                    d["id"] == "DEMO-PAD-1"
                        && d["layoutReference"] == format!("{PLUGIN_ID}::demo-pad")
                        && d["presence"] == "Online"
                        && d["capabilities"]["keyCount"] == 6
                }),
            format!("{device_args:?}"),
        );
    }
    let inv = invoke("device-provider", "provider", "describe", json!({}));
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "device-provider/describe answers the provider and the devices it offers",
        res["correlationId"] == inv["id"]
            && res["payload"]["data"]["providerName"] == "Hello Rust"
            && res["payload"]["data"]["devices"][0]["id"] == "DEMO-PAD-1",
        &res,
    );
    let inv = invoke("layout-provider", "provider", "layouts", json!({}));
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "layout-provider/layouts answers the catalogue",
        res["correlationId"] == inv["id"]
            && res["payload"]["data"]["layouts"][0]["id"] == "demo-pad",
        &res,
    );

    let device_session = "0195f0aa-0000-7000-8000-00000000d5e5";
    let inv = invoke(
        "device-provider",
        "provider",
        "session.open",
        json!({"sessionId":device_session,"deviceId":"0195f0aa-0000-7000-8000-00000000d001",
               "providerDeviceId":"DEMO-PAD-1","keyImages":{"encoding":"jpeg","rotation":180}}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    {
        let calls = DEVICE_CALLS.lock().unwrap().clone();
        let fetched: Vec<Value> = calls
            .iter()
            .filter(|c| c["payload"]["operation"] == "key-image")
            .map(|c| c["payload"]["arguments"].clone())
            .collect();
        r.check(
            "session.open is accepted after the plugin fetched the picture of all six keys",
            res["correlationId"] == inv["id"]
                && res["payload"]["data"] == json!({"accepted":true})
                && fetched.len() == 6
                && fetched.iter().all(|a| a["sessionId"] == device_session)
                && fetched.last() == Some(&json!({"sessionId":device_session,"row":1,"column":2})),
            format!("{res} {fetched:?}"),
        );
    }
    let inv = invoke(
        "device-provider",
        "provider",
        "session.open",
        json!({"sessionId":"other","deviceId":"x","providerDeviceId":"NOT-A-PAD"}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "a session the provider refuses is answered rejected, with its reason, not as an error",
        res["correlationId"] == inv["id"]
            && res.get("error").is_none()
            && res["payload"]["data"] == json!({"accepted":false,"rejectionReason":"No such pad."}),
        &res,
    );

    let inv = invoke(
        "device-provider",
        "provider",
        "session.surface",
        json!({"sessionId":device_session,"surface":{
        "revision":1,
        "profile":{"id":"p1","name":"Demo pad"},
        "folder":{"id":"f1","name":"Root","parentId":null,"isRoot":true},
        "layout":{"rows":2,"columns":3,"widgetSpacing":0,"widgetBorderRadius":0,
                  "backgroundColor":"#000000","layoutReference":format!("{PLUGIN_ID}::demo-pad")},
        "widgets":[
            {"id":"w-light","type":"action-button","positionX":1,"positionY":0,"width":1,"height":1,
             "isPinned":false,"supportedInteractions":["Press","Release","ShortPress","LongPress"],
             "appearance":{"label":"Light","hasProviderIcon":false,"extraLabels":[],"extra":{}}},
            {"id":"w-clock","type":"clock","positionX":0,"positionY":1,"width":1,"height":1,
             "isPinned":false,"supportedInteractions":[]}
        ]}}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "session.surface is taken",
        res["type"] == "capability.result"
            && res["correlationId"] == inv["id"]
            && res.get("error").is_none(),
        &res,
    );

    let before = DEVICE_CALLS.lock().unwrap().len();
    let inv = invoke(
        "actions",
        "press-pad-key",
        "execute",
        json!({"parameters":{"row":0,"column":1}}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    {
        let calls = DEVICE_CALLS.lock().unwrap().clone();
        let sent: Vec<Value> = calls[before.min(calls.len())..]
            .iter()
            .map(|c| c["payload"]["arguments"].clone())
            .collect();
        r.check(
            "a key press reports Press then Release for the widget under that key",
            res["correlationId"] == inv["id"]
                && res.get("error").is_none()
                && sent
                    == [
                        json!({"sessionId":device_session,"kind":"Press","widgetId":"w-light"}),
                        json!({"sessionId":device_session,"kind":"Release","widgetId":"w-light"}),
                    ],
            format!("{res} {sent:?}"),
        );
    }
    let before = DEVICE_CALLS.lock().unwrap().len();
    let inv = invoke(
        "actions",
        "press-pad-key",
        "execute",
        json!({"parameters":{"row":1,"column":0}}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "a key over a widget that reacts to nothing reports nothing",
        res["correlationId"] == inv["id"]
            && res.get("error").is_some()
            && DEVICE_CALLS.lock().unwrap().len() == before,
        &res,
    );

    // A picture too large for a message: the push names a transfer, which follows.
    let picture: Vec<u8> = (0..=255u8).cycle().take(1500).collect();
    let picture_hash = {
        use sha2::{Digest, Sha256};
        let hex: String = Sha256::digest(&picture)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        format!("sha256:{hex}")
    };
    let inv = invoke(
        "device-provider",
        "provider",
        "session.key-images",
        json!({"sessionId":device_session,"images":[
            {"row":0,"column":0,"revision":2,"contentType":"image/jpeg","content":"AQIDBA=="},
            {"row":0,"column":0,"revision":1,"contentType":"image/jpeg","content":"AQ=="},
            {"row":1,"column":2,"revision":5,"contentType":"image/jpeg","transferId":"transfer-1"}
        ]}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "session.key-images is answered before the transfer it names arrives",
        res["type"] == "capability.result"
            && res["correlationId"] == inv["id"]
            && res.get("error").is_none(),
        &res,
    );
    {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let begin = json!({"type":"host.asset.begin","id":id(),"payload":{"assetId":"transfer-1","kind":"key-image",
            "mimeType":"image/jpeg","totalBytes":picture.len(),"contentHash":picture_hash}});
        send(&mut sock, begin.clone()).await?;
        let begin_ack = recv(&mut sock, t).await.unwrap_or_default();
        let mut acks = vec![];
        for (index, part) in picture.chunks(1000).enumerate() {
            let chunk = json!({"type":"host.asset.chunk","id":id(),"payload":{"assetId":"transfer-1","index":index,
                "data":STANDARD.encode(part)}});
            send(&mut sock, chunk.clone()).await?;
            acks.push((chunk, recv(&mut sock, t).await.unwrap_or_default()));
        }
        let commit =
            json!({"type":"host.asset.commit","id":id(),"payload":{"assetId":"transfer-1"}});
        send(&mut sock, commit.clone()).await?;
        let commit_ack = recv(&mut sock, t).await.unwrap_or_default();
        let acked = |step: &Value, ack: &Value| {
            ack["type"] == "host.asset.ack"
                && ack["correlationId"] == step["id"]
                && ack["payload"]["assetId"] == "transfer-1"
                && ack["payload"]["accepted"] == true
        };
        r.check(
            "each host.asset.* step is acknowledged, a chunk with its index, the commit after the hash check",
            acked(&begin, &begin_ack)
                && begin_ack["payload"].get("index").is_none()
                && acks.len() == 2
                && acks.iter().enumerate().all(|(i, (c, a))| acked(c, a) && a["payload"]["index"] == i)
                && acked(&commit, &commit_ack),
            format!("{begin_ack} {acks:?} {commit_ack}"),
        );
        let bad = json!({"type":"host.asset.commit","id":id(),"payload":{"assetId":"never-begun"}});
        send(&mut sock, bad.clone()).await?;
        let refused = recv(&mut sock, t).await.unwrap_or_default();
        r.check(
            "a step of a transfer that never began is refused, not accepted",
            refused["type"] == "host.asset.ack"
                && refused["correlationId"] == bad["id"]
                && refused["payload"]["accepted"] == false,
            &refused,
        );
    }
    let inv = invoke(
        "device-provider",
        "provider",
        "session.close",
        json!({"sessionId":device_session,"reason":"device removed"}),
    );
    send(&mut sock, inv.clone()).await?;
    let res = recv(&mut sock, t).await.unwrap_or_default();
    let inv = invoke(
        "actions",
        "press-pad-key",
        "execute",
        json!({"parameters":{"row":0,"column":1}}),
    );
    send(&mut sock, inv.clone()).await?;
    let pressed = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "session.close ends the session: a later key press has none to report to",
        res["type"] == "capability.result"
            && res.get("error").is_none()
            && pressed["correlationId"] == inv["id"]
            && pressed.get("error").is_some(),
        format!("{res} {pressed}"),
    );

    // --- events raised by a handler
    {
        let published = EVENTS.lock().unwrap().clone();
        r.check(
            "a handler's publish_event reaches the host as event.publish",
            published.first().is_some_and(|e| {
                e["payload"]
                    == json!({"eventId":"light-toggled","parameters":{"light":"kitchen","on":true}})
            }),
            format!("{published:?}"),
        );
    }

    // --- logs forwarded to the host
    // The plugin sends its logs every 2 s; give the last ones (the config read) time.
    let logged = |prefix: &str| {
        LOGS.lock().unwrap().iter().any(|b| {
            b["payload"]["events"].as_array().is_some_and(|e| {
                e.iter().any(|e| {
                    e["renderedMessage"]
                        .as_str()
                        .is_some_and(|m| m.starts_with(prefix))
                })
            })
        })
    };
    let wait_until = Instant::now() + Duration::from_secs(4);
    while !(logged("bridge configured") && logged("pad session closed"))
        && Instant::now() < wait_until
    {
        let _ = collect(&mut sock, Duration::from_millis(250)).await;
    }
    {
        // What the device provider was told, in the order it logged it.
        let batches = LOGS.lock().unwrap().clone();
        let pad: Vec<&str> = batches
            .iter()
            .flat_map(|b| b["payload"]["events"].as_array().into_iter().flatten())
            .filter_map(|e| e["renderedMessage"].as_str())
            .filter(|m| m.starts_with("pad "))
            .collect();
        let expected = [
            "pad session opened key_images=true",
            "pad key 0,0 r1 bytes=2",
            "pad key 0,1 r1 bytes=2",
            "pad key 0,2 r1 bytes=2",
            "pad key 1,0 r1 bytes=2",
            "pad key 1,1 r1 bytes=2",
            "pad key 1,2 r1 bytes=2",
            "pad surface revision=1 widgets=2",
            "pad key 0,0 r2 bytes=4",
            "pad key 1,2 r5 bytes=1500",
            "pad session closed reason=device removed",
        ];
        r.check(
            "the provider saw the session in order: first paint, the surface, newer pictures only, the close",
            pad == expected,
            format!("{pad:?}"),
        );
    }
    {
        let batches = LOGS.lock().unwrap().clone();
        let events: Vec<&Value> = batches
            .iter()
            .flat_map(|b| b["payload"]["events"].as_array().into_iter().flatten())
            .collect();
        let toggled = events.iter().find(|e| {
            e["renderedMessage"]
                .as_str()
                .is_some_and(|m| m.starts_with("toggled"))
        });
        r.check(
            "log.publish forwards a handler's tracing event, with its fields",
            toggled.is_some_and(|e| {
                e["level"] == "information"
                    && e["sourceContext"] == "hello_plugin"
                    && e["properties"]["light"] == "kitchen"
                    && e["timestamp"].is_string()
            }),
            format!("{} batches, {:?}", batches.len(), toggled),
        );
        let configured = events.iter().find(|e| {
            e["renderedMessage"]
                .as_str()
                .is_some_and(|m| m.starts_with("bridge configured"))
        });
        r.check(
            "the plugin read the stored entry: its value, and that a secret is there",
            configured.is_some_and(|e| {
                e["properties"]["host"] == "Some(\"http://bridge.local\")"
                    && e["properties"]["has_token"] == "true"
                    && !e.to_string().contains("secret-1")
            }),
            format!("{configured:?}"),
        );
        r.check(
            "log batches stay within 64 events",
            !batches.is_empty()
                && batches.iter().all(|b| {
                    b["payload"]["events"]
                        .as_array()
                        .is_some_and(|e| e.len() <= 64)
                }),
            batches.len(),
        );
    }

    // --- a device session the host opened before it knew the layout
    {
        let before = DEVICE_CALLS.lock().unwrap().len();
        let inv = invoke(
            "device-provider",
            "provider",
            "session.open",
            json!({"sessionId":"early-session","deviceId":"0195f0aa-0000-7000-8000-00000000d001",
                   "providerDeviceId":"DEMO-PAD-1"}),
        );
        send(&mut sock, inv.clone()).await?;
        let res = recv(&mut sock, t).await.unwrap_or_default();
        let _ = collect(&mut sock, Duration::from_millis(500)).await;
        let calls = DEVICE_CALLS.lock().unwrap().clone();
        let sent: Vec<String> = calls[before.min(calls.len())..]
            .iter()
            .map(|c| {
                let p = &c["payload"];
                let args = &p["arguments"];
                let subject = [
                    &args["layout"]["id"],
                    &args["device"]["id"],
                    &args["deviceId"],
                ]
                .into_iter()
                .find_map(Value::as_str)
                .unwrap_or("-");
                format!(
                    "{}/{} {subject}",
                    p["api"].as_str().unwrap_or_default(),
                    p["operation"].as_str().unwrap_or_default()
                )
            })
            .collect();
        r.check(
            "a session without key images for a layout that asks for them: the plugin offers the device again",
            res["payload"]["data"] == json!({"accepted":true})
                && sent
                    == [
                        "layouts/register demo-pad",
                        "devices/unregister DEMO-PAD-1",
                        "devices/register DEMO-PAD-1",
                    ],
            format!("{res} {sent:?}"),
        );
        let close = invoke(
            "device-provider",
            "provider",
            "session.close",
            json!({"sessionId":"early-session","reason":"unregistered"}),
        );
        send(&mut sock, close).await?;
        let _ = recv(&mut sock, t).await;
    }

    // --- health endpoint
    let http = reqwest::Client::new();
    let st = |p: &'static str| {
        let (http, health) = (http.clone(), health.clone());
        async move {
            http.get(format!("{health}{p}"))
                .send()
                .await
                .map(|r| r.status().as_u16())
                .unwrap_or(0)
        }
    };
    r.check(
        "/_macrodeck/health is 200",
        st("/_macrodeck/health").await == 200,
        "",
    );
    r.check(
        "/_macrodeck/ready is 200 with a session",
        st("/_macrodeck/ready").await == 200,
        "",
    );
    r.check(
        "unmapped /_macrodeck/* is 404",
        st("/_macrodeck/nope").await == 404,
        "",
    );
    let info: Value = http
        .get(format!("{health}/_macrodeck/info"))
        .send()
        .await?
        .json()
        .await
        .unwrap_or_default();
    r.check(
        "/_macrodeck/info reports id and negotiated version",
        info["id"] == PLUGIN_ID && info["protocolVersion"] == 3,
        &info,
    );

    // --- disconnect and resume
    drop(sock); // abrupt: no close frame
    let mut sock = tokio::time::timeout(Duration::from_secs(10), sockets.recv())
        .await?
        .expect("plugin reconnected");
    let hello = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "reconnect resumes with resumeSessionId",
        hello["payload"]["resumeSessionId"] == SESSION_ID,
        &hello,
    );
    r.check(
        "resume reuses the session (no second POST)",
        shared.session_requests.lock().unwrap().len() == 1,
        "",
    );
    send(&mut sock, json!({"type":"session.welcome","id":id(),"correlationId":hello["id"],"payload":{"sessionId":SESSION_ID,"resumed":true}})).await?;
    let inv = invoke("actions", "say-hello", "describe", json!({}));
    send(&mut sock, inv.clone()).await?;
    // The plugin registers its UI resources again on every session; on a resume the host
    // still holds the bytes and answers the handle without an upload.
    let (mut res, mut reregistered, mut uploaded) = (Value::Null, vec![], false);
    let deadline = Instant::now() + t;
    while res.is_null() || reregistered.is_empty() {
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        let Some(m) = recv(&mut sock, left).await else {
            break;
        };
        if m["correlationId"] == inv["id"] {
            res = m;
        } else if m["type"] == "host.invoke" && m["payload"]["operation"] == "register-resource" {
            let args = &m["payload"]["arguments"];
            reregistered.push(args["name"].as_str().unwrap_or_default().to_string());
            let data = json!({"resource":{"resourceId":"res-1","contentHash":args["contentHash"],
                                          "mediaType":"image/png","byteLength":600}});
            send(&mut sock, json!({"type":"host.result","id":id(),"correlationId":m["id"],"payload":{"data":data}})).await?;
        } else if m["type"] == "asset.begin" {
            uploaded = true;
        }
    }
    r.check(
        "resumed session serves invokes without re-declaring",
        res["type"] == "capability.result" && res["correlationId"] == inv["id"],
        &res,
    );
    r.check(
        "a new session gets the plugin's UI resources again, without an upload",
        reregistered == ["hello-tile"] && !uploaded,
        format!("{reregistered:?}, uploaded: {uploaded}"),
    );

    // --- supervisor stop
    send(
        &mut sock,
        json!({"type":"session.goodbye","id":id(),"payload":{"reason":"stopping"}}),
    )
    .await?;
    sock.send(Message::Close(Some(CloseFrame {
        code: 4004,
        reason: "".into(),
    })))
    .await?;
    let exit = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
    r.check(
        "goodbye + 4004 -> plugin exits cleanly",
        matches!(exit, Ok(Ok(s)) if s.success()),
        format!("{exit:?}"),
    );

    // --- host-process watch: plugin must stop when its host pid dies
    let mut fake_host = tokio::process::Command::new("cmd")
        .args(["/C", "ping -n 60 127.0.0.1 >NUL"])
        .kill_on_drop(true)
        .spawn()?;
    let fake_pid = fake_host.id().unwrap();
    let mut orphan = tokio::process::Command::new(&exe)
        .env("MACRO_DECK_PLUGIN_MODE", "Managed")
        .env("MACRO_DECK_PLUGIN_HOST_URL", "http://127.0.0.1:9") // nothing listens: plugin keeps retrying
        .env("MACRO_DECK_PLUGIN_ID", PLUGIN_ID)
        .env("MACRO_DECK_PLUGIN_SECRET", SECRET)
        .env("MACRO_DECK_PLUGIN_HOST_PROCESS_ID", fake_pid.to_string())
        .env("RUST_LOG", "warn")
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    tokio::time::sleep(Duration::from_secs(2)).await;
    r.check(
        "plugin keeps running while its host lives",
        orphan.try_wait()?.is_none(),
        "",
    );
    fake_host.kill().await?;
    let exit = tokio::time::timeout(Duration::from_secs(6), orphan.wait()).await;
    r.check(
        "plugin exits once its host pid is gone",
        matches!(exit, Ok(Ok(_))),
        format!("{exit:?}"),
    );

    println!("\nPassed: {}, Failed: {}", r.pass, r.fail);
    std::process::exit(if r.fail == 0 { 0 } else { 1 });
}
