// capability/mod.rs — one capability kind the plugin serves (`actions`, `variables`, …).
//!
//! The session knows nothing about what a kind does: it finds the [`Capability`] by
//! `kind`, runs `invoke` on a worker thread and sends back what it returns. Supporting a
//! new kind means implementing this trait next to its public API, as `capability/actions/registry.rs`
//! does for actions, and registering it in `runtime::run`.

pub(crate) mod actions;
pub(crate) mod events;
pub(crate) mod icon;
pub(crate) mod setup;
pub(crate) mod variables;

use deck_core::Context;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::capability::actions::CancelToken;
use crate::md_protocol::wire::{CapabilityInvoke, DeclaredCapability, ProtocolError, codes};

/// The one local id a provider-shaped kind (`events`, `config-flow`, …) declares.
pub(crate) const PROVIDER_LOCAL_ID: &str = "provider";

pub(crate) trait Capability: Send + Sync + 'static {
    /// The protocol's name for the kind (`"actions"`).
    fn kind(&self) -> &'static str;

    /// What to declare to the host for this kind (asked each time a session is created).
    fn declared(&self, cx: &Context) -> Vec<DeclaredCapability>;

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

/// Read an invocation's operation and arguments into the kind's operation enum.
///
/// The enum derives `Deserialize` with `#[serde(tag = "operation")]`: one variant per
/// operation, its arguments in an `arguments` field (`#[serde(default, deserialize_with =
/// "or_default")]` when every argument is optional), and an `#[serde(other)]` variant the
/// kind answers with [`ProtocolError::unsupported`]. Arguments that do not fit are
/// `INVALID_PAYLOAD`, naming the operation.
pub(crate) fn parse_op<T: DeserializeOwned>(
    kind: &str,
    call: &CapabilityInvoke,
) -> Result<T, ProtocolError> {
    let op = json!({ "operation": call.operation, "arguments": call.arguments });
    T::deserialize(op).map_err(|e| {
        ProtocolError::new(
            codes::INVALID_PAYLOAD,
            &format!("{kind}/{} arguments: {e}", call.operation),
        )
    })
}
