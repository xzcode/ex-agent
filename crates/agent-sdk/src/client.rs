use crate::*;
use reqwest::{
    header::{HeaderValue, AUTHORIZATION},
    Method,
};
use serde::{de::DeserializeOwned, Serialize};
use std::time::Duration;
use url::Url;

/// Versioned API client. This does not parse terminal output or retry mutations.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: Url,
    authorization: HeaderValue,
    max_response_bytes: usize,
}
impl Client {
    pub fn new(
        endpoint: &str,
        bearer_token: &str,
        allow_insecure_loopback: bool,
    ) -> Result<Self, ApiError> {
        let base =
            Url::parse(endpoint).map_err(|_| ApiError::invalid("invalid service endpoint"))?;
        if !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
            || base.path() != "/"
        {
            return Err(ApiError::invalid(
                "service endpoint must be an origin without credentials/query/fragment",
            ));
        }
        let loopback = matches!(
            base.host_str(),
            Some("127.0.0.1" | "[::1]" | "::1" | "localhost")
        );
        if base.scheme() != "https"
            && !(base.scheme() == "http" && loopback && allow_insecure_loopback)
        {
            return Err(ApiError::invalid(
                "HTTPS is required except explicitly enabled loopback HTTP",
            ));
        }
        validate_token(bearer_token)?;
        let mut authorization = HeaderValue::from_str(&format!("Bearer {bearer_token}"))
            .map_err(|_| ApiError::invalid("invalid bearer token"))?;
        authorization.set_sensitive(true);
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| ApiError::internal())?;
        Ok(Self {
            http,
            base,
            authorization,
            max_response_bytes: 8_388_608,
        })
    }
    async fn request<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<T, ApiError> {
        let url = self
            .base
            .join(path)
            .map_err(|_| ApiError::invalid("invalid API path"))?;
        let mut request = self
            .http
            .request(method, url)
            .header(AUTHORIZATION, self.authorization.clone());
        if let Some(body) = body {
            request = request.json(&body);
        }
        let mut response=request.send().await.map_err(|_|ApiError::new(503,"transport_unknown","service request interrupted; query by session/request_id before any further action"))?;
        let status = response.status();
        if response
            .content_length()
            .is_some_and(|n| n > self.max_response_bytes as u64)
        {
            return Err(ApiError::new(
                502,
                "response_limit",
                "service response exceeded byte limit",
            ));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| {
            ApiError::new(
                503,
                "transport_unknown",
                "service response interrupted; query durable state",
            )
        })? {
            if bytes.len().saturating_add(chunk.len()) > self.max_response_bytes {
                return Err(ApiError::new(
                    502,
                    "response_limit",
                    "service response exceeded byte limit",
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            let mut error: ApiError = serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                ApiError::new(
                    status.as_u16(),
                    "service_error",
                    "service rejected the request",
                )
            });
            error.status = status.as_u16();
            return Err(error);
        }
        serde_json::from_slice(&bytes).map_err(|_| {
            ApiError::new(
                502,
                "invalid_response",
                "service response does not match API v1",
            )
        })
    }
    pub async fn health(&self) -> Result<serde_json::Value, ApiError> {
        self.request(Method::GET, "v1/health", None).await
    }
    pub async fn catalog(&self) -> Result<HostCatalog, ApiError> {
        self.request(Method::GET, "v1/catalog", None).await
    }
    pub async fn sessions(&self, after: &str, limit: usize) -> Result<SessionPage, ApiError> {
        if !after.is_empty() {
            check(after)?;
        }
        if limit == 0 || limit > 100 {
            return Err(ApiError::invalid("session limit must be 1..100"));
        }
        self.request(
            Method::GET,
            &format!("v1/sessions?after={after}&limit={limit}"),
            None,
        )
        .await
    }
    pub async fn session_capabilities(&self, id: &str) -> Result<SessionCapabilities, ApiError> {
        check(id)?;
        self.request(Method::GET, &format!("v1/sessions/{id}/capabilities"), None)
            .await
    }
    pub async fn session_metadata(&self, id: &str) -> Result<SessionMetadata, ApiError> {
        check(id)?;
        self.request(Method::GET, &format!("v1/sessions/{id}/metadata"), None)
            .await
    }
    pub async fn update_session_metadata(
        &self,
        id: &str,
        update: &UpdateSessionMetadata,
    ) -> Result<SessionMetadata, ApiError> {
        check(id)?;
        self.request(
            Method::POST,
            &format!("v1/sessions/{id}/metadata"),
            Some(encode(update)?),
        )
        .await
    }
    pub async fn request_receipt(
        &self,
        id: &str,
        request_id: &str,
    ) -> Result<RequestRecord, ApiError> {
        check(id)?;
        check(request_id)?;
        self.request(
            Method::GET,
            &format!("v1/sessions/{id}/requests/{request_id}"),
            None,
        )
        .await
    }
    pub async fn create_session(&self, request: &CreateSession) -> Result<SessionView, ApiError> {
        self.request(Method::POST, "v1/sessions", Some(encode(request)?))
            .await
    }
    pub async fn session(&self, id: &str) -> Result<SessionView, ApiError> {
        check(id)?;
        self.request(Method::GET, &format!("v1/sessions/{id}"), None)
            .await
    }
    pub async fn start_run(&self, id: &str, request: &StartRun) -> Result<RunReceipt, ApiError> {
        check(id)?;
        self.request(
            Method::POST,
            &format!("v1/sessions/{id}/runs"),
            Some(encode(request)?),
        )
        .await
    }
    pub async fn events(&self, id: &str, after: u64, limit: usize) -> Result<EventPage, ApiError> {
        check(id)?;
        self.request(
            Method::GET,
            &format!("v1/sessions/{id}/events?after={after}&limit={limit}"),
            None,
        )
        .await
    }
    pub async fn approve(
        &self,
        id: &str,
        request: &ApprovalRequest,
    ) -> Result<SessionView, ApiError> {
        self.action(id, "approve", request).await
    }
    pub async fn deny(&self, id: &str, request: &ApprovalRequest) -> Result<SessionView, ApiError> {
        self.action(id, "deny", request).await
    }
    pub async fn cancel(&self, id: &str, request: &RunRequest) -> Result<SessionView, ApiError> {
        self.action(id, "cancel", request).await
    }
    pub async fn resume(&self, id: &str, request: &RunRequest) -> Result<SessionView, ApiError> {
        self.action(id, "resume", request).await
    }
    async fn action(
        &self,
        id: &str,
        action: &str,
        request: &impl Serialize,
    ) -> Result<SessionView, ApiError> {
        check(id)?;
        self.request(
            Method::POST,
            &format!("v1/sessions/{id}/{action}"),
            Some(encode(request)?),
        )
        .await
    }
}
fn check(id: &str) -> Result<(), ApiError> {
    if crate::types::valid_id(id) {
        Ok(())
    } else {
        Err(ApiError::invalid("invalid session id"))
    }
}
fn encode(value: &impl Serialize) -> Result<serde_json::Value, ApiError> {
    serde_json::to_value(value).map_err(|_| ApiError::internal())
}
pub fn validate_token(token: &str) -> Result<(), ApiError> {
    if token.len() < 32 || token.len() > 4096 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(ApiError::invalid(
            "bearer token requires 32..4096 printable non-space ASCII bytes",
        ));
    }
    Ok(())
}

