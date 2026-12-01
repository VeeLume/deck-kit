// capability/ui/client.rs — the `ui` kind's host calls: trees, patches and faults
// (`ui/snapshot`, `ui/patch`, `ui/fault`), what an event's origin does
// (`ui/origin.*`), and opening a dialog from an action (`action-interactions/show-modal`).

use deck_core::Context;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::Arc;

use super::hub::KeptResource;
use super::tree::{WirePatch, WireTree};
use super::{Modal, ModalOutcome, UiResource};
use crate::capability::actions::CancelToken;
use crate::md_protocol::wire::{self, ProtocolError, codes};
use crate::md_protocol::{MdClient, asset_kinds, host_ops};

/// The media types Macro Deck takes as UI resources from a plugin.
const UI_RESOURCE_TYPES: &[&str] = &["image/png", "image/jpeg", "image/webp", "image/gif"];

impl MdClient {
    /// Make `bytes` an image a tree can show ([`UiNode::image`](crate::UiNode::image),
    /// [`UiNode::source`](crate::UiNode::source)), under `name` (a letter or digit, then up
    /// to 63 letters, digits, `-` or `_`). Registering a name again replaces its picture:
    /// the handle's `resource_id` stays, its `content_hash` changes, so put the new handle
    /// in the tree. Bytes the host already holds are not sent again. Blocks.
    ///
    /// `media_type` is `image/png`, `image/jpeg`, `image/webp` or `image/gif` (Macro Deck
    /// takes no SVG from a plugin), at most `maxUiResourceBytes` (2 MiB).
    ///
    /// Macro Deck drops a plugin's resources when its session ends. The client keeps what
    /// it registered (the bytes stay in memory until [`remove_ui_resource`]) and registers
    /// it again on every new session; when a handle changes, every open view rebuilds. So
    /// build trees with the current handle, [`ui_resource`](Self::ui_resource), rather
    /// than one kept from an earlier call.
    ///
    /// [`remove_ui_resource`]: Self::remove_ui_resource
    pub fn register_ui_resource(
        &self,
        name: &str,
        bytes: &[u8],
        media_type: &str,
    ) -> Result<UiResource, ProtocolError> {
        let handle = self.send_ui_resource(name, bytes, media_type)?;
        self.ui_hub().keep_resource(
            name,
            KeptResource {
                bytes: Arc::from(bytes),
                media_type: media_type.to_string(),
                handle: handle.clone(),
            },
        );
        Ok(handle)
    }

    /// The current handle of a resource registered under `name`; `None` for a name never
    /// registered (or removed). Cheap: read it in [`UiView::tree`](crate::UiView::tree).
    pub fn ui_resource(&self, name: &str) -> Option<UiResource> {
        self.ui_hub().resource(name)
    }

    /// Register every kept resource with the session that just opened; rebuild every open
    /// view when a handle changed. On a resumed session the host still holds the bytes, so
    /// each costs one call and no upload.
    pub(crate) fn reregister_ui_resources(&self, cx: &Context) {
        let mut changed = false;
        for (name, kept) in self.ui_hub().kept_resources() {
            match self.send_ui_resource(&name, &kept.bytes, &kept.media_type) {
                Ok(handle) => {
                    if handle != kept.handle {
                        changed = true;
                        self.ui_hub()
                            .keep_resource(&name, KeptResource { handle, ..kept });
                    }
                }
                Err(e) => tracing::warn!("could not register the UI resource '{name}' again: {e}"),
            }
        }
        if changed {
            for session in self.ui_hub().all() {
                session.rebuild(cx);
            }
        }
    }

    fn send_ui_resource(
        &self,
        name: &str,
        bytes: &[u8],
        media_type: &str,
    ) -> Result<UiResource, ProtocolError> {
        if !UI_RESOURCE_TYPES.contains(&media_type) {
            return Err(ProtocolError::new(
                codes::INVALID_PAYLOAD,
                &format!("Macro Deck does not take '{media_type}' as a UI resource from a plugin."),
            ));
        }
        let content_hash = wire::content_hash(bytes);
        let register = || -> Result<RegisterResourceResult, ProtocolError> {
            let args = RegisterResourceArguments {
                name,
                content_hash: &content_hash,
                media_type,
            };
            let data = self.invoke_op(host_ops::UI_REGISTER_RESOURCE, Some(args))?;
            Ok(read::<RegisterResourceResult>(data))
        };
        let mut answer = register()?;
        if answer.resource.is_none() && answer.upload_required {
            self.upload_asset(asset_kinds::UI_RESOURCE, media_type, bytes)?;
            answer = register()?;
        }
        answer.resource.ok_or_else(|| {
            ProtocolError::new(
                codes::INVALID_PAYLOAD,
                "ui/register-resource answered no resource",
            )
        })
    }

