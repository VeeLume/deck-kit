// capability/ui/mod.rs — Macro Deck UI: views the host renders from a tree the plugin
// serves, and the modal dialogs an action opens on the client that ran it.
//!
//! The `ui` kind at local id `provider`: Macro Deck opens a session for one surface, the
//! plugin's [`UiProvider`] answers with a [`UiView`], and the runtime sends the view's tree
//! (`ui/snapshot`) and changes (`ui/patch`) and hands it the client's events. A dialog is
//! such a session, opened when an action calls
//! [`Interactions::show_modal`](crate::Interactions::show_modal) or a view's event calls
//! [`UiOrigin::show_modal`].
//!
//! Only `dialog` surfaces are declared unless the provider names others; the session
//! machinery is the same for every surface, but widgets, configuration views and pages
//! have only been tried as dialogs so far.

pub(crate) mod client;
pub(crate) mod hub;
pub(crate) mod ops;
pub(crate) mod registry;
pub mod style;
mod tree;
mod vocab;

pub use tree::{Align, Direction, Justify, Length, PatchOp, TextRole, TextWeight, UiNode};
pub use vocab::{ConfigEntryPoint, SessionMode, SurfaceKind, UiEventKind};

use deck_core::Context;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::capability::actions::CancelToken;
use crate::md_protocol::MdClient;
use crate::md_protocol::wire::ProtocolError;

/// Serves the plugin's views. Register it with
/// [`Plugin::ui_provider`](crate::Plugin::ui_provider).
pub trait UiProvider: Send + Sync + 'static {
    /// The surfaces this provider serves. Read once per connection, before anything else:
    /// no side effects, no I/O. Declaring a surface does not commit to every session for
    /// it ([`open`](Self::open) may decline).
    fn surfaces(&self) -> Vec<UiSurfaceKind> {
        vec![UiSurfaceKind::dialog()]
    }

    /// Build the view for one session, or `None` to decline it (a `view_id` this plugin
    /// does not serve, a surface kind it does not know). Runs on a worker thread.
    fn open(&self, cx: &Context, surface: &UiSurface) -> Option<Box<dyn UiView>>;
}

/// One open session: what one surface shows. Its methods never overlap.
pub trait UiView: Send + 'static {
    /// The whole tree as it is now. Asked when a client attaches, whenever the host has to
    /// resynchronise, and after [`UiUpdate::Rebuild`]; it must describe the state every
    /// patch sent so far has reached.
    fn tree(&mut self, cx: &Context) -> UiNode;

    /// A client acted on a node that declared the event ([`UiNode::on`]). Return what
    /// changed. A press on a node with an [`answer`](UiNode::answer) settles its dialog and
    /// never arrives here. Panicking faults the session.
    ///
    /// Runs while the session is held: hand anything slow, and any wait on a modal, to a
    /// thread (the `origin` is `Clone + Send`).
    fn event(&mut self, _cx: &Context, _event: &UiEvent, _origin: &UiOrigin) -> UiUpdate {
        UiUpdate::None
    }

    /// The host ended the session, or the connection dropped. Release what it holds.
    fn closed(&mut self, _cx: &Context, _reason: Option<&str>) {}
}

/// What an event changed.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum UiUpdate {
    #[default]
    None,
    /// Send the whole tree again ([`UiView::tree`]).
    Rebuild,
    /// Send these changes, applied together.
    Patch(Vec<PatchOp>),
}

/// A surface kind and how its sessions are shared, as the provider declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiSurfaceKind {
    pub kind: SurfaceKind,
    pub session_mode: SessionMode,
}

impl UiSurfaceKind {
    pub fn new(kind: SurfaceKind, session_mode: SessionMode) -> Self {
        Self { kind, session_mode }
    }

    /// A modal dialog, owned by one client.
    pub fn dialog() -> Self {
        Self::new(SurfaceKind::Dialog, SessionMode::Exclusive)
    }

    /// The tiles of the plugin's widget types, shared by every client showing one.
    pub fn widget() -> Self {
        Self::new(SurfaceKind::Widget, SessionMode::Shared)
    }

    /// A widget in the editor, and the picker card.
    pub fn preview() -> Self {
        Self::new(SurfaceKind::Preview, SessionMode::Shared)
    }

    /// A configuration form (a widget type's, with [`WidgetConfig`](crate::WidgetConfig)).
    pub fn config() -> Self {
        Self::new(SurfaceKind::Config, SessionMode::Exclusive)
    }
}

/// The surface a session is opened for.
#[derive(Debug, Clone, PartialEq)]
pub struct UiSurface {
    /// Host-issued; names the session in [`MdClient::rebuild_ui`].
    pub session_id: String,
    pub kind: SurfaceKind,
    pub session_mode: SessionMode,
    /// Everything the host says about the surface, as sent. The accessors below read the
    /// attributes this crate knows.
    pub attributes: Map<String, Value>,
    /// The UI model version the session is served at.
    pub ui_model_version: i32,
    /// The known attributes, read once.
    known: ops::SurfaceAttributes,
}

