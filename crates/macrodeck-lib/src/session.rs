// session.rs — the Macro Deck session: HTTP bootstrap, the WebSocket, reconnect/resume,
// and capability dispatch. Internal; plugin code never sees it.

use crossbeam_channel::Sender;
use deck_core::Context;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tokio::sync::{Semaphore, mpsc};
use tokio_tungstenite::tungstenite::{
    Message, client::IntoClientRequest, http::HeaderValue, protocol::frame::coding::CloseCode,
};
use tokio_util::sync::CancellationToken;

use crate::action_registry::ActionRegistry;
use crate::actions::{CancelToken, ExecuteRequest};
use crate::bus::{RuntimeMsg, SessionEvent};
use crate::health::SessionStatus;
use crate::launch::{LaunchConfig, Mode};
use crate::md_protocol::MdClient;
use crate::md_protocol::wire::{self as p, Envelope, ProtocolError, codes};

const DEFAULT_RESUME_WINDOW: Duration = Duration::from_secs(60);
const PING_INTERVAL: Duration = Duration::from_secs(20);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CONCURRENT: usize = 32;
const MAX_AUTH_FAILURES: u32 = 3;

pub(crate) struct SessionDeps {
    pub(crate) cfg: LaunchConfig,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) registry: Arc<ActionRegistry>,
    pub(crate) cx: Context,
    pub(crate) client: MdClient,
    pub(crate) events: Sender<RuntimeMsg>,
    pub(crate) status: Arc<SessionStatus>,
    pub(crate) shutdown: CancellationToken,
}

struct Session {
    id: String,
    token: String,
    version: i32,
    resume_window: Duration,
    dropped_at: Option<Instant>,
}

enum SocketEnd {
    Stop,
    NewSession,
    Dropped,
}

enum CreateError {
    Retry(anyhow::Error),
    Fatal(String),
}

