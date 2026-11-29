//! Entry point and launch configuration (from the supervisor-injected environment).

use anyhow::{Context as _, bail};
use std::net::SocketAddr;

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
    pub secret: String,
    pub instance_id: Option<String>,
    pub data_dir: Option<String>,
    pub health_addr: Option<SocketAddr>,
    pub host_pid: Option<u32>,
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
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
        let (Some(plugin_id), Some(secret)) = (plugin_id, secret) else {
            // Self-registering pairing (PKCE + desktop approval) is out of scope for the spike.
            bail!(
                "MACRO_DECK_PLUGIN_ID and MACRO_DECK_PLUGIN_SECRET are required (pairing not implemented)"
            );
        };
        let health_addr = var("ASPNETCORE_URLS")
            .and_then(|u| u.split(';').next().map(str::to_string))
            .map(|u| {
                u.trim_start_matches("http://")
                    .trim_end_matches('/')
                    .parse::<SocketAddr>()
                    .with_context(|| format!("ASPNETCORE_URLS {u}"))
            })
            .transpose()?;
        Ok(Self {
            mode,
            host_url: var("MACRO_DECK_PLUGIN_HOST_URL")
                .unwrap_or_else(|| "http://127.0.0.1:8193".into()),
            plugin_id,
            secret,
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
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(crate::runtime::run(plugin, cfg))
}
