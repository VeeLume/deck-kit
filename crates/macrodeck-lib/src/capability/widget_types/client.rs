// capability/widget_types/client.rs — registering widget types (the `widget-types` host API).

use super::ops::{GetDataArguments, RegisterArguments, UnregisterArguments};
use super::{StoredWidget, WidgetType, WidgetTypeRegistration};
use crate::md_protocol::wire::{ProtocolError, codes};
use crate::md_protocol::{MdClient, host_ops};

impl MdClient {
    /// Offer a widget type, or replace the one under the same local id; placed widgets pick
    /// up the new descriptor (`widget-types`/`register`). Blocks.
    ///
    /// The runtime keeps it and registers it again with every session. While no session is
    /// open it is only kept: `Ok(None)`. For types known at start,
    /// [`Plugin::add_widget_type`](crate::Plugin::add_widget_type) does the same.
    pub fn register_widget_type(
        &self,
        widget_type: WidgetType,
    ) -> Result<Option<WidgetTypeRegistration>, ProtocolError> {
        let id = widget_type.id().to_string();
        self.widget_type_catalog().put(widget_type);
        if !self.is_connected() {
            return Ok(None);
        }
        self.send_widget_type(&id).map(Some)
    }

    /// Stop offering a widget type (`widget-types`/`unregister`). Widgets already placed
    /// keep their type and data and come back when it is registered again. Blocks.
    pub fn unregister_widget_type(&self, local_id: &str) -> Result<(), ProtocolError> {
        self.widget_type_catalog().remove(local_id);
        if !self.is_connected() {
            return Ok(());
        }
        let arguments = UnregisterArguments {
            widget_type_id: local_id,
        };
        self.invoke_op(host_ops::WIDGET_TYPES_UNREGISTER, Some(arguments))
            .map(|_| ())
    }

    /// A widget's saved configuration at this moment (`widgets/get-data`), for a widget of
    /// one of the plugin's own types: an action or a dialog outlives the press that started
    /// it, and the user may have changed the widget meanwhile. `Ok(None)` for a widget that
    /// does not exist or is not the plugin's, and on a Macro Deck that predates the call:
    /// treat it as "not known". Blocks.
    pub fn widget_data(&self, widget_id: &str) -> Result<Option<StoredWidget>, ProtocolError> {
        let arguments = GetDataArguments { widget_id };
        let data = match self.invoke_op(host_ops::WIDGETS_GET_DATA, Some(arguments)) {
            Ok(data) => data,
            Err(e) if e.code == codes::CAPABILITY_UNSUPPORTED => return Ok(None),
            Err(e) => return Err(e),
        };
        // No result (or an empty one) for a widget the plugin may not read.
        Ok(serde_json::from_value::<StoredWidget>(data).ok())
    }

    /// The qualified id of one of the plugin's widget types (`plugin.id::id`): what a
    /// widget surface's `widgetType` names. See [`UiSurface::is_widget_of`](crate::UiSurface::is_widget_of).
    pub fn widget_type_id(&self, local_id: &str) -> String {
        self.widget_type_catalog().qualified(local_id)
    }

    fn send_widget_type(&self, local_id: &str) -> Result<WidgetTypeRegistration, ProtocolError> {
        let Some(widget_type) = self.widget_type_catalog().get(local_id) else {
            return Err(ProtocolError::new(
                codes::INVALID_PAYLOAD,
                &format!("no widget type '{local_id}'"),
            ));
        };
        let arguments = RegisterArguments {
            widget_type: &widget_type,
        };
        let data = self.invoke_op(host_ops::WIDGET_TYPES_REGISTER, Some(arguments))?;
        let registration: WidgetTypeRegistration = serde_json::from_value(data).map_err(|e| {
            ProtocolError::new(
                codes::INVALID_PAYLOAD,
                &format!("widget-types/register: {e}"),
            )
        })?;
        self.widget_type_catalog()
            .registered(local_id, &registration.widget_type_id);
        Ok(registration)
    }

    /// Register every type of the catalogue (a session just opened). Blocks.
    pub(crate) fn send_widget_types(&self) {
        for widget_type in self.widget_type_catalog().all() {
            match self.send_widget_type(widget_type.id()) {
                Ok(r) => tracing::debug!(widget_type = %r.widget_type_id, "widget type registered"),
                Err(e) if e.code == codes::CANCELLED => {
                    tracing::debug!(widget_type = widget_type.id(), "registration cut off: {e}")
                }
                Err(e) => {
                    tracing::warn!(widget_type = widget_type.id(), error = %e, "widget type not registered")
                }
            }
        }
    }
}
