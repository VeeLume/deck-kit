//! A two-action example plugin built on the spike runtime.

use macrodeck_lib::{Action, Outcome, Param, Plugin};
use serde_json::json;
use std::time::Duration;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(std::env::var("RUST_LOG").unwrap_or_else(|_| "info".into()))
        .with_writer(std::io::stderr)
        .init();

    Plugin::new("Hello Rust", "0.1.0")
        .action(
            Action::new("say-hello", "Say hello", |cx| async move {
                let name = cx.str_param("name").unwrap_or("world").to_string();
                // Plugin → host callback from inside a capability handler.
                let r = cx
                    .host
                    .invoke(
                        "notifications",
                        "notify",
                        Some(json!({ "title": "Hello", "message": format!("Hello, {name}!") })),
                    )
                    .await;
                match r {
                    Ok(_) => Ok(Outcome::Success),
                    Err(e) => Ok(Outcome::Failed(e.to_string())),
                }
            })
            .description("Shows a greeting notification")
            .param(
                Param::text("name", "Name")
                    .required()
                    .default_value(json!("world")),
            ),
        )
        .action(
            Action::new("wait", "Wait", |cx| async move {
                let secs = cx
                    .parameters
                    .get("seconds")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0);
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs_f64(secs)) => Ok(Outcome::Success),
                    _ = cx.cancel.cancelled() => Ok(Outcome::Failed("cancelled".into())),
                }
            })
            .param(Param::slider("seconds", "Seconds", 0.0, 60.0).default_value(json!(1))),
        )
        .run()
        .await
}
