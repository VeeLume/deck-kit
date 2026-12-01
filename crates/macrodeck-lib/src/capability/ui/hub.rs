// capability/ui/hub.rs — what the runtime holds for the `ui` kind: the provider, the open
// sessions and the modals an action or a view is waiting on.
//!
//! A session delivers to its view under its own lock, so the view's methods never overlap,
//! and sends what the view produced through its own queue and thread, in order: a tree and
//! the patches that follow it reach the host in the order they were made, and a slow host
//! never holds up the worker that served the event.
//!
//! A modal's answer is a separate `ui/modal.result` call that can arrive before the opener
//! has started waiting (right after the host answered `show-modal`); it is kept until then.

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded, unbounded};
use deck_core::Context;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::tree::{WirePatch, WireTree, patch_to_wire};
use super::{ModalOutcome, UiEvent, UiOrigin, UiResource, UiSurface, UiUpdate, UiView};
use crate::capability::actions::CancelToken;
use crate::md_protocol::MdClient;

/// Answers kept for modals nobody waits on yet. The host sends one per awaited modal, so
/// this only grows if openers give up between the open and the answer.
const MAX_EARLY_ANSWERS: usize = 64;

#[derive(Default)]
pub(crate) struct UiHub {
    /// By session id.
    sessions: Mutex<HashMap<String, Arc<UiSession>>>,
    modals: Mutex<Modals>,
    /// The resources the plugin registered, by name: Macro Deck drops them with the plugin
    /// session, so they are registered again on every session.
    resources: Mutex<HashMap<String, KeptResource>>,
}

/// A registered resource: its bytes (to register it again) and the handle last answered.
#[derive(Clone)]
pub(crate) struct KeptResource {
    pub bytes: Arc<[u8]>,
    pub media_type: String,
    pub handle: UiResource,
}

#[derive(Default)]
struct Modals {
    waiting: HashMap<String, Sender<ModalOutcome>>,
    /// Answers that arrived before their opener waited, oldest first.
    early: Vec<(String, ModalOutcome)>,
}

impl UiHub {
    // ---- sessions -----------------------------------------------------------

    pub(crate) fn insert(&self, session: Arc<UiSession>) {
        let mut sessions = self.sessions.lock().unwrap();
        sessions.insert(session.surface.session_id.clone(), session);
    }

    pub(crate) fn session(&self, session_id: &str) -> Option<Arc<UiSession>> {
        self.sessions.lock().unwrap().get(session_id).cloned()
    }

    /// Forget a session; the caller closes it.
    pub(crate) fn take(&self, session_id: &str) -> Option<Arc<UiSession>> {
        self.sessions.lock().unwrap().remove(session_id)
    }

    /// The open sessions that show the widget `widget_id` (one per viewer: the app, a web
    /// client, the renderer of a hardware deck's keys).
    pub(crate) fn sessions_of_widget(&self, widget_id: &str) -> Vec<Arc<UiSession>> {
        let sessions = self.sessions.lock().unwrap();
        sessions
            .values()
            .filter(|s| s.surface.widget_id() == Some(widget_id))
            .cloned()
            .collect()
    }

    pub(crate) fn all(&self) -> Vec<Arc<UiSession>> {
        self.sessions.lock().unwrap().values().cloned().collect()
    }

    pub(crate) fn take_all(&self) -> Vec<Arc<UiSession>> {
        self.sessions
            .lock()
            .unwrap()
            .drain()
            .map(|(_, s)| s)
            .collect()
    }

    // ---- resources ----------------------------------------------------------

    pub(crate) fn keep_resource(&self, name: &str, kept: KeptResource) {
        self.resources
            .lock()
            .unwrap()
            .insert(name.to_string(), kept);
    }

    pub(crate) fn forget_resource(&self, name: &str) {
        self.resources.lock().unwrap().remove(name);
    }

    pub(crate) fn resource(&self, name: &str) -> Option<UiResource> {
        let resources = self.resources.lock().unwrap();
        resources.get(name).map(|k| k.handle.clone())
    }

    pub(crate) fn kept_resources(&self) -> Vec<(String, KeptResource)> {
        let resources = self.resources.lock().unwrap();
        resources
            .iter()
            .map(|(n, k)| (n.clone(), k.clone()))
            .collect()
    }

    // ---- modals -------------------------------------------------------------

