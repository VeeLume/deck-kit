// md_protocol/notifications.rs — in-app and desktop notifications.

use serde::Serialize;

use super::wire::ProtocolError;
use super::{MdClient, host_ops};

impl MdClient {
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
}

/// `notifications/notify`, and `DesktopNotificationShowArguments`.
#[derive(Serialize)]
pub(crate) struct NotificationArguments {
    pub title: String,
    pub message: String,
}