/// A resumable event subscription backed by the durable HTTP cursor, with no
/// unbounded channel. Transport errors are surfaced; reconnect using `cursor()`.
pub struct EventFeed {
    client: Client,
    session_id: String,
    cursor: u64,
    queued: std::collections::VecDeque<RuntimeEvent>,
}
impl Client {
    pub fn subscribe(&self, session_id: &str, after_sequence: u64) -> Result<EventFeed, ApiError> {
        check(session_id)?;
        Ok(EventFeed {
            client: self.clone(),
            session_id: session_id.into(),
            cursor: after_sequence,
            queued: std::collections::VecDeque::new(),
        })
    }
}
impl EventFeed {
    pub fn cursor(&self) -> u64 {
        self.cursor
    }
    pub async fn recv(
        &mut self,
        cancellation: &CancellationToken,
    ) -> Result<Option<RuntimeEvent>, ApiError> {
        loop {
            if cancellation.is_cancelled() {
                return Ok(None);
            }
            if let Some(event) = self.queued.pop_front() {
                if event.session_id != self.session_id
                    || self.cursor.checked_add(1) != Some(event.sequence)
                {
                    return Err(ApiError::new(
                        502,
                        "event_gap",
                        "durable event sequence or session identity differs",
                    ));
                }
                self.cursor = event.sequence;
                return Ok(Some(event));
            }
            let page = tokio::select! {
                _=cancellation.cancelled()=>return Ok(None),
                page=self.client.events(&self.session_id,self.cursor,100)=>page?,
            };
            if page.events.is_empty() {
                tokio::select! {_=cancellation.cancelled()=>return Ok(None),_=tokio::time::sleep(Duration::from_millis(100))=>{}}
            } else {
                if page.events.last().map(|e| e.sequence) != Some(page.next_cursor) {
                    return Err(ApiError::new(
                        502,
                        "event_gap",
                        "event cursor does not match its page",
                    ));
                }
                self.queued.extend(page.events);
            }
        }
    }
}
