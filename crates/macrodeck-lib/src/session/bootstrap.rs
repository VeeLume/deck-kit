// bootstrap.rs — creating a session over HTTP (`POST /api/plugins/sessions`).

use std::time::{Duration, Instant};

use super::{MAX_AUTH_FAILURES, SessionDeps};
use crate::md_protocol::wire::{
    self, Limits, SdkUsage, SessionRequest, SessionResponse, VersionRange,
};

const HTTP_TIMEOUT: Duration = Duration::from_secs(15);

/// A session the host granted: what the WebSocket authenticates with and resumes by.
pub(crate) struct Session {
    pub(crate) id: String,
    pub(crate) token: String,
    pub(crate) version: i32,
    /// The limits and timeouts the host advertised for this session.
    pub(crate) limits: Limits,
    /// When its socket dropped, if it has.
    pub(crate) dropped_at: Option<Instant>,
}

impl Session {
    /// Dropped, and still inside the window in which the host lets it be resumed.
    pub(crate) fn resumable(&self) -> bool {
        self.dropped_at
            .is_some_and(|t| t.elapsed() < self.limits.session_resume_window)
    }
}

pub(crate) enum CreateError {
    /// Worth trying again after a backoff.
    Retry(String),
    /// The host will never accept this plugin as it is.
    Fatal(String),
}

pub(crate) fn create_session(
    d: &SessionDeps,
    auth_failures: &mut u32,
) -> Result<Session, CreateError> {
    let request = SessionRequest {
        requested_version: VersionRange {
            minimum: wire::MIN_VERSION,
            maximum: wire::MAX_VERSION,
        },
        capabilities: d.declared(),
        declared_name: Some(d.name.clone()),
        declared_version: Some(d.version.clone()),
        sdk: Some(SdkUsage {
            sdk_version: "3.0.0".into(),
            deprecated_apis: Vec::new(),
        }),
    };
    let response = ureq::post(&format!("{}/api/plugins/sessions", d.cfg.host_url))
        .set("X-MacroDeck-Plugin-Id", &d.cfg.plugin_id)
        .set("X-MacroDeck-Plugin-Secret", &d.cfg.secret)
        .timeout(HTTP_TIMEOUT)
        .send_json(&request);

    let response = match response {
        Ok(r) => r,
        Err(ureq::Error::Status(422, r)) => {
            let body = r.into_string().unwrap_or_default();
            return Err(CreateError::Fatal(format!(
                "version negotiation failed: {body}"
            )));
        }
        Err(ureq::Error::Status(401, r)) => {
            let body = r.into_string().unwrap_or_default();
            *auth_failures += 1;
            return Err(if *auth_failures >= MAX_AUTH_FAILURES {
                CreateError::Fatal(format!(
                    "authentication failed {auth_failures} times: {body}"
                ))
            } else {
                CreateError::Retry(format!("401 {body}"))
            });
        }
        Err(ureq::Error::Status(code, r)) => {
            let body = r.into_string().unwrap_or_default();
            return Err(CreateError::Retry(format!("{code} {body}")));
        }
        Err(e) => return Err(CreateError::Retry(e.to_string())),
    };

    let r: SessionResponse = response
        .into_json()
        .map_err(|e| CreateError::Retry(format!("unreadable session response: {e}")))?;
    let limits = Limits::from_response(&r.limits, &r.timeouts);
    tracing::info!(session = %r.session_id, version = r.negotiated_version, ?limits, "session created");
    Ok(Session {
        id: r.session_id,
        token: r.session_token,
        version: r.negotiated_version,
        limits,
        dropped_at: None,
    })
}
