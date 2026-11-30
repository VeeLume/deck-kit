// capability/variables/client.rs — what the `variables` kind asks of the host: reading
// variables sooner, describing them again.

use serde::Serialize;

use crate::md_protocol::wire::{ProtocolError, codes};
use crate::md_protocol::{MdClient, host_ops};

impl MdClient {
    /// Tell the host that the set of variables changed (a provider's `variables()` now
    /// answers differently, say after configuration), so it describes them again
    /// (`state.update` for `variables`). Does not block; held back while paused.
    pub fn variables_changed(&self) {
        self.state_update(crate::capability::variables::ops::KIND, None);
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
}

/// `VariablesRefreshArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VariablesRefreshArguments<'a> {
    pub definition_ids: &'a [&'a str],
}
