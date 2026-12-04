// md_protocol/pacing.rs — keeping `host.invoke` within the host's callback rate.
//!
//! Macro Deck charges every `host.invoke` of a plugin to one token bucket
//! (`HostCallbackThrottle`: `ProtocolLimits.MaxHostCallbackBurst` 20 tokens, refilled at
//! `MaxHostCallbacksPerSecond` 10 per second) and answers `RATE_LIMITED` (retryable, with no
//! retry time) when it is empty. The `ui` api's tree traffic is exempt; its `origin.*`
//! operations are charged. The session response does not advertise these numbers, so this
//! keeps the same bucket on the plugin's side: a call waits for its token before it goes
//! out, and a `RATE_LIMITED` that still arrives (the host's bucket was emptier than ours,
//! say after a restart) empties ours and is sent again while the call's time lasts. The
//! host refuses before it runs anything, so sending again is safe.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// `ProtocolLimits.MaxHostCallbackBurst`.
const BURST: f64 = 20.0;
/// `ProtocolLimits.MaxHostCallbacksPerSecond`.
const PER_SECOND: f64 = 10.0;

/// Whether the host charges this call to the plugin's callback bucket.
pub(crate) fn is_charged(api: &str, operation: &str) -> bool {
    api != "ui" || operation.starts_with("origin.")
}

/// The plugin's copy of the host's bucket. Tokens may go negative: each one below zero is
/// a caller already waiting its turn.
#[derive(Debug)]
pub(crate) struct Pacer {
    state: Mutex<(f64, Instant)>,
}

impl Default for Pacer {
    fn default() -> Self {
        Self {
            state: Mutex::new((BURST, Instant::now())),
        }
    }
}

impl Pacer {
    /// Take a token; how long to wait before sending.
    pub(crate) fn reserve(&self) -> Duration {
        self.reserve_at(Instant::now())
    }

    fn reserve_at(&self, now: Instant) -> Duration {
        let mut state = self.state.lock().unwrap();
        let (tokens, last) = &mut *state;
        let elapsed = now.saturating_duration_since(*last).as_secs_f64();
        *tokens = (*tokens + elapsed * PER_SECOND).min(BURST);
        *last = now;
        *tokens -= 1.0;
        if *tokens >= 0.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(-*tokens / PER_SECOND)
        }
    }

    /// The host said its bucket is empty: so is ours.
    pub(crate) fn drain(&self) {
        let mut state = self.state.lock().unwrap();
        state.0 = state.0.min(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_passes_then_calls_are_spaced() {
        let pacer = Pacer::default();
        let now = Instant::now();
        for _ in 0..20 {
            assert_eq!(pacer.reserve_at(now), Duration::ZERO);
        }
        // The 21st waits one refill, the 22nd two.
        assert_eq!(pacer.reserve_at(now), Duration::from_millis(100));
        assert_eq!(pacer.reserve_at(now), Duration::from_millis(200));
        // A second later ten tokens came back, two of them already promised.
        let later = now + Duration::from_secs(1);
        assert_eq!(pacer.reserve_at(later), Duration::ZERO);
    }

    #[test]
    fn draining_makes_the_next_call_wait() {
        let pacer = Pacer::default();
        pacer.drain();
        assert!(pacer.reserve() >= Duration::from_millis(99));
    }

    #[test]
    fn only_the_ui_tree_traffic_is_free() {
        assert!(is_charged("icon-packs", "get-icon-resource"));
        assert!(is_charged("ui", "origin.show-modal"));
        assert!(!is_charged("ui", "patch"));
        assert!(!is_charged("ui", "register-resource"));
    }
}