    /// Free a resource's name and bytes (`ui/remove-resource`). Removing a name that holds
    /// nothing is not an error. Blocks.
    pub fn remove_ui_resource(&self, name: &str) -> Result<(), ProtocolError> {
        self.ui_hub().forget_resource(name);
        let args = RemoveResourceArguments { name };
        self.invoke_op(host_ops::UI_REMOVE_RESOURCE, Some(args))
            .map(|_| ())
    }

    /// Send a session's whole tree again, at a new revision, because what it shows changed
    /// outside an event (an adapter learnt something). `false` when no such session is
    /// open. Does not wait for the host.
    pub fn rebuild_ui(&self, cx: &Context, session_id: &str) -> bool {
        match self.ui_hub().session(session_id) {
            Some(session) => session.rebuild(cx),
            None => false,
        }
    }

    /// Send the whole tree again to every open view of the widget `widget_id`: the app,
    /// web clients and the renderer of a hardware deck's keys each have a session of their
    /// own, so keep a widget's state outside the view (by widget id) and call this when it
    /// changes. Does not wait: the views rebuild on a thread of their own, so it is safe
    /// from a view's own [`event`](crate::UiView::event) (whose session then rebuilds
    /// after the event returns). Returns how many views will rebuild.
    pub fn rebuild_widget(&self, cx: &Context, widget_id: &str) -> usize {
        let sessions = self.ui_hub().sessions_of_widget(widget_id);
        let count = sessions.len();
        if count == 0 {
            return 0;
        }
        let cx = cx.clone();
        let spawned = std::thread::Builder::new()
            .name("macrodeck-ui-rebuild".into())
            .spawn(move || {
                for session in sessions {
                    session.rebuild(&cx);
                }
            });
        match spawned {
            Ok(_) => count,
            Err(e) => {
                tracing::warn!("no thread to rebuild widget views: {e}");
                0
            }
        }
    }

    pub(crate) fn ui_snapshot(
        &self,
        session_id: &str,
        tree: &WireTree,
    ) -> Result<(), ProtocolError> {
        let args = SnapshotArguments { session_id, tree };
        self.invoke_op(host_ops::UI_SNAPSHOT, Some(args))
            .map(|_| ())
    }

    pub(crate) fn ui_patch(
        &self,
        session_id: &str,
        patch: &WirePatch,
    ) -> Result<(), ProtocolError> {
        let args = PatchArguments { session_id, patch };
        self.invoke_op(host_ops::UI_PATCH, Some(args)).map(|_| ())
    }

    pub(crate) fn ui_fault(
        &self,
        session_id: &str,
        code: &str,
        message: &str,
    ) -> Result<(), ProtocolError> {
        let args = FaultArguments {
            session_id,
            code,
            message: Some(message),
        };
        self.invoke_op(host_ops::UI_FAULT, Some(args)).map(|_| ())
    }

    pub(crate) fn ui_report_failure(
        &self,
        session_id: &str,
        client_id: &str,
        message: &str,
    ) -> Result<bool, ProtocolError> {
        let args = ReportFailureArguments {
            session_id,
            client_id,
            event_name: None,
            message,
        };
        let data = self.invoke_op(host_ops::UI_ORIGIN_REPORT_FAILURE, Some(args))?;
        Ok(read::<DeliveredResult>(data).delivered)
    }

    pub(crate) fn ui_open_url(
        &self,
        session_id: &str,
        client_id: &str,
        url: &str,
    ) -> Result<bool, ProtocolError> {
        let args = OpenUrlArguments {
            session_id,
            client_id,
            url,
        };
        let data = self.invoke_op(host_ops::UI_ORIGIN_OPEN_URL, Some(args))?;
        Ok(read::<DeliveredResult>(data).delivered)
    }

    /// `ui/origin.show-modal`. The modal id when it opened.
    pub(crate) fn ui_origin_show_modal(
        &self,
        session_id: &str,
        client_id: &str,
        modal: &Modal,
        await_result: bool,
    ) -> Result<Option<String>, ProtocolError> {
        let args = OriginShowModalArguments {
            session_id,
            client_id,
            modal: ModalArguments::of(modal, await_result),
        };
        let data = self.invoke_op(host_ops::UI_ORIGIN_SHOW_MODAL, Some(args))?;
        Ok(read::<ShowModalResult>(data).modal_id())
    }

    /// `action-interactions/show-modal`, for the execute `execute_id` names. The modal id
    /// when it opened.
    pub(crate) fn action_show_modal(
        &self,
        execute_id: &str,
        origin_client_id: Option<&str>,
        modal: &Modal,
        await_result: bool,
    ) -> Result<Option<String>, ProtocolError> {
        let args = ActionShowModalArguments {
            execute_correlation_id: execute_id,
            origin_client_id,
            modal: ModalArguments::of(modal, await_result),
        };
        let data = self.invoke_op(host_ops::ACTION_SHOW_MODAL, Some(args))?;
        Ok(read::<ShowModalResult>(data).modal_id())
    }

