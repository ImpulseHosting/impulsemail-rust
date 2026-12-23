pub mod webhooks;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue, ACCEPT, AUTHORIZATION, USER_AGENT};
use reqwest::{Method, redirect::Policy};
use serde_json::{json, Value};
use std::fmt;
use std::time::Duration;
use url::Url;

pub const VERSION: &str = "0.3.0";
pub const DEFAULT_BASE_URL: &str = "https://api.impulsemail.io";

#[derive(Debug)]
pub struct ImpulseMailError {
    pub status: u16,
    pub code: String,
    pub detail: String,
    pub retry_after: Option<u64>,
}

impl fmt::Display for ImpulseMailError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ImpulseMail API error ({} {}): {}", self.status, self.code, self.detail)
    }
}

impl std::error::Error for ImpulseMailError {}

pub type Result<T> = std::result::Result<T, ImpulseMailError>;

#[derive(Clone)]
pub struct ImpulseMail {
    api_key: String,
    base_url: String,
    http: reqwest::Client,
}

impl ImpulseMail {
    pub fn new(api_key: impl Into<String>) -> Result<Self> {
        Self::with_options(api_key, DEFAULT_BASE_URL, Duration::from_secs(30), false)
    }

    pub fn from_env() -> Result<Self> {
        let key = std::env::var("IMPULSEMAIL_API_KEY").unwrap_or_default();
        let base = std::env::var("IMPULSEMAIL_BASE_URL").unwrap_or_else(|_| DEFAULT_BASE_URL.to_string());
        Self::with_options(key, base, Duration::from_secs(30), false)
    }

    pub fn with_options(
        api_key: impl Into<String>,
        base_url: impl AsRef<str>,
        timeout: Duration,
        allow_insecure_http: bool,
    ) -> Result<Self> {
        let key = api_key.into().trim().to_string();
        if key.is_empty() {
            return Err(ImpulseMailError {
                status: 0,
                code: "invalid_config".into(),
                detail: "API key is required".into(),
                retry_after: None,
            });
        }
        let parsed = Url::parse(base_url.as_ref().trim()).map_err(|e| ImpulseMailError {
            status: 0,
            code: "invalid_config".into(),
            detail: format!("Invalid base_url: {e}"),
            retry_after: None,
        })?;
        let host = parsed.host_str().unwrap_or("");
        if host.is_empty() {
            return Err(ImpulseMailError {
                status: 0,
                code: "invalid_config".into(),
                detail: "base_url must include a host".into(),
                retry_after: None,
            });
        }
        if parsed.scheme() == "http" && !allow_insecure_http && !matches!(host, "localhost" | "127.0.0.1" | "::1") {
            return Err(ImpulseMailError {
                status: 0,
                code: "invalid_config".into(),
                detail: "base_url must use https://".into(),
                retry_after: None,
            });
        }
        let clean_path = parsed.path().trim_end_matches('/');
        let clean_path = clean_path.strip_suffix("/v1").unwrap_or(clean_path);
        let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
        let normalized = format!("{}://{}{}{}", parsed.scheme(), host, port, clean_path);

        let http = reqwest::Client::builder()
            .timeout(timeout)
            .redirect(Policy::none())
            .build()
            .map_err(|e| ImpulseMailError {
                status: 0,
                code: "client_init".into(),
                detail: e.to_string(),
                retry_after: None,
            })?;

        Ok(Self {
            api_key: key,
            base_url: normalized,
            http,
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn safe_segment(value: &str, label: &str) -> Result<String> {
        let s = value.trim();
        if s.is_empty()
            || s.len() > 254
            || s.contains("..")
            || s.contains('/')
            || s.contains('\\')
            || s.bytes().any(|b| b < 0x20 || b == 0x7f)
        {
            return Err(ImpulseMailError {
                status: 0,
                code: "invalid_argument".into(),
                detail: format!("Invalid {label}"),
                retry_after: None,
            });
        }
        Ok(url::form_urlencoded::byte_serialize(s.as_bytes()).collect())
    }

    fn safe_domain(domain: &str) -> Result<String> {
        let d = domain.trim().to_ascii_lowercase();
        let d = d.trim_end_matches('.');
        if d.is_empty() || !d.contains('.') || d.contains("..") || d.contains('/') || d.contains('\\') {
            return Err(ImpulseMailError {
                status: 0,
                code: "invalid_argument".into(),
                detail: "Invalid domain".into(),
                retry_after: None,
            });
        }
        Ok(d.to_string())
    }

    pub async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        extra_headers: &[(&str, &str)],
    ) -> Result<Value> {
        let mut headers = HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {}", self.api_key)).map_err(|e| ImpulseMailError {
                status: 0,
                code: "invalid_header".into(),
                detail: e.to_string(),
                retry_after: None,
            })?,
        );
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        headers.insert(
            USER_AGENT,
            HeaderValue::from_str(&format!("impulsemail-rust/{VERSION}")).unwrap(),
        );
        for (k, v) in extra_headers {
            let name = HeaderName::from_bytes(k.as_bytes()).map_err(|e| ImpulseMailError {
                status: 0,
                code: "invalid_header".into(),
                detail: e.to_string(),
                retry_after: None,
            })?;
            let val = HeaderValue::from_str(v).map_err(|e| ImpulseMailError {
                status: 0,
                code: "invalid_header".into(),
                detail: e.to_string(),
                retry_after: None,
            })?;
            headers.insert(name, val);
        }

