//! Runtime for out-of-process Macro Deck 3 plugins (protocol family `macrodeck.plugin.v1`).
//!
//! Started as a spike; passes the official `macrodeck-plugin test` conformance suite for
//! the `actions` kind. Not yet built on `deck-core` (adapters/extensions/topics).

pub mod actions;
pub mod health;
pub mod host_watch;
pub mod launch;
pub mod protocol;
pub mod runtime;

pub use actions::{Action, ActionCx, Outcome, Param};
pub use runtime::{Host, Plugin};
