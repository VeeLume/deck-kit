// invocations.rs — running `capability.invoke`s.
//!
//! Handlers are plain blocking code, so each invocation runs on a worker thread. Three
//! things can answer an invocation, and exactly one does (whoever claims it first):
//!
//! - the handler returning: its result;
//! - the host's `capability.cancel`: `CANCELLED`, at once;
//! - its deadline passing: `TIMEOUT`.
//!
//! A handler cannot be interrupted, so on cancel or timeout its [`CancelToken`] is set
//! and its eventual result is dropped. It keeps its worker until it returns, which is why
//! long handlers must honour the token.
//!
//! An invocation with an `idempotencyKey` is run at most once per session: a repeat while
//! it runs answers `DUPLICATE_IDEMPOTENCY_KEY`, a repeat after it finished replays its
//! result. The cache lives here, outside any one connection, so it survives a resume.

use crossbeam_channel::{Receiver, Sender, unbounded};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::capability::actions::CancelToken;
use crate::health::SessionStatus;
use crate::md_protocol::wire::{Envelope, Frame, Limits, ProtocolError, codes};

/// Handlers running at once; further invocations queue.
pub(crate) const MAX_CONCURRENT: usize = 32;
/// Finished idempotent results kept for replay; the oldest go first.
const IDEMPOTENCY_CACHE: usize = 1024;

type Job = Box<dyn FnOnce() + Send>;
type Outcome = Result<Value, ProtocolError>;

/// What the session knows about one `capability.invoke` before running it.
pub(crate) struct Request {
    pub(crate) id: String,
    pub(crate) protocol_version: Option<i32>,
    /// From `deadlineMs`; `None` takes the session's `capabilityInvoke` timeout.
    pub(crate) timeout: Option<Duration>,
    pub(crate) idempotency_key: Option<String>,
    /// Where the answer goes: the outbound queue of the connection it arrived on.
    pub(crate) reply: Sender<Frame>,
    pub(crate) limits: Limits,
}

/// Send the answer to `id`, cut to the session's limits.
fn send_answer(req: &Request, outcome: Outcome) {
    let outcome = outcome.map_err(|mut e| {
        e.truncate_message(req.limits.max_error_message_length);
        e
    });
    let mut frame = Envelope::capability_result(&req.id, req.protocol_version, outcome).to_frame();
    if frame.text.len() > req.limits.max_message_bytes {
        tracing::warn!(
            bytes = frame.text.len(),
            "a capability result exceeds maxMessageBytes"
        );
        let err = ProtocolError::new(
            codes::PAYLOAD_TOO_LARGE,
            "The result exceeds the message size limit.",
        );
        frame = Envelope::capability_result(&req.id, req.protocol_version, Err(err)).to_frame();
    }
    let _ = req.reply.send(frame);
}

/// One invocation the host is waiting on.
struct Live {
    req: Request,
    /// Set when the handler starts: a queued invocation's clock is not running yet.
    deadline: Mutex<Option<Instant>>,
    answered: AtomicBool,
    cancel: CancelToken,
    /// Invocations not answered yet, shared with [`Invocations`].
    pending: Arc<AtomicUsize>,
}

impl Live {
    /// Take the right to answer. True exactly once.
    fn claim(&self) -> bool {
        let first = !self.answered.swap(true, Ordering::SeqCst);
        if first {
            self.pending.fetch_sub(1, Ordering::SeqCst);
        }
        first
    }

    /// Answer the invocation, unless something else already did.
    fn answer(&self, outcome: Outcome) {
        if self.claim() {
            send_answer(&self.req, outcome);
        }
    }
}

enum Cached {
    Running,
    Done(Outcome),
}

#[derive(Default)]
struct IdempotencyCache {
    entries: HashMap<String, Cached>,
    /// Finished keys, oldest first, for eviction.
    done: VecDeque<String>,
}

impl IdempotencyCache {
    /// The handler for `key` returned; keep `outcome` for replays, or forget the key.
    fn finish(&mut self, key: &str, outcome: Option<Outcome>) {
        // Only a key still marked running: a reset session dropped the others.
        if !matches!(self.entries.get(key), Some(Cached::Running)) {
            return;
        }
        match outcome {
            None => {
                self.entries.remove(key);
            }
            Some(o) => {
                self.entries.insert(key.to_string(), Cached::Done(o));
                self.done.push_back(key.to_string());
                while self.done.len() > IDEMPOTENCY_CACHE {
                    if let Some(old) = self.done.pop_front() {
                        self.entries.remove(&old);
                    }
                }
            }
        }
    }
}

