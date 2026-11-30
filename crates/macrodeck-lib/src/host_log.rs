// host_log.rs — forward `tracing` events to the host's log (`log.publish`).
//!
//! The host writes forwarded lines into its own log files and log viewer, attributed to
//! the plugin. A log call never blocks: [`HostLogLayer`] turns an event into a
//! `LogEventDto` and puts it on a bounded in-process queue; a shipper thread sends the
//! queue as batches while a session is attached.
//!
//! - **Bounded.** Warnings and errors have their own queue, so informational noise never
//!   pushes them out. Past capacity the oldest events are dropped and counted, and the
//!   count travels as the next batch's `dropped`.
//! - **Within the host's limits**: at most 64 events a batch, sent every 2 seconds (sooner
//!   when a batch is full), at most 20 events a second with a burst of 500, and each event
//!   cut to the protocol's field limits.
//! - **No replay.** `log.publish` has no acknowledgement; queued events wait across a
//!   reconnect, but a batch sent into a dying connection is gone. Lines written just
//!   before exit may never arrive (the local log file still has them).

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::Context as LayerContext;
use tracing_subscriber::registry::LookupSpan;

use crate::capability::actions::CancelToken;
use crate::md_protocol::MdClient;
use crate::md_protocol::wire::{Envelope, LogEventDto, LogLevel, LogPublishPayload, PluginMessage};

const WARN_CAPACITY: usize = 500;
const REST_CAPACITY: usize = 1500;
const BATCH: usize = 64;
const FLUSH_INTERVAL: Duration = Duration::from_secs(2);
const RATE_PER_SECOND: f64 = 20.0;
const BURST: f64 = 500.0;

// Ingestion limits of `log.publish`, in characters.
const MAX_MESSAGE: usize = 4096;
const MAX_PROPERTIES: usize = 32;
const MAX_PROPERTY_NAME: usize = 64;
const MAX_PROPERTY_VALUE: usize = 512;
const MAX_SOURCE_CONTEXT: usize = 128;

static QUEUE: LazyLock<Queue<LogEventDto>> = LazyLock::new(Queue::default);

/// A `tracing` layer that forwards events to the Macro Deck host. Use
/// [`host_log_layer`] to get one with a level filter; `macrodeck_lib::init` installs it.
#[derive(Debug, Default, Clone, Copy)]
pub struct HostLogLayer;

/// The host-forwarding layer, forwarding `min` and more severe. Add it to your own
/// subscriber when you do not use `macrodeck_lib::init`:
///
/// ```no_run
/// use tracing_subscriber::prelude::*;
///
/// tracing_subscriber::registry()
///     .with(tracing_subscriber::fmt::layer())
///     .with(macrodeck_lib::host_log_layer(tracing::Level::INFO))
///     .init();
/// ```
pub fn host_log_layer<S>(min: Level) -> impl Layer<S> + Send + Sync + 'static
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    HostLogLayer.with_filter(LevelFilter::from_level(min))
}

/// Logging for a Macro Deck plugin: `deck_core::init` (one log file per run, `RUST_LOG`)
/// plus forwarding of `info` and more severe to the host. Keep the guard alive.
pub fn init(plugin_id: &str) -> tracing_appender::non_blocking::WorkerGuard {
    init_with(plugin_id, "plugin", 4)
}

/// [`init`] with the log file prefix and how many runs to keep.
pub fn init_with(
    plugin_id: &str,
    file_prefix: &str,
    keep_runs: usize,
) -> tracing_appender::non_blocking::WorkerGuard {
    deck_core::init_layered(
        plugin_id,
        file_prefix,
        keep_runs,
        vec![Box::new(host_log_layer(Level::INFO))],
    )
}

impl<S: Subscriber> Layer<S> for HostLogLayer {
    fn on_event(&self, event: &Event<'_>, _cx: LayerContext<'_, S>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let level = *event.metadata().level();
        QUEUE.push(
            level <= Level::WARN,
            to_dto(level, event.metadata().target(), fields),
        );
    }
}

/// An event's message and its other fields, rendered to text.
#[derive(Default)]
struct Fields {
    message: String,
    properties: Vec<(String, String)>,
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.put(field, value.to_string());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.put(field, format!("{value:?}"));
    }
}

impl Fields {
    fn put(&mut self, field: &Field, value: String) {
        if field.name() == "message" {
            self.message = value;
        } else {
            self.properties.push((field.name().to_string(), value));
        }
    }
}

