// md_protocol.rs — the plugin → host side of the Macro Deck 3 protocol.
//!
//! [`MdClient`] is the Macro Deck counterpart of `streamdeck_lib::SdClient`: the handle
//! plugin code uses to talk to the host. Every host API goes through one generic
//! `host.invoke` / `host.result` pair, so [`MdClient::invoke`] covers all of them; a few
//! typed helpers sit on top.
//!
//! Calls are **blocking** and meant for the threads plugin code runs on: action handlers,
//! hooks, adapter threads. Never call them from inside an async task.

pub mod wire;

use crossbeam_channel::{Sender, bounded};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

use wire::{Envelope, ProtocolError, codes};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

type Reply = Result<Value, ProtocolError>;

#[derive(Default)]
struct Inner {
    /// Outbound frames of the current WebSocket session; `None` while disconnected.
    link: Mutex<Option<UnboundedSender<String>>>,
    /// In-flight `host.invoke`s by envelope id.
    pending: Mutex<HashMap<String, Sender<Reply>>>,
}

/// Handle for plugin → host calls. Cheap to clone; survives reconnects.
#[derive(Clone, Default)]
pub struct MdClient {
    inner: Arc<Inner>,
}

impl MdClient {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Whether a session is currently open.
    pub fn is_connected(&self) -> bool {
        self.inner.link.lock().map(|l| l.is_some()).unwrap_or(false)
    }

    /// Call any host API (`api` / `operation` from the protocol's host-API catalogue) and
    /// wait for its `data`. Blocks the calling thread, up to 30 s.
    pub fn invoke(&self, api: &str, operation: &str, arguments: Option<Value>) -> Reply {
        self.invoke_timeout(api, operation, arguments, DEFAULT_TIMEOUT)
    }

    pub fn invoke_timeout(
        &self,
        api: &str,
        operation: &str,
        arguments: Option<Value>,
        timeout: Duration,
    ) -> Reply {
        let mut payload = json!({ "api": api, "operation": operation });
        if let Some(a) = arguments {
            payload["arguments"] = a;
        }
        let env = Envelope::new("host.invoke", Some(payload));
        let id = env.id.clone();
        let (tx, rx) = bounded(1);
        self.inner.pending.lock().unwrap().insert(id.clone(), tx);

        if !self.send(env.to_json()) {
            self.inner.pending.lock().unwrap().remove(&id);
            return Err(ProtocolError::new(
                codes::CAPABILITY_UNAVAILABLE,
                "Not connected to Macro Deck.",
            ));
        }

        match rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(_) => {
                self.inner.pending.lock().unwrap().remove(&id);
                let cancel =
                    Envelope::reply("host.cancel", &id, Some(json!({ "reason": "timeout" })));
                self.send(cancel.to_json());
                Err(ProtocolError::new(codes::TIMEOUT, "host.invoke timed out"))
            }
        }
    }

    // ---- typed helpers ---------------------------------------------------

    /// Show an in-app notification (`notifications`/`notify`, level Info).
    pub fn notify(
        &self,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Result<(), ProtocolError> {
        self.invoke(
            "notifications",
            "notify",
            Some(json!({ "title": title.into(), "message": message.into() })),
        )
        .map(|_| ())
    }

    /// Show a desktop notification (`desktop-notifications`/`show`; needs the
    /// `host:desktop-notifications` permission in the manifest).
    pub fn desktop_notification(
        &self,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Result<(), ProtocolError> {
        self.invoke(
            "desktop-notifications",
            "show",
            Some(json!({ "title": title.into(), "message": message.into() })),
        )
        .map(|_| ())
    }

    // ---- runtime side ----------------------------------------------------

    fn send(&self, text: String) -> bool {
        match self.inner.link.lock().unwrap().as_ref() {
            Some(tx) => tx.send(text).is_ok(),
            None => false,
        }
    }

    pub(crate) fn attach(&self, tx: UnboundedSender<String>) {
        *self.inner.link.lock().unwrap() = Some(tx);
    }

    /// Session ended: refuse new calls and fail the in-flight ones.
    pub(crate) fn detach(&self) {
        *self.inner.link.lock().unwrap() = None;
        for (_, tx) in self.inner.pending.lock().unwrap().drain() {
            let _ = tx.send(Err(ProtocolError::new(codes::CANCELLED, "session dropped")));
        }
    }

    /// Route a `host.result` / correlated `protocol.error`. Returns false if nothing waited.
    pub(crate) fn deliver(&self, correlation_id: &str, reply: Reply) -> bool {
        match self.inner.pending.lock().unwrap().remove(correlation_id) {
            Some(tx) => {
                let _ = tx.send(reply);
                true
            }
            None => false,
        }
    }
}
