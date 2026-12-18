use crate::{SseDecoder, SseEvent};
use agent_core::CancellationToken;
use agent_protocol::{ErrorKind, ModelError};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;
use url::{Host, Url};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HttpConfig {
    pub base_url: String,
    pub api_key_env: Option<String>,
    pub allow_insecure_localhost: bool,
    pub timeout_ms: u64,
    pub max_event_bytes: usize,
    pub max_response_bytes: usize,
}
impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            base_url: String::new(),
            api_key_env: None,
            allow_insecure_localhost: false,
            timeout_ms: 120_000,
            max_event_bytes: 1_048_576,
            max_response_bytes: 16_777_216,
        }
    }
}
#[derive(Clone, Debug)]
pub enum Auth {
    Bearer,
    Header(String),
    None,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamControl {
    Continue,
    Done,
}

/// No Debug impl: authentication headers must never enter ordinary traces.
pub struct HttpTransport {
    client: reqwest::Client,
    base_url: Url,
    headers: HeaderMap,
    max_event_bytes: usize,
    max_response_bytes: usize,
}
impl HttpConfig {
    pub fn validate(&self) -> Result<Url, ModelError> {
        let mut base =
            Url::parse(&self.base_url).map_err(|_| invalid("invalid model endpoint URL"))?;
        if base.host().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err(invalid(
                "endpoint must have a host and no credentials, query or fragment",
            ));
        }
        let loopback = match base.host() {
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            Some(Host::Domain(name)) => name == "localhost",
            _ => false,
        };
        if base.scheme() != "https"
            && !(base.scheme() == "http" && self.allow_insecure_localhost && loopback)
        {
            return Err(invalid(
                "HTTPS is required; local HTTP needs explicit loopback opt-in",
            ));
        }
        if self.timeout_ms == 0 || self.max_event_bytes == 0 || self.max_response_bytes == 0 {
            return Err(invalid("HTTP timeout and byte limits must be positive"));
        }
        if let Some(name) = &self.api_key_env {
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                return Err(invalid("invalid credential environment variable name"));
            }
        }
        if !base.path().ends_with('/') {
            base.set_path(&format!("{}/", base.path()));
        }
        Ok(base)
    }
}
impl HttpTransport {
    pub fn new(config: HttpConfig, auth: Auth) -> Result<Self, ModelError> {
        let base_url = config.validate()?;
        let mut headers = HeaderMap::new();
        if !matches!(auth, Auth::None) {
            let variable = config
                .api_key_env
                .as_deref()
                .ok_or_else(|| invalid("credential environment variable is required"))?;
            let secret = std::env::var(variable).map_err(|_| {
                ModelError::new(
                    ErrorKind::Authentication,
                    "credential environment variable is missing",
                )
            })?;
            if secret.trim().is_empty() {
                return Err(ModelError::new(
                    ErrorKind::Authentication,
                    "credential is empty",
                ));
            }
            let (name, value) = match auth {
                Auth::Bearer => (
                    HeaderName::from_static("authorization"),
                    format!("Bearer {secret}"),
                ),
                Auth::Header(name) => (
                    HeaderName::from_bytes(name.as_bytes())
                        .map_err(|_| invalid("invalid auth header"))?,
                    secret,
                ),
                Auth::None => unreachable!(),
            };
            let mut value = HeaderValue::from_str(&value)
                .map_err(|_| invalid("invalid credential header value"))?;
            value.set_sensitive(true);
            headers.insert(name, value);
        }
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_millis(config.timeout_ms))
            .build()
            .map_err(|_| {
                ModelError::new(ErrorKind::Transport, "cannot initialize TLS HTTP client")
            })?;
        Ok(Self {
            client,
            base_url,
            headers,
            max_event_bytes: config.max_event_bytes,
            max_response_bytes: config.max_response_bytes,
        })
    }
    pub async fn stream(
        &self,
        path: &str,
        query: &[(&str, &str)],
        headers: &[(&str, &str)],
        body: &Value,
        cancellation: &CancellationToken,
        on_event: &mut (dyn FnMut(SseEvent) -> Result<StreamControl, ModelError> + Send),
    ) -> Result<(), ModelError> {
        if cancellation.is_cancelled() {
            return Err(ModelError::cancelled());
        }
        if path.is_empty()
            || path.starts_with('/')
            || path
                .split('/')
                .any(|s| s.is_empty() || s == "." || s == "..")
            || path.contains(['?', '#', '%', '\\'])
            || path.contains("://")
        {
            return Err(invalid("invalid relative model endpoint path"));
        }
        let mut endpoint = self
            .base_url
            .join(path)
            .map_err(|_| invalid("invalid model endpoint path"))?;
        if endpoint.origin() != self.base_url.origin() {
            return Err(invalid("endpoint origin cannot change"));
        }
        if !query.is_empty() {
            endpoint
                .query_pairs_mut()
                .extend_pairs(query.iter().copied());
        }
        let mut request = self
            .client
            .post(endpoint)
            .headers(self.headers.clone())
            .header("accept", "text/event-stream")
            .json(body);
        for &(name, value) in headers {
            let name = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| invalid("invalid request header"))?;
            if self.headers.contains_key(&name) || name.as_str() == "host" {
                return Err(invalid("cannot override connection authentication or host"));
            }
            let value = HeaderValue::from_str(value)
                .map_err(|_| invalid("invalid request header value"))?;
            request = request.header(name, value);
        }
        let mut response = tokio::select! {
            biased;
            _ = cancellation.cancelled() => return Err(ModelError::cancelled()),
            result = request.send() => result.map_err(|e| network_error(&e, true))?,
        };
        let status = response.status();
        if !status.is_success() {
            let hint = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let mut data = Vec::new();
            loop {
                let next = tokio::select! {
                    biased;
                    _ = cancellation.cancelled() => return Err(ModelError::cancelled()),
                    result = response.chunk() => result.map_err(|e| network_error(&e, false))?,
                };
                match next {
                    Some(chunk) if data.len().saturating_add(chunk.len()) <= 65_536 => {
                        data.extend_from_slice(&chunk)
                    }
                    _ => break,
                }
            }
            return Err(status_error(status.as_u16(), &data, hint.as_deref()));
        }
        if !response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(|v| {
                v.split(';')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .eq_ignore_ascii_case("text/event-stream")
            })
            .unwrap_or(false)
        {
            return Err(ModelError::new(
                ErrorKind::Protocol,
                "model response is not text/event-stream",
            ));
        }
        let mut decoder = SseDecoder::new(self.max_event_bytes);
        let mut bytes = 0usize;
        loop {
            let chunk = tokio::select! {
                biased;
                _ = cancellation.cancelled() => return Err(ModelError::cancelled()),
                result = response.chunk() => result.map_err(|e| network_error(&e, false))?,
            };
            let Some(chunk) = chunk else {
                break;
            };
            bytes = bytes
                .checked_add(chunk.len())
                .ok_or_else(|| invalid("response size overflow"))?;
            if bytes > self.max_response_bytes {
                return Err(ModelError::new(
                    ErrorKind::Protocol,
                    "model response exceeds configured byte limit",
                ));
            }
            for event in decoder.push(&chunk)? {
                if on_event(event)? == StreamControl::Done {
                    return Ok(());
                }
            }
        }
        decoder.finish()
    }
}
fn invalid(message: &str) -> ModelError {
    ModelError::new(ErrorKind::InvalidRequest, message)
}
fn network_error(error: &reqwest::Error, before_headers: bool) -> ModelError {
    let mut e = ModelError::new(
        if error.is_timeout() {
            ErrorKind::Timeout
        } else {
            ErrorKind::Transport
        },
        if before_headers {
            "model HTTP request failed"
        } else {
            "model stream interrupted; partial response will not execute tools"
        },
    );
    e.retryable = before_headers && error.is_connect() && !error.is_timeout();
    e
}
fn status_error(status: u16, body: &[u8], retry_after: Option<&str>) -> ModelError {
    let value: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let code = value
        .pointer("/error/code")
        .and_then(Value::as_str)
        .or_else(|| value.pointer("/error/type").and_then(Value::as_str))
        .or_else(|| value.pointer("/error/status").and_then(Value::as_str));
    let rate = matches!(
        code,
        Some("rate_limit_exceeded" | "rate_limit_error" | "slow_down")
    );
    let kind = match status {
        401 | 403 => ErrorKind::Authentication,
        429 => ErrorKind::RateLimit,
        _ => ErrorKind::Provider,
    };
    let mut error = ModelError::new(kind, format!("model endpoint returned HTTP {status}"));
    error.retryable = matches!(status, 500 | 502 | 503 | 504 | 529) || (status == 429 && rate);
    if let Some(hint) = retry_after {
        match hint.parse::<u64>() {
            Ok(seconds) if seconds <= 60 => error.retry_after_ms = Some(seconds * 1000),
            _ => error.retryable = false,
        }
    }
    error
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn endpoint_rejects_credentials_queries_remote_http_and_zero_limits() {
        for endpoint in [
            "http://example.com/v1",
            "https://key@example.com/v1",
            "https://example.com/v1?api_key=x",
            "https://example.com/#x",
            "file:///tmp/a",
        ] {
            assert!(HttpConfig {
                base_url: endpoint.into(),
                ..Default::default()
            }
            .validate()
            .is_err());
        }
        let mut local = HttpConfig {
            base_url: "http://127.0.0.1:1234/v1".into(),
            ..Default::default()
        };
        assert!(local.validate().is_err());
        local.allow_insecure_localhost = true;
        assert!(local.validate().is_ok());
        local.base_url = "http://example.com/".into();
        assert!(local.validate().is_err());
    }
    #[test]
    fn quota_and_bad_retry_hint_are_terminal_and_error_body_is_not_exposed() {
        let secret = br#"{"error":{"code":"insufficient_quota","message":"secret-value"}}"#;
        let e = status_error(429, secret, None);
        assert!(!e.retryable);
        assert!(!e.message.contains("secret"));
        assert!(!status_error(503, b"", Some("300")).retryable);
        assert!(status_error(503, b"", Some("2")).retryable);
        assert_eq!(status_error(503, b"", Some("2")).retry_after_ms, Some(2000));
    }
}
