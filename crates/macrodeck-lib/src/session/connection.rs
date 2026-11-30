// connection.rs — one WebSocket to the host: connect, handshake, then the loop.
//!
//! One thread owns the socket. Reads use a short timeout, so the same loop also writes
//! whatever is queued for the host, pings, and expires invocation deadlines. Everything
//! that sends (the router here, worker threads, `MdClient` calls from plugin code) puts
//! a frame on the outbound queue; only this thread touches the socket.
//!
//! Backpressure works both ways. While the host has sent `flow.pause`, frames that are
//! not exempt (`state.update`, `asset.*`) wait here in order and go out on `flow.resume`.
//! When more invocations are pending than the high watermark, the plugin sends
//! `flow.pause` itself, and `flow.resume` once they drop to the low watermark.

use anyhow::Context as _;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::VecDeque;
use std::net::TcpStream;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

use super::SessionDeps;
use super::bootstrap::Session;
use super::invocations::Request;
use crate::bus::{RuntimeMsg, SessionEvent};
use crate::md_protocol::wire::{
    self, Envelope, Frame, HostMessage, Incoming, Invocation, Limits, PluginMessage, ProtocolError,
    codes,
};
/// How long a read waits before the loop turns to its other duties. Bounds how long a
/// queued outbound message waits to be written.
const READ_SLICE: Duration = Duration::from_millis(10);

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

/// Why a connection ended, as far as the session lifecycle cares.
pub(crate) enum SocketEnd {
    /// The plugin should stop.
    Stop,
    /// The session is gone; create a new one.
    NewSession,
    /// The socket dropped; reconnect and resume.
    Dropped,
}

/// Connect, shake hands and serve until the connection ends.
pub(crate) fn run(d: &SessionDeps, s: &mut Session, resuming: bool) -> anyhow::Result<SocketEnd> {
    d.client.set_limits(s.limits.clone());
    d.client.set_negotiated(s.negotiated.clone());
    let mut ws = match connect(d, s)? {
        Ok(ws) => ws,
        Err(end) => return Ok(end),
    };
    let resumed = match handshake(d, s, &mut ws, resuming)? {
        Ok(resumed) => resumed,
        Err(end) => return Ok(end),
    };
    tracing::info!(resumed, "session open");

    let (out_tx, out_rx) = unbounded::<Frame>();
    d.status.accepted.store(s.accepted, Ordering::Relaxed);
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
    // No `capability.declare` here: the session request already declared everything, and
    // on the socket it is a *re*-declaration, for which the host unregisters the plugin
    // and registers it again. Sent right after the welcome, that collides with the
    // registration the host has just started and stalls the session for a minute.
    for capability in &d.capabilities {
        capability.session_opened(&d.cx);
    }

    let end = Connection {
        d,
        ws,
        out_tx,
        out_rx,
        limits: s.limits.clone(),
        last_ping: Instant::now(),
        last_heard: Instant::now(),
        paused: None,
        held: VecDeque::new(),
        pausing_host: false,
    }
    .serve();

    d.invocations.abandon_all();
    d.client.detach();
    for capability in &d.capabilities {
        capability.session_lost(&d.cx);
    }
    Ok(end)
}

/// Open the WebSocket with the session's bearer token.
fn connect(d: &SessionDeps, s: &Session) -> anyhow::Result<Result<Socket, SocketEnd>> {
    let url = format!("{}/plugins/ws", d.cfg.host_url.replacen("http", "ws", 1));
    let mut request = url.into_client_request()?;
    request.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {}", s.token))?,
    );
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_static(wire::SUBPROTOCOL),
    );

    let mut ws = match tungstenite::connect(request) {
        Ok((ws, _)) => ws,
        Err(tungstenite::Error::Http(r)) if r.status() == 401 => {
            tracing::info!("upgrade refused with 401, opening a new session");
            return Ok(Err(SocketEnd::NewSession));
        }
        Err(e) => return Err(e.into()),
    };
    if let MaybeTlsStream::Plain(tcp) = ws.get_mut() {
        tcp.set_read_timeout(Some(READ_SLICE))
            .context("set the socket read timeout")?;
        let _ = tcp.set_nodelay(true);
    }
    Ok(Ok(ws))
}

