// context.rs — Macro Deck access on the shared `deck_core::Context`.

use std::path::{Path, PathBuf};

pub use deck_core::{Context, Extensions};

use crate::launch::Mode;
use crate::md_protocol::MdClient;

/// What the Macro Deck runtime stores as the `deck_core::Context` platform handle.
pub(crate) struct MdPlatform {
    pub(crate) client: MdClient,
    pub(crate) data_dir: Option<PathBuf>,
    pub(crate) mode: Mode,
}

/// Macro Deck access on [`Context`]: `cx.md()`, `cx.data_dir()`, `cx.is_managed()`.
///
/// In the prelude. Panics only if called on a context that the Macro Deck runtime did not
/// create (e.g. a Stream Deck one).
pub trait MdContextExt {
    /// The host client: `host.invoke` for every host API, plus typed helpers.
    fn md(&self) -> &MdClient;
    /// The plugin's persistent data directory (survives updates and rollbacks), if the
    /// supervisor provided one.
    fn data_dir(&self) -> Option<&Path>;
    /// Started by the Macro Deck supervisor (installed plugin) rather than self-registering.
    fn is_managed(&self) -> bool;
}

impl MdContextExt for Context {
    fn md(&self) -> &MdClient {
        &md_platform(self).client
    }
    fn data_dir(&self) -> Option<&Path> {
        md_platform(self).data_dir.as_deref()
    }
    fn is_managed(&self) -> bool {
        md_platform(self).mode == Mode::Managed
    }
}

fn md_platform(cx: &Context) -> &MdPlatform {
    cx.platform::<MdPlatform>()
        .expect("not a Macro Deck context: cx.md() needs the macrodeck-lib runtime")
}