    /// Start waiting for `modal_id`'s answer.
    fn expect(&self, modal_id: &str) -> Receiver<ModalOutcome> {
        let (tx, rx) = bounded(1);
        let mut modals = self.modals.lock().unwrap();
        match modals.early.iter().position(|(id, _)| id == modal_id) {
            Some(i) => {
                let (_, outcome) = modals.early.remove(i);
                let _ = tx.send(outcome);
            }
            None => {
                modals.waiting.insert(modal_id.to_string(), tx);
            }
        }
        rx
    }

    /// A modal ended: wake its opener, or keep the answer for it.
    pub(crate) fn settle(&self, modal_id: &str, outcome: ModalOutcome) {
        let mut modals = self.modals.lock().unwrap();
        match modals.waiting.remove(modal_id) {
            Some(tx) => {
                let _ = tx.send(outcome);
            }
            None => {
                if modals.early.len() >= MAX_EARLY_ANSWERS {
                    modals.early.remove(0);
                }
                modals.early.push((modal_id.to_string(), outcome));
            }
        }
    }

    fn forget(&self, modal_id: &str) {
        self.modals.lock().unwrap().waiting.remove(modal_id);
    }

    /// The connection dropped: the host cancels every open modal, so nobody waits on.
    pub(crate) fn cancel_modals(&self) {
        let mut modals = self.modals.lock().unwrap();
        for (_, tx) in modals.waiting.drain() {
            let _ = tx.send(ModalOutcome::Cancelled);
        }
        modals.early.clear();
    }

    /// Block until `modal_id` ends or `cancel` is set (a cancel reads as
    /// [`ModalOutcome::Cancelled`]).
    pub(crate) fn await_modal(&self, modal_id: &str, cancel: &CancelToken) -> ModalOutcome {
        let rx = self.expect(modal_id);
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(outcome) => return outcome,
                Err(RecvTimeoutError::Timeout) if cancel.is_cancelled() => {
                    self.forget(modal_id);
                    return ModalOutcome::Cancelled;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return ModalOutcome::Cancelled,
            }
        }
    }
}

/// What a session sends, in order, from its own thread.
enum Outbound {
    Snapshot(WireTree),
    Patch(WirePatch),
    Fault {
        code: &'static str,
        message: String,
    },
    /// Answered once everything queued before it was sent.
    Flush(Sender<()>),
}

/// One open UI session.
pub(crate) struct UiSession {
    pub(crate) surface: UiSurface,
    state: Mutex<State>,
    out: Sender<Outbound>,
}

struct State {
    view: Box<dyn UiView>,
    revision: i64,
    closed: bool,
}

/// Fault codes the provider reports (`ui/fault`).
pub(crate) mod fault_codes {
    /// The view panicked.
    pub(crate) const PROVIDER_FAULTED: &str = "PROVIDER_FAULTED";
    /// The view built a tree or patch the runtime cannot send (a bad or repeated key).
    pub(crate) const INVALID_TREE: &str = "INVALID_TREE";
}

impl UiSession {
    /// Start a session and its sender thread. `None` when no thread could be started.
    pub(crate) fn start(
        client: MdClient,
        surface: UiSurface,
        view: Box<dyn UiView>,
    ) -> Option<Arc<Self>> {
        let (tx, rx) = unbounded::<Outbound>();
        let session_id = surface.session_id.clone();
        let spawned = std::thread::Builder::new()
            .name("macrodeck-ui-session".into())
            .spawn(move || send_loop(&client, &session_id, &rx));
        if let Err(e) = spawned {
            tracing::warn!("no thread for a UI session: {e}");
            return None;
        }
        Some(Arc::new(Self {
            surface,
            state: Mutex::new(State {
                view,
                revision: 0,
                closed: false,
            }),
            out: tx,
        }))
    }

    /// Send the whole tree at the current revision.
    pub(crate) fn snapshot(&self, cx: &Context) {
        let mut state = self.state.lock().unwrap();
        if !state.closed {
            self.send_tree(cx, &mut state);
        }
    }

