//! RFC 8620 JMAP session discovery and `Identity/get` sending-alias importer
//! (primarily for Fastmail accounts and RFC 8620 compliant JMAP servers).

use std::collections::HashMap;
use std::time::Duration;

use poolb_core::{AccountAlias, AccountId, PoolbError, PoolbResult, new_id};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::tls::{SsrfPolicy, build_ssrf_pinned_client};

/// Default Fastmail JMAP session endpoint.
pub const FASTMAIL_JMAP_SESSION_URL: &str = "https://api.fastmail.com/jmap/session";

const CAP_CORE: &str = "urn:ietf:params:jmap:core";
const CAP_SUBMISSION: &str = "urn:ietf:params:jmap:submission";

/// Parsed JMAP Session object (RFC 8620 Section 2).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JmapSession {
    pub api_url: String,
    #[serde(default)]
    pub primary_accounts: HashMap<String, String>,
    #[serde(default)]
    pub capabilities: HashMap<String, Value>,
    #[serde(default)]
    pub username: Option<String>,
}

/// Single JMAP `Identity` record returned by `Identity/get` (RFC 8621 Section 6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JmapIdentity {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub may_delete: bool,
}

/// Client for RFC 8620 JMAP session lookup and `Identity/get` alias discovery.
#[derive(Debug, Clone)]
pub struct JmapIdentityClient {
    session_url: String,
    ssrf_policy: SsrfPolicy,
}

impl Default for JmapIdentityClient {
    fn default() -> Self {
        Self::fastmail()
    }
}

impl JmapIdentityClient {
    /// Creates a client targeting Fastmail's production JMAP session URL with strict SSRF checks.
    #[must_use]
    pub fn fastmail() -> Self {
        Self {
            session_url: FASTMAIL_JMAP_SESSION_URL.to_string(),
            ssrf_policy: SsrfPolicy::Strict,
        }
    }

    /// Creates a client targeting a custom RFC 8620 JMAP session URL.
    #[must_use]
    pub fn with_session_url(session_url: impl Into<String>, ssrf_policy: SsrfPolicy) -> Self {
        Self {
            session_url: session_url.into(),
            ssrf_policy,
        }
    }

    /// Fetches the JMAP session document using Bearer authentication over SSRF-pinned HTTPS.
    pub async fn fetch_session(&self, api_token: &SecretString) -> PoolbResult<JmapSession> {
        let (url, client) = build_ssrf_pinned_client(
            &self.session_url,
            true,
            Duration::from_secs(20),
            self.ssrf_policy,
        )
        .await?;

        let resp = client
            .get(url)
            .bearer_auth(api_token.expose_secret())
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| PoolbError::Network(format!("JMAP session fetch failed: {e}")))?;

        let status = resp.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(PoolbError::Unauthorized(
                "JMAP API token was rejected by server".to_string(),
            ));
        }
        if !status.is_success() {
            return Err(PoolbError::Protocol(format!(
                "JMAP session endpoint returned HTTP {}",
                status.as_u16()
            )));
        }

        resp.json::<JmapSession>()
            .await
            .map_err(|e| PoolbError::Protocol(format!("invalid JMAP session JSON: {e}")))
    }

    /// Discovers all sending identities via JMAP `Identity/get` and maps them into `AccountAlias`.
    pub async fn discover_aliases(
        &self,
        account_id: &AccountId,
        primary_email: &str,
        api_token: &SecretString,
    ) -> PoolbResult<Vec<AccountAlias>> {
        let session = self.fetch_session(api_token).await?;

        if !session.capabilities.contains_key(CAP_CORE)
            || !session.capabilities.contains_key(CAP_SUBMISSION)
        {
            return Err(PoolbError::Protocol(
                "JMAP server does not advertise required core/submission capabilities".to_string(),
            ));
        }

        let jmap_account_id = session
            .primary_accounts
            .get(CAP_SUBMISSION)
            .or_else(|| session.primary_accounts.get(CAP_CORE))
            .ok_or_else(|| {
                PoolbError::Protocol("JMAP session missing primary submission account".to_string())
            })?;

        // Re-validate session.api_url via SSRF guard before transmitting the Bearer token!
        let (api_url, client) = build_ssrf_pinned_client(
            &session.api_url,
            true,
            Duration::from_secs(20),
            self.ssrf_policy,
        )
        .await?;

        let payload = json!({
            "using": [CAP_CORE, CAP_SUBMISSION],
            "methodCalls": [
                ["Identity/get", { "accountId": jmap_account_id, "ids": null }, "i0"]
            ]
        });

        let resp = client
            .post(api_url)
            .bearer_auth(api_token.expose_secret())
            .json(&payload)
            .send()
            .await
            .map_err(|e| PoolbError::Network(format!("JMAP Identity/get failed: {e}")))?;

        let status = resp.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(PoolbError::Unauthorized(
                "JMAP Identity/get rejected token".to_string(),
            ));
        }
        if !status.is_success() {
            return Err(PoolbError::Protocol(format!(
                "JMAP Identity/get returned HTTP {}",
                status.as_u16()
            )));
        }

        let body: Value = resp
            .json()
            .await
            .map_err(|e| PoolbError::Protocol(format!("invalid JMAP response JSON: {e}")))?;

        let identities = parse_identity_get_response(&body)?;
        let normalized_primary = primary_email.trim().to_ascii_lowercase();

        let aliases = identities
            .into_iter()
            .filter(|id| !id.email.trim().is_empty())
            .filter(|id| id.email.trim().to_ascii_lowercase() != normalized_primary)
            .map(|id| {
                let email = id.email.trim().to_string();
                let is_wildcard = email.starts_with("*@");
                AccountAlias {
                    id: new_id(),
                    account_id: account_id.clone(),
                    email,
                    display_name: id.name.trim().to_string(),
                    custom_smtp_host: None,
                    custom_smtp_port: None,
                    custom_smtp_tls: None,
                    custom_smtp_username: None,
                    has_custom_smtp_password: false,
                    signature_id: None,
                    is_wildcard_domain: is_wildcard,
                    from_fastmail_jmap: true,
                }
            })
            .collect();

        Ok(aliases)
    }
}

fn parse_identity_get_response(body: &Value) -> PoolbResult<Vec<JmapIdentity>> {
    let calls = body
        .get("methodResponses")
        .and_then(Value::as_array)
        .ok_or_else(|| PoolbError::Protocol("JMAP response missing methodResponses".to_string()))?;

    for call in calls {
        let Some(arr) = call.as_array() else {
            continue;
        };
        if arr.len() < 2 {
            continue;
        }
        match arr[0].as_str() {
            Some("Identity/get") => {
                let list = arr[1].get("list").cloned().unwrap_or(Value::Array(vec![]));
                let parsed: Vec<JmapIdentity> = serde_json::from_value(list).map_err(|e| {
                    PoolbError::Protocol(format!("failed to decode JMAP Identity list: {e}"))
                })?;
                return Ok(parsed);
            }
            Some("error") => {
                let err_type = arr[1]
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                return Err(PoolbError::Protocol(format!(
                    "JMAP Identity/get method error: {err_type}"
                )));
            }
            _ => {}
        }
    }

    Err(PoolbError::Protocol(
        "JMAP response did not contain an Identity/get result".to_string(),
    ))
}