/// Run sessions until the plugin should stop.
pub(crate) async fn run(d: SessionDeps) -> anyhow::Result<()> {
    let d = Arc::new(d);
    let http = reqwest::Client::new();
    let mut session: Option<Session> = None;
    let mut backoff = Duration::from_secs(1);
    let mut auth_failures = 0u32;

    loop {
        if d.shutdown.is_cancelled() {
            return Ok(());
        }
        let resuming = matches!(&session, Some(s) if s.dropped_at.is_some_and(|t| t.elapsed() < s.resume_window));
        if !resuming {
            match create_session(&d, &http, &mut auth_failures).await {
                Ok(s) => {
                    auth_failures = 0;
                    session = Some(s);
                }
                Err(CreateError::Fatal(reason)) => {
                    tracing::error!("fatal protocol error, giving up: {reason}");
                    d.status.faulted.store(true, Ordering::Relaxed);
                    if d.cfg.mode == Mode::Managed {
                        return Ok(()); // StopApplicationOnFatalProtocolError: on when managed
                    }
                    d.shutdown.cancelled().await; // self-registering: stay up, report Faulted
                    return Ok(());
                }
                Err(CreateError::Retry(e)) => {
                    tracing::warn!("session creation failed: {e:#}");
                    if !sleep_backoff(&mut backoff, &d.shutdown).await {
                        return Ok(());
                    }
                    continue;
                }
            }
        }

        let s = session.as_mut().expect("session set");
        let end = run_socket(&d, s, resuming).await;
        if d.status.ready.swap(false, Ordering::Relaxed) {
            let _ = d.events.send(RuntimeMsg::Session(SessionEvent::Lost));
        }
        d.client.detach();
        match end {
            Ok(SocketEnd::Stop) => return Ok(()),
            Ok(SocketEnd::NewSession) => session = None,
            Ok(SocketEnd::Dropped) => {
                s.dropped_at.get_or_insert_with(Instant::now);
                backoff = Duration::from_secs(1);
                if !sleep_backoff(&mut backoff, &d.shutdown).await {
                    return Ok(());
                }
            }
            Err(e) => {
                tracing::warn!("socket error: {e:#}");
                s.dropped_at.get_or_insert_with(Instant::now);
                if !sleep_backoff(&mut backoff, &d.shutdown).await {
                    return Ok(());
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// HTTP bootstrap
// ---------------------------------------------------------------------------

async fn create_session(
    d: &SessionDeps,
    http: &reqwest::Client,
    auth_failures: &mut u32,
) -> Result<Session, CreateError> {
    match try_create_session(d, http).await {
        Ok(s) => Ok(s),
        Err((Some(422), body)) => Err(CreateError::Fatal(format!(
            "version negotiation failed: {body}"
        ))),
        Err((Some(401), body)) => {
            *auth_failures += 1;
            if *auth_failures >= MAX_AUTH_FAILURES {
                Err(CreateError::Fatal(format!(
                    "authentication failed {auth_failures} times: {body}"
                )))
            } else {
                Err(CreateError::Retry(anyhow::anyhow!("401 {body}")))
            }
        }
        Err((status, body)) => Err(CreateError::Retry(anyhow::anyhow!("{status:?} {body}"))),
    }
}

async fn try_create_session(
    d: &SessionDeps,
    http: &reqwest::Client,
) -> Result<Session, (Option<u16>, String)> {
    let err = |e: reqwest::Error| (None, e.to_string());
    let req = p::SessionRequest {
        requested_version: p::VersionRange {
            minimum: p::MIN_VERSION,
            maximum: p::MAX_VERSION,
        },
        capabilities: d.registry.declared(),
        declared_name: Some(d.name.clone()),
        declared_version: Some(d.version.clone()),
        sdk: Some(json!({ "sdkVersion": "3.0.0", "deprecatedApis": [] })),
    };
    let resp = http
        .post(format!("{}/api/plugins/sessions", d.cfg.host_url))
        .header("X-MacroDeck-Plugin-Id", &d.cfg.plugin_id)
        .header("X-MacroDeck-Plugin-Secret", &d.cfg.secret)
        .json(&req)
        .send()
        .await
        .map_err(err)?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err((Some(status.as_u16()), body));
    }
    let r: p::SessionResponse = resp.json().await.map_err(err)?;
    let resume_window = r.timeouts["sessionResumeWindow"]
        .as_str()
        .and_then(parse_timespan)
        .unwrap_or(DEFAULT_RESUME_WINDOW);
    tracing::info!(session = %r.session_id, version = r.negotiated_version, ?resume_window, "session created");
    Ok(Session {
        id: r.session_id,
        token: r.session_token,
        version: r.negotiated_version,
        resume_window,
        dropped_at: None,
    })
}

/// Parses a .NET TimeSpan in its "c" format: `[-][d.]hh:mm:ss[.fffffff]`.
fn parse_timespan(s: &str) -> Option<Duration> {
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
// WebSocket
// ---------------------------------------------------------------------------

async fn run_socket(
    d: &Arc<SessionDeps>,
    s: &mut Session,
    resuming: bool,
) -> anyhow::Result<SocketEnd> {
    let ws_url = format!("{}/plugins/ws", d.cfg.host_url.replacen("http", "ws", 1));
    let mut req = ws_url.into_client_request()?;
    req.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {}", s.token))?,
    );
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_static(p::SUBPROTOCOL),
    );

    let ws = match tokio_tungstenite::connect_async(req).await {
        Ok((ws, _)) => ws,
        Err(tokio_tungstenite::tungstenite::Error::Http(r)) if r.status() == 401 => {
            tracing::info!("upgrade refused with 401, opening a new session");
            return Ok(SocketEnd::NewSession);
        }
        Err(e) => return Err(e.into()),
    };
    let (mut sink, mut stream) = ws.split();

    // Writer task: every outbound frame goes through one channel; `close` flushes, then closes.
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
    let close = CancellationToken::new();
    let writer = {
        let close = close.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    m = out_rx.recv() => match m {
                        Some(t) => if sink.send(Message::text(t)).await.is_err() { break },
                        None => break,
                    },
                    _ = close.cancelled() => {
                        while let Ok(t) = out_rx.try_recv() {
                            let _ = sink.send(Message::text(t)).await;
                        }
                        break;
                    }
                }
            }
            let _ = sink.send(Message::Close(None)).await;
            let _ = sink.close().await;
        })
    };
    let send = |e: Envelope| {
        let _ = out_tx.send(e.to_json());
    };

    // ---- handshake ----
    let mut hello = json!({ "protocolVersion": s.version, "sessionId": s.id });
    if resuming {
        hello["resumeSessionId"] = json!(s.id);
    }
    if let Some(i) = &d.cfg.instance_id {
        hello["instanceId"] = json!(i);
    }
    let mut hello_env = Envelope::new("session.hello", Some(hello));
    hello_env.protocol_version = Some(s.version);
    let hello_id = hello_env.id.clone();
    send(hello_env);

    let welcome = tokio::time::timeout(HANDSHAKE_TIMEOUT, async {
        while let Some(msg) = stream.next().await {
            match msg? {
                Message::Text(t) => {
                    return Ok::<_, anyhow::Error>(Some(serde_json::from_str::<Envelope>(&t)?));
                }
                Message::Close(_) => return Ok(None),
                _ => continue,
            }
        }
        Ok(None)
    })
    .await
    .map_err(|_| anyhow::anyhow!("handshake timed out"))??;
    let Some(welcome) = welcome else {
        return Ok(SocketEnd::Dropped);
    };
    if let Some(err) = welcome.error {
        tracing::warn!("handshake refused: {err}");
        return Ok(if err.code == codes::SESSION_NOT_RESUMABLE {
            SocketEnd::NewSession
        } else {
            SocketEnd::Stop
        });
    }
    if welcome.ty != "session.welcome"
        || welcome.correlation_id.as_deref() != Some(hello_id.as_str())
    {
        anyhow::bail!("expected session.welcome, got {}", welcome.ty);
    }
    let resumed = welcome
        .payload
        .as_ref()
        .and_then(|p| p["resumed"].as_bool())
        .unwrap_or(false);
    tracing::info!(resumed, "session open");
    s.dropped_at = None;
    d.client.attach(out_tx.clone());
    d.status.ready.store(true, Ordering::Relaxed);
    d.status
        .negotiated_version
        .store(s.version, Ordering::Relaxed);
    let _ = d.events.send(RuntimeMsg::Session(SessionEvent::Opened {
        resumed,
        negotiated_version: s.version,
    }));
    if !resumed {
        // Complete re-declaration on the open socket (not a delta).
        send(Envelope::new(
            "capability.declare",
            Some(json!({ "capabilities": d.registry.declared() })),
        ));
    }

    // ---- message loop ----
    let in_flight: Arc<std::sync::Mutex<HashMap<String, CancellationToken>>> = Arc::default();
    let limiter = Arc::new(Semaphore::new(MAX_CONCURRENT));
    let mut ping = tokio::time::interval(PING_INTERVAL);
    ping.tick().await;

    let end = loop {
        tokio::select! {
            _ = d.shutdown.cancelled() => {
                send(Envelope::new("session.goodbye", Some(json!({ "reason": "plugin shutting down" }))));
                break SocketEnd::Stop;
            }
            _ = ping.tick() => send(Envelope::new("session.ping", None)),
            msg = stream.next() => {
                let msg = match msg {
                    None => break SocketEnd::Dropped,
                    Some(Err(e)) => { tracing::warn!("socket read: {e}"); break SocketEnd::Dropped }
                    Some(Ok(m)) => m,
                };
                let text = match msg {
                    Message::Text(t) => t,
                    Message::Close(frame) => break close_outcome(frame.map(|f| f.code)),
                    _ => continue,
                };
                let env: Envelope = match serde_json::from_str(&text) {
                    Ok(e) => e,
                    Err(e) => {
                        send(Envelope::error_reply("protocol.error", None,
                            ProtocolError::new(codes::MALFORMED_ENVELOPE, &format!("The message envelope could not be parsed. ({e})"))));
                        continue;
                    }
                };
                if let Some(end) = dispatch(d, env, &out_tx, &in_flight, &limiter, &send) {
                    break end;
                }
            }
        }
    };

    for t in in_flight.lock().unwrap().values() {
        t.cancel();
    }
    d.client.detach();
    close.cancel();
    drop(out_tx);
    let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
    Ok(end)
}