pub(crate) struct Invocations {
    live: Mutex<HashMap<String, Arc<Live>>>,
    idempotency: Mutex<IdempotencyCache>,
    pending: Arc<AtomicUsize>,
    pool: WorkerPool,
    status: Arc<SessionStatus>,
}

impl Invocations {
    pub(crate) fn new(status: Arc<SessionStatus>) -> Arc<Self> {
        Arc::new(Self {
            live: Mutex::default(),
            idempotency: Mutex::default(),
            pending: Arc::default(),
            pool: WorkerPool::new(MAX_CONCURRENT),
            status,
        })
    }

    /// Invocations the host is still waiting on (queued or running). Drives the plugin's
    /// own `flow.pause`.
    pub(crate) fn pending(&self) -> usize {
        self.pending.load(Ordering::SeqCst)
    }

    /// A new session: idempotency keys are scoped to a session, so forget them.
    pub(crate) fn reset_idempotency(&self) {
        *self.idempotency.lock().unwrap() = IdempotencyCache::default();
    }

    /// Run `handler` for the invocation and answer it on `req.reply`.
    pub(crate) fn start(
        self: &Arc<Self>,
        req: Request,
        handler: impl FnOnce(&CancelToken) -> Outcome + Send + 'static,
    ) {
        if let Some(key) = &req.idempotency_key {
            let mut cache = self.idempotency.lock().unwrap();
            match cache.entries.get(key) {
                Some(Cached::Running) => {
                    let err = ProtocolError::new(
                        codes::DUPLICATE_IDEMPOTENCY_KEY,
                        "This idempotency key is already in flight.",
                    );
                    drop(cache);
                    send_answer(&req, Err(err));
                    return;
                }
                Some(Cached::Done(outcome)) => {
                    let outcome = outcome.clone();
                    drop(cache);
                    send_answer(&req, outcome);
                    return;
                }
                None => {
                    cache.entries.insert(key.clone(), Cached::Running);
                }
            }
        }

        let id = req.id.clone();
        self.pending.fetch_add(1, Ordering::SeqCst);
        let live = Arc::new(Live {
            req,
            deadline: Mutex::new(None),
            answered: AtomicBool::new(false),
            cancel: CancelToken::default(),
            pending: self.pending.clone(),
        });
        self.live.lock().unwrap().insert(id.clone(), live.clone());

        let this = self.clone();
        self.pool.submit(Box::new(move || {
            let key = live.req.idempotency_key.clone();
            if live.answered.load(Ordering::SeqCst) {
                // Cancelled, or its connection closed, while it was queued: it never ran.
                if let Some(key) = &key {
                    this.idempotency.lock().unwrap().finish(key, None);
                }
                this.live.lock().unwrap().remove(&id);
                return;
            }
            let timeout = live
                .req
                .timeout
                .unwrap_or(live.req.limits.capability_invoke);
            *live.deadline.lock().unwrap() = Some(Instant::now() + timeout);
            this.status.in_flight.fetch_add(1, Ordering::Relaxed);

            let outcome =
                catch_unwind(AssertUnwindSafe(|| handler(&live.cancel))).unwrap_or_else(|_| {
                    tracing::error!("a capability handler panicked");
                    Err(ProtocolError::new(
                        codes::INTERNAL_ERROR,
                        "An internal error occurred.",
                    ))
                });

            this.status.in_flight.fetch_sub(1, Ordering::Relaxed);
            if let Some(key) = &key {
                // A cancelled handler that gave up (an error) ran nothing worth replaying,
                // so a retry runs again; one that finished despite the cancel keeps its result.
                let gave_up = live.cancel.is_cancelled() && outcome.is_err();
                let keep = (!gave_up).then(|| outcome.clone());
                this.idempotency.lock().unwrap().finish(key, keep);
            }
            live.answer(outcome);
            this.live.lock().unwrap().remove(&id);
        }));
    }

    /// The host cancelled `id`. Unknown and already-answered ids are ignored.
    pub(crate) fn cancel(&self, id: &str) {
        if let Some(live) = self.live.lock().unwrap().get(id) {
            live.answer(Err(ProtocolError::new(
                codes::CANCELLED,
                "The operation was cancelled.",
            )));
            live.cancel.cancel();
        }
    }