impl UiSurface {
    pub(crate) fn new(
        session_id: String,
        kind: SurfaceKind,
        session_mode: SessionMode,
        attributes: Map<String, Value>,
        ui_model_version: i32,
    ) -> Self {
        let known = ops::SurfaceAttributes::read(&attributes);
        Self {
            session_id,
            kind,
            session_mode,
            attributes,
            ui_model_version,
            known,
        }
    }

    pub fn is_dialog(&self) -> bool {
        self.kind == SurfaceKind::Dialog
    }

    /// Which of the plugin's dialogs to build ([`Modal::new`]'s `view_id`).
    pub fn view_id(&self) -> Option<&str> {
        self.known.view_id.as_deref()
    }

    pub fn modal_id(&self) -> Option<&str> {
        self.known.modal_id.as_deref()
    }

    /// Which form a `config` surface is for.
    pub fn entry_point(&self) -> Option<&ConfigEntryPoint> {
        self.known.entry_point.as_ref()
    }

    /// Whether this `widget` or `preview` surface draws the widget type with this qualified
    /// id (`cx.md().widget_type_id("tile")`).
    pub fn is_widget_of(&self, widget_type_id: &str) -> bool {
        matches!(self.kind, SurfaceKind::Widget | SurfaceKind::Preview)
            && self.widget_type() == Some(widget_type_id)
    }

    /// Whether this is the `config` surface (`widget-config` entry point) of the widget type
    /// with this qualified id: serve its form, usually [`WidgetConfig::view`](crate::WidgetConfig::view).
    pub fn is_widget_config_of(&self, widget_type_id: &str) -> bool {
        self.kind == SurfaceKind::Config
            && self.entry_point() == Some(&ConfigEntryPoint::WidgetConfig)
            && self.widget_type() == Some(widget_type_id)
    }

    /// The widget's data: on a `widget` or `preview` surface the stored (or draft) data, on
    /// a configuration surface the draft being edited. Empty when absent.
    pub fn widget_data(&self) -> Map<String, Value> {
        self.known.widget_data().cloned().unwrap_or_default()
    }

    /// The widget a `widget` or configuration surface is for; `None` for a preview or an
    /// unsaved widget.
    pub fn widget_id(&self) -> Option<&str> {
        self.known.widget_id.as_deref()
    }

    /// The qualified widget type id of a widget, preview or configuration surface.
    pub fn widget_type(&self) -> Option<&str> {
        self.known.widget_type.as_deref()
    }

    /// A picker card: draw a representative sample, without reading anything live.
    pub fn is_sample(&self) -> bool {
        self.known.sample == Some(true)
    }

    /// The corner radius the tile is drawn with, in reference pixels: the folder's, else
    /// the profile's default. A surface that states none (a preview) answers the default.
    pub fn corner_radius(&self) -> i32 {
        self.known
            .corner_radius
            .unwrap_or(tree::DEFAULT_CORNER_RADIUS)
    }

    /// The padding a tile keeps so its content clears its rounded corner
    /// ([`Length::widget_safe_area`] of [`corner_radius`](Self::corner_radius)): put it on
    /// the tile's root.
    pub fn safe_area(&self) -> Length {
        Length::widget_safe_area(self.corner_radius())
    }

    /// For a dialog, what the opener passed with [`Modal::data`]; for a widget or preview,
    /// the widget's stored (or draft) data.
    pub fn data(&self) -> Option<&Map<String, Value>> {
        self.known.data.as_ref()
    }

    /// One value of [`data`](Self::data).
    pub fn data_value(&self, key: &str) -> Option<&Value> {
        self.data()?.get(key)
    }

    /// The language the person reads Macro Deck in (`de`). An older host sends none.
    pub fn culture(&self) -> Option<&str> {
        self.known.culture.as_deref()
    }

    /// `h12` or `h23`, following the person's time format setting.
    pub fn hour_cycle(&self) -> Option<&str> {
        self.known.hour_cycle.as_deref()
    }
}

/// A client acted on a node.
#[derive(Debug, Clone, PartialEq)]
pub struct UiEvent {
    /// The node's id: a composed path (`picker.devices.dev-7`), or an input's data key.
    pub node_id: String,
    pub kind: UiEventKind,
    /// The event's payload, if it has one (an input's new value, a filter text, …).
    pub data: Option<Value>,
    /// The tree revision the client acted on.
    pub revision: Option<i64>,
}

