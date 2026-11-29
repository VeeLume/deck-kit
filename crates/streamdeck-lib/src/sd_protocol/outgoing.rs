use streamdeck_views_macros::eventify;

pub use outgoing::views::*;
pub use outgoing::*;

#[eventify]
pub(crate) mod outgoing {
    use serde::Serialize;
    use serde_json::{Map, Value};

    #[derive(Debug, Serialize)]
    pub struct WireLogMessage {
        message: String,
    }
    #[derive(Debug, Serialize)]
    pub struct WireOpenUrl {
        url: String,
    }
    #[derive(Debug, Serialize)]
    pub struct WireLayout {
        layout: String,
    }
    #[derive(Debug, Serialize)]
    pub struct WireState {
        state: u8,
    }

    #[derive(Debug, Clone, Serialize)]
    #[serde(rename_all = "lowercase")]
    pub enum Target {
        Both,
        Hardware,
        Software,
    }

    #[derive(Debug, Serialize)]
    #[serde(rename_all = "camelCase")]
    #[serde(tag = "event")]
    pub enum OutgoingEvent {
        GetGlobalSettings {
            context: String,
        },

        GetSettings {
            context: String,
        },

        LogMessage {
            #[view(flatten)]
            payload: WireLogMessage,
        },

        OpenUrl {
            #[view(flatten)]
            payload: WireOpenUrl,
        },

        SendToPropertyInspector {
            context: String,
            payload: Value,
        },

        SetFeedback {
            context: String,
            payload: Value,
        },

        SetFeedbackLayout {
            context: String,
            #[view(flatten)]
            payload: WireLayout,
        },

        SetGlobalSettings {
            context: String,
            payload: Map<String, Value>,
        },

        SetImage {
            context: String,
            #[view(flatten)]
            payload: SetImagePayload,
        },

        SetSettings {
            context: String,
            payload: Map<String, Value>,
        },

        SetState {
            context: String,
            #[view(flatten)]
            payload: WireState,
        },

        SetTitle {
            context: String,
            #[view(flatten)]
            payload: SetTitlePayload,
        },

        SetTriggerDescription {
            context: String,
            #[view(flatten)]
            payload: TriggerPayload,
        },

        ShowAlert {
            context: String,
        },

        ShowOk {
            context: String,
        },

        SwitchToProfile {
            context: String,
            device: String,
            #[view(flatten)]
            payload: SwitchToProfilePayload,
        },
    }

    /// Payload for `switchToProfile`. Plugins may only switch to profiles
    /// bundled in their manifest; `profile` must match the manifest `Name`.
    #[derive(Debug, Clone, Serialize)]
    pub struct SwitchToProfilePayload {
        /// Bundled profile name; omitted switches back to the previous profile.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub profile: Option<String>,
        /// Zero-based page; omitted shows the page that was last visible.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub page: Option<u32>,
    }

    #[derive(Debug, Clone, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SetTitlePayload {
        /// Title to display; None resets to the user-configured title.
        pub title: Option<String>,
        /// Optional state for multi-state actions.
        pub state: Option<u8>,
        /// Which aspects to update.
        pub target: Option<Target>,
    }

    #[derive(Debug, Clone, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SetImagePayload {
        /// Path or base64 with data URI.
        pub image: Option<String>,
        /// Optional state for multi-state actions.
        pub state: Option<u8>,
        /// Which aspects to update.
        pub target: Option<Target>,
    }

    #[derive(Debug, Clone, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct TriggerPayload {
        pub long_touch: Option<String>,
        pub push: Option<String>,
        pub rotate: Option<String>,
        pub touch: Option<String>,
    }
}