/// `LogEventDto`, within the ingestion limits.
fn to_dto(level: Level, target: &str, fields: Fields) -> LogEventDto {
    // The host's files keep only the rendered message, so the fields go into it too.
    let mut rendered = fields.message;
    for (name, value) in &fields.properties {
        let _ = write!(rendered, " {name}={value}");
    }
    let rendered = cut(&rendered, MAX_MESSAGE);
    // The rendered text is literal, so the template escapes its braces.
    let template = template_of(&rendered);

    let properties: BTreeMap<String, String> = fields
        .properties
        .into_iter()
        .take(MAX_PROPERTIES)
        .map(|(name, value)| {
            (
                cut(&name, MAX_PROPERTY_NAME),
                cut(&value, MAX_PROPERTY_VALUE),
            )
        })
        .collect();

    LogEventDto {
        timestamp: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        level: log_level(level),
        message_template: template,
        rendered_message: rendered,
        source_context: cut(target, MAX_SOURCE_CONTEXT),
        properties,
    }
}

fn log_level(level: Level) -> LogLevel {
    match level {
        Level::ERROR => LogLevel::Error,
        Level::WARN => LogLevel::Warning,
        Level::INFO => LogLevel::Information,
        Level::DEBUG => LogLevel::Debug,
        Level::TRACE => LogLevel::Verbose,
    }
}

/// At most `max` characters.
fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// A message template that renders to `literal`: braces doubled, within the length limit
/// and without a pair cut in half.
fn template_of(literal: &str) -> String {
    let mut t = String::with_capacity(literal.len());
    let mut n = 0;
    for c in literal.chars() {
        let width = if matches!(c, '{' | '}') { 2 } else { 1 };
        if n + width > MAX_MESSAGE {
            break;
        }
        t.push(c);
        if width == 2 {
            t.push(c);
        }
        n += width;
    }
    t
}

// ---- queue ----------------------------------------------------------------

struct Queue<T>(Mutex<Inner<T>>);

struct Inner<T> {
    /// Warnings and errors, with a sequence number to send in order.
    warn: VecDeque<(u64, T)>,
    rest: VecDeque<(u64, T)>,
    seq: u64,
    /// Dropped since the last batch.
    dropped: u64,
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self(Mutex::new(Inner {
            warn: VecDeque::new(),
            rest: VecDeque::new(),
            seq: 0,
            dropped: 0,
        }))
    }
}

impl<T> Queue<T> {
    fn push(&self, important: bool, event: T) {
        let mut q = self.0.lock().unwrap_or_else(|e| e.into_inner());
        q.seq += 1;
        let seq = q.seq;
        let (lane, capacity) = if important {
            (&mut q.warn, WARN_CAPACITY)
        } else {
            (&mut q.rest, REST_CAPACITY)
        };
        let full = lane.len() >= capacity;
        if full {
            lane.pop_front();
        }
        lane.push_back((seq, event));
        if full {
            q.dropped += 1;
        }
    }

    fn len(&self) -> usize {
        let q = self.0.lock().unwrap_or_else(|e| e.into_inner());
        q.warn.len() + q.rest.len()
    }

    /// Up to `n` events in the order they were logged, and the dropped count to report
    /// with them.
    fn take(&self, n: usize) -> (Vec<T>, u64) {
        let mut q = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = Vec::with_capacity(n.min(BATCH));
        while out.len() < n {
            let from_warn = match (q.warn.front(), q.rest.front()) {
                (Some((a, _)), Some((b, _))) => a < b,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            let lane = if from_warn { &mut q.warn } else { &mut q.rest };
            out.extend(lane.pop_front().map(|(_, e)| e));
        }
        (out, std::mem::take(&mut q.dropped))
    }

    fn add_dropped(&self, n: u64) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).dropped += n;
    }
}

// ---- shipper --------------------------------------------------------------

