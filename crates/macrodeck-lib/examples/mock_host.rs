//! A scripted stand-in for the Macro Deck supervisor + host, to exercise the spike end to end.
//! Usage: mock-host <path-to-plugin-exe>

use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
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
        .map(|c| json!({"kind": c["kind"], "accepted": true, "negotiatedVersion": 1}))
        .collect();
    let max = body["requestedVersion"]["maximum"]
        .as_i64()
        .unwrap_or(1)
        .min(3);
    (
        StatusCode::CREATED,
        Json(json!({
            "sessionId": SESSION_ID, "sessionToken": TOKEN, "negotiatedVersion": max, "capabilities": caps,
            "limits": {"maxMessageBytes": 262144, "maxConcurrentInvocations": 32},
            "timeouts": {"handshakeMs": 10000}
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

/// Next JSON envelope from the plugin, answering its pings on the way.
async fn recv(sock: &mut WebSocket, within: Duration) -> Option<Value> {
    let deadline = Instant::now() + within;
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        match tokio::time::timeout(left, sock.recv()).await {
            Ok(Some(Ok(Message::Text(t)))) => {
                let v: Value = serde_json::from_str(&t).ok()?;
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
        r.check(
            "session request declares two actions",
            req["capabilities"].as_array().map(Vec::len) == Some(2),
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
    let decl = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "capability.declare follows welcome",
        decl["type"] == "capability.declare",
        &decl,
    );
    send(&mut sock, json!({"type":"capability.declare.ack","id":id(),"correlationId":decl["id"],
        "payload":{"capabilities":[{"kind":"actions","accepted":true,"negotiatedVersion":1},{"kind":"actions","accepted":true,"negotiatedVersion":1}]}})).await?;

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
            && actions.len() == 2
            && actions[0]["parameters"][0]["type"] == "Text",
        &res,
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
        "execute answers accepted after host.result",
        res["correlationId"] == inv["id"] && res["payload"]["data"]["accepted"] == true,
        &res,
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
    let res = recv(&mut sock, t).await.unwrap_or_default();
    r.check(
        "resumed session serves invokes without re-declaring",
        res["type"] == "capability.result" && res["correlationId"] == inv["id"],
        &res,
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
