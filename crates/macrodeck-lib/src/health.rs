//! The reserved `/_macrodeck/*` routes the supervisor probes. Bodies mirror
//! MacroDeck.Plugin.Hosting's MacroDeckEndpoints: every route answers JSON.

use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
use tiny_http::{Header, Response, Server};

/// What the session reports about itself; read by the routes.
#[derive(Default)]
pub struct SessionStatus {
    pub ready: AtomicBool,
    pub faulted: AtomicBool,
    pub negotiated_version: AtomicI32,
    pub declared: AtomicUsize,
    pub accepted: AtomicUsize,
    pub in_flight: AtomicUsize,
}

pub struct Info {
    pub plugin_id: String,
    pub name: String,
    pub version: String,
    pub mode: String,
}

/// Bind `addr` (`host:port`) and serve on a thread of its own for the process lifetime.
pub fn spawn(addr: &str, status: Arc<SessionStatus>, info: Info) -> anyhow::Result<()> {
    let server = Server::http(addr)
        .map_err(|e| anyhow::anyhow!("bind the health endpoint on {addr}: {e}"))?;
    tracing::info!(%addr, "health endpoint listening");
    std::thread::Builder::new()
        .name("macrodeck-health".into())
        .spawn(move || {
            let json_type =
                Header::from_bytes("Content-Type", "application/json").expect("a valid header");
            for request in server.incoming_requests() {
                let path = request.url().split('?').next().unwrap_or_default();
                let (code, body) = route(path, &status, &info);
                let response = Response::from_string(body.to_string())
                    .with_status_code(code)
                    .with_header(json_type.clone());
                let _ = request.respond(response);
            }
        })?;
    Ok(())
}

fn route(path: &str, s: &SessionStatus, i: &Info) -> (u16, Value) {
    let version = s.negotiated_version.load(Ordering::Relaxed);
    match path {
        "/_macrodeck/health" => (200, json!({ "status": "healthy" })),
        "/_macrodeck/ready" if s.ready.load(Ordering::Relaxed) => {
            (200, json!({ "status": "ready" }))
        }
        "/_macrodeck/ready" => (
            503,
            json!({ "status": "not-ready", "state": status_name(s) }),
        ),
        "/_macrodeck/info" => (
            200,
            json!({
                "id": i.plugin_id,
                "name": i.name,
                "version": i.version,
                "mode": i.mode,
                "sdkVersion": concat!("macrodeck-lib/", env!("CARGO_PKG_VERSION")),
                "protocolVersion":
                    if version == 0 { crate::md_protocol::wire::MAX_VERSION } else { version },
            }),
        ),
        "/_macrodeck/diagnostics" => (
            200,
            json!({
                "status": status_name(s),
                "negotiatedVersion": if version == 0 { None } else { Some(version) },
                "inFlightInvocations": s.in_flight.load(Ordering::Relaxed),
                "declaredCapabilities": s.declared.load(Ordering::Relaxed),
                "acceptedCapabilities": s.accepted.load(Ordering::Relaxed),
            }),
        ),
        // Everything else, including unmapped /_macrodeck/*.
        _ => (404, json!({ "status": "not-found" })),
    }
}

fn status_name(s: &SessionStatus) -> &'static str {
    if s.faulted.load(Ordering::Relaxed) {
        "Faulted"
    } else if s.ready.load(Ordering::Relaxed) {
        "Connected"
    } else {
        "Connecting"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes() {
        let s = SessionStatus::default();
        let i = Info {
            plugin_id: "com.example".into(),
            name: "Example".into(),
            version: "1.0.0".into(),
            mode: "Managed".into(),
        };
        assert_eq!(route("/_macrodeck/health", &s, &i).0, 200);
        assert_eq!(route("/_macrodeck/ready", &s, &i).0, 503);
        assert_eq!(route("/_macrodeck/nope", &s, &i).0, 404);
        assert_eq!(route("/", &s, &i).0, 404);

        s.ready.store(true, Ordering::Relaxed);
        s.negotiated_version.store(2, Ordering::Relaxed);
        assert_eq!(route("/_macrodeck/ready", &s, &i).0, 200);
        let (_, info) = route("/_macrodeck/info", &s, &i);
        assert_eq!(
            (&info["id"], &info["protocolVersion"]),
            (&json!("com.example"), &json!(2))
        );
        assert_eq!(
            route("/_macrodeck/diagnostics", &s, &i).1["status"],
            "Connected"
        );
    }
}