/// Send queued events while a session is attached, until `stop`.
pub(crate) fn spawn_shipper(client: MdClient, stop: CancelToken) {
    let spawned = std::thread::Builder::new()
        .name("macrodeck-logs".into())
        .spawn(move || {
            let mut bucket = Bucket::new();
            let mut last_flush = Instant::now();
            while !stop.wait(Duration::from_millis(200)) {
                let due = QUEUE.len() >= BATCH || last_flush.elapsed() >= FLUSH_INTERVAL;
                if !due || !client.is_connected() {
                    continue;
                }
                last_flush = Instant::now();
                ship(&client, &QUEUE, &mut bucket);
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("no log shipper thread, logs stay local: {e}");
    }
}

/// One flush: full batches while the rate allows, then what is left.
fn ship(client: &MdClient, queue: &Queue<LogEventDto>, bucket: &mut Bucket) {
    loop {
        let n = bucket.available().min(BATCH);
        if n == 0 {
            return;
        }
        let (events, dropped) = queue.take(n);
        if events.is_empty() {
            queue.add_dropped(dropped);
            return;
        }
        let sent = events.len();
        bucket.spend(sent);
        if !client.publish_logs(events, dropped) {
            queue.add_dropped(dropped + sent as u64);
            return;
        }
        if sent < BATCH || queue.len() < BATCH {
            return;
        }
    }
}

/// The host's rate limit (per plugin, not per session), kept on this side so events wait
/// in the queue instead of being refused.
struct Bucket {
    tokens: f64,
    at: Instant,
}

impl Bucket {
    fn new() -> Self {
        Self {
            tokens: BURST,
            at: Instant::now(),
        }
    }

    fn available(&mut self) -> usize {
        let now = Instant::now();
        let refill = now.duration_since(self.at).as_secs_f64() * RATE_PER_SECOND;
        self.tokens = (self.tokens + refill).min(BURST);
        self.at = now;
        self.tokens as usize
    }

    fn spend(&mut self, n: usize) {
        self.tokens -= n as f64;
    }
}

impl MdClient {
    /// Queue a `log.publish` batch. False when no session is attached.
    pub(crate) fn publish_logs(&self, events: Vec<LogEventDto>, dropped: u64) -> bool {
        let publish = PluginMessage::LogPublish {
            payload: LogPublishPayload {
                events,
                dropped: (dropped > 0).then_some(dropped),
            },
        };
        self.send(Envelope::new(publish).to_frame())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(message: &str, properties: &[(&str, &str)]) -> Fields {
        Fields {
            message: message.into(),
            properties: properties
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn events_become_log_event_dtos() {
        let dto = to_dto(
            Level::WARN,
            "hello::bridge",
            fields("bridge {slow}", &[("host", "10.0.0.2")]),
        );
        assert_eq!(dto.level, LogLevel::Warning);
        assert_eq!(dto.rendered_message, "bridge {slow} host=10.0.0.2");
        assert_eq!(dto.message_template, "bridge {{slow}} host=10.0.0.2");
        assert_eq!(dto.source_context, "hello::bridge");
        assert_eq!(dto.properties["host"], "10.0.0.2");
        assert!(dto.timestamp.ends_with('Z'));

        let wire = serde_json::to_value(&dto).unwrap();
        assert_eq!(wire["level"], "warning");
        assert_eq!(wire["renderedMessage"], "bridge {slow} host=10.0.0.2");
        let plain = serde_json::to_value(to_dto(Level::TRACE, "t", fields("x", &[]))).unwrap();
        assert_eq!(plain["level"], "verbose");
        assert!(plain.get("properties").is_none(), "no empty properties");
    }

    #[test]
    fn events_are_cut_to_the_limits() {
        let long = "é".repeat(5000);
        let many: Vec<(String, String)> = (0..40)
            .map(|i| (format!("{i}{}", "n".repeat(100)), "v".repeat(600)))
            .collect();
        let dto = to_dto(
            Level::INFO,
            &"t".repeat(200),
            Fields {
                message: long,
                properties: many,
            },
        );
        assert_eq!(dto.rendered_message.chars().count(), MAX_MESSAGE);
        assert_eq!(dto.source_context.len(), MAX_SOURCE_CONTEXT);
        let props = &dto.properties;
        assert_eq!(props.len(), MAX_PROPERTIES);
        assert!(props.keys().all(|k| k.chars().count() <= MAX_PROPERTY_NAME));
        assert!(props.values().all(|v| v.len() <= MAX_PROPERTY_VALUE));

        let braces = template_of(&"{".repeat(3000));
        assert_eq!(braces.len(), MAX_MESSAGE, "pairs are never cut in half");
    }

    #[test]
    fn the_queue_keeps_order_and_warnings_and_counts_drops() {
        let q = Queue::<usize>::default();
        q.push(true, 0);
        for i in 1..=REST_CAPACITY + 10 {
            q.push(false, i);
        }
        q.push(true, usize::MAX);
        assert_eq!(q.len(), REST_CAPACITY + 2);

        let (first, dropped) = q.take(3);
        assert_eq!(dropped, 10, "the oldest informational events made room");
        assert_eq!(first, vec![0, 11, 12]);
        let (rest, dropped) = q.take(usize::MAX);
        assert_eq!(dropped, 0, "reported once");
        assert_eq!(rest.last(), Some(&usize::MAX));
    }

    #[test]
    fn the_bucket_limits_the_rate() {
        let mut b = Bucket::new();
        assert_eq!(b.available(), BURST as usize);
        b.spend(BURST as usize);
        assert_eq!(b.available(), 0);
    }
}
