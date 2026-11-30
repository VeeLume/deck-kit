// capability/actions/client.rs — what the `actions` kind asks of the host: re-reading a
// button's state or icon sooner than the next poll.

use serde::Serialize;

use crate::md_protocol::wire::ProtocolError;
use crate::md_protocol::{MdClient, host_ops};

impl MdClient {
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
        self.state_update(crate::capability::actions::ops::KIND, Some(local_id));
    }
}

/// `widgets/invalidate-icon`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActionIdArguments<'a> {
    pub action_id: &'a str,
}
