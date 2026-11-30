// session — the connection to the Macro Deck host. Internal; plugin code never sees it.
//!
//! - [`bootstrap`]: the HTTP exchange that creates a session.
//! - [`enrollment`]: how a self-registering plugin gets the credential for it.
//! - [`connection`]: one WebSocket: handshake, then the read/write loop and message routing.
//! - [`invocations`]: running `capability.invoke`s on worker threads, with deadlines and
//!   cancellation.
//!
//! This file is the lifecycle around them: create a session, run a connection, and when
//! it ends decide whether to stop, resume the session or start a new one.

mod bootstrap;
mod connection;
mod enrollment;
mod invocations;

use crossbeam_channel::Sender;
use deck_core::Context;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::bus::{RuntimeMsg, SessionEvent};
use crate::capability::Capability;
use crate::capability::actions::CancelToken;
use crate::health::SessionStatus;
use crate::launch::{LaunchConfig, Mode};
use crate::md_protocol::MdClient;
use crate::md_protocol::wire::DeclaredCapability;

use bootstrap::{CreateError, Session};
use connection::SocketEnd;
pub(crate) use invocations::Invocations;

const MAX_AUTH_FAILURES: u32 = 3;
const BACKOFF_START: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(30);

/// Everything a session needs from the rest of the runtime.
pub(crate) struct SessionDeps {
    pub(crate) cfg: LaunchConfig,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) capabilities: Vec<Arc<dyn Capability>>,
    pub(crate) cx: Context,
    pub(crate) client: MdClient,
    /// To the runtime thread: session events and `host.state` pushes.
    pub(crate) events: Sender<RuntimeMsg>,
    pub(crate) status: Arc<SessionStatus>,
    /// Set when the plugin should stop (supervisor stop, host process gone).
    pub(crate) shutdown: CancelToken,
    pub(crate) invocations: Arc<Invocations>,
}

impl SessionDeps {
    /// Every kind's declarations; also what `/_macrodeck/diagnostics` counts.
    pub(crate) fn declared(&self) -> Vec<DeclaredCapability> {
        let declared: Vec<_> = self
            .capabilities
            .iter()
            .flat_map(|c| c.declared(&self.cx))
            .collect();
        self.status
            .declared
            .store(declared.len(), Ordering::Relaxed);
        declared
    }
}

/// Run sessions until the plugin should stop. Blocks the calling thread.
pub(crate) fn run(d: &SessionDeps) {
    let mut session: Option<Session> = None;
    let mut backoff = BACKOFF_START;
    let mut auth_failures = 0u32;
    // A managed plugin is handed its credential; a self-registering one keeps its own.
    let mut enrollment = enrollment::Enrollment::new(&d.cfg, &d.name);
    let mut secret = d.cfg.secret.clone();
    let mut from_store = false;
    if secret.is_none() {
        secret = enrollment.stored();
        from_store = secret.is_some();
    }
    let mut connected_once = false;

    while !d.shutdown.is_cancelled() {
        // A dropped session can be resumed while its window is open; otherwise start over.
        let resuming = session.as_ref().is_some_and(Session::resumable);
        if !resuming {
            let created = match &secret {
                Some(secret) => bootstrap::create_session(d, secret),
                None => enrollment.obtain(&d.shutdown).and_then(|obtained| {
                    from_store = false;
                    let created = bootstrap::create_session(d, &obtained);
                    secret = Some(obtained);
                    created
                }),
            };
            let failure = match created {
                Ok(s) => {
                    auth_failures = 0;
                    // Idempotency keys are scoped to a session; a resume keeps them.
                    d.invocations.reset_idempotency();
                    session = Some(s);
                    None
                }
                // A stored credential the host no longer knows (its registration was
                // removed, another machine's file): pair once more and replace it.
                Err(CreateError::Unauthenticated(reason))
                    if from_store && !connected_once && enrollment.can_pair_again() =>
                {
                    tracing::warn!("the stored credential was refused ({reason}); pairing again");
                    secret = None;
                    continue;
                }
                Err(CreateError::Unauthenticated(reason)) => {
                    auth_failures += 1;
                    Some(if auth_failures >= MAX_AUTH_FAILURES {
                        CreateError::Fatal(format!(
                            "authentication failed {auth_failures} times: {reason}"
                        ))
                    } else {
                        CreateError::Retry(reason)
                    })
                }
                Err(e) => Some(e),
            };
            match failure {
                None => {}
                Some(CreateError::Fatal(reason)) => {
                    tracing::error!("fatal protocol error, giving up: {reason}");
                    d.status.faulted.store(true, Ordering::Relaxed);
                    if d.cfg.mode != Mode::Managed {
                        // Self-registering: stay up and report Faulted until told to stop.
                        while !d.shutdown.wait(Duration::from_secs(3600)) {}
                    }
                    return;
                }
                Some(CreateError::Retry(e) | CreateError::Unauthenticated(e)) => {
                    tracing::warn!("session creation failed: {e}");
                    if !sleep_backoff(&mut backoff, &d.shutdown) {
                        return;
                    }
                    continue;
                }
            }
        }

        let s = session.as_mut().expect("session set");
        let end = connection::run(d, s, resuming);
        if d.status.ready.swap(false, Ordering::Relaxed) {
            connected_once = true;
            let _ = d.events.send(RuntimeMsg::Session(SessionEvent::Lost));
        }
        d.client.detach();

        match end {
            Ok(SocketEnd::Stop) => return,
            Ok(SocketEnd::NewSession) => session = None,
            Ok(SocketEnd::Dropped) => {
                s.dropped_at.get_or_insert_with(Instant::now);
                backoff = BACKOFF_START;
                if !sleep_backoff(&mut backoff, &d.shutdown) {
                    return;
                }
            }
            Err(e) => {
                tracing::warn!("socket error: {e:#}");
                s.dropped_at.get_or_insert_with(Instant::now);
                if !sleep_backoff(&mut backoff, &d.shutdown) {
                    return;
                }
            }
        }
    }
}

/// Full-jitter exponential backoff. Returns false when shut down meanwhile.
fn sleep_backoff(backoff: &mut Duration, shutdown: &CancelToken) -> bool {
    let jitter = (uuid::Uuid::now_v7().as_u128() % 1000) as f64 / 1000.0;
    let wait = backoff.mul_f64(jitter.max(0.05));
    *backoff = (*backoff * 2).min(BACKOFF_MAX);
    !shutdown.wait(wait)
}
