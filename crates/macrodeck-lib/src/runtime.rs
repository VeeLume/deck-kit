//! Session runtime: bootstrap over HTTP, the WebSocket session, dispatch, reconnect/resume.

use crate::actions::{Action, ActionCx, outcome_json};
use crate::health::{self, Info, SessionStatus};
use crate::host_watch;
use crate::launch::{LaunchConfig, Mode};
use crate::protocol::{self as p, Envelope, ProtocolError, codes};
use anyhow::Context as _;
use dashmap::DashMap;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tokio::sync::{Semaphore, mpsc, oneshot};
use tokio_tungstenite::tungstenite::{
    Message, client::IntoClientRequest, http::HeaderValue, protocol::frame::coding::CloseCode,
};
use tokio_util::sync::CancellationToken;

const RESUME_WINDOW: Duration = Duration::from_secs(60);
const PING_INTERVAL: Duration = Duration::from_secs(20);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CONCURRENT: usize = 32;

type Pending = Arc<DashMap<String, oneshot::Sender<Result<Value, ProtocolError>>>>;

/// Plugin → host calls (`host.invoke`), usable from inside a capability handler.
#[derive(Clone)]
pub struct Host {
    out: mpsc::UnboundedSender<Message>,
    pending: Pending,
}

impl Host {
    pub async fn invoke(
        &self,
        api: &str,
        operation: &str,
        arguments: Option<Value>,
    ) -> Result<Value, ProtocolError> {
        let mut payload = json!({ "api": api, "operation": operation });
        if let Some(a) = arguments {
            payload["arguments"] = a;
        }
        let env = Envelope::new("host.invoke", Some(payload));
        let (tx, rx) = oneshot::channel();
        self.pending.insert(env.id.clone(), tx);
        let id = env.id.clone();
        if self.out.send(Message::text(env.to_json())).is_err() {
            self.pending.remove(&id);
            return Err(ProtocolError::new(codes::INTERNAL_ERROR, "session closed"));
        }
        match tokio::time::timeout(Duration::from_secs(30), rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err(ProtocolError::new(codes::CANCELLED, "session dropped")),
            Err(_) => {
                self.pending.remove(&id);
                let cancel =
                    Envelope::reply("host.cancel", &id, Some(json!({ "reason": "timeout" })));
                let _ = self.out.send(Message::text(cancel.to_json()));
                Err(ProtocolError::new(codes::TIMEOUT, "host.invoke timed out"))
            }
        }
    }
}

pub struct Plugin {
    name: String,
    version: String,
    actions: Vec<Action>,
}

struct Session {
    id: String,
    token: String,
    version: i32,
    resume_window: Duration,
    dropped_at: Option<Instant>,
}

/// Why session creation failed: retry with backoff, or give up for good.
enum CreateError {
    Retry(anyhow::Error),
    Fatal(String),
}

const MAX_AUTH_FAILURES: u32 = 3;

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

enum SocketEnd {
    Stop,
    NewSession,
    Dropped,
}

impl Plugin {
    pub fn new(name: &str, version: &str) -> Self {
        Self {
            name: name.into(),
            version: version.into(),
            actions: vec![],
        }
    }

    pub fn action(mut self, a: Action) -> Self {
        self.actions.push(a);
        self
    }

    fn declared(&self) -> Vec<p::DeclaredCapability> {
        self.actions
            .iter()
            .map(|a| p::DeclaredCapability {
                kind: "actions".into(),
                local_id: a.id.clone(),
                version_range: p::VersionRange {
                    minimum: 1,
                    maximum: 1,
                },
                display_name: Some(a.display_name().into()),
            })
            .collect()
    }

