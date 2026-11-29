use streamdeck_views_macros::viewify;

pub use incoming::views::*;
pub use incoming::*;

#[viewify]
pub(crate) mod incoming {
    use serde::Deserialize;
    use serde_json::{Map, Value};

    #[derive(Debug, Clone, Deserialize)]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub struct Size {
        pub columns: i64,
        pub rows: i64,
    }

    #[derive(Debug, Clone, Deserialize, Copy)]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub struct Coordinates {
        pub column: i64,
        pub row: i64,
    }

    #[derive(Debug, Clone, Deserialize)]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub struct DeviceInfo {
        pub name: String,
        #[serde(rename = "type")]
        pub r#type: i64,
        pub size: Size,
    }

    #[derive(Debug, Clone, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub enum TitleAlignment {
        Bottom,
        Middle,
        Top,
    }

    #[derive(Debug, Clone, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub struct TitleParameters {
        pub font_family: String,
        pub font_size: i64,
        pub font_style: String,
        pub font_underline: bool,
        pub show_title: bool,
        pub title_alignment: TitleAlignment,
        pub title_color: String,
    }

    #[derive(Debug, Deserialize)]
    #[serde(tag = "event")]
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub enum IncomingEvent {
        ApplicationDidLaunch {
            #[view(flatten)]
            payload: ApplicationPayload,
        },

        ApplicationDidTerminate {
            #[view(flatten)]
            payload: ApplicationPayload,
        },

        DeviceDidChange {
            device: String,
            #[serde(rename = "deviceInfo")]
            #[view(flatten)]
            device_info: DeviceInfo,
        },

        DeviceDidConnect {
            device: String,
            #[serde(rename = "deviceInfo")]
            #[view(flatten)]
            device_info: DeviceInfo,
        },

        DeviceDidDisconnect {
            device: String,
        },

        DialDown {
            action: String,
            context: String,
            device: String,
            #[view(flatten)]
            payload: DialDownPayload,
        },

        DialRotate {
            action: String,
            context: String,
            device: String,
            #[view(flatten)]
            payload: DialRotatePayload,
        },

        DialUp {
            action: String,
            context: String,
            device: String,
            #[view(flatten)]
            payload: DialDownPayload,
        },

        DidReceiveDeepLink {
            #[view(flatten)]
            payload: UrlPayload,
        },

        DidReceiveGlobalSettings {
            id: Option<String>,
            #[view(flatten)]
            payload: SettingsPayload,
        },

        #[serde(rename = "sendToPlugin")]
        DidReceivePropertyInspectorMessage {
            action: String,
            context: String,
            device: String,
            payload: Value,
        },

        DidReceiveResources {
            action: String,
            context: String,
            device: String,
            id: Option<String>,
            #[view(flatten)]
            payload: ActionPayload,
        },

        DidReceiveSecrets {
            #[view(flatten)]
            payload: SecretsPayload,
        },

        DidReceiveSettings {
            action: String,
            context: String,
            device: String,
            id: Option<String>,
            #[view(flatten)]
            payload: ActionPayload,
        },

        KeyDown {
            action: String,
            context: String,
            device: String,
            #[view(flatten)]
            payload: KeyPayload,
        },

        KeyUp {
            action: String,
            context: String,
            device: String,
            #[view(flatten)]
            payload: KeyPayload,
        },

        PropertyInspectorDidAppear {
            action: String,
            context: String,
            device: String,
        },

        PropertyInspectorDidDisappear {
            action: String,
            context: String,
            device: String,
        },

        SystemDidWakeUp,

        TitleParametersDidChange {
            action: String,
            context: String,
            device: String,
            #[view(flatten)]
            payload: TitleParametersDidChangePayload,
        },

        TouchTap {
            action: String,
            context: String,
            device: String,
            #[view(flatten)]
            payload: TouchTapPayload,
        },

        WillAppear {
            action: String,
            context: String,
            device: String,
            #[view(flatten)]
            payload: ActionPayload,
        },

        WillDisappear {
            action: String,
            context: String,
            device: String,
            #[view(flatten)]
            payload: ActionPayload,
        },
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub struct ApplicationPayload {
        pub application: String,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub struct UrlPayload {
        pub url: String,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub struct SettingsPayload {
        pub settings: Map<String, Value>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub struct SecretsPayload {
        pub secrets: Map<String, Value>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub struct DialDownPayload {
        pub controller: String,
        pub coordinates: Coordinates,
        pub settings: Map<String, Value>,
        pub resources: Map<String, Value>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub struct DialRotatePayload {
        pub controller: String,
        pub coordinates: Coordinates,
        pub pressed: bool,
        pub ticks: i64,
        pub settings: Map<String, Value>,
        pub resources: Map<String, Value>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub struct TouchTapPayload {
        pub controller: String,
        pub coordinates: Coordinates,
        pub hold: bool,
        pub resources: Map<String, Value>,
        pub settings: Map<String, Value>,
        pub tap_pos: [i64; 2],
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub struct TitleParametersDidChangePayload {
        pub controller: String,
        pub coordinates: Coordinates,
        pub is_in_multi_action: bool,
        pub resources: Map<String, Value>,
        pub settings: Map<String, Value>,
        pub state: Option<u8>,
        pub title: String,
        pub title_parameters: TitleParameters,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub struct ActionPayload {
        pub controller: String,
        pub coordinates: Option<Coordinates>,
        pub is_in_multi_action: bool,
        pub resources: Map<String, Value>,
        pub settings: Map<String, Value>,
        pub state: Option<u8>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[cfg_attr(debug_assertions, serde(deny_unknown_fields))]
    pub struct KeyPayload {
        pub controller: String,
        pub coordinates: Option<Coordinates>,
        pub is_in_multi_action: bool,
        pub resources: Map<String, Value>,
        pub settings: Map<String, Value>,
        pub state: Option<u8>,
        pub user_desired_state: Option<u8>,
    }
}
