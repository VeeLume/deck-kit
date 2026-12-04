//! Entry point and launch configuration (from the supervisor-injected environment).

use anyhow::bail;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Managed,
    SelfRegistering,
}

#[derive(Debug, Clone)]
pub struct LaunchConfig {
    pub mode: Mode,
    pub host_url: String,
    pub plugin_id: String,
    /// The credential the launcher supplied: a managed plugin's launch token. `None` for a
    /// self-registering plugin, which stores its own (see `session/enrollment.rs`).
    pub secret: Option<String>,
    /// A Developer token to enrol with instead of pairing (self-registering only).
    pub enrollment_token: Option<String>,
    /// Whether a self-registering plugin without a credential may ask the user to pair.
    pub pairing: bool,
    /// How long to wait for the pairing prompt; `None` takes the host's request lifetime.
    pub pairing_timeout: Option<Duration>,
    /// Where a self-registering plugin keeps its credential (`<dir>/<pluginId>/credentials.json`).
    pub state_dir: Option<PathBuf>,
    pub instance_id: Option<String>,
    pub data_dir: Option<String>,
    /// `host:port` to serve the `/_macrodeck/*` routes on.
    pub health_addr: Option<String>,
    pub host_pid: Option<u32>,
}

/// `http://localhost:5000/` → `localhost:5000`; the ASP.NET wildcard hosts `+` and `*`
/// become `0.0.0.0`.
fn health_bind_address(url: &str) -> String {
    let rest = url
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_end_matches('/');
    match rest.rsplit_once(':') {
        Some(("+" | "*", port)) => format!("0.0.0.0:{port}"),
        _ => rest.to_string(),
    }
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// The plugin's directory: where its `manifest.json` is, and what the manifest's relative
/// paths (`icon`, `bundledIconPacks`) start from. That is the executable's folder or one of
/// the two above it, the first that holds a `manifest.json`: next to the executable, two
/// levels up when the package keeps each platform's executable under `runtimes/<rid>/`
/// (as `macrodeck-plugin build` lays it out), or `bundle/` for an executable built into
/// `bundle/out/<rid>/`. `None` when there is none.
pub fn plugin_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    plugin_dir_of(&exe)
}

fn plugin_dir_of(exe: &std::path::Path) -> Option<PathBuf> {
    exe.ancestors()
        .skip(1)
        .take(3)
        .find(|dir| dir.join("manifest.json").is_file())
        .map(PathBuf::from)
}

/// The `id` of the plugin's `manifest.json`: how a plugin started by hand knows who it is.
fn manifest_plugin_id() -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Manifest {
        id: String,
    }
    let text = std::fs::read_to_string(plugin_dir()?.join("manifest.json")).ok()?;
    let manifest: Manifest = serde_json::from_str(&text).ok()?;
    Some(manifest.id).filter(|id| !id.is_empty())
}

/// Where self-registering plugins keep their credentials unless told otherwise.
fn default_state_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        var("LOCALAPPDATA").map(|d| PathBuf::from(d).join("MacroDeck").join("plugins"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| PathBuf::from(h).join("Library/Application Support/MacroDeck/plugins"))
    } else {
        var("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".local/state")))
            .map(|d| d.join("macro-deck").join("plugins"))
    }
}

