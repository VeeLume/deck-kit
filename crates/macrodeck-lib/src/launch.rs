//! Entry point and launch configuration (from the supervisor-injected environment).

use anyhow::bail;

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
        let health_addr =
            var("ASPNETCORE_URLS").and_then(|urls| urls.split(';').next().map(health_bind_address));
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
    crate::runtime::run(plugin, cfg)
}

#[cfg(test)]
mod tests {
    use super::health_bind_address;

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