/// The client an event came from: show it a failure, a dialog or a link. Usable after the
/// event returned (`Clone + Send`), but it acts only while that client is still attached
/// to the session; otherwise the calls answer `false`. An event Macro Deck raised itself
/// has no client and reaches nobody.
#[derive(Clone)]
pub struct UiOrigin {
    client: MdClient,
    session_id: String,
    client_id: Option<String>,
}

impl UiOrigin {
    pub(crate) fn new(client: MdClient, session_id: String, client_id: Option<String>) -> Self {
        Self {
            client,
            session_id,
            client_id,
        }
    }

    pub fn client_id(&self) -> Option<&str> {
        self.client_id.as_deref()
    }

    /// Show `message` on the client the way a failed action is shown. `false` when it no
    /// longer shows the session.
    pub fn report_failure(&self, message: &str) -> Result<bool, ProtocolError> {
        let Some(client_id) = &self.client_id else {
            return Ok(false);
        };
        self.client
            .ui_report_failure(&self.session_id, client_id, message)
    }

    /// Open an `http`/`https` page in the browser of the device that pressed. Only for
    /// about 10 seconds after the event, once per event, and only on a client that can
    /// open links (not a hardware deck): show the address in a dialog when it answers
    /// `false`.
    pub fn open_url(&self, url: &str) -> Result<bool, ProtocolError> {
        let Some(client_id) = &self.client_id else {
            return Ok(false);
        };
        self.client.ui_open_url(&self.session_id, client_id, url)
    }

    /// Open one of the plugin's dialogs on this client without waiting for an answer.
    /// `true` when it opened.
    pub fn show_modal(&self, modal: &Modal) -> Result<bool, ProtocolError> {
        let Some(client_id) = &self.client_id else {
            return Ok(false);
        };
        self.client
            .ui_origin_show_modal(&self.session_id, client_id, modal, false)
            .map(|id| id.is_some())
    }

    /// Open one of the plugin's dialogs on this client and wait for the answer, until the
    /// person answers, the dialog goes away, or `cancel` is set. Blocks: call it from a
    /// thread of its own, not from [`UiView::event`].
    pub fn show_modal_and_wait(
        &self,
        modal: &Modal,
        cancel: &CancelToken,
    ) -> Result<ModalOutcome, ProtocolError> {
        let Some(client_id) = &self.client_id else {
            return Ok(ModalOutcome::NotShown);
        };
        match self
            .client
            .ui_origin_show_modal(&self.session_id, client_id, modal, true)?
        {
            Some(modal_id) => Ok(self.client.await_modal(&modal_id, cancel)),
            None => Ok(ModalOutcome::NotShown),
        }
    }
}

impl std::fmt::Debug for UiOrigin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiOrigin")
            .field("session_id", &self.session_id)
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

/// A handle to an image Macro Deck serves (`UiResourceHandleDto`), from
/// [`MdClient::register_ui_resource`]. A tree references it instead of carrying bytes;
/// clients cache the bytes by `content_hash`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiResource {
    pub resource_id: String,
    pub content_hash: String,
    pub media_type: String,
    pub byte_length: i64,
}

impl From<&UiResource> for Value {
    fn from(r: &UiResource) -> Self {
        serde_json::to_value(r).expect("a resource handle serializes")
    }
}

/// A dialog to open: one of the plugin's views, by id.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Modal {
    pub(crate) view_id: String,
    pub(crate) title: Option<String>,
    pub(crate) data: Map<String, Value>,
}

impl Modal {
    /// `view_id` reaches the provider as [`UiSurface::view_id`].
    pub fn new(view_id: impl Into<String>) -> Self {
        Self {
            view_id: view_id.into(),
            ..Self::default()
        }
    }

    /// The heading Macro Deck draws above the view.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// What the dialog is about; reaches the provider as [`UiSurface::data`].
    pub fn data(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.data.insert(key.into(), value.into());
        self
    }
}

/// How a dialog ended.
#[derive(Debug, Clone, PartialEq)]
pub enum ModalOutcome {
    /// The person answered: the pressed node's [`answer`](UiNode::answer), or what a
    /// `modal.complete` event carried.
    Completed(Value),
    /// Everything else: dismissed, the client left, the run was cancelled or reached its
    /// deadline, the session faulted, the connection dropped.
    Cancelled,
    /// It never opened: nobody to show it to (a run without a client, a client that is
    /// gone), or a Macro Deck without modals.
    NotShown,
}

impl ModalOutcome {
    /// The answer, if there is one.
    pub fn value(&self) -> Option<&Value> {
        match self {
            Self::Completed(v) => Some(v),
            _ => None,
        }
    }

    /// The answer as a string ([`UiNode::answer`] values are strings).
    pub fn as_str(&self) -> Option<&str> {
        self.value().and_then(Value::as_str)
    }
}
