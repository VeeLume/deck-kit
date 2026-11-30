//! The shared half of the hello plugin: everything here runs unchanged on Stream Deck
//! and on Macro Deck.
//!
//! This crate depends on `deck-core` alone, so it cannot touch a platform: no
//! `cx.sd()`, no `cx.md()`, no actions. What it holds is what both platforms have in
//! common:
//!
//! - a **topic** ([`HEARTBEAT`]) and the **adapter** that publishes it ([`HeartbeatAdapter`]),
//! - **extensions**, the shared state actions read ([`Stats`], [`Lights`]),
//! - **typed settings** ([`GreetSettings`]): reading a button's values is shared, declaring
//!   the form is not (a property inspector on Stream Deck, `Param`/`ActionParams` on
//!   Macro Deck).
//!
//! The platform halves:
//!
//! - `crates/streamdeck-lib/examples/hello_streamdeck.rs`: per-key actions that draw on the key.
//! - `crates/macrodeck-lib/examples/hello_plugin.rs`: actions the host asks, plus variables,
//!   events, a setup flow and a device.

use crossbeam_channel::{Receiver, bounded, select, tick};
use deck_core::prelude::*;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// ---- topics ----------------------------------------------------------------

/// The n-th heartbeat since the adapter started.
#[derive(Debug, Clone)]
pub struct Heartbeat(pub u64);

/// Published by [`HeartbeatAdapter`] every five seconds; actions on both platforms
/// subscribe to it with `topics()` and read it in `on_notify`.
pub const HEARTBEAT: TopicId<Heartbeat> = TopicId::new("hello.heartbeat");

// ---- adapter ---------------------------------------------------------------

/// A background worker. It only uses the bus it is handed, so the same adapter is
/// registered with `Plugin::add_adapter` on either platform.
pub struct HeartbeatAdapter;

impl AdapterStatic for HeartbeatAdapter {
    const NAME: &'static str = "hello.heartbeat";
}

impl Adapter for HeartbeatAdapter {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn start(
        &self,
        _cx: &Context,
        bus: Arc<dyn Bus>,
        _inbox: Receiver<Arc<ErasedTopic>>,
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

// ---- state (extensions) ----------------------------------------------------

/// Counters. Registered with `Plugin::add_extension(Arc::new(Stats::default()))`, read
/// anywhere with `cx.try_ext::<Stats>()`.
#[derive(Default)]
pub struct Stats {
    greetings: AtomicU64,
    beats: AtomicU64,
}

impl Stats {
    /// Counts one greeting and returns the new total.
    pub fn greet(&self) -> u64 {
        self.greetings.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn greetings(&self) -> u64 {
        self.greetings.load(Ordering::Relaxed)
    }

    pub fn set_beats(&self, n: u64) {
        self.beats.store(n, Ordering::Relaxed);
    }

    pub fn beats(&self) -> u64 {
        self.beats.load(Ordering::Relaxed)
    }
}

/// The lights the plugin knows: `(id, label)`. Stream Deck lists them in a property
/// inspector datasource, Macro Deck as dynamic options.
pub const KNOWN_LIGHTS: &[(&str, &str)] = &[("kitchen", "Kitchen"), ("desk", "Desk lamp")];

/// Which lights are on. A real plugin would mirror a device here from an adapter.
#[derive(Default)]
pub struct Lights(Mutex<BTreeSet<String>>);

impl Lights {
    /// Switches `light` and returns whether it is on now.
    pub fn toggle(&self, light: &str) -> bool {
        let mut on = self.0.lock().unwrap();
        if on.remove(light) {
            false
        } else {
            on.insert(light.to_owned())
        }
    }

    pub fn is_on(&self, light: &str) -> bool {
        self.0.lock().unwrap().contains(light)
    }

    /// How many lights are on.
    pub fn count(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

// ---- typed settings --------------------------------------------------------

/// The values of a "say hello" button. Both platforms hand an action a JSON map of
/// what the user configured (Stream Deck: the key's settings, Macro Deck: the
/// parameters); `Settings::from(map).parse()` reads it into this struct.
#[derive(ActionSettings)]
pub struct GreetSettings {
    /// `"name"`; empty or missing reads as "world".
    #[setting(default = "world")]
    pub name: String,
}

impl GreetSettings {
    pub fn greeting(&self) -> String {
        let name = if self.name.is_empty() {
            "world"
        } else {
            &self.name
        };
        format!("Hello, {name}!")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use deck_core::settings::Settings;

    #[test]
    fn lights_toggle() {
        let lights = Lights::default();
        assert!(lights.toggle("desk"));
        assert!(lights.is_on("desk"));
        assert_eq!(lights.count(), 1);
        assert!(!lights.toggle("desk"));
        assert_eq!(lights.count(), 0);
    }

    #[test]
    fn greet_settings_default() {
        let empty: GreetSettings = Settings::default().parse();
        assert_eq!(empty.greeting(), "Hello, world!");
        let map = serde_json::json!({ "name": "Ada" });
        let named: GreetSettings = Settings::from(map.as_object().unwrap()).parse();
        assert_eq!(named.greeting(), "Hello, Ada!");
    }
}