    pub async fn run(self) -> anyhow::Result<()> {
        let cfg = LaunchConfig::from_env()?;
        let shutdown = CancellationToken::new();
        let status = Arc::new(SessionStatus::default());
        let info = Arc::new(Info {
            plugin_id: cfg.plugin_id.clone(),
            name: self.name.clone(),
            version: self.version.clone(),
            mode: format!("{:?}", cfg.mode),
        });

        if let Some(addr) = cfg.health_addr {
            let (s, i) = (status.clone(), info.clone());
            tokio::spawn(async move {
                if let Err(e) = health::serve(addr, s, i).await {
                    tracing::error!("health endpoint failed: {e:#}");
                }
            });
        }
        if cfg.mode == Mode::Managed
            && let Some(pid) = cfg.host_pid
        {
            tokio::spawn(host_watch::watch(pid, shutdown.clone()));
        }

        let me = Arc::new(self);
        let http = reqwest::Client::new();
        let mut session: Option<Session> = None;
        let mut backoff = Duration::from_secs(1);
        let mut auth_failures = 0u32;

        loop {
            if shutdown.is_cancelled() {
                return Ok(());
            }
            let resuming = matches!(&session, Some(s) if s.dropped_at.is_some_and(|t| t.elapsed() < s.resume_window));
            if !resuming {
                match me.create_session(&http, &cfg, &mut auth_failures).await {
                    Ok(s) => {
                        auth_failures = 0;
                        session = Some(s)
                    }
                    Err(CreateError::Fatal(reason)) => {
                        tracing::error!("fatal protocol error, giving up: {reason}");
                        status.faulted.store(true, Ordering::Relaxed);
                        if cfg.mode == Mode::Managed {
                            return Ok(()); // StopApplicationOnFatalProtocolError: on when managed
                        }
                        shutdown.cancelled().await; // self-registering: stay up, report Faulted
                        return Ok(());
                    }
                    Err(CreateError::Retry(e)) => {
                        tracing::warn!("session creation failed: {e:#}");
                        if !sleep_backoff(&mut backoff, &shutdown).await {
                            return Ok(());
                        }
                        continue;
                    }
                }
            }
            let s = session.as_mut().expect("session set");
            let end = me.run_socket(&cfg, s, resuming, &status, &shutdown).await;
            status.ready.store(false, Ordering::Relaxed);
            match end {
                Ok(SocketEnd::Stop) => return Ok(()),
                Ok(SocketEnd::NewSession) => {
                    session = None;
                }
                Ok(SocketEnd::Dropped) => {
                    s.dropped_at.get_or_insert_with(Instant::now);
                    backoff = Duration::from_secs(1);
                    if !sleep_backoff(&mut backoff, &shutdown).await {
                        return Ok(());
                    }
                }
                Err(e) => {
                    tracing::warn!("socket error: {e:#}");
                    s.dropped_at.get_or_insert_with(Instant::now);
                    if !sleep_backoff(&mut backoff, &shutdown).await {
                        return Ok(());
                    }
                }
            }
        }
    }

    async fn create_session(
        &self,
        http: &reqwest::Client,
        cfg: &LaunchConfig,
        auth_failures: &mut u32,
    ) -> Result<Session, CreateError> {
        match self.try_create_session(http, cfg).await {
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
        &self,
        http: &reqwest::Client,
        cfg: &LaunchConfig,
    ) -> Result<Session, (Option<u16>, String)> {
        self.try_create_session_inner(http, cfg).await.map_err(|e| {
            match e.downcast::<HttpStatus>() {
                Ok(HttpStatus(code, body)) => (Some(code), body),
                Err(e) => (None, format!("{e:#}")),
            }
        })
    }

    async fn try_create_session_inner(
        &self,
        http: &reqwest::Client,
        cfg: &LaunchConfig,
    ) -> anyhow::Result<Session> {
        let req = p::SessionRequest {
            requested_version: p::VersionRange {
                minimum: p::MIN_VERSION,
                maximum: p::MAX_VERSION,
            },
            capabilities: self.declared(),
            declared_name: Some(self.name.clone()),
            declared_version: Some(self.version.clone()),
            sdk: Some(json!({ "sdkVersion": "3.0.0", "deprecatedApis": [] })),
        };
        let resp = http
            .post(format!("{}/api/plugins/sessions", cfg.host_url))
            .header("X-MacroDeck-Plugin-Id", &cfg.plugin_id)
            .header("X-MacroDeck-Plugin-Secret", &cfg.secret)
            .json(&req)
            .send()
            .await
            .context("POST /api/plugins/sessions")?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(HttpStatus(status.as_u16(), body).into());
        }
        let r: p::SessionResponse = resp.json().await?;
        let resume_window = r.timeouts["sessionResumeWindow"]
            .as_str()
            .and_then(parse_timespan)
            .unwrap_or(RESUME_WINDOW);
        tracing::info!(session = %r.session_id, version = r.negotiated_version, ?resume_window, "session created");
        Ok(Session {
            id: r.session_id,
            token: r.session_token,
            version: r.negotiated_version,
            resume_window,
            dropped_at: None,
        })
    }