/// `session.hello` → `session.welcome`. Returns whether the host resumed the session.
fn handshake(
    d: &SessionDeps,
    s: &Session,
    ws: &mut Socket,
    resuming: bool,
) -> anyhow::Result<Result<bool, SocketEnd>> {
    let hello = Envelope::hello(&s.id, s.version, resuming, d.cfg.instance_id.as_deref());
    ws.send(Message::text(hello.to_json()))?;

    let deadline = Instant::now() + s.limits.handshake;
    let welcome: Envelope<HostMessage> = loop {
        if Instant::now() >= deadline {
            anyhow::bail!("handshake timed out");
        }
        match read(ws) {
            Read::Message(Message::Text(text)) => break serde_json::from_str(&text)?,
            Read::Message(Message::Close(_)) | Read::Closed => return Ok(Err(SocketEnd::Dropped)),
            Read::Message(_) | Read::Nothing => continue,
            Read::Failed(e) => return Err(e.into()),
        }
    };

    if let Some(err) = welcome.error {
        tracing::warn!("handshake refused: {err}");
        return Ok(Err(if err.code == codes::SESSION_NOT_RESUMABLE {
            SocketEnd::NewSession
        } else {
            SocketEnd::Stop
        }));
    }
    match welcome.message {
        HostMessage::SessionWelcome { payload }
            if welcome.correlation_id.as_deref() == Some(hello.id.as_str()) =>
        {
            Ok(Ok(payload.resumed))
        }
        other => anyhow::bail!("expected the session.welcome to our hello, got {other:?}"),
    }
}

enum Read {
    Message(Message),
    /// The read slice passed with nothing to read.
    Nothing,
    Closed,
    Failed(tungstenite::Error),
}

fn read(ws: &mut Socket) -> Read {
    match ws.read() {
        Ok(m) => Read::Message(m),
        Err(tungstenite::Error::Io(e))
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            Read::Nothing
        }
        Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
            Read::Closed
        }
        Err(e) => Read::Failed(e),
    }
}

struct Connection<'a> {
    d: &'a SessionDeps,
    ws: Socket,
    /// The outbound queue. Clones go to `MdClient` and to each invocation.
    out_tx: Sender<Frame>,
    out_rx: Receiver<Frame>,
    limits: Limits,
    last_ping: Instant,
    /// When the host last sent anything; silence past `keepAliveTimeout` is a dead link.
    last_heard: Instant,
    /// The host paused the plugin: `Some(until)`, `until` being `None` without a
    /// `resumeAfterMs`.
    paused: Option<Option<Instant>>,
    /// Non-exempt frames waiting for the host's `flow.resume`, in order.
    held: VecDeque<Frame>,
    /// The plugin has asked the host to pause.
    pausing_host: bool,
}

