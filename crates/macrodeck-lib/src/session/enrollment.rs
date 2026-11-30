// enrollment.rs — how a self-registering plugin gets its credential.
//!
//! A managed plugin is handed a launch token by the supervisor and never comes here. A
//! self-registering one (started by hand, from an IDE, by `macrodeck-plugin run`) holds a
//! per-plugin secret of its own, in this order:
//!
//! 1. the stored one: `<state>/<pluginId>/credentials.json`;
//! 2. with a Developer token (`MACRO_DECK_PLUGIN_ENROLLMENT_TOKEN`): headless enrolment at
//!    `POST /api/plugins/registration`;
//! 3. interactive pairing: a PKCE request the user approves in the desktop app, then
//!    redeemed for the secret.
//!
//! The secret is stored before it is first used and goes nowhere but the session exchange.
//! A pairing request is made at most once per process: a rejected or expired prompt is
//! fatal, never asked again behind the user's back.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::bootstrap::CreateError;
use crate::capability::actions::CancelToken;
use crate::launch::LaunchConfig;
use crate::md_protocol::wire::{
    PairingClientInfo, PairingRedemptionRequest, PairingRequest, PairingResponse, PairingStatus,
    PairingStatusResponse, ProtocolDescriptor, ProtocolError, RegistrationRequest,
    RegistrationResponse,
};

const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
/// The only challenge method the protocol defines.
const CHALLENGE_METHOD: &str = "S256";
/// Why the host refuses a development credential while Developer Mode is off.
const DEVELOPER_MODE_DISABLED: &str = "developer_mode_disabled";

/// Where a self-registering plugin's credential comes from and is kept.
pub(crate) struct Enrollment {
    host_url: String,
    plugin_id: String,
    display_name: String,
    enrollment_token: Option<String>,
    pairing: bool,
    pairing_timeout: Option<Duration>,
    /// `<state>/<pluginId>/credentials.json`; `None` when no state directory is known.
    file: Option<PathBuf>,
    /// A pairing request was made in this process.
    paired: bool,
}

/// `credentials.json`.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredCredential {
    plugin_id: String,
    plugin_secret: String,
}

impl Enrollment {
    pub(crate) fn new(cfg: &LaunchConfig, display_name: &str) -> Self {
        Self {
            host_url: cfg.host_url.clone(),
            plugin_id: cfg.plugin_id.clone(),
            display_name: display_name.to_string(),
            enrollment_token: cfg.enrollment_token.clone(),
            pairing: cfg.pairing,
            pairing_timeout: cfg.pairing_timeout,
            file: cfg
                .state_dir
                .as_ref()
                .map(|dir| dir.join(&cfg.plugin_id).join("credentials.json")),
            paired: false,
        }
    }