fn dispatch(
    d: &Arc<SessionDeps>,
    env: Envelope,
    out: &mpsc::UnboundedSender<String>,
    in_flight: &Arc<std::sync::Mutex<HashMap<String, CancellationToken>>>,
    limiter: &Arc<Semaphore>,
    send: &impl Fn(Envelope),
) -> Option<SocketEnd> {
    match env.ty.as_str() {
        "session.ping" => send(Envelope::reply("session.pong", &env.id, None)),
        "session.pong" | "session.welcome" | "flow.pause" | "flow.resume" => {
            // flow.pause would gate non-exempt outbound types (event.publish, logs); none sent yet.
            tracing::debug!(ty = %env.ty, "noted");
        }
        "session.goodbye" => {
            tracing::info!("host said goodbye");
            return Some(SocketEnd::Stop);
        }
        "capability.declare.ack" => {
            let accepted = env
                .payload
                .as_ref()
                .and_then(|p| p["capabilities"].as_array())
                .map(|a| {
                    a.iter()
                        .filter(|c| c["accepted"].as_bool() == Some(true))
                        .count()
                })
                .unwrap_or(0);
            d.status.accepted.store(accepted, Ordering::Relaxed);
        }
        "host.state" => {
            let mut payload = env.payload.unwrap_or(Value::Null);
            let api = payload["api"].as_str().unwrap_or_default().to_string();
            let data = payload
                .get_mut("data")
                .map(Value::take)
                .unwrap_or(Value::Null);
            let _ = d.events.send(RuntimeMsg::HostState { api, data });
        }
        "host.result" | "protocol.error" if env.correlation_id.is_some() => {
            let corr = env.correlation_id.clone().unwrap();
            let reply = match env.error.clone() {
                Some(e) => Err(e),
                None => Ok(env
                    .payload
                    .clone()
                    .and_then(|mut p| p.get_mut("data").map(Value::take))
                    .unwrap_or(Value::Null)),
            };
            if !d.client.deliver(&corr, reply) && env.ty == "protocol.error" {
                tracing::warn!(error = ?env.error, "protocol.error from host");
            }
        }
        "protocol.error" => tracing::warn!(error = ?env.error, "protocol.error from host"),
        "capability.cancel" => {
            if let Some(t) = env
                .correlation_id
                .as_ref()
                .and_then(|c| in_flight.lock().unwrap().get(c).cloned())
            {
                t.cancel();
            }
        }
        "capability.invoke" => spawn_invoke(d, env, out.clone(), in_flight, limiter),
        _ => send(Envelope::error_reply(
            "protocol.error",
            Some(&env.id),
            ProtocolError::new(
                codes::UNKNOWN_MESSAGE_TYPE,
                "The message type is not recognised.",
            ),
        )),
    }
    None
}