    /// Block until the modal ends or `cancel` is set.
    pub(crate) fn await_modal(&self, modal_id: &str, cancel: &CancelToken) -> ModalOutcome {
        self.ui_hub().await_modal(modal_id, cancel)
    }
}

/// A result's fields, or their defaults when the host sent none (an older host).
fn read<T: for<'de> Deserialize<'de> + Default>(data: Value) -> T {
    serde_json::from_value(data).unwrap_or_default()
}

/// `UiRegisterResourceArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RegisterResourceArguments<'a> {
    pub name: &'a str,
    pub content_hash: &'a str,
    pub media_type: &'a str,
}

/// `UiRegisterResourceResult`: a handle, or a request to upload the bytes first.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct RegisterResourceResult {
    pub resource: Option<UiResource>,
    pub upload_required: bool,
}

/// `UiRemoveResourceArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RemoveResourceArguments<'a> {
    pub name: &'a str,
}

/// `UiSnapshotArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotArguments<'a> {
    pub session_id: &'a str,
    pub tree: &'a WireTree,
}

/// `UiPatchArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PatchArguments<'a> {
    pub session_id: &'a str,
    pub patch: &'a WirePatch,
}

/// `UiFaultArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FaultArguments<'a> {
    pub session_id: &'a str,
    pub code: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<&'a str>,
}

/// `UiOriginReportFailureArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReportFailureArguments<'a> {
    pub session_id: &'a str,
    pub client_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_name: Option<&'a str>,
    /// A localized text: a plain string is one.
    pub message: &'a str,
}

/// `UiOriginOpenUrlArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OpenUrlArguments<'a> {
    pub session_id: &'a str,
    pub client_id: &'a str,
    pub url: &'a str,
}

/// What both ways of opening a modal carry.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ModalArguments<'a> {
    pub view_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<&'a str>,
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub data: &'a Map<String, Value>,
    pub await_result: bool,
}

impl<'a> ModalArguments<'a> {
    fn of(modal: &'a Modal, await_result: bool) -> Self {
        Self {
            view_id: &modal.view_id,
            title: modal.title.as_deref(),
            data: &modal.data,
            await_result,
        }
    }
}

/// `UiOriginShowModalArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OriginShowModalArguments<'a> {
    pub session_id: &'a str,
    pub client_id: &'a str,
    #[serde(flatten)]
    pub modal: ModalArguments<'a>,
}

/// `ActionInteractionsShowModalArguments`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ActionShowModalArguments<'a> {
    /// The host opens the modal only while this names a live execute of this plugin.
    pub execute_correlation_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin_client_id: Option<&'a str>,
    #[serde(flatten)]
    pub modal: ModalArguments<'a>,
}

/// `ActionInteractionsShowModalResult`, `UiOriginShowModalResult`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct ShowModalResult {
    pub opened: bool,
    pub modal_id: String,
}

impl ShowModalResult {
    fn modal_id(self) -> Option<String> {
        (self.opened && !self.modal_id.is_empty()).then_some(self.modal_id)
    }
}

/// `UiOriginReportFailureResult`, `UiOriginOpenUrlResult`.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct DeliveredResult {
    pub delivered: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn modal_arguments_are_flat() {
        let modal = Modal::new("pick")
            .title("Pick one")
            .data("deviceId", "dev-7");
        let args = ActionShowModalArguments {
            execute_correlation_id: "exec-1",
            origin_client_id: Some("c1"),
            modal: ModalArguments::of(&modal, true),
        };
        assert_eq!(
            serde_json::to_value(args).unwrap(),
            json!({ "executeCorrelationId": "exec-1", "originClientId": "c1", "viewId": "pick",
                    "title": "Pick one", "data": { "deviceId": "dev-7" }, "awaitResult": true })
        );
        let bare = Modal::new("pick");
        let args = OriginShowModalArguments {
            session_id: "s",
            client_id: "c",
            modal: ModalArguments::of(&bare, false),
        };
        assert_eq!(
            serde_json::to_value(args).unwrap(),
            json!({ "sessionId": "s", "clientId": "c", "viewId": "pick", "awaitResult": false })
        );
    }

    #[test]
    fn a_modal_that_did_not_open_has_no_id() {
        assert_eq!(
            read::<ShowModalResult>(json!({ "opened": false })).modal_id(),
            None
        );
        assert_eq!(read::<ShowModalResult>(Value::Null).modal_id(), None);
        assert_eq!(
            read::<ShowModalResult>(json!({ "opened": true, "modalId": "m" })).modal_id(),
            Some("m".into())
        );
    }
}