impl Connection<'_> {
    fn serve(mut self) -> SocketEnd {
        let end = loop {
            if self.d.shutdown.is_cancelled() {
                self.send(Envelope::goodbye("plugin shutting down"));
                break SocketEnd::Stop;
            }
            if self.last_heard.elapsed() >= self.limits.keep_alive_timeout {
                tracing::warn!("nothing from the host within the keep-alive timeout");
                break SocketEnd::Dropped;
            }
            if self.last_ping.elapsed() >= self.limits.keep_alive_interval {
                self.last_ping = Instant::now();
                self.send(Envelope::ping());
            }
            self.d.invocations.expire();
            self.apply_backpressure();
            if !self.flush() {
                break SocketEnd::Dropped;
            }

            match read(&mut self.ws) {
                Read::Nothing => {}
                Read::Message(Message::Ping(_) | Message::Pong(_)) => {
                    self.last_heard = Instant::now();
                }
                Read::Message(Message::Text(text)) => {
                    self.last_heard = Instant::now();
                    if let Some(end) = self.receive(&text) {
                        break end;
                    }
                }
                Read::Message(Message::Close(frame)) => {
                    break close_outcome(frame.map(|f| f.code));
                }
                Read::Message(_) => {}
                Read::Closed => break SocketEnd::Dropped,
                Read::Failed(e) => {
                    tracing::warn!("socket read: {e}");
                    break SocketEnd::Dropped;
                }
            }
        };

        // Let what is already queued (a goodbye, final results) out, then close.
        self.flush();
        let _ = self.ws.close(None);
        let _ = self.ws.flush();
        end
    }

    fn send(&self, env: Envelope<PluginMessage>) {
        let _ = self.out_tx.send(env.to_frame());
    }

    /// Whether the host's pause still holds non-exempt frames back.
    fn host_paused(&mut self) -> bool {
        match self.paused {
            Some(Some(until)) if Instant::now() >= until => {
                tracing::debug!("flow.pause ran out (resumeAfterMs)");
                self.paused = None;
                false
            }
            Some(_) => true,
            None => false,
        }
    }

    /// Write everything that may go out now. False when the socket is gone.
    fn flush(&mut self) -> bool {
        let paused = self.host_paused();
        if !paused {
            while let Some(frame) = self.held.pop_front() {
                if !self.write(frame) {
                    return false;
                }
            }
        }
        while let Ok(frame) = self.out_rx.try_recv() {
            if paused && !frame.exempt {
                self.held.push_back(frame);
            } else if !self.write(frame) {
                return false;
            }
        }
        true
    }

    fn write(&mut self, frame: Frame) -> bool {
        match self.ws.send(Message::text(frame.text)) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("socket write: {e}");
                false
            }
        }
    }

    /// Ask the host to pause while too many invocations wait, and to resume once they
    /// have drained well below that (the gap stops a stream of alternating messages).
    fn apply_backpressure(&mut self) {
        let pending = self.d.invocations.pending();
        if !self.pausing_host && pending >= self.limits.queue_high_watermark {
            tracing::info!(pending, "asking the host to pause");
            self.pausing_host = true;
            self.send(Envelope::flow_pause(
                "The plugin's inbound queue is filling.",
            ));
        } else if self.pausing_host && pending <= self.limits.queue_low_watermark {
            tracing::info!(pending, "asking the host to resume");
            self.pausing_host = false;
            self.send(Envelope::flow_resume(
                "The plugin's inbound queue has drained.",
            ));
        }
    }

    /// Parse one frame and route it.
    fn receive(&mut self, text: &str) -> Option<SocketEnd> {
        let env: Envelope<HostMessage> = match serde_json::from_str(text) {
            Ok(e) => e,
            Err(e) => {
                // The host waits out its deadline for whatever this was.
                let shown: String = text.chars().take(300).collect();
                tracing::warn!(error = %e, frame = %shown, "unreadable message from the host");
                self.send(Envelope::malformed(&e.to_string()));
                return None;
            }
        };
        match Incoming::from(env) {
            Incoming::Ping { id } => self.send(Envelope::pong(&id)),
            Incoming::Noted(message) => tracing::debug!(?message, "noted"),
            Incoming::Goodbye => {
                tracing::info!("host said goodbye");
                return Some(SocketEnd::Stop);
            }
            Incoming::FlowPause { resume_after } => {
                tracing::debug!(?resume_after, "host paused the plugin");
                self.paused = Some(resume_after.map(|d| Instant::now() + d));
            }
            Incoming::FlowResume => {
                tracing::debug!(held = self.held.len(), "host resumed the plugin");
                self.paused = None;
            }
            Incoming::DeclareAck { accepted } => {
                self.d.status.accepted.store(accepted, Ordering::Relaxed);
            }
            Incoming::HostState { api, data } => {
                let _ = self.d.events.send(RuntimeMsg::HostState { api, data });
            }
            Incoming::Reply { to, result } => {
                let failed = result.as_ref().err().cloned();
                if !self.d.client.deliver(&to, result)
                    && let Some(e) = failed
                {
                    tracing::warn!(error = %e, "protocol.error from host");
                }
            }
            Incoming::HostError(e) => tracing::warn!(error = %e, "protocol.error from host"),
            Incoming::Cancel { target } => self.d.invocations.cancel(&target),
            Incoming::Invoke(inv) => self.invoke(inv),
            Incoming::HostAsset { id, step } => {
                let (asset_id, index, accepted) = self.d.client.receive_asset(step);
                self.send(Envelope::host_asset_ack(&id, &asset_id, index, accepted));
            }
            Incoming::Unknown { id } => self.send(Envelope::unknown_type(&id)),
        }
        None
    }

    /// Hand a `capability.invoke` to the capability that serves its kind.
    fn invoke(&self, inv: Invocation) {
        let Invocation {
            id,
            protocol_version,
            timeout,
            idempotency_key,
            call,
        } = inv;
        let capability = call.as_ref().ok().and_then(|c| {
            self.d
                .capabilities
                .iter()
                .find(|cap| cap.kind() == c.kind)
                .cloned()
        });
        let cx = self.d.cx.clone();
        let request = Request {
            id: id.clone(),
            protocol_version,
            timeout,
            idempotency_key,
            reply: self.out_tx.clone(),
            limits: self.limits.clone(),
        };
        self.d.invocations.start(request, move |cancel| {
            let call = call?;
            match capability {
                Some(capability) => capability.invoke(&cx, &id, &call, cancel),
                None => Err(ProtocolError::unsupported(&call.kind, &call.operation)),
            }
        });
    }
}

/// What a close code from the host means for the session.
fn close_outcome(code: Option<CloseCode>) -> SocketEnd {
    let code: u16 = code.map(u16::from).unwrap_or(1005);
    tracing::info!(code, "socket closed by host");
    match code {
        wire::close::SESSION_REPLACED
        | wire::close::VERSION_UNSUPPORTED
        | wire::close::SUPERVISOR_STOP
        | wire::close::CAPABILITIES_REJECTED => SocketEnd::Stop,
        wire::close::SESSION_EXPIRED | wire::close::AUTH_FAILED => SocketEnd::NewSession,
        _ => SocketEnd::Dropped, // includes 1013 QUEUE_OVERFLOW: reconnect
    }
}