    /// The stored secret, if there is one for this plugin.
    pub(crate) fn stored(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.file.as_ref()?).ok()?;
        let stored: StoredCredential = serde_json::from_str(&text).ok()?;
        (stored.plugin_id == self.plugin_id && !stored.plugin_secret.is_empty())
            .then_some(stored.plugin_secret)
    }

    /// Whether a rejected stored secret may be replaced by pairing once more: only with
    /// pairing on, no Developer token, somewhere to store the result, and no pairing
    /// request made yet.
    pub(crate) fn can_pair_again(&self) -> bool {
        self.pairing && self.enrollment_token.is_none() && self.file.is_some() && !self.paired
    }

    /// Get a new secret from the host and store it. Blocks while the user decides.
    pub(crate) fn obtain(&mut self, shutdown: &CancelToken) -> Result<String, CreateError> {
        let secret = match &self.enrollment_token {
            Some(token) => self.enrol(token)?,
            None if self.pairing => self.pair(shutdown)?,
            None => {
                return Err(CreateError::Fatal(
                    "This plugin has no stored credentials, and interactive pairing is disabled."
                        .into(),
                ));
            }
        };
        self.store(&secret);
        Ok(secret)
    }

    /// Headless enrolment with a Developer token.
    fn enrol(&self, token: &str) -> Result<String, CreateError> {
        let request = RegistrationRequest {
            plugin_id: self.plugin_id.clone(),
            display_name: self.display_name.clone(),
        };
        let response = ureq::post(&format!("{}/api/plugins/registration", self.host_url))
            .set("X-MacroDeck-Enrollment-Token", token)
            .timeout(HTTP_TIMEOUT)
            .send_json(&request);
        let registered: RegistrationResponse = read(response, "enrolment")?;
        tracing::info!("enrolled with the Developer token");
        Ok(registered.plugin_secret)
    }

    /// Interactive pairing: create a request, wait for the user, redeem it.
    fn pair(&mut self, shutdown: &CancelToken) -> Result<String, CreateError> {
        if self.paired {
            return Err(CreateError::Fatal(
                "Pairing was already tried once in this run; restart the plugin to pair again."
                    .into(),
            ));
        }
        let descriptor: ProtocolDescriptor = read(
            ureq::get(&format!("{}/api/plugins/protocol", self.host_url))
                .timeout(HTTP_TIMEOUT)
                .call(),
            "the protocol descriptor",
        )?;
        let Some(pairing) = descriptor.pairing.filter(|p| p.supported) else {
            return Err(CreateError::Fatal(
                "This Macro Deck does not support interactive pairing; set \
                 MACRO_DECK_PLUGIN_ENROLLMENT_TOKEN to a Developer token."
                    .into(),
            ));
        };
        if pairing.developer_mode_enabled == Some(false) {
            // No request is made, so nothing counts against the host's rate limit.
            return Err(CreateError::Retry(
                "Developer Mode is off in Macro Deck; enable it to pair this plugin.".into(),
            ));
        }

        let verifier = code_verifier().map_err(CreateError::Fatal)?;
        let request = PairingRequest {
            plugin_id: self.plugin_id.clone(),
            display_name: self.display_name.clone(),
            code_challenge: code_challenge(&verifier),
            code_challenge_method: CHALLENGE_METHOD.into(),
            client: Some(PairingClientInfo {
                executable_path: std::env::current_exe()
                    .ok()
                    .map(|p| p.display().to_string()),
                process_id: Some(std::process::id()),
                sdk_version: Some(format!("macrodeck-lib {}", env!("CARGO_PKG_VERSION"))),
            }),
        };
        let created: PairingResponse = read(
            ureq::post(&format!("{}/api/plugins/pairing", self.host_url))
                .timeout(HTTP_TIMEOUT)
                .send_json(&request),
            "the pairing request",
        )?;
        // From here on the user has seen a prompt: whatever happens, never a second one.
        self.paired = true;
        tracing::info!(
            plugin = %self.plugin_id,
            "waiting for the pairing prompt in Macro Deck to be approved"
        );

        let lifetime = Duration::from_secs(pairing.request_lifetime_seconds.max(1));
        let deadline = Instant::now() + self.pairing_timeout.unwrap_or(lifetime);
        let poll = Duration::from_secs(created.poll_interval_seconds.clamp(1, 10));
        let status_url = format!(
            "{}/api/plugins/pairing/{}",
            self.host_url, created.request_id
        );
        loop {
            if shutdown.wait(poll) {
                return Err(CreateError::Fatal("stopped while pairing".into()));
            }
            let status: PairingStatusResponse = read(
                ureq::get(&status_url).timeout(HTTP_TIMEOUT).call(),
                "the pairing status",
            )
            .map_err(CreateError::fatal)?;
            match status.status {
                PairingStatus::Approved => break,
                PairingStatus::Pending if Instant::now() < deadline => {}
                PairingStatus::Rejected => {
                    return Err(CreateError::Fatal(
                        "The pairing request was rejected in Macro Deck.".into(),
                    ));
                }
                PairingStatus::Pending | PairingStatus::Expired | PairingStatus::Unknown => {
                    return Err(CreateError::Fatal(
                        "The pairing request expired before it was approved.".into(),
                    ));
                }
            }
        }

        let redeemed: RegistrationResponse = read(
            ureq::post(&format!("{status_url}/redemption"))
                .timeout(HTTP_TIMEOUT)
                .send_json(&PairingRedemptionRequest {
                    code_verifier: verifier,
                }),
            "the pairing redemption",
        )
        .map_err(CreateError::fatal)?;
        tracing::info!("paired with Macro Deck");
        Ok(redeemed.plugin_secret)
    }

    /// Keep the secret for the next start. A plugin without a state directory pairs again
    /// each time.
    fn store(&self, secret: &str) {
        let Some(file) = &self.file else {
            tracing::warn!("no state directory: the credential is not kept across restarts");
            return;
        };
        let stored = StoredCredential {
            plugin_id: self.plugin_id.clone(),
            plugin_secret: secret.to_string(),
        };
        if let Err(e) = write_private(file, &stored) {
            tracing::warn!(file = %file.display(), "the credential could not be stored: {e}");
        }
    }
}