// ---------------------------------------------------------------------------
// Capability invocations
// ---------------------------------------------------------------------------

fn spawn_invoke(
    d: &Arc<SessionDeps>,
    env: Envelope,
    out: mpsc::UnboundedSender<String>,
    in_flight: &Arc<std::sync::Mutex<HashMap<String, CancellationToken>>>,
    limiter: &Arc<Semaphore>,
) {
    let cancel = CancellationToken::new();
    in_flight
        .lock()
        .unwrap()
        .insert(env.id.clone(), cancel.clone());
    let (d, in_flight, limiter) = (d.clone(), in_flight.clone(), limiter.clone());
    tokio::spawn(async move {
        let _permit = limiter.acquire_owned().await;
        d.status.in_flight.fetch_add(1, Ordering::Relaxed);
        let deadline = Duration::from_millis(env.deadline_ms.unwrap_or(30_000));
        let handler_cancel = CancelToken::default();
        let cancelled = || {
            Err(ProtocolError::new(
                codes::CANCELLED,
                "The operation was cancelled.",
            ))
        };
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => cancelled(),
            // A handler that returned *because* it saw the cancel still reports CANCELLED.
            r = invoke(&d, &env, handler_cancel.clone()) => if cancel.is_cancelled() { cancelled() } else { r },
            _ = tokio::time::sleep(deadline) => Err(ProtocolError::new(codes::TIMEOUT, "The operation timed out.")),
        };
        // Tell a still-running blocking handler to give up (no-op if it finished).
        handler_cancel.cancel();

        let reply = match result {
            Ok(data) => {
                let mut r =
                    Envelope::reply("capability.result", &env.id, Some(json!({ "data": data })));
                r.protocol_version = env.protocol_version;
                r
            }
            Err(e) => Envelope::error_reply("capability.result", Some(&env.id), e),
        };
        let _ = out.send(reply.to_json());
        in_flight.lock().unwrap().remove(&env.id);
        d.status.in_flight.fetch_sub(1, Ordering::Relaxed);
    });
}

