use crate::{
    config::{endpoint, McpLimits, McpServerConfig, McpTransportConfig, PROTOCOL_VERSION},
    wire::{self, Message},
    McpError, McpErrorKind,
};
use agent_provider_http::SseDecoder;
use reqwest::{
    header::{HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE},
    Client, Response,
};
use serde_json::{json, Value};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

#[derive(Clone)]
pub(crate) struct HttpTransport {
    client: Client,
    endpoint: url::Url,
    authorization: Option<HeaderValue>,
    session: Option<HeaderValue>,
}
impl HttpTransport {
    pub(crate) fn configuration_digest(&self, config: &McpServerConfig) -> String {
        config.resolved_digest(
            None,
            self.authorization
                .as_ref()
                .map_or(&[], HeaderValue::as_bytes),
        )
    }
    pub(crate) fn new(config: &McpTransportConfig) -> Result<Self, McpError> {
        let McpTransportConfig::Http {
            url,
            bearer_token_env,
            allow_insecure_loopback,
        } = config
        else {
            return Err(McpError::new(
                McpErrorKind::Configuration,
                "MCP HTTP transport configuration required",
                false,
            ));
        };
        let endpoint = endpoint(url, *allow_insecure_loopback)?;
        let authorization = bearer_token_env
            .as_ref()
            .map(|name| {
                let token = std::env::var(name).map_err(|_| {
                    McpError::new(
                        McpErrorKind::Configuration,
                        "configured MCP credential is absent or not UTF-8",
                        false,
                    )
                })?;
                if token.is_empty() {
                    return Err(McpError::new(
                        McpErrorKind::Configuration,
                        "configured MCP credential is empty",
                        false,
                    ));
                }
                let mut value =
                    HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| {
                        McpError::new(
                            McpErrorKind::Configuration,
                            "configured MCP credential is not a valid header value",
                            false,
                        )
                    })?;
                value.set_sensitive(true);
                Ok(value)
            })
            .transpose()?;
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| {
                McpError::new(
                    McpErrorKind::Configuration,
                    "cannot construct MCP HTTP client",
                    false,
                )
            })?;
        Ok(Self {
            client,
            endpoint,
            authorization,
            session: None,
        })
    }
    fn post(&self, body: &Value) -> reqwest::RequestBuilder {
        let mut request = self
            .client
            .post(self.endpoint.clone())
            .header(ACCEPT, "application/json, text/event-stream")
            .header("MCP-Protocol-Version", PROTOCOL_VERSION)
            .json(body);
        if let Some(auth) = &self.authorization {
            request = request.header(AUTHORIZATION, auth.clone());
        }
        if let Some(session) = &self.session {
            request = request.header("Mcp-Session-Id", session.clone());
        }
        request
    }
    pub(crate) async fn request(
        &mut self,
        body: &Value,
        id: &str,
        limits: &McpLimits,
        epoch: &AtomicU64,
    ) -> Result<Value, McpError> {
        let response = self
            .post(body)
            .send()
            .await
            .map_err(|_| transport("MCP HTTP request failed"))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND && self.session.is_some() {
            return Err(McpError::new(
                McpErrorKind::SessionLost,
                "MCP session expired; reconnect explicitly without replaying the tool call",
                true,
            ));
        }
        if !response.status().is_success() {
            return Err(transport("MCP HTTP server rejected the request"));
        }
        if let Some(session) = response.headers().get("Mcp-Session-Id") {
            let raw = session.as_bytes();
            if raw.is_empty() || raw.len() > 1024 || !raw.iter().all(|b| (0x21..=0x7e).contains(b))
            {
                return Err(wire::protocol("MCP server returned an invalid session ID"));
            }
            if body.get("method").and_then(Value::as_str) == Some("initialize") {
                let mut session = session.clone();
                session.set_sensitive(true);
                self.session = Some(session);
            } else if self.session.as_ref() != Some(session) {
                return Err(wire::protocol("MCP session changed outside initialization"));
            }
        }
        let content_type = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .map(str::trim)
            .unwrap_or("")
            .to_ascii_lowercase();
        match content_type.as_str() {
            "application/json" => {
                let bytes = bounded_body(response, limits.max_message_bytes).await?;
                match wire::message(&bytes, id)? {
                    Message::Result(result) => Ok(result),
                    Message::Remote(code) => Err(remote(code)),
                    _ => Err(wire::protocol(
                        "MCP JSON HTTP response did not contain the expected result",
                    )),
                }
            }
            "text/event-stream" => self.sse(response, id, limits, epoch).await,
            _ => Err(wire::protocol(
                "MCP HTTP response has an unsupported content type",
            )),
        }
    }
    async fn sse(
        &self,
        mut response: Response,
        id: &str,
        limits: &McpLimits,
        epoch: &AtomicU64,
    ) -> Result<Value, McpError> {
        let mut decoder = SseDecoder::new(limits.max_message_bytes);
        let mut bytes = 0usize;
        let mut messages = 0usize;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| transport("MCP SSE disconnected"))?
        {
            bytes = bytes
                .checked_add(chunk.len())
                .ok_or_else(|| wire::protocol("MCP response size overflow"))?;
            if bytes > limits.max_response_bytes {
                return Err(wire::protocol("MCP response exceeds its byte limit"));
            }
            for event in decoder
                .push(&chunk)
                .map_err(|_| wire::protocol("MCP SSE framing is invalid or exceeds its limit"))?
            {
                // 2025-11-25 permits an empty data priming event with a cursor.
                if event.data.is_empty() {
                    continue;
                }
                match wire::message(event.data.as_bytes(), id)? {
                    Message::Result(result) => return Ok(result),
                    Message::Remote(code) => return Err(remote(code)),
                    Message::Notification(method) => {
                        check_notification(&method, epoch);
                        messages += 1;
                    }
                    Message::Request { id, method } => {
                        messages += 1;
                        let reply = server_reply(id, &method);
                        self.notify(&reply).await?;
                    }
                }
                if messages > limits.max_notifications {
                    return Err(wire::protocol(
                        "MCP response contains too many server messages",
                    ));
                }
            }
        }
        decoder
            .finish()
            .map_err(|_| wire::protocol("MCP SSE ended in a partial frame"))?;
        Err(transport(
            "MCP SSE ended without a correlated response; result is unknown",
        ))
    }
    pub(crate) async fn notify(&self, body: &Value) -> Result<(), McpError> {
        let response = self
            .post(body)
            .send()
            .await
            .map_err(|_| transport("MCP notification failed"))?;
        if response.status() != reqwest::StatusCode::ACCEPTED {
            return Err(wire::protocol("MCP notification was not accepted"));
        }
        let bytes = bounded_body(response, 1).await?;
        if !bytes.is_empty() {
            return Err(wire::protocol(
                "MCP notification response must have no body",
            ));
        }
        Ok(())
    }
    pub(crate) async fn cancel(&self, id: &str) {
        let body = json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":id,"reason":"client cancelled or timed out"}});
        let _ = tokio::time::timeout(Duration::from_millis(250), self.notify(&body)).await;
    }
    pub(crate) async fn close(&self) -> Result<(), McpError> {
        if self.session.is_none() {
            return Ok(());
        }
        let mut request = self
            .client
            .delete(self.endpoint.clone())
            .header("MCP-Protocol-Version", PROTOCOL_VERSION);
        if let Some(auth) = &self.authorization {
            request = request.header(AUTHORIZATION, auth.clone());
        }
        if let Some(session) = &self.session {
            request = request.header("Mcp-Session-Id", session.clone());
        }
        let response = request
            .send()
            .await
            .map_err(|_| transport("MCP session termination failed"))?;
        if response.status().is_success()
            || response.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED
            || response.status() == reqwest::StatusCode::NOT_FOUND
        {
            Ok(())
        } else {
            Err(transport("MCP server rejected session termination"))
        }
    }
}
async fn bounded_body(mut response: Response, max: usize) -> Result<Vec<u8>, McpError> {
    if response
        .content_length()
        .is_some_and(|len| len > max as u64)
    {
        return Err(wire::protocol("MCP response exceeds its byte limit"));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| transport("MCP HTTP response was interrupted"))?
    {
        if chunk.len() > max.saturating_sub(bytes.len()) {
            return Err(wire::protocol("MCP response exceeds its byte limit"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
pub(crate) fn server_reply(id: Value, method: &str) -> Value {
    if method == "ping" {
        json!({"jsonrpc":"2.0","id":id,"result":{}})
    } else {
        json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Client capability is not supported"}})
    }
}
pub(crate) fn check_notification(method: &str, epoch: &AtomicU64) {
    if method == "notifications/tools/list_changed" {
        epoch.fetch_add(1, Ordering::AcqRel);
    }
}
pub(crate) fn remote(code: i64) -> McpError {
    let mut error = McpError::new(
        McpErrorKind::Remote,
        "MCP server returned a JSON-RPC error",
        true,
    );
    error.remote_code = Some(code);
    error
}
fn transport(message: &str) -> McpError {
    McpError::new(McpErrorKind::Transport, message, true)
}