    /// The view's state changed outside an event: send it again at a new revision.
    pub(crate) fn rebuild(&self, cx: &Context) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.closed {
            return false;
        }
        state.revision += 1;
        self.send_tree(cx, &mut state);
        true
    }

    /// Hand a client event to the view and send what it changed.
    pub(crate) fn event(&self, cx: &Context, event: &UiEvent, origin: &UiOrigin) {
        let mut state = self.state.lock().unwrap();
        if state.closed {
            return;
        }
        let update = catch_unwind(AssertUnwindSafe(|| state.view.event(cx, event, origin)));
        match update {
            Ok(UiUpdate::None) => {}
            Ok(UiUpdate::Rebuild) => {
                state.revision += 1;
                self.send_tree(cx, &mut state);
            }
            Ok(UiUpdate::Patch(ops)) if ops.is_empty() => {}
            Ok(UiUpdate::Patch(ops)) => match patch_to_wire(state.revision, &ops) {
                Ok(patch) => {
                    state.revision += 1;
                    let _ = self.out.send(Outbound::Patch(patch));
                }
                Err(e) => self.fault(&mut state, fault_codes::INVALID_TREE, e),
            },
            Err(_) => self.fault(
                &mut state,
                fault_codes::PROVIDER_FAULTED,
                format!("the view panicked on '{}'", event.kind),
            ),
        }
    }

    /// Return once every event handled so far has had its changes sent.
    pub(crate) fn flush(&self, timeout: Duration) {
        let (tx, rx) = bounded(1);
        {
            // Taking the lock waits out an event the view is still handling.
            let _state = self.state.lock().unwrap();
            if self.out.send(Outbound::Flush(tx)).is_err() {
                return;
            }
        }
        let _ = rx.recv_timeout(timeout);
    }

    /// End the session and tell the view, once.
    pub(crate) fn close(&self, cx: &Context, reason: Option<&str>) {
        let mut state = self.state.lock().unwrap();
        if std::mem::replace(&mut state.closed, true) {
            return;
        }
        if catch_unwind(AssertUnwindSafe(|| state.view.closed(cx, reason))).is_err() {
            tracing::warn!(session = %self.surface.session_id, "a UI view panicked while closing");
        }
    }

    fn send_tree(&self, cx: &Context, state: &mut State) {
        let root = catch_unwind(AssertUnwindSafe(|| state.view.tree(cx)));
        let Ok(root) = root else {
            return self.fault(
                state,
                fault_codes::PROVIDER_FAULTED,
                "the view panicked building its tree".into(),
            );
        };
        match root.to_wire(None) {
            Ok(root) => {
                let tree = WireTree::new(state.revision, &self.surface, root);
                let _ = self.out.send(Outbound::Snapshot(tree));
            }
            Err(e) => self.fault(state, fault_codes::INVALID_TREE, e),
        }
    }

    /// The view cannot go on: tell the host, which ends the session (and closes it here).
    fn fault(&self, state: &mut State, code: &'static str, message: String) {
        tracing::warn!(session = %self.surface.session_id, code, "{message}");
        state.closed = true;
        let _ = self.out.send(Outbound::Fault { code, message });
    }
}