impl LaunchConfig {
    pub fn from_env() -> anyhow::Result<Self> {
        let plugin_id = var("MACRO_DECK_PLUGIN_ID");
        let secret = var("MACRO_DECK_PLUGIN_SECRET");
        let mode = match var("MACRO_DECK_PLUGIN_MODE").as_deref() {
            Some(m) if m.eq_ignore_ascii_case("managed") => Mode::Managed,
            Some(m) if m.eq_ignore_ascii_case("selfregistering") => Mode::SelfRegistering,
            Some(other) => bail!("unknown MACRO_DECK_PLUGIN_MODE {other}"),
            // Inferred like the .NET SDK: id + secret means the host supplied them.
            None if plugin_id.is_some() && secret.is_some() => Mode::Managed,
            None => Mode::SelfRegistering,
        };
        if mode == Mode::Managed && (plugin_id.is_none() || secret.is_none()) {
            bail!("a managed plugin needs MACRO_DECK_PLUGIN_ID and MACRO_DECK_PLUGIN_SECRET");
        }
        let Some(plugin_id) = plugin_id.or_else(manifest_plugin_id) else {
            bail!(
                "this plugin does not know its id: put its manifest.json next to the executable \
                 (or two folders above it, for a runtimes/<rid>/ layout), \
                 or set MACRO_DECK_PLUGIN_ID"
            );
        };
        let health_addr =
            var("ASPNETCORE_URLS").and_then(|urls| urls.split(';').next().map(health_bind_address));
        Ok(Self {
            mode,
            host_url: var("MACRO_DECK_PLUGIN_HOST_URL")
                .unwrap_or_else(|| "http://127.0.0.1:8193".into()),
            plugin_id,
            secret,
            enrollment_token: var("MACRO_DECK_PLUGIN_ENROLLMENT_TOKEN"),
            pairing: !var("MACRO_DECK_PLUGIN_PAIRING")
                .is_some_and(|v| v.eq_ignore_ascii_case("false")),
            pairing_timeout: var("MACRO_DECK_PLUGIN_PAIRING_TIMEOUT")
                .and_then(|t| crate::md_protocol::wire::parse_timespan(&t))
                .filter(|t| !t.is_zero()),
            state_dir: var("MACRO_DECK_PLUGIN_STATE_DIRECTORY")
                .map(PathBuf::from)
                .or_else(default_state_dir),
            instance_id: var("MACRO_DECK_PLUGIN_INSTANCE_ID"),
            data_dir: var("MACRO_DECK_PLUGIN_DATA_DIRECTORY"),
            health_addr,
            host_pid: var("MACRO_DECK_PLUGIN_HOST_PROCESS_ID").and_then(|p| p.parse().ok()),
        })
    }
}

/// Batteries-included entrypoint for binaries: reads the launch environment, starts the
/// runtime and blocks until the session ends (supervisor stop, fatal protocol error, or
/// the host process exiting).
///
/// Started by Macro Deck, the plugin is handed its id and a launch token. Started by hand
/// (`macrodeck-plugin run`, an IDE) it registers itself: it reads its id from the
/// `manifest.json` next to the executable, asks the user once to approve it in Macro Deck
/// (Developer Mode), and keeps the credential it gets for the next start.
///
/// ```no_run
/// use macrodeck_lib::prelude::*;
///
/// fn main() -> anyhow::Result<()> {
///     let _guard = init("com.example.myplugin");
///     run_plugin(Plugin::new().identity("My plugin", env!("CARGO_PKG_VERSION")))
/// }
/// ```
pub fn run_plugin(plugin: crate::plugin::Plugin) -> anyhow::Result<()> {
    tracing::info!("macrodeck-lib v{}", env!("CARGO_PKG_VERSION"));
    let cfg = LaunchConfig::from_env()?;
    crate::runtime::run(plugin, cfg)
}

#[cfg(test)]
mod tests {
    use super::{health_bind_address, plugin_dir_of};

    #[test]
    fn the_manifest_is_beside_the_executable_or_above_its_runtime_folder() {
        let root =
            std::env::temp_dir().join(format!("macrodeck-lib-layout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let runtime = root.join("runtimes").join("win-x64");
        std::fs::create_dir_all(&runtime).unwrap();
        assert_eq!(plugin_dir_of(&runtime.join("plugin.exe")), None);

        std::fs::write(root.join("manifest.json"), "{}").unwrap();
        assert_eq!(
            plugin_dir_of(&runtime.join("plugin.exe")),
            Some(root.clone())
        );
        assert_eq!(plugin_dir_of(&root.join("plugin.exe")), Some(root.clone()));

        // The nearest one wins.
        std::fs::write(runtime.join("manifest.json"), "{}").unwrap();
        assert_eq!(
            plugin_dir_of(&runtime.join("plugin.exe")),
            Some(runtime.clone())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn health_address_from_aspnetcore_urls() {
        assert_eq!(
            health_bind_address("http://127.0.0.1:5123"),
            "127.0.0.1:5123"
        );
        assert_eq!(
            health_bind_address("http://localhost:5000/"),
            "localhost:5000"
        );
        assert_eq!(health_bind_address("http://+:5000"), "0.0.0.0:5000");
        assert_eq!(health_bind_address("http://*:80"), "0.0.0.0:80");
        assert_eq!(health_bind_address("http://[::1]:5000"), "[::1]:5000");
    }
}
