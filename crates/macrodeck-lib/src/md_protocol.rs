// md_protocol.rs — the plugin → host side of the Macro Deck 3 protocol.
//!
//! [`MdClient`] is the Macro Deck counterpart of `streamdeck_lib::SdClient`: the handle
//! plugin code uses to talk to the host. Every host API goes through one generic
//! `host.invoke` / `host.result` pair, so [`MdClient::invoke`] covers all of them; a few
//! typed helpers sit on top.
//!
//! Calls are **blocking**: use them from action handlers and adapter threads. A hook runs
//! on the runtime thread, which also delivers every topic event, so a slow call from a hook
//! holds those up; hand it to a thread instead.

pub mod wire;

use crossbeam_channel::{Sender, bounded};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use wire::{Envelope, Frame, Limits, ProtocolError, codes};

type Reply = Result<Value, ProtocolError>;

#[derive(Default)]
struct Inner {
    /// Outbound frames of the current WebSocket session; `None` while disconnected.
    link: Mutex<Option<Sender<Frame>>>,
    /// In-flight `host.invoke`s by envelope id.
    pending: Mutex<HashMap<String, Sender<Reply>>>,
    /// What the current session's response advertised.
    limits: RwLock<Limits>,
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

    /// The limits and timeouts of the current (or last) session.
    pub fn limits(&self) -> Limits {
        self.inner.limits.read().unwrap().clone()
    }

    pub(crate) fn set_limits(&self, limits: Limits) {
        *self.inner.limits.write().unwrap() = limits;
    }

    /// Call any host API (`api` / `operation` from the protocol's host-API catalogue) and
    /// wait for its `data`. Blocks the calling thread, up to the session's default request
    /// timeout (30 s).
    pub fn invoke(&self, api: &str, operation: &str, arguments: Option<Value>) -> Reply {
        let timeout = self.limits().default_request;
        self.invoke_timeout(api, operation, arguments, timeout)
    }

    pub fn invoke_timeout(
        &self,
        api: &str,
        operation: &str,
        arguments: Option<Value>,
        timeout: Duration,
    ) -> Reply {
        self.call(host_invoke(api, operation, arguments), timeout)
    }

    /// [`invoke`](Self::invoke) a call that must not run twice, so it can be retried
    /// safely: the host answers a repeat of `key` with the first call's cached result, or
    /// `DUPLICATE_IDEMPOTENCY_KEY` while the first is still running. Keep `key` stable
    /// across retries of one logical operation and unique otherwise (at most
    /// `maxIdempotencyKeyLength`, 128, characters).
    pub fn invoke_idempotent(
        &self,
        api: &str,
        operation: &str,
        arguments: Option<Value>,
        key: &str,
    ) -> Reply {
        let limits = self.limits();
        if key.is_empty() || key.chars().count() > limits.max_idempotency_key_length {
            return Err(ProtocolError::new(
                codes::INVALID_PAYLOAD,
                &format!(
                    "an idempotency key must be 1 to {} characters",
                    limits.max_idempotency_key_length
                ),
            ));
        }
        let mut env = host_invoke(api, operation, arguments);
        env.idempotency_key = Some(key.to_string());
        self.call(env, limits.default_request)
    }

    /// Send a `host.invoke` and wait; on timeout, tell the host it may stop.
    fn call(&self, env: Envelope, timeout: Duration) -> Reply {
        let id = env.id.clone();
        let reply = self.request(env, timeout);
        if matches!(&reply, Err(e) if e.code == codes::TIMEOUT) {
            let cancel = Envelope::reply("host.cancel", &id, Some(json!({ "reason": "timeout" })));
            self.send(cancel.to_frame());
        }
        reply
    }