/// Send a session's frames in order until the session is gone.
fn send_loop(client: &MdClient, session_id: &str, rx: &Receiver<Outbound>) {
    while let Ok(item) = rx.recv() {
        let sent = match item {
            Outbound::Snapshot(tree) => client.ui_snapshot(session_id, &tree),
            Outbound::Patch(patch) => client.ui_patch(session_id, &patch),
            Outbound::Fault { code, message } => client.ui_fault(session_id, code, &message),
            Outbound::Flush(done) => {
                let _ = done.send(());
                Ok(())
            }
        };
        // A refused patch is answered by the host asking for a fresh tree; nothing to do.
        if let Err(e) = sent {
            tracing::debug!(session = session_id, code = %e.code, "UI update refused: {}", e.message);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::capability::test_cx;
    use crate::capability::ui::{PatchOp, SessionMode, SurfaceKind, UiEventKind, UiNode};
    use serde_json::json;
    use std::time::Instant;

    /// A view that counts presses and records what it was told.
    pub(crate) struct Counter {
        pub(crate) count: i64,
        pub(crate) seen: Arc<Mutex<Vec<String>>>,
    }

    impl UiView for Counter {
        fn tree(&mut self, _cx: &Context) -> UiNode {
            UiNode::button("counter")
                .on(UiEventKind::Press)
                .child(UiNode::text("value", self.count.to_string()))
        }

        fn event(&mut self, _cx: &Context, event: &UiEvent, origin: &UiOrigin) -> UiUpdate {
            self.seen.lock().unwrap().push(format!(
                "{} {} {}",
                event.kind,
                event.node_id,
                origin.client_id().unwrap_or("-")
            ));
            match &event.kind {
                UiEventKind::Press => {
                    self.count += 1;
                    UiUpdate::Patch(vec![PatchOp::set(
                        "counter.value",
                        "text",
                        self.count.to_string(),
                    )])
                }
                UiEventKind::Other(name) if name == "reset" => {
                    self.count = 0;
                    UiUpdate::Rebuild
                }
                UiEventKind::Other(name) if name == "boom" => panic!("boom"),
                _ => UiUpdate::None,
            }
        }

        fn closed(&mut self, _cx: &Context, reason: Option<&str>) {
            let mut seen = self.seen.lock().unwrap();
            seen.push(format!("closed {}", reason.unwrap_or("-")));
        }
    }

    #[test]
    fn an_answer_that_arrives_first_is_kept() {
        let hub = UiHub::default();
        hub.settle("m1", ModalOutcome::Completed(json!("a")));
        let cancel = CancelToken::default();
        assert_eq!(
            hub.await_modal("m1", &cancel),
            ModalOutcome::Completed(json!("a"))
        );
    }

    #[test]
    fn a_waiting_opener_is_woken() {
        let hub = Arc::new(UiHub::default());
        let h = hub.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            h.settle("m2", ModalOutcome::Completed(json!("b")));
        });
        let outcome = hub.await_modal("m2", &CancelToken::default());
        assert_eq!(outcome.as_str(), Some("b"));
    }

    #[test]
    fn cancel_and_a_lost_connection_end_the_wait() {
        let hub = Arc::new(UiHub::default());
        let cancel = CancelToken::default();
        let c = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            c.cancel();
        });
        let start = Instant::now();
        assert_eq!(hub.await_modal("m3", &cancel), ModalOutcome::Cancelled);
        assert!(start.elapsed() < Duration::from_secs(2));
        // Answered after the opener gave up: kept a while, then dropped.
        hub.settle("m3", ModalOutcome::Completed(json!("late")));

        let h = hub.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            h.cancel_modals();
        });
        assert_eq!(
            hub.await_modal("m4", &CancelToken::default()),
            ModalOutcome::Cancelled
        );
    }

    #[test]
    fn a_widget_is_found_in_every_view_of_it() {
        let hub = UiHub::default();
        let view = |session: &str, widget: &str| {
            let surface = UiSurface::new(
                session.into(),
                SurfaceKind::Widget,
                SessionMode::Shared,
                serde_json::from_value(json!({ "widgetId": widget })).unwrap(),
                4,
            );
            let counter = Counter {
                count: 0,
                seen: Arc::default(),
            };
            UiSession::start(MdClient::new(), surface, Box::new(counter)).unwrap()
        };
        hub.insert(view("app", "w-1"));
        hub.insert(view("keys", "w-1"));
        hub.insert(view("other", "w-2"));
        assert_eq!(hub.sessions_of_widget("w-1").len(), 2);
        assert_eq!(hub.sessions_of_widget("w-3").len(), 0);
    }

    #[test]
    fn early_answers_are_bounded() {
        let hub = UiHub::default();
        for i in 0..(MAX_EARLY_ANSWERS + 5) {
            hub.settle(&format!("m{i}"), ModalOutcome::Cancelled);
        }
        assert_eq!(hub.modals.lock().unwrap().early.len(), MAX_EARLY_ANSWERS);
    }

    #[test]
    fn a_closed_session_ignores_events_and_closes_once() {
        let cx = test_cx();
        let seen = Arc::new(Mutex::new(vec![]));
        let surface = UiSurface::new(
            "s1".into(),
            SurfaceKind::Dialog,
            SessionMode::Exclusive,
            Default::default(),
            4,
        );
        let view = Counter {
            count: 0,
            seen: seen.clone(),
        };
        let session = UiSession::start(MdClient::new(), surface, Box::new(view)).unwrap();
        let origin = UiOrigin::new(MdClient::new(), "s1".into(), Some("c1".into()));
        let press = UiEvent {
            node_id: "counter".into(),
            kind: UiEventKind::Press,
            data: None,
            revision: Some(0),
        };
        session.event(&cx, &press, &origin);
        assert_eq!(session.state.lock().unwrap().revision, 1);
        session.close(&cx, Some("gone"));
        session.close(&cx, None);
        session.event(&cx, &press, &origin);
        assert!(!session.rebuild(&cx));
        assert_eq!(*seen.lock().unwrap(), ["press counter c1", "closed gone"]);
    }
}
