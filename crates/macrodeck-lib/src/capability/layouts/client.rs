// capability/layouts/client.rs — registering layouts (the `layouts` host API).

use super::ops::{RegisterArguments, UnregisterArguments};
use super::{Layout, LayoutRegistration};
use crate::md_protocol::wire::{ProtocolError, codes};
use crate::md_protocol::{MdClient, host_ops};

impl MdClient {
    /// Offer a layout, or replace the one under the same local id; devices that use it
    /// pick up the new descriptor (`layouts`/`register`). Blocks.
    ///
    /// The runtime keeps the layout and registers it again with every session, so call
    /// this once per layout. While no session is open it is only kept: `Ok(None)`. For
    /// layouts known at start, [`Plugin::add_layout`](crate::Plugin::add_layout) does the
    /// same without a call.
    pub fn register_layout(
        &self,
        layout: Layout,
    ) -> Result<Option<LayoutRegistration>, ProtocolError> {
        let id = layout.id().to_string();
        self.layout_catalog().put(layout);
        if !self.is_connected() {
            return Ok(None);
        }
        self.send_layout(&id).map(Some)
    }

    /// Withdraw a layout by local id (`layouts`/`unregister`). Devices that use it keep
    /// their last geometry. Blocks.
    pub fn unregister_layout(&self, layout_id: &str) -> Result<(), ProtocolError> {
        self.layout_catalog().remove(layout_id);
        if !self.is_connected() {
            return Ok(());
        }
        let arguments = UnregisterArguments { layout_id };
        self.invoke_op(host_ops::LAYOUTS_UNREGISTER, Some(arguments))
            .map(|_| ())
    }

    /// Register one layout of the catalogue with the host and remember its qualified id.
    pub(crate) fn send_layout(&self, local_id: &str) -> Result<LayoutRegistration, ProtocolError> {
        let Some(layout) = self.layout_catalog().get(local_id) else {
            return Err(ProtocolError::new(
                codes::INVALID_PAYLOAD,
                &format!("no layout '{local_id}'"),
            ));
        };
        let arguments = RegisterArguments { layout: &layout };
        let data = self.invoke_op(host_ops::LAYOUTS_REGISTER, Some(arguments))?;
        let registration: LayoutRegistration = serde_json::from_value(data).map_err(|e| {
            ProtocolError::new(codes::INVALID_PAYLOAD, &format!("layouts/register: {e}"))
        })?;
        self.layout_catalog()
            .registered(local_id, &registration.layout_id);
        Ok(registration)
    }

    /// Register every layout of the catalogue (a session just opened). Blocks.
    pub(crate) fn send_layouts(&self) {
        for layout in self.layout_catalog().all() {
            match self.send_layout(layout.id()) {
                Ok(_) => {}
                // The session dropped meanwhile; the next one registers again.
                Err(e) if e.code == codes::CANCELLED => {
                    tracing::debug!(layout = layout.id(), "layout registration cut off: {e}")
                }
                Err(e) => tracing::warn!(layout = layout.id(), error = %e, "layout not registered"),
            }
        }
    }
}