/// Write `credentials.json` through a temporary file, so it is never half-written. On
/// Windows the per-user profile's ACL protects it; elsewhere it is made owner-only before
/// anything is written to it.
fn write_private(file: &Path, stored: &StoredCredential) -> std::io::Result<()> {
    use std::io::Write;

    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temporary = file.with_extension("json.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = options.open(&temporary)?;
    out.write_all(&serde_json::to_vec_pretty(stored)?)?;
    out.sync_all()?;
    drop(out);
    std::fs::rename(&temporary, file)
}

/// A PKCE code verifier: 32 random bytes, base64url.
fn code_verifier() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("no random bytes for pairing: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// `base64url(SHA-256(verifier))`.
fn code_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Read a response of the enrolment endpoints, turning a refusal into what to do about it.
fn read<T: DeserializeOwned>(
    response: Result<ureq::Response, ureq::Error>,
    what: &str,
) -> Result<T, CreateError> {
    match response {
        Ok(r) => r
            .into_json()
            .map_err(|e| CreateError::Retry(format!("unreadable answer to {what}: {e}"))),
        Err(ureq::Error::Status(code, r)) => {
            let error: Option<ProtocolError> = r.into_json().ok();
            let reason = error
                .as_ref()
                .and_then(|e| e.details.as_ref()?.get("reason").cloned());
            let detail = error.map(|e| e.to_string()).unwrap_or_default();
            Err(match (code, reason.as_deref()) {
                (403, Some(DEVELOPER_MODE_DISABLED)) => CreateError::Retry(
                    "Developer Mode is off in Macro Deck; enable it to register this plugin."
                        .into(),
                ),
                (409, Some("plugin_installed")) => CreateError::Fatal(
                    "This plugin is installed in Macro Deck; a Developer token cannot take it \
                     over. Use interactive pairing, or uninstall it."
                        .into(),
                ),
                (409, _) => CreateError::Fatal(format!(
                    "Macro Deck already has a registration for this plugin id ({detail})."
                )),
                (429, _) => CreateError::Retry(format!("{what} is rate limited ({detail})")),
                (401 | 403, _) => CreateError::Fatal(format!("{what} was refused ({detail})")),
                _ => CreateError::Retry(format!("{what} failed with {code} ({detail})")),
            })
        }
        Err(e) => Err(CreateError::Retry(format!("{what}: {e}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::Mode;
    use serde_json::{Value, json};
    use std::sync::{Arc, Mutex};

    /// A host that answers the enrolment endpoints from a script, and records the calls.
    struct FakeHost {
        url: String,
        calls: Arc<Mutex<Vec<(String, String, Value)>>>,
    }

    fn fake_host(answer: impl Fn(&str, &str, usize) -> (u16, Value) + Send + 'static) -> FakeHost {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.server_addr().to_ip().unwrap());
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        std::thread::spawn(move || {
            for mut request in server.incoming_requests() {
                let mut body = String::new();
                let _ = request.as_reader().read_to_string(&mut body);
                let token = request
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv("X-MacroDeck-Enrollment-Token"))
                    .map(|h| h.value.to_string());
                let mut body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                if let Some(token) = token {
                    body["$token"] = json!(token);
                }
                let (method, path) = (request.method().to_string(), request.url().to_string());
                let nth = {
                    let mut seen = seen.lock().unwrap();
                    seen.push((method.clone(), path.clone(), body));
                    seen.iter().filter(|c| c.1 == path).count()
                };
                let (status, answer) = answer(&method, &path, nth);
                let response = tiny_http::Response::from_string(answer.to_string())
                    .with_status_code(status)
                    .with_header(
                        "Content-Type: application/json"
                            .parse::<tiny_http::Header>()
                            .unwrap(),
                    );
                let _ = request.respond(response);
            }
        });
        FakeHost { url, calls }
    }

    fn enrollment(host: &FakeHost, state: Option<&Path>, token: Option<&str>) -> Enrollment {
        let cfg = LaunchConfig {
            mode: Mode::SelfRegistering,
            host_url: host.url.clone(),
            plugin_id: "com.example.pads".into(),
            secret: None,
            enrollment_token: token.map(str::to_string),
            pairing: true,
            pairing_timeout: None,
            state_dir: state.map(Path::to_path_buf),
            instance_id: None,
            data_dir: None,
            health_addr: None,
            host_pid: None,
        };
        Enrollment::new(&cfg, "Pads")
    }

    fn state_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("macrodeck-lib-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    const DESCRIPTOR: &str = "/api/plugins/protocol";

    fn descriptor(developer_mode: Option<bool>) -> Value {
        let mut pairing =
            json!({ "supported": true, "requestLifetimeSeconds": 30, "pollIntervalSeconds": 1 });
        if let Some(on) = developer_mode {
            pairing["developerModeEnabled"] = json!(on);
        }
        json!({ "supportedVersions": [1, 2, 3], "pairing": pairing })
    }

    #[test]
    fn pairing_redeems_the_approved_request_and_stores_the_secret() {
        let host = fake_host(|method, path, nth| match (method, path) {
            ("GET", DESCRIPTOR) => (200, descriptor(Some(true))),
            ("POST", "/api/plugins/pairing") => (
                201,
                json!({ "requestId": "r1", "expiresAt": "2026-01-01T00:00:00+00:00", "pollIntervalSeconds": 1 }),
            ),
            ("GET", "/api/plugins/pairing/r1") => {
                let status = if nth < 2 { "pending" } else { "approved" };
                (
                    200,
                    json!({ "status": status, "expiresAt": "2026-01-01T00:00:00+00:00" }),
                )
            }
            ("POST", "/api/plugins/pairing/r1/redemption") => (
                201,
                json!({ "pluginId": "com.example.pads", "pluginSecret": "s3cret" }),
            ),
            _ => (404, Value::Null),
        });
        let dir = state_dir("pairing");
        let mut e = enrollment(&host, Some(&dir), None);
        assert!(e.stored().is_none());
        assert!(e.can_pair_again());

        let secret = e.obtain(&CancelToken::default());
        assert!(matches!(secret, Ok(s) if s == "s3cret"));
        assert_eq!(
            e.stored().as_deref(),
            Some("s3cret"),
            "stored before first use"
        );
        assert!(
            dir.join("com.example.pads")
                .join("credentials.json")
                .is_file()
        );
        assert!(!e.can_pair_again(), "one prompt per run");

        // The challenge is the hash of the verifier the redemption proves possession of.
        let calls = host.calls.lock().unwrap().clone();
        let body = |path: &str| calls.iter().find(|c| c.1 == path).unwrap().2.clone();
        let request = body("/api/plugins/pairing");
        let verifier = body("/api/plugins/pairing/r1/redemption")["codeVerifier"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(request["pluginId"], "com.example.pads");
        assert_eq!(request["displayName"], "Pads");
        assert_eq!(request["codeChallengeMethod"], "S256");
        assert_eq!(request["codeChallenge"], code_challenge(&verifier));
        assert!(verifier.len() >= 43, "32 random bytes");
        assert!(request["client"]["processId"].is_number());

        // A second run reads the file and asks nobody.
        let again = enrollment(&host, Some(&dir), None);
        assert_eq!(again.stored().as_deref(), Some("s3cret"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_rejected_or_unavailable_pairing() {
        let rejected = fake_host(|method, path, _| match (method, path) {
            ("GET", DESCRIPTOR) => (200, descriptor(None)),
            ("POST", "/api/plugins/pairing") => (
                201,
                json!({ "requestId": "r1", "expiresAt": "2026-01-01T00:00:00+00:00", "pollIntervalSeconds": 1 }),
            ),
            ("GET", _) => (
                200,
                json!({ "status": "rejected", "expiresAt": "2026-01-01T00:00:00+00:00" }),
            ),
            _ => (404, Value::Null),
        });
        let mut e = enrollment(&rejected, None, None);
        assert!(
            matches!(e.obtain(&CancelToken::default()), Err(CreateError::Fatal(m)) if m.contains("rejected"))
        );
        assert!(
            matches!(e.obtain(&CancelToken::default()), Err(CreateError::Fatal(m)) if m.contains("already tried")),
            "no second prompt"
        );

        // Developer Mode off: wait for it, and make no request meanwhile.
        let off = fake_host(|_, _, _| (200, descriptor(Some(false))));
        let mut e = enrollment(&off, None, None);
        assert!(
            matches!(e.obtain(&CancelToken::default()), Err(CreateError::Retry(m)) if m.contains("Developer Mode"))
        );
        assert_eq!(off.calls.lock().unwrap().len(), 1);
        assert!(!e.paired);

        // A host without pairing.
        let old = fake_host(|_, _, _| (200, json!({ "supportedVersions": [1] })));
        let mut e = enrollment(&old, None, None);
        assert!(
            matches!(e.obtain(&CancelToken::default()), Err(CreateError::Fatal(m)) if m.contains("Developer token"))
        );

        // Refused when the request is made.
        let refused = fake_host(|method, _, _| match method {
            "GET" => (200, descriptor(None)),
            _ => (
                403,
                json!({ "code": "UNAUTHENTICATED", "message": "Authentication failed.",
                        "details": { "reason": "developer_mode_disabled" }, "retryable": false }),
            ),
        });
        let mut e = enrollment(&refused, None, None);
        assert!(matches!(
            e.obtain(&CancelToken::default()),
            Err(CreateError::Retry(_))
        ));
        assert!(!e.paired, "a refused request showed no prompt");
    }

    #[test]
    fn a_developer_token_enrols_without_a_prompt() {
        let host = fake_host(|method, path, _| match (method, path) {
            ("POST", "/api/plugins/registration") => (
                201,
                json!({ "pluginId": "com.example.pads", "pluginSecret": "from-token" }),
            ),
            _ => (404, Value::Null),
        });
        let dir = state_dir("token");
        let mut e = enrollment(&host, Some(&dir), Some("dev-token"));
        assert!(!e.can_pair_again(), "a token never falls back to a prompt");
        assert!(matches!(e.obtain(&CancelToken::default()), Ok(s) if s == "from-token"));
        let calls = host.calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0].2,
            json!({ "pluginId": "com.example.pads", "displayName": "Pads", "$token": "dev-token" })
        );
        assert_eq!(e.stored().as_deref(), Some("from-token"));
        let _ = std::fs::remove_dir_all(&dir);

        let taken = fake_host(|_, _, _| {
            (
                409,
                json!({ "code": "PLUGIN_ALREADY_REGISTERED", "message": "Already registered.", "retryable": false }),
            )
        });
        let mut e = enrollment(&taken, None, Some("dev-token"));
        assert!(
            matches!(e.obtain(&CancelToken::default()), Err(CreateError::Fatal(m)) if m.contains("already has"))
        );
    }

    #[test]
    fn a_credential_of_another_plugin_is_not_used() {
        let host = fake_host(|_, _, _| (404, Value::Null));
        let dir = state_dir("foreign");
        let file = dir.join("com.example.pads").join("credentials.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            r#"{"pluginId":"com.example.other","pluginSecret":"x"}"#,
        )
        .unwrap();
        assert!(enrollment(&host, Some(&dir), None).stored().is_none());
        std::fs::write(&file, "not json").unwrap();
        assert!(enrollment(&host, Some(&dir), None).stored().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
