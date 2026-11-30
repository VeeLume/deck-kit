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
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use wire::{
    AssetBeginPayload, AssetChunkPayload, AssetCommitPayload, Envelope, Frame, HostInvokePayload,
    Limits, LogEventDto, LogPublishPayload, PluginMessage, ProtocolError, ReasonPayload,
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
        let mut env = host_invoke(api, operation, arguments);
        env.idempotency_key = Some(key.to_string());
        self.call(env, limits.default_request)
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
    fn request(&self, env: Envelope<PluginMessage>, timeout: Duration) -> Reply {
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

    /// Ask the host to re-read the icon of every button following the action `local_id`
    /// now instead of at its next poll (`widgets`/`invalidate-icon`). A hint: the host
    /// still compares versions before refetching bytes.
    pub fn invalidate_icon(&self, local_id: &str) -> Result<(), ProtocolError> {
        self.invoke_op(
            host_ops::WIDGETS_INVALIDATE_ICON,
            Some(ActionIdArguments {
                action_id: local_id,
            }),
        )
        .map(|_| ())
    }

    /// Tell the host that what the action `local_id` reports through `state` changed, so
    /// it reads again now instead of at its next poll (`state.update`). Does not block;
    /// held back while the host has paused the plugin.
    pub fn state_changed(&self, local_id: &str) {
        self.state_update(crate::action_ops::KIND, Some(local_id));
    }

    /// Tell the host that the set of variables changed (a provider's `variables()` now
    /// answers differently, say after configuration), so it describes them again
    /// (`state.update` for `variables`). Does not block; held back while paused.
    pub fn variables_changed(&self) {
        self.state_update(crate::variable_ops::KIND, None);
    }

    fn state_update(&self, kind: &str, local_id: Option<&str>) {
        let update = PluginMessage::StateUpdate {
            payload: StateUpdatePayload {
                kind: kind.to_string(),
                local_id: local_id.map(str::to_string),
            },
        };
        self.send(Envelope::new(update).to_frame());
    }

    /// Ask the host to read variables on its next poll instead of at their refresh
    /// interval (`variables`/`refresh`): the ones named in `ids`, or every one when `ids`
    /// is empty. Requests are merged while one is pending, so calling it from every
    /// callback of an event stream is fine. Best effort: a host that predates it answers
    /// `CAPABILITY_UNSUPPORTED`, which counts as done (the variables are still polled).
    /// Blocks until the host answered.
    pub fn refresh_variables(&self, ids: &[&str]) -> Result<(), ProtocolError> {
        let arguments = (!ids.is_empty()).then_some(VariablesRefreshArguments {
            definition_ids: ids,
        });
        match self.invoke_op(host_ops::VARIABLES_REFRESH, arguments) {
            Err(e) if e.code == codes::CAPABILITY_UNSUPPORTED => Ok(()),
            other => other.map(|_| ()),
        }
    }

    /// Queue a `log.publish` batch. False when no session is attached.
    pub(crate) fn publish_logs(&self, events: Vec<LogEventDto>, dropped: u64) -> bool {
        let publish = PluginMessage::LogPublish {
            payload: LogPublishPayload {
                events,
                dropped: (dropped > 0).then_some(dropped),
            },
        };
        self.send(Envelope::new(publish).to_frame())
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
        // Each step waits for its `asset.ack`; a refused step comes back as an error.
        let step = |message: PluginMessage| -> Result<(), ProtocolError> {
            let left = deadline.saturating_duration_since(Instant::now());
            self.request(Envelope::new(message), left).map(|_| ())
        };

        step(PluginMessage::AssetBegin {
            payload: AssetBeginPayload {
                asset_id: asset_id.clone(),
                kind: kind.to_string(),
                mime_type: mime_type.to_string(),
                total_bytes: bytes.len(),
                content_hash: hash.clone(),
            },
        })?;
        for (index, chunk) in bytes.chunks(limits.max_asset_chunk_bytes).enumerate() {
            step(PluginMessage::AssetChunk {
                payload: AssetChunkPayload {
                    asset_id: asset_id.clone(),
                    index,
                    data: STANDARD.encode(chunk),
                },
            })?;
        }
        step(PluginMessage::AssetCommit {
            payload: AssetCommitPayload { asset_id },
        })?;
        Ok(hash)
    }

    // ---- typed helpers ---------------------------------------------------

    /// Show an in-app notification (`notifications`/`notify`, level Info).
    pub fn notify(
        &self,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Result<(), ProtocolError> {
        let arguments = NotificationArguments {
            title: title.into(),
            message: message.into(),
        };
        self.invoke_op(host_ops::NOTIFICATIONS_NOTIFY, Some(arguments))
            .map(|_| ())
    }

    /// Show a desktop notification (`desktop-notifications`/`show`; needs the
    /// `host:desktop-notifications` permission in the manifest).
    pub fn desktop_notification(
        &self,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Result<(), ProtocolError> {
        let arguments = NotificationArguments {
            title: title.into(),
            message: message.into(),
        };
        self.invoke_op(host_ops::DESKTOP_NOTIFICATIONS_SHOW, Some(arguments))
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

fn host_invoke(api: &str, operation: &str, arguments: Option<Value>) -> Envelope<PluginMessage> {
    Envelope::new(PluginMessage::HostInvoke {
        payload: HostInvokePayload {
            api: api.to_string(),
            operation: operation.to_string(),
            arguments,
        },
    })
}

/// One host API operation, as `x-macrodeck-host-operations` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HostOp {
    pub api: &'static str,
    pub operation: &'static str,
}

/// The host operations this crate calls itself. The drift tests check each against the
/// spec's catalogue.
pub(crate) mod host_ops {
    use super::HostOp;

    const fn op(api: &'static str, operation: &'static str) -> HostOp {
        HostOp { api, operation }
    }

    pub(crate) const WIDGETS_INVALIDATE_ICON: HostOp = op("widgets", "invalidate-icon");
    pub(crate) const VARIABLES_REFRESH: HostOp = op("variables", "refresh");
    pub(crate) const NOTIFICATIONS_NOTIFY: HostOp = op("notifications", "notify");
    pub(crate) const DESKTOP_NOTIFICATIONS_SHOW: HostOp = op("desktop-notifications", "show");
    pub(crate) const REQUEST_ITEM_PICKER: HostOp = op("action-interactions", "request-item-picker");
    pub(crate) const REQUEST_DEVICE_PICKER: HostOp =
        op("action-interactions", "request-device-picker");

    #[cfg(test)]
    pub(crate) const ALL: &[HostOp] = &[
        WIDGETS_INVALIDATE_ICON,
        VARIABLES_REFRESH,
        NOTIFICATIONS_NOTIFY,
        DESKTOP_NOTIFICATIONS_SHOW,
        REQUEST_ITEM_PICKER,
        REQUEST_DEVICE_PICKER,
    ];
}

/// `widgets/invalidate-icon`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActionIdArguments<'a> {
    pub action_id: &'a str,
}

/// `VariablesRefreshArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VariablesRefreshArguments<'a> {
    pub definition_ids: &'a [&'a str],
}

/// `notifications/notify`, and `DesktopNotificationShowArguments`.
#[derive(Serialize)]
pub(crate) struct NotificationArguments {
    pub title: String,
    pub message: String,
}
