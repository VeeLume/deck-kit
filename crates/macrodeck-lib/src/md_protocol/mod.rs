// md_protocol/mod.rs — the plugin → host side of the Macro Deck 3 protocol.
//!
//! [`MdClient`] is the Macro Deck counterpart of `streamdeck_lib::SdClient`: the handle
//! plugin code uses to talk to the host. Every host API goes through one generic
//! `host.invoke` / `host.result` pair, so [`MdClient::invoke`] covers all of them; a few
//! typed helpers sit on top.
//!
//! Calls are **blocking**: use them from action handlers and adapter threads. A hook runs
//! on the runtime thread, which also delivers every topic event, so a slow call from a hook
//! holds those up; hand it to a thread instead.

mod assets;
mod catalog;
mod notifications;
mod pacing;
pub mod wire;

#[cfg(test)]
pub(crate) use catalog::received_asset_kinds;
pub(crate) use catalog::{HostOp, asset_kinds, host_apis, host_ops};

use crate::capability::devices::hub::DeviceHub;
use crate::capability::layouts::catalog::LayoutCatalog;
use crate::capability::ui::hub::UiHub;
use crate::capability::widget_types::catalog::WidgetTypeCatalog;

use crossbeam_channel::{Sender, bounded};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use wire::{
    Envelope, Frame, HostInvokePayload, Limits, PluginMessage, ProtocolError, ReasonPayload,
    StateUpdatePayload, codes,
};

type Reply = Result<Value, ProtocolError>;

#[derive(Default)]
struct Inner {
    /// Outbound frames of the current WebSocket session; `None` while disconnected.
    link: Mutex<Option<Sender<Frame>>>,
    /// In-flight `host.invoke`s by envelope id.
    pending: Mutex<HashMap<String, Sender<Reply>>>,
    /// What the current session's response advertised.
    limits: RwLock<Limits>,
    /// The capability version the host agreed to, per accepted kind, for the current session.
    negotiated: RwLock<HashMap<String, i32>>,
    /// Transfers the host sends (`host.asset.*`).
    inbound: assets::Inbound,
    /// The layouts the plugin offers (the `layout-provider` kind).
    layouts: LayoutCatalog,
    /// The devices the plugin offers and their open sessions (the `device-provider` kind).
    devices: DeviceHub,
    /// The UI sessions and the modals being waited on (the `ui` kind).
    ui: UiHub,
    /// The widget types the plugin offers (the `widget-type-provider` kind).
    widget_types: WidgetTypeCatalog,
    /// The plugin's copy of the host's callback rate limit.
    pacer: pacing::Pacer,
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

    pub(crate) fn layout_catalog(&self) -> &LayoutCatalog {
        &self.inner.layouts
    }

    pub(crate) fn device_hub(&self) -> &DeviceHub {
        &self.inner.devices
    }

    pub(crate) fn ui_hub(&self) -> &UiHub {
        &self.inner.ui
    }

    pub(crate) fn widget_type_catalog(&self) -> &WidgetTypeCatalog {
        &self.inner.widget_types
    }

    /// The version of a capability kind (`"device-provider"`) the host agreed to serve in
    /// the current (or last) session. `None`: the host did not accept the kind. An older
    /// Macro Deck agrees to a lower version and never sends what came later.
    pub fn capability_version(&self, kind: &str) -> Option<i32> {
        self.inner.negotiated.read().unwrap().get(kind).copied()
    }

    pub(crate) fn set_negotiated(&self, versions: HashMap<String, i32>) {
        *self.inner.negotiated.write().unwrap() = versions;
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
        self.paced(api, operation, timeout, || {
            host_invoke(api, operation, arguments.clone())
        })
    }

    /// Send a `host.invoke` within the host's callback rate (see `pacing.rs`): wait for a
    /// token, and send again on `RATE_LIMITED` while `timeout` lasts.
    fn paced(
        &self,
        api: &str,
        operation: &str,
        timeout: Duration,
        envelope: impl Fn() -> Envelope<PluginMessage>,
    ) -> Reply {
        const RETRY_PAUSE: Duration = Duration::from_millis(500);
        let charged = pacing::is_charged(api, operation);
        let deadline = Instant::now() + timeout;
        loop {
            if charged {
                let wait = self.inner.pacer.reserve();
                let left = deadline.saturating_duration_since(Instant::now());
                std::thread::sleep(wait.min(left));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            match self.call(envelope(), left) {
                Err(e)
                    if e.code == codes::RATE_LIMITED && Instant::now() + RETRY_PAUSE < deadline =>
                {
                    tracing::debug!(api, operation, "host callback rate limited; sending again");
                    self.inner.pacer.drain();
                    std::thread::sleep(RETRY_PAUSE);
                }
                reply => return reply,
            }
        }
    }

    /// [`invoke`](Self::invoke) one of the host operations this crate calls, with typed
    /// arguments.
    pub(crate) fn invoke_op<A: Serialize>(&self, op: HostOp, arguments: Option<A>) -> Reply {
        let arguments =
            arguments.map(|a| serde_json::to_value(a).expect("host API arguments serialize"));
        self.invoke(op.api, op.operation, arguments)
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
        self.paced(api, operation, limits.default_request, || {
            let mut env = host_invoke(api, operation, arguments.clone());
            env.idempotency_key = Some(key.to_string());
            env
        })
    }

    /// Send a `host.invoke` and wait; on timeout, tell the host it may stop.
    fn call(&self, env: Envelope<PluginMessage>, timeout: Duration) -> Reply {
        let id = env.id.clone();
        let reply = self.request(env, timeout);
        if matches!(&reply, Err(e) if e.code == codes::TIMEOUT) {
            let cancel = PluginMessage::HostCancel {
                payload: ReasonPayload::new("timeout"),
            };
            self.send(Envelope::reply(cancel, &id).to_frame());
        }
        reply
    }

    /// Send `env` and block until the host's correlated reply (or `timeout`).
    pub(crate) fn request(&self, env: Envelope<PluginMessage>, timeout: Duration) -> Reply {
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
                    &format!("{} timed out", env.message.type_name()),
                ))
            }
        }
    }

    pub(crate) fn state_update(&self, kind: &str, local_id: Option<&str>) {
        let update = PluginMessage::StateUpdate {
            payload: StateUpdatePayload {
                kind: kind.to_string(),
                local_id: local_id.map(str::to_string),
            },
        };
        self.send(Envelope::new(update).to_frame());
    }

    // ---- runtime side ----------------------------------------------------

    pub(crate) fn send(&self, frame: Frame) -> bool {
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
        self.reset_assets();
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

fn host_invoke(api: &str, operation: &str, arguments: Option<Value>) -> Envelope<PluginMessage> {
    Envelope::new(PluginMessage::HostInvoke {
        payload: HostInvokePayload {
            api: api.to_string(),
            operation: operation.to_string(),
            arguments,
        },
    })
}