    async fn run_socket(
        self: &Arc<Self>,
        cfg: &LaunchConfig,
        s: &mut Session,
        resuming: bool,
        status: &Arc<SessionStatus>,
        shutdown: &CancellationToken,
    ) -> anyhow::Result<SocketEnd> {
        let ws_url = format!("{}/plugins/ws", cfg.host_url.replacen("http", "ws", 1));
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

        // Writer task: everything outbound goes through one channel.
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Message>();
        let writer = tokio::spawn(async move {
            while let Some(m) = out_rx.recv().await {
                let close = matches!(m, Message::Close(_));
                if sink.send(m).await.is_err() || close {
                    break;
                }
            }
            let _ = sink.close().await;
        });
        let send = |e: Envelope| {
            let _ = out_tx.send(Message::text(e.to_json()));
        };

        // Handshake.
        let mut hello = json!({ "protocolVersion": s.version, "sessionId": s.id });
        if resuming {
            hello["resumeSessionId"] = json!(s.id);
        }
        if let Some(i) = &cfg.instance_id {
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
        .context("handshake timed out")??;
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
        status.ready.store(true, Ordering::Relaxed);
        status
            .negotiated_version
            .store(s.version, Ordering::Relaxed);
        status.declared.store(self.actions.len(), Ordering::Relaxed);
        if !resumed {
            // Complete re-declaration on the open socket (not a delta).
            send(Envelope::new(
                "capability.declare",
                Some(json!({ "capabilities": self.declared() })),
            ));
        }

        let host = Host {
            out: out_tx.clone(),
            pending: Arc::new(DashMap::new()),
        };
        let in_flight: Arc<DashMap<String, CancellationToken>> = Arc::new(DashMap::new());
        let limiter = Arc::new(Semaphore::new(MAX_CONCURRENT));
        let mut ping = tokio::time::interval(PING_INTERVAL);
        ping.tick().await;

        let end = loop {
            tokio::select! {
                _ = shutdown.cancelled() => {
                    send(Envelope::new("session.goodbye", Some(json!({ "reason": "plugin shutting down" }))));
                    let _ = out_tx.send(Message::Close(None));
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
                    if let Some(end) = self.dispatch(env, &host, &in_flight, &limiter, status, &send) {
                        break end;
                    }
                }
            }
        };

        for c in in_flight.iter() {
            c.value().cancel();
        }
        host.pending.clear();
        drop(host);
        drop(out_tx);
        let _ = tokio::time::timeout(Duration::from_secs(2), writer).await;
        Ok(end)
    }

    fn dispatch(
        self: &Arc<Self>,
        env: Envelope,
        host: &Host,
        in_flight: &Arc<DashMap<String, CancellationToken>>,
        limiter: &Arc<Semaphore>,
        status: &Arc<SessionStatus>,
        send: &impl Fn(Envelope),
    ) -> Option<SocketEnd> {
        match env.ty.as_str() {
            "session.ping" => send(Envelope::reply("session.pong", &env.id, None)),
            "session.pong" | "flow.pause" | "flow.resume" | "host.state" | "session.welcome" => {
                // flow.pause would gate non-exempt outbound types (event.publish, logs); the spike sends none.
                tracing::debug!(ty = %env.ty, "noted");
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
                status.accepted.store(accepted, Ordering::Relaxed);
            }
            "session.goodbye" => {
                tracing::info!("host said goodbye");
                return Some(SocketEnd::Stop);
            }
            "host.result" | "protocol.error"
                if env
                    .correlation_id
                    .as_ref()
                    .is_some_and(|c| host.pending.contains_key(c)) =>
            {
                let (_, tx) = host
                    .pending
                    .remove(env.correlation_id.as_ref().unwrap())
                    .unwrap();
                let _ = tx.send(match env.error {
                    Some(e) => Err(e),
                    None => Ok(env
                        .payload
                        .and_then(|mut p| p.get_mut("data").map(Value::take))
                        .unwrap_or(Value::Null)),
                });
            }
            "protocol.error" => tracing::warn!(error = ?env.error, "protocol.error from host"),
            "capability.cancel" => {
                if let Some(t) = env.correlation_id.as_ref().and_then(|c| in_flight.get(c)) {
                    t.cancel();
                }
            }
            "capability.invoke" => self.spawn_invoke(env, host, in_flight, limiter, status, send),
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

    fn spawn_invoke(
        self: &Arc<Self>,
        env: Envelope,
        host: &Host,
        in_flight: &Arc<DashMap<String, CancellationToken>>,
        limiter: &Arc<Semaphore>,
        status: &Arc<SessionStatus>,
        _send: &impl Fn(Envelope),
    ) {
        let me = self.clone();
        let host = host.clone();
        let cancel = CancellationToken::new();
        in_flight.insert(env.id.clone(), cancel.clone());
        let (in_flight, limiter, status) = (in_flight.clone(), limiter.clone(), status.clone());
        tokio::spawn(async move {
            let _permit = limiter.acquire_owned().await;
            status.in_flight.fetch_add(1, Ordering::Relaxed);
            let deadline = Duration::from_millis(env.deadline_ms.unwrap_or(30_000));
            let fut = me.invoke(&env, host.clone(), cancel.clone());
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
                r = fut => if cancel.is_cancelled() { cancelled() } else { r },
                _ = tokio::time::sleep(deadline) => Err(ProtocolError::new(codes::TIMEOUT, "The operation timed out.")),
            };
            let reply = match result {
                Ok(data) => {
                    let mut r = Envelope::reply(
                        "capability.result",
                        &env.id,
                        Some(json!({ "data": data })),
                    );
                    r.protocol_version = env.protocol_version;
                    r
                }
                Err(e) => Envelope::error_reply("capability.result", Some(&env.id), e),
            };
            let _ = host.out.send(Message::text(reply.to_json()));
            in_flight.remove(&env.id);
            status.in_flight.fetch_sub(1, Ordering::Relaxed);
        });
    }

    async fn invoke(
        &self,
        env: &Envelope,
        host: Host,
        cancel: CancellationToken,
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
            ("actions", "describe") => Ok(
                json!({ "actions": self.actions.iter().map(Action::descriptor).collect::<Vec<_>>() }),
            ),
            ("actions", "execute") => {
                let action = self
                    .actions
                    .iter()
                    .find(|a| a.id == inv.local_id)
                    .ok_or_else(|| ProtocolError::new(codes::INVALID_PAYLOAD, "unknown action"))?;
                let args = inv.arguments.unwrap_or(Value::Null);
                let parameters: Map<String, Value> =
                    args["parameters"].as_object().cloned().unwrap_or_default();
                let cx = ActionCx {
                    parameters,
                    origin_client_id: args["originClientId"].as_str().map(str::to_string),
                    host,
                    cancel,
                };
                match (action.exec)(cx).await {
                    Ok(o) => Ok(outcome_json(o)),
                    Err(e) => Ok(json!({ "accepted": false, "message": e.to_string() })),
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
}

#[derive(Debug)]
struct HttpStatus(u16, String);
impl std::fmt::Display for HttpStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP {} {}", self.0, self.1)
    }
}
impl std::error::Error for HttpStatus {}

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
