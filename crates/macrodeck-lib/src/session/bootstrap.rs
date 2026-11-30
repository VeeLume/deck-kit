// bootstrap.rs — creating a session over HTTP (`POST /api/plugins/sessions`).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::SessionDeps;
use crate::md_protocol::wire::{
    self, Limits, SdkUsage, SessionRequest, SessionResponse, VersionRange,
};

const HTTP_TIMEOUT: Duration = Duration::from_secs(15);

/// A session the host granted: what the WebSocket authenticates with and resumes by.
pub(crate) struct Session {
    pub(crate) id: String,
    pub(crate) token: String,
    pub(crate) version: i32,
    /// How many of the declared capabilities the host accepted.
    pub(crate) accepted: usize,
    /// The version the host agreed to, per accepted kind.
    pub(crate) negotiated: HashMap<String, i32>,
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
    /// The host refused the credential (`401`).
    Unauthenticated(String),
    /// The host will never accept this plugin as it is.
    Fatal(String),
}

impl CreateError {
    /// The same failure, with no further attempt: for a step that must not be repeated.
    pub(crate) fn fatal(self) -> Self {
        match self {
            Self::Retry(reason) | Self::Unauthenticated(reason) | Self::Fatal(reason) => {
                Self::Fatal(reason)
            }
        }
    }
}

/// Exchange the plugin's credential for a session.
pub(crate) fn create_session(d: &SessionDeps, secret: &str) -> Result<Session, CreateError> {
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
        .set("X-MacroDeck-Plugin-Secret", secret)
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
            return Err(CreateError::Unauthenticated(format!("401 {body}")));
        }
        Err(ureq::Error::Status(403, r)) => {
            // A development credential while Developer Mode is off: it works again, with
            // the same credential, as soon as the user switches it on.
            let body = r.into_string().unwrap_or_default();
            return Err(CreateError::Retry(format!(
                "403 {body} (is Developer Mode on in Macro Deck?)"
            )));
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
    for refused in r.capabilities.iter().filter(|c| !c.accepted) {
        tracing::warn!(
            kind = %refused.kind,
            reason = refused.rejection_reason.as_deref().unwrap_or("-"),
            "the host does not accept a declared capability"
        );
    }
    tracing::info!(session = %r.session_id, version = r.negotiated_version, ?limits, "session created");
    Ok(Session {
        id: r.session_id,
        token: r.session_token,
        version: r.negotiated_version,
        accepted: r.capabilities.iter().filter(|c| c.accepted).count(),
        negotiated: r
            .capabilities
            .iter()
            .filter(|c| c.accepted)
            .filter_map(|c| Some((c.kind.clone(), c.negotiated_version?)))
            .collect(),
        limits,
        dropped_at: None,
    })
}