    /// Answer every invocation whose deadline has passed. Called from the connection loop.
    pub(crate) fn expire(&self) {
        let now = Instant::now();
        for live in self.live.lock().unwrap().values() {
            let due = live.deadline.lock().unwrap().is_some_and(|d| d <= now);
            if due && !live.answered.load(Ordering::SeqCst) {
                live.answer(Err(ProtocolError::new(
                    codes::TIMEOUT,
                    "The operation timed out.",
                )));
                live.cancel.cancel();
            }
        }
    }

    /// The connection closed: nobody is waiting any more. Tell the handlers to give up
    /// and drop their answers. Handlers still running keep their idempotency entry, so a
    /// resumed session's retry is answered from it.
    pub(crate) fn abandon_all(&self) {
        for (_, live) in self.live.lock().unwrap().drain() {
            live.claim();
            live.cancel.cancel();
        }
    }
}

/// A pool that grows on demand up to `max` threads and keeps them for the process.
struct WorkerPool {
    tx: Sender<Job>,
    rx: Receiver<Job>,
    /// Jobs submitted and not yet finished.
    pending: Arc<AtomicUsize>,
    workers: AtomicUsize,
    max: usize,
}

impl WorkerPool {
    fn new(max: usize) -> Self {
        let (tx, rx) = unbounded();
        Self {
            tx,
            rx,
            pending: Arc::default(),
            workers: AtomicUsize::new(0),
            max,
        }
    }