        let mut req = self.http.request(method, format!("{}{}", self.base_url, path)).headers(headers);
        if let Some(b) = body {
            req = req.json(&b);
        }

        let resp = req.send().await.map_err(|e| ImpulseMailError {
            status: 0,
            code: if e.is_timeout() { "timeout" } else { "network_error" }.into(),
            detail: e.to_string(),
            retry_after: None,
        })?;

        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok());
        let raw = resp.text().await.unwrap_or_default();

        if (300..400).contains(&status) {
            return Err(ImpulseMailError {
                status,
                code: "redirect_not_allowed".into(),
                detail: "HTTP redirects are not allowed".into(),
                retry_after,
            });
        }

        let parsed: Option<Value> = if raw.trim().is_empty() {
            None
        } else {
            serde_json::from_str(&raw).ok()
        };

        if !(200..300).contains(&status) {
            let code = parsed
                .as_ref()
                .and_then(|v| v.get("error"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| format!("http_{status}"));
            let detail = parsed
                .as_ref()
                .and_then(|v| v.get("detail").or_else(|| v.get("message")))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or(raw);
            return Err(ImpulseMailError {
                status,
                code,
                detail,
                retry_after,
            });
        }

        match parsed {
            Some(v) => Ok(v),
            None if raw.trim().is_empty() => Ok(json!({})),
            None => Err(ImpulseMailError {
                status,
                code: "invalid_json".into(),
                detail: "Invalid JSON response from ImpulseMail API".into(),
                retry_after: None,
            }),
        }
    }

    // Core Sending & Messages
    pub async fn send_email(&self, payload: Value, idempotency_key: Option<&str>) -> Result<Value> {
        let mut hdrs = Vec::new();
        if let Some(k) = idempotency_key.filter(|s| !s.trim().is_empty()) {
            hdrs.push(("Idempotency-Key", k));
        }
        self.request(Method::POST, "/v1/send", Some(payload), &hdrs).await
    }

    pub async fn send_batch(&self, messages: Value, idempotency_key: Option<&str>) -> Result<Value> {
        let mut hdrs = Vec::new();
        if let Some(k) = idempotency_key.filter(|s| !s.trim().is_empty()) {
            hdrs.push(("Idempotency-Key", k));
        }
        self.request(Method::POST, "/v1/send/batch", Some(json!({ "messages": messages })), &hdrs).await
    }

    pub async fn get_message(&self, uid: &str) -> Result<Value> {
        self.request(Method::GET, &format!("/v1/messages/{}", Self::safe_segment(uid, "message_uid")?), None, &[]).await
    }

    pub async fn resend_message(&self, uid: &str) -> Result<Value> {
        self.request(Method::POST, &format!("/v1/messages/{}/resend", Self::safe_segment(uid, "message_uid")?), None, &[]).await
    }

    pub async fn list_scheduled(&self) -> Result<Value> {
        self.request(Method::GET, "/v1/scheduled", None, &[]).await
    }

    pub async fn cancel_scheduled(&self, uid: &str) -> Result<Value> {
        self.request(Method::DELETE, &format!("/v1/messages/{}/schedule", Self::safe_segment(uid, "message_uid")?), None, &[]).await
    }

    // Domains, BIMI & Shield / MTA-STS
    pub async fn list_domains(&self) -> Result<Value> { self.request(Method::GET, "/v1/domains", None, &[]).await }
    pub async fn get_domain(&self, domain: &str) -> Result<Value> { self.request(Method::GET, &format!("/v1/domains/{}", Self::safe_domain(domain)?), None, &[]).await }
    pub async fn create_domain(&self, domain: &str, list_unsub_mode: &str) -> Result<Value> {
        self.request(Method::POST, "/v1/domains", Some(json!({ "domain": Self::safe_domain(domain)?, "list_unsub_mode": list_unsub_mode })), &[]).await
    }
    pub async fn verify_domain(&self, domain: &str) -> Result<Value> { self.request(Method::POST, &format!("/v1/domains/{}/verify", Self::safe_domain(domain)?), None, &[]).await }
    pub async fn audit_domain(&self, domain: &str) -> Result<Value> { self.request(Method::GET, &format!("/v1/domains/{}/audit", Self::safe_domain(domain)?), None, &[]).await }
    pub async fn shield_summary(&self) -> Result<Value> { self.request(Method::GET, "/v1/shield/summary", None, &[]).await }
    pub async fn get_mtasts(&self, domain: &str) -> Result<Value> { self.request(Method::GET, &format!("/v1/domains/{}/mtasts", Self::safe_domain(domain)?), None, &[]).await }
    pub async fn save_mtasts(&self, domain: &str, policy: Value) -> Result<Value> { self.request(Method::PUT, &format!("/v1/domains/{}/mtasts", Self::safe_domain(domain)?), Some(policy), &[]).await }
    pub async fn tlsrpt_reports(&self) -> Result<Value> { self.request(Method::GET, "/v1/tlsrpt/reports", None, &[]).await }

    // Advisor, Validation, Placement, Templates, Webhooks, Events, Suppressions, Health
    pub async fn deliverability_advisor(&self) -> Result<Value> { self.request(Method::GET, "/v1/deliverability/advisor", None, &[]).await }
    pub async fn validate_email(&self, email: &str) -> Result<Value> { self.request(Method::POST, "/v1/validate", Some(json!({ "email": email })), &[]).await }
    pub async fn run_placement_test(&self, payload: Value) -> Result<Value> { self.request(Method::POST, "/v1/tests/placement", Some(payload), &[]).await }
    pub async fn list_templates(&self) -> Result<Value> { self.request(Method::GET, "/v1/templates", None, &[]).await }
    pub async fn save_template(&self, payload: Value) -> Result<Value> { self.request(Method::POST, "/v1/templates", Some(payload), &[]).await }
    pub async fn list_webhooks(&self) -> Result<Value> { self.request(Method::GET, "/v1/webhooks", None, &[]).await }
    pub async fn list_events(&self) -> Result<Value> { self.request(Method::GET, "/v1/events", None, &[]).await }
    pub async fn list_suppressions(&self) -> Result<Value> { self.request(Method::GET, "/v1/suppressions", None, &[]).await }
    pub async fn health(&self) -> Result<Value> { self.request(Method::GET, "/healthz", None, &[]).await }
}
