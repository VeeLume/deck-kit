// md_protocol/catalog.rs — the protocol names this crate uses: host operations, the
// host APIs it tells apart in a `host.state` push, asset kinds. The drift tests check each
// against the spec's `x-macrodeck-*` lists.

/// The asset kinds this crate uploads (`x-macrodeck-asset-kinds`).
pub(crate) mod asset_kinds {
    /// The plugin's own icon.
    pub(crate) const ICON: &str = "icon";
    /// A button icon an action provides.
    pub(crate) const ACTION_ICON: &str = "action-icon";
    /// An image a UI tree shows (`ui/register-resource`).
    pub(crate) const UI_RESOURCE: &str = "ui-resource";
    /// A bundled icon pack archive (development sync, `icon-packs/sync-bundled`).
    pub(crate) const ICON_PACK: &str = "icon-pack";

    #[cfg(test)]
    pub(crate) const ALL: &[&str] = &[ICON, ACTION_ICON, UI_RESOURCE, ICON_PACK];
}

/// The asset kinds the host sends this crate over `host.asset.*`: an icon of a device's
/// surface (`icon`, as above) and the picture of one key. The receiver takes a transfer by
/// its id, whatever its kind.
#[cfg(test)]
pub(crate) mod received_asset_kinds {
    pub(crate) const KEY_IMAGE: &str = "key-image";

    pub(crate) const ALL: &[&str] = &[super::asset_kinds::ICON, KEY_IMAGE];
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
    pub(crate) const ACTION_SHOW_MODAL: HostOp = op("action-interactions", "show-modal");
    pub(crate) const UI_SNAPSHOT: HostOp = op("ui", "snapshot");
    pub(crate) const UI_PATCH: HostOp = op("ui", "patch");
    pub(crate) const UI_FAULT: HostOp = op("ui", "fault");
    pub(crate) const UI_ORIGIN_REPORT_FAILURE: HostOp = op("ui", "origin.report-failure");
    pub(crate) const UI_ORIGIN_SHOW_MODAL: HostOp = op("ui", "origin.show-modal");
    pub(crate) const UI_ORIGIN_OPEN_URL: HostOp = op("ui", "origin.open-url");
    pub(crate) const UI_REGISTER_RESOURCE: HostOp = op("ui", "register-resource");
    pub(crate) const UI_REMOVE_RESOURCE: HostOp = op("ui", "remove-resource");
    pub(crate) const WIDGET_TYPES_REGISTER: HostOp = op("widget-types", "register");
    pub(crate) const WIDGET_TYPES_UNREGISTER: HostOp = op("widget-types", "unregister");
    pub(crate) const WIDGETS_GET_DATA: HostOp = op("widgets", "get-data");
    pub(crate) const CONFIG_ENTRIES: HostOp = op(super::host_apis::CONFIG, "entries");
    pub(crate) const CONFIG_GET_STRING: HostOp = op(super::host_apis::CONFIG, "get-string");
    pub(crate) const CONFIG_GET_SECRET: HostOp = op(super::host_apis::CONFIG, "get-secret");
    pub(crate) const CONFIG_SET_STRING: HostOp = op(super::host_apis::CONFIG, "set-string");
    pub(crate) const CONFIG_SET_SECRET: HostOp = op(super::host_apis::CONFIG, "set-secret");
    pub(crate) const LAYOUTS_REGISTER: HostOp = op("layouts", "register");
    pub(crate) const LAYOUTS_UNREGISTER: HostOp = op("layouts", "unregister");
    pub(crate) const DEVICES_REGISTER: HostOp = op("devices", "register");
    pub(crate) const DEVICES_UPDATE: HostOp = op("devices", "update");
    pub(crate) const DEVICES_PRESENCE: HostOp = op("devices", "presence");
    pub(crate) const DEVICES_UNREGISTER: HostOp = op("devices", "unregister");
    pub(crate) const DEVICES_INTERACTION: HostOp = op("devices", "interaction");
    pub(crate) const DEVICES_ICON: HostOp = op("devices", "icon");
    pub(crate) const DEVICES_WIDGET_ICON: HostOp = op("devices", "widget-icon");
    pub(crate) const DEVICES_KEY_IMAGE: HostOp = op("devices", "key-image");
    pub(crate) const DEVICES_CLOSE: HostOp = op("devices", "close");
    pub(crate) const ICON_PACKS_SYNC_BUNDLED: HostOp = op("icon-packs", "sync-bundled");
    pub(crate) const ICON_PACKS_GET_ICON_RESOURCE: HostOp = op("icon-packs", "get-icon-resource");
    pub(crate) const ICON_PACKS_GET_ICON: HostOp = op("icon-packs", "get-icon");

    #[cfg(test)]
    pub(crate) const ALL: &[HostOp] = &[
        WIDGETS_INVALIDATE_ICON,
        VARIABLES_REFRESH,
        NOTIFICATIONS_NOTIFY,
        DESKTOP_NOTIFICATIONS_SHOW,
        REQUEST_ITEM_PICKER,
        REQUEST_DEVICE_PICKER,
        ACTION_SHOW_MODAL,
        UI_SNAPSHOT,
        UI_PATCH,
        UI_FAULT,
        UI_ORIGIN_REPORT_FAILURE,
        UI_ORIGIN_SHOW_MODAL,
        UI_ORIGIN_OPEN_URL,
        UI_REGISTER_RESOURCE,
        UI_REMOVE_RESOURCE,
        WIDGET_TYPES_REGISTER,
        WIDGET_TYPES_UNREGISTER,
        WIDGETS_GET_DATA,
        CONFIG_ENTRIES,
        CONFIG_GET_STRING,
        CONFIG_GET_SECRET,
        CONFIG_SET_STRING,
        CONFIG_SET_SECRET,
        LAYOUTS_REGISTER,
        LAYOUTS_UNREGISTER,
        DEVICES_REGISTER,
        DEVICES_UPDATE,
        DEVICES_PRESENCE,
        DEVICES_UNREGISTER,
        DEVICES_INTERACTION,
        DEVICES_ICON,
        DEVICES_WIDGET_ICON,
        DEVICES_KEY_IMAGE,
        DEVICES_CLOSE,
        ICON_PACKS_SYNC_BUNDLED,
        ICON_PACKS_GET_ICON_RESOURCE,
        ICON_PACKS_GET_ICON,
    ];
}

/// Host APIs this crate tells apart in a `host.state` push.
pub(crate) mod host_apis {
    /// No data: "your config changed, read it again".
    pub(crate) const CONFIG: &str = "config";
}
