// capability.rs — one capability kind the plugin serves (`actions`, later `variables`, …).
//!
//! The session knows nothing about what a kind does: it finds the [`Capability`] by
//! `kind`, runs `invoke` on a worker thread and sends back what it returns. Supporting a
//! new kind means implementing this trait next to its public API, as `action_registry`
//! does for actions, and registering it in `runtime::run`.

use deck_core::Context;
use serde_json::Value;

use crate::actions::CancelToken;
use crate::md_protocol::wire::{CapabilityInvoke, DeclaredCapability, ProtocolError};

pub(crate) trait Capability: Send + Sync + 'static {
    /// The protocol's name for the kind (`"actions"`).
    fn kind(&self) -> &'static str;

    /// What to declare to the host for this kind.
    fn declared(&self) -> Vec<DeclaredCapability>;

    /// Serve one `capability.invoke`. Blocking; runs on a worker thread. `id` is the
    /// invocation's envelope id, which host calls made on its behalf name (a picker's
    /// `executeCorrelationId`). `cancel` is set when the host cancels the invocation or its
    /// deadline passes.
    fn invoke(
        &self,
        cx: &Context,
        id: &str,
        call: &CapabilityInvoke,
        cancel: &CancelToken,
    ) -> Result<Value, ProtocolError>;
}