    /// Send `env` and block until the host's correlated reply (or `timeout`).
    fn request(&self, env: Envelope, timeout: Duration) -> Reply {
        let id = env.id.clone();
        let (tx, rx) = bounded(1);
        self.inner.pending.lock().unwrap().insert(id.clone(), tx);

        if !self.send(env.to_frame()) {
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
                Err(ProtocolError::new(
                    codes::TIMEOUT,
                    &format!("{} timed out", env.ty),
                ))
            }
        }
    }

    /// Ask the host to re-read the icon of every button following the action `local_id`
    /// now instead of at its next poll (`widgets`/`invalidate-icon`). A hint: the host
    /// still compares versions before refetching bytes.
    pub fn invalidate_icon(&self, local_id: &str) -> Result<(), ProtocolError> {
        self.invoke(
            "widgets",
            "invalidate-icon",
            Some(json!({ "actionId": local_id })),
        )
        .map(|_| ())
    }

    /// Tell the host that what the action `local_id` reports through `state` changed, so
    /// it reads again now instead of at its next poll (`state.update`). Does not block;
    /// held back while the host has paused the plugin.
    pub fn state_changed(&self, local_id: &str) {
        let env = Envelope::new(
            "state.update",
            Some(json!({ "kind": "actions", "localId": local_id })),
        );
        self.send(env.to_frame());
    }

    /// Upload `bytes` over the `asset.*` pipeline (one acknowledged step at a time, all
    /// within the session's asset-upload timeout) and return the content hash the upload
    /// was announced with.
    pub(crate) fn upload_asset(
        &self,
        kind: &str,
        mime_type: &str,
        bytes: &[u8],
    ) -> Result<String, ProtocolError> {
        use base64::{Engine, engine::general_purpose::STANDARD};
        use sha2::{Digest, Sha256};

        let limits = self.limits();
        if bytes.len() > limits.max_asset_bytes {
            return Err(ProtocolError::new(
                codes::ASSET_TOO_LARGE,
                "The asset exceeds the size limit.",
            ));
        }
        let hash: String = Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let asset_id = wire::new_id();
        let deadline = Instant::now() + limits.asset_upload;
        let step = |ty: &str, payload: Value| -> Result<(), ProtocolError> {
            let left = deadline.saturating_duration_since(Instant::now());
            let ack = self.request(Envelope::new(ty, Some(payload)), left)?;
            if ack["accepted"].as_bool() == Some(true) {
                Ok(())
            } else {
                Err(ProtocolError::new(
                    codes::INTERNAL_ERROR,
                    &format!("the host refused {ty}"),
                ))
            }
        };

        step(
            "asset.begin",
            json!({
                "assetId": asset_id, "kind": kind, "mimeType": mime_type,
                "totalBytes": bytes.len(), "contentHash": hash,
            }),
        )?;
        for (index, chunk) in bytes.chunks(limits.max_asset_chunk_bytes).enumerate() {
            step(
                "asset.chunk",
                json!({ "assetId": asset_id, "index": index, "data": STANDARD.encode(chunk) }),
            )?;
        }
        step("asset.commit", json!({ "assetId": asset_id }))?;
        Ok(hash)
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

    fn send(&self, frame: Frame) -> bool {
        match self.inner.link.lock().unwrap().as_ref() {
            Some(tx) => tx.send(frame).is_ok(),
            None => false,
        }
    }

    pub(crate) fn attach(&self, tx: Sender<Frame>) {
        *self.inner.link.lock().unwrap() = Some(tx);
    }

    /// Session ended: refuse new calls and fail the in-flight ones.
    pub(crate) fn detach(&self) {
        *self.inner.link.lock().unwrap() = None;
        for (_, tx) in self.inner.pending.lock().unwrap().drain() {
            let _ = tx.send(Err(ProtocolError::new(codes::CANCELLED, "session dropped")));
        }
    }

    /// Route a `host.result` / `asset.ack` / correlated `protocol.error`. Returns false if nothing waited.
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

fn host_invoke(api: &str, operation: &str, arguments: Option<Value>) -> Envelope {
    let mut payload = json!({ "api": api, "operation": operation });
    if let Some(a) = arguments {
        payload["arguments"] = a;
    }
    Envelope::new("host.invoke", Some(payload))
}
