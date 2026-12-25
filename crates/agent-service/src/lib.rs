//! Bounded HTTP/1.1 JSON facade over the public SDK. No Agent Loop lives here.
mod browser;
use agent_core::CancellationToken;
use agent_sdk::{ApiError, Engine, API_VERSION};
pub use browser::{BrowserOptions, BrowserState};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    task::JoinSet,
};
const MAX_BODY: usize = 1_048_576;
const MAX_RESPONSE: usize = 8_388_608;
const MAX_HEADERS: usize = 16_384;

pub async fn serve(
    listener: TcpListener,
    engine: Arc<Engine>,
    bearer_token: String,
    shutdown: CancellationToken,
) -> Result<(), ApiError> {
    serve_with_browser(listener, engine, bearer_token, None, shutdown).await
}
/// The optional same-origin facade uses the same Engine and never adds a second Agent loop.
pub async fn serve_with_browser(
    listener: TcpListener,
    engine: Arc<Engine>,
    bearer_token: String,
    browser: Option<Arc<BrowserState>>,
    shutdown: CancellationToken,
) -> Result<(), ApiError> {
    agent_sdk::validate_token(&bearer_token)?;
    if !listener
        .local_addr()
        .map_err(|_| ApiError::internal())?
        .ip()
        .is_loopback()
    {
        return Err(ApiError::invalid(
            "service listens on loopback; use an authenticated TLS reverse proxy for remote access",
        ));
    }
    let auth = Arc::new(format!("Bearer {bearer_token}"));
    let semaphore = Arc::new(Semaphore::new(64));
    let mut jobs = JoinSet::new();
    loop {
        tokio::select! {
            _=shutdown.cancelled()=>break,
            Some(_)=jobs.join_next(),if !jobs.is_empty()=>{},
            accepted=listener.accept()=>{
                let (stream,_)=accepted.map_err(|_|ApiError::internal())?;
                let Ok(permit)=semaphore.clone().try_acquire_owned() else {drop(stream);continue};
                let engine=engine.clone();let auth=auth.clone();let browser=browser.clone();
                jobs.spawn(async move{let _permit=permit;let _=tokio::time::timeout(Duration::from_secs(35),connection(stream,engine,auth,browser)).await;});
            }
        }
    }
    jobs.abort_all();
    while jobs.join_next().await.is_some() {}
    if !engine.shutdown(Duration::from_secs(30)).await {
        return Err(ApiError::new(
            503,
            "cleanup_unknown",
            "service stopped accepting requests; some task cleanup remains unknown",
        ));
    }
    Ok(())
}
struct Request {
    method: String,
    target: String,
    body: Vec<u8>,
    headers: BTreeMap<String, String>,
}
struct Response {
    status: u16,
    body: Vec<u8>,
    content_type: &'static str,
    headers: Vec<(&'static str, String)>,
}
impl Response {
    fn json(value: Value) -> Self {
        Self {
            status: 200,
            body: serde_json::to_vec(&value).unwrap_or_default(),
            content_type: "application/json",
            headers: Vec::new(),
        }
    }
    fn error(error: ApiError) -> Self {
        Self {
            status: error.status,
            body: serde_json::to_vec(&error).unwrap_or_default(),
            content_type: "application/json",
            headers: Vec::new(),
        }
    }
}
async fn connection(
    mut stream: TcpStream,
    engine: Arc<Engine>,
    auth: Arc<String>,
    browser: Option<Arc<BrowserState>>,
) -> Result<(), std::io::Error> {
    let result = match tokio::time::timeout(
        Duration::from_secs(10),
        read_request(&mut stream, &auth, browser.as_deref()),
    )
    .await
    {
        Ok(Ok(request)) => {
            if let Some(browser) = browser.filter(|_| !request.target.starts_with("/v1/")) {
                browser.route(engine, request).await
            } else {
                route(engine, request).await.map(Response::json)
            }
        }
        Ok(Err(error)) => Err(error),
        Err(_) => Err(ApiError::new(408, "timeout", "request timed out")),
    };
    let mut response = result.unwrap_or_else(Response::error);
    if response.body.len() > MAX_RESPONSE {
        response = Response::error(ApiError::new(
            413,
            "response_limit",
            "reduce event page size",
        ));
    }
    let mut header = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'\r\nConnection: close\r\n",
        response.status, reason(response.status), response.content_type, response.body.len(),
    );
    for (name, value) in response.headers {
        header.push_str(&format!("{name}: {value}\r\n"));
    }
    header.push_str("\r\n");
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(&response.body).await?;
    stream.shutdown().await
}
fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        408 => "Request Timeout",
        409 => "Conflict",
        413 => "Content Too Large",
        429 => "Too Many Requests",
        _ => "Internal Server Error",
    }
}
async fn read_request(
    stream: &mut TcpStream,
    expected: &str,
    browser: Option<&BrowserState>,
) -> Result<Request, ApiError> {
    let mut bytes = Vec::new();
    let header_end;
    loop {
        if let Some(i) = bytes.windows(4).position(|x| x == b"\r\n\r\n") {
            header_end = i + 4;
            break;
        }
        if bytes.len() >= MAX_HEADERS {
            return Err(ApiError::new(
                413,
                "header_limit",
                "request headers too large",
            ));
        }
        let mut chunk = [0u8; 2048];
        let n = stream
            .read(&mut chunk)
            .await
            .map_err(|_| ApiError::invalid("cannot read request"))?;
        if n == 0 {
            return Err(ApiError::invalid("incomplete headers"));
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
    if header_end > MAX_HEADERS {
        return Err(ApiError::new(
            413,
            "header_limit",
            "request headers too large",
        ));
    }
    let text = std::str::from_utf8(&bytes[..header_end])
        .map_err(|_| ApiError::invalid("invalid header text"))?;
    let mut lines = text.split("\r\n");
    let start = lines
        .next()
        .ok_or_else(|| ApiError::invalid("missing request line"))?;
    let parts = start.split(' ').collect::<Vec<_>>();
    if parts.len() != 3
        || parts[2] != "HTTP/1.1"
        || !matches!(parts[0], "GET" | "POST")
        || !parts[1].starts_with('/')
        || parts[1].contains('%')
        || parts[1].contains('#')
    {
        return Err(ApiError::invalid("unsupported request line"));
    }
    let method = parts[0].to_owned();
    let target = parts[1].to_owned();
    let mut headers = BTreeMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| ApiError::invalid("invalid header"))?;
        if name.is_empty()
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            || value.bytes().any(|b| b < 32 && b != b'\t')
        {
            return Err(ApiError::invalid("invalid header"));
        }
        if headers
            .insert(name.to_ascii_lowercase(), value.trim())
            .is_some()
        {
            return Err(ApiError::invalid("duplicate headers are not supported"));
        }
    }
    if headers.contains_key("transfer-encoding") || headers.contains_key("expect") {
        return Err(ApiError::new(
            403,
            "unsupported_transport",
            "chunked and expect requests are unsupported",
        ));
    }
    if !headers.contains_key("host") {
        return Err(ApiError::invalid("host header required"));
    }
    if let Some(browser) = browser.filter(|_| !target.starts_with("/v1/")) {
        browser.validate_transport(&method, &target, &headers)?;
    } else {
        if headers.contains_key("origin") {
            return Err(ApiError::new(
                403,
                "unsupported_transport",
                "browser-origin requests are unsupported by the bearer API",
            ));
        }
        if !constant_equal(
            headers
                .get("authorization")
                .copied()
                .unwrap_or_default()
                .as_bytes(),
            expected.as_bytes(),
        ) {
            return Err(ApiError::new(
                401,
                "unauthorized",
                "valid bearer authentication is required",
            ));
        }
    }
    let length = match headers.get("content-length") {
        Some(raw) if raw.bytes().all(|b| b.is_ascii_digit()) => raw
            .parse::<usize>()
            .map_err(|_| ApiError::invalid("invalid content length"))?,
        Some(_) => return Err(ApiError::invalid("invalid content length")),
        None => 0,
    };
    if length > MAX_BODY {
        return Err(ApiError::new(413, "body_limit", "request body too large"));
    }
    if method == "GET" && length != 0 {
        return Err(ApiError::invalid("GET cannot contain a body"));
    }
    if method == "POST" && headers.get("content-type").copied() != Some("application/json") {
        return Err(ApiError::invalid("POST requires application/json"));
    }
    let mut body = bytes[header_end..].to_vec();
    if body.len() > length {
        return Err(ApiError::invalid("pipelined requests are unsupported"));
    }
    while body.len() < length {
        let mut chunk = vec![0u8; (length - body.len()).min(8192)];
        let n = stream
            .read(&mut chunk)
            .await
            .map_err(|_| ApiError::invalid("cannot read body"))?;
        if n == 0 {
            return Err(ApiError::invalid("incomplete body"));
        }
        body.extend_from_slice(&chunk[..n]);
    }
    let headers = headers
        .into_iter()
        .map(|(k, v)| (k, v.to_owned()))
        .collect();
    Ok(Request {
        method,
        target,
        body,
        headers,
    })
}
fn constant_equal(a: &[u8], b: &[u8]) -> bool {
    let mut difference = a.len() ^ b.len();
    for (i, value) in b.iter().enumerate() {
        difference |= usize::from(a.get(i).copied().unwrap_or_default() ^ value);
    }
    difference == 0
}
fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, ApiError> {
    serde_json::from_slice(bytes)
        .map_err(|_| ApiError::invalid("request JSON does not match API v1"))
}
fn encode(value: impl serde::Serialize) -> Result<Value, ApiError> {
    serde_json::to_value(value).map_err(|_| ApiError::internal())
}
async fn route(engine: Arc<Engine>, request: Request) -> Result<Value, ApiError> {
    let (path, query) = request
        .target
        .split_once('?')
        .unwrap_or((&request.target, ""));
    let p = path.split('/').collect::<Vec<_>>();
    if !query.is_empty() && !path.ends_with("/events") && path != "/v1/sessions" {
        return Err(ApiError::invalid("unexpected query"));
    }
    match (request.method.as_str(), p.as_slice()) {
        ("GET", ["", "v1", "health"]) => Ok(json!({"api_version":API_VERSION})),
        ("GET", ["", "v1", "catalog"]) => encode(engine.catalog()),
        ("GET", ["", "v1", "sessions"]) => {
            let (after, limit) = page_query(query, 50)?;
            encode(engine.sessions(&after, limit).await?)
        }
        ("GET", ["", "v1", "sessions", id, "capabilities"]) => {
            encode(engine.session_capabilities(id).await?)
        }
        ("GET", ["", "v1", "sessions", id, "metadata"]) => encode(engine.metadata(id)?),
        ("POST", ["", "v1", "sessions", id, "metadata"]) => {
            encode(engine.update_metadata(id, decode(&request.body)?)?)
        }
        ("GET", ["", "v1", "sessions", id, "requests", request_id]) => {
            encode(engine.request(id, request_id)?)
        }
        ("POST", ["", "v1", "sessions"]) => {
            encode(engine.create_session(decode(&request.body)?).await?)
        }
        ("GET", ["", "v1", "sessions", id]) => encode(engine.session(id).await?),
        ("POST", ["", "v1", "sessions", id, "runs"]) => {
            encode(engine.start_run(id, decode(&request.body)?).await?)
        }
        ("POST", ["", "v1", "sessions", id, "approve"]) => {
            encode(engine.approve(id, decode(&request.body)?).await?)
        }
        ("POST", ["", "v1", "sessions", id, "deny"]) => {
            encode(engine.deny(id, decode(&request.body)?).await?)
        }
        ("POST", ["", "v1", "sessions", id, "cancel"]) => {
            encode(engine.cancel(id, decode(&request.body)?).await?)
        }
        ("POST", ["", "v1", "sessions", id, "resume"]) => {
            encode(engine.resume(id, decode(&request.body)?).await?)
        }
        ("GET", ["", "v1", "sessions", id, "events"]) => {
            let mut after = 0;
            let mut limit = 100;
            let mut seen = BTreeMap::new();
            for part in query.split('&').filter(|p| !p.is_empty()) {
                let (key, value) = part
                    .split_once('=')
                    .ok_or_else(|| ApiError::invalid("invalid event query"))?;
                if seen.insert(key, true).is_some() {
                    return Err(ApiError::invalid("duplicate query field"));
                }
                match key {
                    "after" => {
                        after = value
                            .parse()
                            .map_err(|_| ApiError::invalid("invalid cursor"))?
                    }
                    "limit" => {
                        limit = value
                            .parse()
                            .map_err(|_| ApiError::invalid("invalid limit"))?
                    }
                    _ => return Err(ApiError::invalid("unknown event query field")),
                }
            }
            encode(engine.events(id, after, limit)?)
        }
        _ => Err(ApiError::new(404, "not_found", "API endpoint not found")),
    }
}

fn page_query(query: &str, default_limit: usize) -> Result<(String, usize), ApiError> {
    let mut after = String::new();
    let mut limit = default_limit;
    let mut seen = BTreeMap::new();
    for part in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = part
            .split_once('=')
            .ok_or_else(|| ApiError::invalid("invalid page query"))?;
        if seen.insert(key, true).is_some() {
            return Err(ApiError::invalid("duplicate query field"));
        }
        match key {
            "after" => after = value.into(),
            "limit" => {
                limit = value
                    .parse()
                    .map_err(|_| ApiError::invalid("invalid limit"))?
            }
            _ => return Err(ApiError::invalid("unknown page query field")),
        }
    }
    Ok((after, limit))
}
