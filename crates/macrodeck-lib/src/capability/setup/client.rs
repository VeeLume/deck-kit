// capability/setup/client.rs — reading and writing what a setup flow stored (the `config`
// host API).

use serde::Serialize;

use super::ConfigEntry;
use crate::md_protocol::wire::{ProtocolError, codes};
use crate::md_protocol::{HostOp, MdClient, host_ops};

impl MdClient {
    /// The plugin's stored config entries (`config`/`entries`), in the order the user
    /// sees them. Empty until the user completed the setup flow once. Blocks.
    pub fn config_entries(&self) -> Result<Vec<ConfigEntry>, ProtocolError> {
        let data = self.invoke_op(host_ops::CONFIG_ENTRIES, None::<()>)?;
        if data.is_null() {
            return Ok(Vec::new());
        }
        serde_json::from_value(data).map_err(|e| {
            ProtocolError::new(codes::INVALID_PAYLOAD, &format!("config/entries: {e}"))
        })
    }

    /// A plain value of an entry (`config`/`get-string`); `None` when it has none. Blocks.
    pub fn config_string(
        &self,
        entry_id: &str,
        key: &str,
    ) -> Result<Option<String>, ProtocolError> {
        self.config_get(host_ops::CONFIG_GET_STRING, entry_id, key)
    }

    /// A secret value of an entry, decrypted (`config`/`get-secret`). Never log it. Blocks.
    pub fn config_secret(
        &self,
        entry_id: &str,
        key: &str,
    ) -> Result<Option<String>, ProtocolError> {
        self.config_get(host_ops::CONFIG_GET_SECRET, entry_id, key)
    }

    /// Store a plain value in an entry (`config`/`set-string`); `None` removes it. Blocks.
    pub fn set_config_string(
        &self,
        entry_id: &str,
        key: &str,
        value: Option<&str>,
    ) -> Result<(), ProtocolError> {
        let arguments = ConfigSetArguments {
            entry_id,
            key,
            value,
        };
        self.invoke_op(host_ops::CONFIG_SET_STRING, Some(arguments))
            .map(|_| ())
    }

    /// Store a secret in an entry, encrypted (`config`/`set-secret`): a refreshed OAuth
    /// token, say. Blocks.
    pub fn set_config_secret(
        &self,
        entry_id: &str,
        key: &str,
        value: &str,
    ) -> Result<(), ProtocolError> {
        let arguments = ConfigSetArguments {
            entry_id,
            key,
            value: Some(value),
        };
        self.invoke_op(host_ops::CONFIG_SET_SECRET, Some(arguments))
            .map(|_| ())
    }

    fn config_get(
        &self,
        op: HostOp,
        entry_id: &str,
        key: &str,
    ) -> Result<Option<String>, ProtocolError> {
        let data = self.invoke_op(op, Some(ConfigGetArguments { entry_id, key }))?;
        serde_json::from_value(data).map_err(|e| {
            ProtocolError::new(
                codes::INVALID_PAYLOAD,
                &format!("{}/{}: {e}", op.api, op.operation),
            )
        })
    }
}

/// `ConfigGetArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConfigGetArguments<'a> {
    pub entry_id: &'a str,
    pub key: &'a str,
}

/// `ConfigSetStringArguments` and `ConfigSetSecretArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConfigSetArguments<'a> {
    pub entry_id: &'a str,
    pub key: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<&'a str>,
}
