// sd_protocol.rs
use serde_json::{Map, Value};
use tracing::trace;

pub mod incoming;
pub mod outgoing;

// =========================
// Thin, typed client
// =========================

use crossbeam_channel::Sender;

use crate::{
    bus::RuntimeMsg,
    outgoing::{OutgoingEvent, Target, views::*},
};

#[derive(Clone)]
pub struct SdClient {
    tx: Sender<RuntimeMsg>,
    plugin_uuid: String,
}

impl SdClient {
    pub(crate) fn new(tx: Sender<RuntimeMsg>, plugin_uuid: impl Into<String>) -> Self {
        Self {
            tx,
            plugin_uuid: plugin_uuid.into(),
        }
    }

    #[inline]
    fn send(&self, o: OutgoingEvent) {
        trace!("📤 WebSocket outgoing: {:#?}", o);
        let _ = self.tx.send(RuntimeMsg::Outgoing(o));
    }

    pub fn get_global_settings(&self) {
        self.send(
            GetGlobalSettings {
                context: self.plugin_uuid.clone(),
            }
            .into_event(),
        );
    }
    pub fn get_settings(&self, context: impl Into<String>) {
        self.send(OutgoingEvent::GetSettings {
            context: context.into(),
        });
    }
    pub fn log_message(&self, message: impl Into<String>) {
        self.send(
            outgoing::views::LogMessage {
                message: message.into(),
            }
            .into_event(),
        );
    }
    pub fn open_url(&self, url: impl Into<String>) {
        self.send(OpenUrl { url: url.into() }.into_event());
    }
    pub fn send_to_property_inspector(&self, context: impl Into<String>, payload: Value) {
        self.send(
            SendToPropertyInspector {
                context: context.into(),
                payload,
            }
            .into_event(),
        );
    }
    pub fn set_feedback(&self, context: impl Into<String>, payload: Value) {
        self.send(
            SetFeedback {
                context: context.into(),
                payload,
            }
            .into_event(),
        );
    }
    pub fn set_feedback_layout(&self, context: impl Into<String>, layout: impl Into<String>) {
        self.send(
            SetFeedbackLayout {
                context: context.into(),
                layout: layout.into(),
            }
            .into_event(),
        );
    }
    pub fn set_global_settings(&self, settings: Map<String, Value>) {
        self.send(
            SetGlobalSettings {
                context: self.plugin_uuid.clone(),
                payload: settings,
            }
            .into_event(),
        );
    }
    pub fn set_image(
        &self,
        context: impl Into<String>,
        image_base64: Option<String>,
        state: Option<u8>,
        target: Option<Target>,
    ) {
        self.send(
            SetImage {
                context: context.into(),
                image: image_base64,
                state,
                target,
            }
            .into_event(),
        );
    }
    pub fn set_settings(&self, context: impl Into<String>, settings: Map<String, Value>) {
        self.send(
            SetSettings {
                context: context.into(),
                payload: settings,
            }
            .into_event(),
        );
    }
    /// Switch `device` to a profile bundled with the plugin (`profile` must
    /// match the manifest `Profiles[].Name`), optionally at a zero-based
    /// `page`. `profile: None` switches back to the previous profile.
    pub fn switch_to_profile(
        &self,
        device: impl Into<String>,
        profile: Option<String>,
        page: Option<u32>,
    ) {
        self.send(
            SwitchToProfile {
                context: self.plugin_uuid.clone(),
                device: device.into(),
                profile,
                page,
            }
            .into_event(),
        );
    }
    pub fn set_state(&self, context: impl Into<String>, state: u8) {
        self.send(
            SetState {
                context: context.into(),
                state,
            }
            .into_event(),
        );
    }
    pub fn set_title(
        &self,
        context: impl Into<String>,
        title: Option<String>,
        state: Option<u8>,
        target: Option<Target>,
    ) {
        self.send(
            SetTitle {
                context: context.into(),
                title: title,
                state,
                target,
            }
            .into_event(),
        );
    }

    // ergonomic helpers
    pub fn set_title_simple(&self, ctx: impl Into<String>, title: impl Into<String>) {
        self.set_title(ctx, Some(title.into()), None, None);
    }
    pub fn clear_title(&self, ctx: impl Into<String>) {
        self.set_title(ctx, None, None, None);
    }
    pub fn set_image_b64(&self, ctx: impl Into<String>, b64: impl Into<String>) {
        self.set_image(ctx, Some(b64.into()), None, None);
    }

    pub fn set_trigger_description(
        &self,
        context: impl Into<String>,
        long_touch: Option<String>,
        push: Option<String>,
        rotate: Option<String>,
        touch: Option<String>,
    ) {
        self.send(
            SetTriggerDescription {
                context: context.into(),
                long_touch,
                push,
                rotate,
                touch,
            }
            .into_event(),
        );
    }
    pub fn show_alert(&self, context: impl Into<String>) {
        self.send(
            ShowAlert {
                context: context.into(),
            }
            .into_event(),
        );
    }
    pub fn show_ok(&self, context: impl Into<String>) {
        self.send(
            ShowOk {
                context: context.into(),
            }
            .into_event(),
        );
    }
}
