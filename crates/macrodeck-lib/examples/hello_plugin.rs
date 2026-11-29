//! Example Macro Deck 3 plugin, laid out like a streamdeck-lib plugin:
//! actions as structs with `ActionStatic` ids, an extension for shared state, a topic, and an
//! adapter (a plain `deck-core` adapter that would run unchanged on Stream Deck).
//!
//! Run it against the scripted mock host:
//!   cargo run -p macrodeck-lib --example mock_host -- target/debug/examples/hello_plugin.exe

use constcat::concat;
use crossbeam_channel::{bounded, select, tick};
use macrodeck_lib::prelude::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const PLUGIN_ID: &str = "com.example.hello-rust";

// ---- topics --------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Heartbeat(pub u64);
pub const HEARTBEAT: TopicId<Heartbeat> = TopicId::new("hello.heartbeat");

// ---- state (extension) ---------------------------------------------------

#[derive(Default)]
pub struct Stats {
    greetings: AtomicU64,
    beats: AtomicU64,
}

// ---- actions -------------------------------------------------------------

#[derive(Default)]
pub struct SayHello;

impl ActionStatic for SayHello {
    const ID: &'static str = "say-hello";
}

impl Action for SayHello {
    fn id(&self) -> &str {
        Self::ID
    }

    fn definition(&self) -> ActionDefinition {
        ActionDefinition::new("Say hello")
            .description("Shows a greeting notification")
            .param(
                Param::text("name", "Name")
                    .required()
                    .default_value("world"),
            )
    }

    fn topics(&self) -> &'static [&'static str] {
        &[HEARTBEAT.name]
    }

    fn on_notify(&self, cx: &Context, event: &ErasedTopic) {
        if let Some(Heartbeat(n)) = event.downcast(HEARTBEAT)
            && let Some(stats) = cx.try_ext::<Stats>()
        {
            stats.beats.store(*n, Ordering::Relaxed);
        }
    }

    fn execute(&self, cx: &Context, req: &ExecuteRequest) -> ActionResult {
        let name = req.str_param("name").unwrap_or("world");
        if let Some(stats) = cx.try_ext::<Stats>() {
            stats.greetings.fetch_add(1, Ordering::Relaxed);
        }
        // Plugin → host call from inside the handler (blocking; we are on a worker thread).
        cx.md().notify("Hello", format!("Hello, {name}!")).into()
    }
}

#[derive(Default)]
pub struct Wait;

impl ActionStatic for Wait {
    const ID: &'static str = "wait";
}

impl Action for Wait {
    fn id(&self) -> &str {
        Self::ID
    }

    fn definition(&self) -> ActionDefinition {
        ActionDefinition::new("Wait")
            .param(Param::slider("seconds", "Seconds", 0.0, 60.0).default_value(1))
    }

    fn execute(&self, _cx: &Context, req: &ExecuteRequest) -> ActionResult {
        let secs = req.f64_param("seconds").unwrap_or(1.0);
        if req.cancel.wait(Duration::from_secs_f64(secs)) {
            ActionResult::failed("cancelled")
        } else {
            ActionResult::Success
        }
    }
}

// ---- adapter (platform-neutral deck-core adapter) -------------------------

pub struct HeartbeatAdapter;

impl AdapterStatic for HeartbeatAdapter {
    const NAME: &'static str = concat!("hello", ".heartbeat");
}

impl Adapter for HeartbeatAdapter {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn start(
        &self,
        _cx: &Context,
        bus: Arc<dyn Bus>,
        _inbox: crossbeam_channel::Receiver<Arc<ErasedTopic>>,
    ) -> AdapterResult {
        let (stop_tx, stop_rx) = bounded::<()>(1);
        let join = std::thread::spawn(move || {
            let ticker = tick(Duration::from_secs(5));
            let mut n = 0;
            loop {
                select! {
                    recv(ticker) -> _ => { n += 1; bus.publish_t(HEARTBEAT, Heartbeat(n)); }
                    recv(stop_rx) -> _ => break,
                }
            }
        });
        Ok(AdapterHandle::from_crossbeam(join, stop_tx))
    }
}

// ---- entry ---------------------------------------------------------------

fn main() -> anyhow::Result<()> {
    // Log to stderr for the example; a real plugin would use `init(PLUGIN_ID)` (log files).
    tracing_subscriber::fmt()
        .with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into()))
        .with_writer(std::io::stderr)
        .init();
    tracing::info!(plugin = PLUGIN_ID, "starting");

    let hooks = AppHooks::new().append(|_cx, ev| {
        if let HookEvent::SessionOpened { resumed, .. } = ev {
            tracing::info!(resumed, "hook: session opened");
        }
    });

    let plugin = Plugin::new()
        .identity("Hello Rust", "0.1.0")
        .add_action(SayHello)
        .add_action(Wait)
        .add_adapter(HeartbeatAdapter)
        .add_extension(Arc::new(Stats::default()))
        .set_hooks(hooks);
    run_plugin(plugin)
}