    fn submit(&self, job: Job) {
        let pending = self.pending.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = self.tx.send(job);

        // More work than workers: add one, unless the pool is full.
        let grow = self
            .workers
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < self.max && n < pending).then_some(n + 1)
            });
        if let Ok(n) = grow {
            let (rx, pending) = (self.rx.clone(), self.pending.clone());
            let spawned = std::thread::Builder::new()
                .name(format!("macrodeck-worker-{n}"))
                .spawn(move || {
                    while let Ok(job) = rx.recv() {
                        job();
                        pending.fetch_sub(1, Ordering::SeqCst);
                    }
                });
            if let Err(e) = spawned {
                self.workers.fetch_sub(1, Ordering::SeqCst);
                tracing::error!("could not start a worker thread: {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn setup() -> (Arc<Invocations>, Sender<Frame>, Receiver<Frame>) {
        let (tx, rx) = unbounded();
        (Invocations::new(Arc::default()), tx, rx)
    }

    fn req(id: &str, timeout: Option<Duration>, tx: &Sender<Frame>) -> Request {
        Request {
            id: id.into(),
            protocol_version: None,
            timeout,
            idempotency_key: None,
            reply: tx.clone(),
            limits: Limits::default(),
        }
    }

    fn keyed(id: &str, key: &str, tx: &Sender<Frame>) -> Request {
        Request {
            idempotency_key: Some(key.into()),
            ..req(id, None, tx)
        }
    }

    fn next(rx: &Receiver<Frame>) -> Value {
        let frame = rx.recv_timeout(Duration::from_secs(5)).expect("an answer");
        assert!(frame.exempt, "a capability.result flows during a pause");
        serde_json::from_str(&frame.text).unwrap()
    }

    #[test]
    fn a_handler_result_is_the_answer() {
        let (inv, tx, rx) = setup();
        let mut r = req("a", Some(Duration::from_secs(5)), &tx);
        r.protocol_version = Some(3);
        inv.start(r, |_| Ok(json!({ "ok": true })));
        let v = next(&rx);
        assert_eq!(v["type"], "capability.result");
        assert_eq!(v["correlationId"], "a");
        assert_eq!(v["protocolVersion"], 3);
        assert_eq!(v["payload"]["data"]["ok"], true);
        assert_eq!(inv.pending(), 0);
    }

    #[test]
    fn cancel_answers_at_once_and_the_late_result_is_dropped() {
        let (inv, tx, rx) = setup();
        inv.start(req("a", None, &tx), |cancel| {
            assert!(
                cancel.wait(Duration::from_secs(10)),
                "token is set on cancel"
            );
            Ok(json!("late"))
        });
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(inv.pending(), 1);
        inv.cancel("a");
        assert_eq!(next(&rx)["error"]["code"], "CANCELLED");
        assert_eq!(inv.pending(), 0, "a cancelled call no longer counts");
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        inv.cancel("unknown"); // ignored
    }

    #[test]
    fn a_passed_deadline_answers_timeout() {
        let (inv, tx, rx) = setup();
        inv.start(req("a", Some(Duration::from_millis(30)), &tx), |cancel| {
            cancel.wait(Duration::from_secs(10));
            Ok(Value::Null)
        });
        std::thread::sleep(Duration::from_millis(120));
        inv.expire();
        assert_eq!(next(&rx)["error"]["code"], "TIMEOUT");
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    }

    #[test]
    fn a_panicking_handler_answers_internal_error() {
        let (inv, tx, rx) = setup();
        inv.start(req("a", None, &tx), |_| panic!("boom"));
        assert_eq!(next(&rx)["error"]["code"], "INTERNAL_ERROR");
    }

    #[test]
    fn answers_respect_the_size_and_message_limits() {
        let (inv, tx, rx) = setup();
        let mut r = req("big", None, &tx);
        r.limits.max_message_bytes = 64;
        inv.start(r, |_| Ok(json!("x".repeat(200))));
        assert_eq!(next(&rx)["error"]["code"], "PAYLOAD_TOO_LARGE");

        let mut r = req("long", None, &tx);
        r.limits.max_error_message_length = 5;
        inv.start(r, |_| {
            Err(ProtocolError::new("PROVIDER_ERROR", "far too long"))
        });
        assert_eq!(next(&rx)["error"]["message"], "far t");
    }

    #[test]
    fn an_idempotent_retry_replays_or_is_refused_while_running() {
        let (inv, tx, rx) = setup();
        let runs = Arc::new(AtomicUsize::new(0));
        let gate = CancelToken::default();
        let (r2, g2) = (runs.clone(), gate.clone());
        inv.start(keyed("first", "k", &tx), move |_| {
            r2.fetch_add(1, Ordering::SeqCst);
            g2.wait(Duration::from_secs(5));
            Ok(json!({ "n": 1 }))
        });
        std::thread::sleep(Duration::from_millis(50));

        inv.start(keyed("dup", "k", &tx), |_| unreachable!("not run twice"));
        let v = next(&rx);
        assert_eq!(
            (v["correlationId"].as_str(), v["error"]["code"].as_str()),
            (Some("dup"), Some("DUPLICATE_IDEMPOTENCY_KEY"))
        );

        gate.cancel(); // let the first finish
        assert_eq!(next(&rx)["correlationId"], "first");
        inv.start(keyed("retry", "k", &tx), |_| unreachable!("replayed"));
        let v = next(&rx);
        assert_eq!(v["correlationId"], "retry");
        assert_eq!(v["payload"]["data"]["n"], 1);
        assert_eq!(runs.load(Ordering::SeqCst), 1);

        inv.reset_idempotency();
        inv.start(keyed("fresh", "k", &tx), |_| Ok(json!({ "n": 2 })));
        assert_eq!(
            next(&rx)["payload"]["data"]["n"],
            2,
            "a new session runs again"
        );
    }

    #[test]
    fn a_cancelled_idempotent_call_that_gave_up_runs_again() {
        let (inv, tx, rx) = setup();
        inv.start(keyed("a", "k", &tx), |cancel| {
            cancel.wait(Duration::from_secs(5));
            Err(ProtocolError::new("CANCELLED", "gave up"))
        });
        std::thread::sleep(Duration::from_millis(50));
        inv.cancel("a");
        assert_eq!(next(&rx)["error"]["code"], "CANCELLED");
        std::thread::sleep(Duration::from_millis(50)); // the handler returns

        inv.start(keyed("b", "k", &tx), |_| Ok(json!("ran")));
        assert_eq!(next(&rx)["payload"]["data"], "ran");
    }

    #[test]
    fn no_more_than_the_limit_run_at_once_and_all_complete() {
        let (inv, tx, rx) = setup();
        let running = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let total = MAX_CONCURRENT * 2;
        for i in 0..total {
            let (running, peak) = (running.clone(), peak.clone());
            inv.start(req(&i.to_string(), None, &tx), move |_| {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(20));
                running.fetch_sub(1, Ordering::SeqCst);
                Ok(Value::Null)
            });
        }
        for _ in 0..total {
            assert_eq!(next(&rx)["type"], "capability.result");
        }
        assert!(peak.load(Ordering::SeqCst) <= MAX_CONCURRENT);
    }
}
