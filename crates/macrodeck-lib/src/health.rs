//! The reserved `/_macrodeck/*` routes the supervisor probes. Bodies mirror
//! MacroDeck.Plugin.Hosting's MacroDeckEndpoints: every route answers JSON.

use axum::{Json, Router, extract::State, http::StatusCode, response::IntoResponse, routing::get};
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};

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

type S = (Arc<SessionStatus>, Arc<Info>);

pub async fn serve(
    addr: SocketAddr,
    status: Arc<SessionStatus>,
    info: Arc<Info>,
) -> anyhow::Result<()> {
    let app = Router::new()
        .route(
            "/_macrodeck/health",
            get(|| async { Json(json!({ "status": "healthy" })) }),
        )
        .route("/_macrodeck/ready", get(ready))
        .route("/_macrodeck/info", get(info_route))
        .route("/_macrodeck/diagnostics", get(diagnostics))
        // Everything else (including unmapped /_macrodeck/*) is 404 by default.
        .with_state((status, info));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(%addr, "health endpoint listening");
    axum::serve(listener, app).await?;
    Ok(())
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

async fn ready(State((s, _)): State<S>) -> impl IntoResponse {
    if s.ready.load(Ordering::Relaxed) {
        (StatusCode::OK, Json(json!({ "status": "ready" })))
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "not-ready", "state": status_name(&s) })),
        )
    }
}

async fn info_route(State((s, i)): State<S>) -> impl IntoResponse {
    let v = s.negotiated_version.load(Ordering::Relaxed);
    Json(json!({
        "id": i.plugin_id,
        "name": i.name,
        "version": i.version,
        "mode": i.mode,
        "sdkVersion": concat!("macrodeck-lib/", env!("CARGO_PKG_VERSION")),
        "protocolVersion": if v == 0 { crate::md_protocol::wire::MAX_VERSION } else { v },
    }))
}

async fn diagnostics(State((s, _)): State<S>) -> impl IntoResponse {
    let v = s.negotiated_version.load(Ordering::Relaxed);
    Json(json!({
        "status": status_name(&s),
        "negotiatedVersion": if v == 0 { None } else { Some(v) },
        "inFlightInvocations": s.in_flight.load(Ordering::Relaxed),
        "declaredCapabilities": s.declared.load(Ordering::Relaxed),
        "acceptedCapabilities": s.accepted.load(Ordering::Relaxed),
    }))
}