async fn invoke(
    d: &SessionDeps,
    env: &Envelope,
    cancel: CancelToken,
) -> Result<Value, ProtocolError> {
    let inv: p::CapabilityInvoke = env
        .payload
        .clone()
        .ok_or_else(|| ProtocolError::new(codes::INVALID_PAYLOAD, "missing payload"))
        .and_then(|v| {
            serde_json::from_value(v)
                .map_err(|e| ProtocolError::new(codes::INVALID_PAYLOAD, &e.to_string()))
        })?;

    match (inv.kind.as_str(), inv.operation.as_str()) {
        ("actions", "describe") => Ok(d.registry.describe()),
        ("actions", "execute") => {
            let action = d
                .registry
                .get(&inv.local_id)
                .ok_or_else(|| ProtocolError::new(codes::INVALID_PAYLOAD, "unknown action"))?;
            let req = ExecuteRequest::from_wire(&inv.arguments.unwrap_or(Value::Null), cancel);
            let cx = d.cx.clone();
            match tokio::task::spawn_blocking(move || action.execute(&cx, &req)).await {
                Ok(r) => Ok(r.to_wire()),
                Err(e) => {
                    tracing::error!("action {} panicked: {e}", inv.local_id);
                    Err(ProtocolError::new(
                        codes::INTERNAL_ERROR,
                        "An internal error occurred.",
                    ))
                }
            }
        }
        _ => Err(ProtocolError {
            code: codes::CAPABILITY_UNSUPPORTED.into(),
            message: "The capability kind is not supported.".into(),
            details: Some(HashMap::from([
                ("kind".into(), inv.kind),
                ("operation".into(), inv.operation),
            ])),
            retryable: false,
        }),
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn close_outcome(code: Option<CloseCode>) -> SocketEnd {
    let code: u16 = code.map(u16::from).unwrap_or(1005);
    tracing::info!(code, "socket closed by host");
    match code {
        p::close::SESSION_REPLACED
        | p::close::VERSION_UNSUPPORTED
        | p::close::SUPERVISOR_STOP
        | p::close::CAPABILITIES_REJECTED => SocketEnd::Stop,
        p::close::SESSION_EXPIRED | p::close::AUTH_FAILED => SocketEnd::NewSession,
        _ => SocketEnd::Dropped, // includes 1013 QUEUE_OVERFLOW: reconnect
    }
}

/// Full-jitter exponential backoff, 1 s initial, 30 s max. Returns false when shut down meanwhile.
async fn sleep_backoff(backoff: &mut Duration, shutdown: &CancellationToken) -> bool {
    let jitter = (uuid::Uuid::now_v7().as_u128() % 1000) as f64 / 1000.0;
    let wait = backoff.mul_f64(jitter.max(0.05));
    *backoff = (*backoff * 2).min(Duration::from_secs(30));
    tokio::select! {
        _ = shutdown.cancelled() => false,
        _ = tokio::time::sleep(wait) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::parse_timespan;
    use std::time::Duration;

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
}
