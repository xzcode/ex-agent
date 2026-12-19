//! Opt-in same-origin browser facade. Bearer API permissions and Engine dispatch stay unchanged.
use crate::{constant_equal, decode, route, Request, Response};
use agent_sdk::{ApiError, Engine, API_VERSION};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use url::Url;

const COOKIE_NAME: &str = "ex_agent_session";
const SESSION_SECONDS: u64 = 43_200;
const MAX_SESSIONS: usize = 64;
const BOOTSTRAP_SECONDS: u64 = 60;

/// Operator-owned browser hosting configuration. Never accepted from an API request.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserOptions {
    pub origin: String,
    pub assets: PathBuf,
}
struct BrowserSession {
    csrf: String,
    expires: Instant,
}
struct AuthState {
    sessions: BTreeMap<String, BrowserSession>,
    failures: VecDeque<Instant>,
    bootstrap: Option<(String, Instant)>,
}
pub struct BrowserState {
    origin: String,
    host: String,
    secure: bool,
    assets: PathBuf,
    token: String,
    desktop: bool,
    auth: Mutex<AuthState>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login {
    token: String,
}
fn forbidden(message: &str) -> ApiError {
    ApiError::new(403, "browser_boundary", message)
}
fn random_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}
impl BrowserState {
    pub fn new(
        options: BrowserOptions,
        access_token: String,
        desktop_bootstrap: Option<String>,
    ) -> Result<Arc<Self>, ApiError> {
        agent_sdk::validate_token(&access_token)?;
        if let Some(token) = &desktop_bootstrap {
            agent_sdk::validate_token(token)?;
        }
        let origin =
            Url::parse(&options.origin).map_err(|_| ApiError::invalid("invalid browser origin"))?;
        if origin.cannot_be_a_base()
            || !origin.username().is_empty()
            || origin.password().is_some()
            || origin.query().is_some()
            || origin.fragment().is_some()
            || origin.path() != "/"
        {
            return Err(ApiError::invalid(
                "browser origin must have no credentials, path, query or fragment",
            ));
        }
        let loopback = matches!(origin.host_str(), Some("127.0.0.1" | "[::1]" | "::1"));
        if origin.scheme() != "https" && !(origin.scheme() == "http" && loopback) {
            return Err(ApiError::invalid(
                "browser origin requires HTTPS except numeric loopback",
            ));
        }
        if desktop_bootstrap.is_some() && !(loopback && origin.scheme() == "http") {
            return Err(ApiError::invalid(
                "desktop bootstrap is restricted to owned numeric-loopback HTTP",
            ));
        }
        let canonical_origin = origin.origin().ascii_serialization();
        if options.origin.trim_end_matches('/') != canonical_origin {
            return Err(ApiError::invalid("browser origin must be canonical"));
        }
        let assets = std::fs::canonicalize(options.assets)
            .map_err(|_| ApiError::invalid("browser assets unavailable"))?;
        if !assets.is_dir() {
            return Err(ApiError::invalid("browser assets must be a directory"));
        }
        // Fail before opening a listener-backed application if mandatory entry assets are absent.
        for name in ["index.html", "app.js", "styles.css"] {
            let path = std::fs::canonicalize(assets.join(name))
                .map_err(|_| ApiError::invalid("browser entry assets missing"))?;
            if !path.starts_with(&assets) || !path.is_file() {
                return Err(ApiError::invalid("invalid browser asset path"));
            }
        }
        let host = origin[url::Position::BeforeHost..url::Position::AfterPort].to_string();
        Ok(Arc::new(Self {
            origin: canonical_origin,
            host,
            secure: origin.scheme() == "https",
            assets,
            token: access_token,
            desktop: desktop_bootstrap.is_some(),
            auth: Mutex::new(AuthState {
                sessions: BTreeMap::new(),
                failures: VecDeque::new(),
                bootstrap: desktop_bootstrap.map(|token| {
                    (
                        token,
                        Instant::now() + Duration::from_secs(BOOTSTRAP_SECONDS),
                    )
                }),
            }),
        }))
    }
    pub(crate) fn validate_transport(
        &self,
        method: &str,
        target: &str,
        headers: &BTreeMap<String, &str>,
    ) -> Result<(), ApiError> {
        if headers.get("host").copied() != Some(self.host.as_str()) {
            return Err(forbidden("browser Host does not match configured origin"));
        }
        if let Some(origin) = headers.get("origin") {
            if *origin != self.origin {
                return Err(forbidden("cross-origin browser request refused"));
            }
        }
        if headers
            .get("sec-fetch-site")
            .is_some_and(|v| !matches!(*v, "same-origin" | "none"))
        {
            return Err(forbidden("cross-site browser request refused"));
        }
        if headers.contains_key("authorization") {
            return Err(forbidden(
                "use the dedicated bearer API or a browser session",
            ));
        }
        if method == "POST"
            && target != "/api/desktop-bootstrap"
            && headers.get("origin").copied() != Some(self.origin.as_str())
        {
            return Err(forbidden("browser mutations require the exact Origin"));
        }
        Ok(())
    }
    fn session_key(request: &Request) -> Result<Option<String>, ApiError> {
        let mut found = None;
        if let Some(raw) = request.headers.get("cookie") {
            for part in raw.split(';') {
                if let Some((key, value)) = part.trim().split_once('=') {
                    if key == COOKIE_NAME {
                        if found.is_some()
                            || value.len() != 64
                            || !value.bytes().all(|b| b.is_ascii_hexdigit())
                        {
                            return Err(forbidden("invalid or duplicate browser session cookie"));
                        }
                        found = Some(value.to_owned());
                    }
                }
            }
        }
        Ok(found)
    }
    fn csrf(&self, request: &Request) -> Result<Option<String>, ApiError> {
        let Some(key) = Self::session_key(request)? else {
            return Ok(None);
        };
        let mut state = self.auth.lock().map_err(|_| ApiError::internal())?;
        state
            .sessions
            .retain(|_, session| session.expires > Instant::now());
        Ok(state.sessions.get(&key).map(|session| session.csrf.clone()))
    }
    fn bootstrap_value(csrf: Option<String>) -> Value {
        json!({
            "product":"EX Agent", "version":env!("CARGO_PKG_VERSION"), "api_version":API_VERSION,
            "authenticated":csrf.is_some(), "csrf_token":csrf,
        })
    }
    fn cookie(&self, token: &str, clear: bool) -> String {
        format!(
            "{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{}",
            if clear { 0 } else { SESSION_SECONDS },
            if self.secure { "; Secure" } else { "" }
        )
    }
    fn authorize(&self, request: &Request) -> Result<String, ApiError> {
        let csrf = self.csrf(request)?.ok_or_else(|| {
            ApiError::new(401, "unauthorized", "connect to this host to continue")
        })?;
        if request.method == "POST"
            && !constant_equal(
                request
                    .headers
                    .get("x-ex-agent-csrf")
                    .map(String::as_str)
                    .unwrap_or_default()
                    .as_bytes(),
                csrf.as_bytes(),
            )
        {
            return Err(ApiError::new(
                403,
                "csrf_required",
                "browser action requires its current CSRF token",
            ));
        }
        Ok(csrf)
    }
    fn login(&self, request: &Request, desktop: bool) -> Result<Response, ApiError> {
        let supplied = if desktop {
            let body: Value = decode(&request.body)?;
            if body != json!({}) {
                return Err(ApiError::invalid(
                    "desktop bootstrap requires an empty object",
                ));
            }
            request
                .headers
                .get("x-ex-agent-bootstrap")
                .cloned()
                .unwrap_or_default()
        } else {
            decode::<Login>(&request.body)?.token
        };
        let mut state = self.auth.lock().map_err(|_| ApiError::internal())?;
        let now = Instant::now();
        while state
            .failures
            .front()
            .is_some_and(|when| now.duration_since(*when) > Duration::from_secs(60))
        {
            state.failures.pop_front();
        }
        if state.failures.len() >= 8 {
            return Err(ApiError::new(
                429,
                "login_limited",
                "wait before trying another host access token",
            ));
        }
        let allowed = if desktop {
            state.bootstrap.as_ref().is_some_and(|(token, expiry)| {
                *expiry > now && constant_equal(supplied.as_bytes(), token.as_bytes())
            })
        } else {
            !self.desktop && constant_equal(supplied.as_bytes(), self.token.as_bytes())
        };
        if !allowed {
            state.failures.push_back(now);
            return Err(ApiError::new(
                401,
                "unauthorized",
                "host access token is invalid or expired",
            ));
        }
        // A one-use desktop bootstrap is consumed before the cookie is issued. It cannot replay.
        if desktop {
            state.bootstrap = None;
        }
        state.sessions.retain(|_, session| session.expires > now);
        if state.sessions.len() >= MAX_SESSIONS {
            return Err(ApiError::new(
                429,
                "browser_capacity",
                "host browser session capacity reached",
            ));
        }
        let token = random_token();
        let csrf = random_token();
        state.sessions.insert(
            token.clone(),
            BrowserSession {
                csrf: csrf.clone(),
                expires: now + Duration::from_secs(SESSION_SECONDS),
            },
        );
        let mut response = Response::json(Self::bootstrap_value(Some(csrf)));
        response
            .headers
            .push(("Set-Cookie", self.cookie(&token, false)));
        Ok(response)
    }
    pub(crate) async fn route(
        &self,
        engine: Arc<Engine>,
        mut request: Request,
    ) -> Result<Response, ApiError> {
        match (request.method.as_str(), request.target.as_str()) {
            ("GET", "/api/bootstrap") => {
                return Ok(Response::json(Self::bootstrap_value(self.csrf(&request)?)))
            }
            ("POST", "/api/auth") => return self.login(&request, false),
            ("POST", "/api/desktop-bootstrap") if self.desktop => {
                return self.login(&request, true)
            }
            ("POST", "/api/logout") => {
                self.authorize(&request)?;
                if decode::<Value>(&request.body)? != json!({}) {
                    return Err(ApiError::invalid("logout requires an empty object"));
                }
                if let Some(key) = Self::session_key(&request)? {
                    self.auth
                        .lock()
                        .map_err(|_| ApiError::internal())?
                        .sessions
                        .remove(&key);
                }
                let mut response = Response::json(Self::bootstrap_value(None));
                response.headers.push(("Set-Cookie", self.cookie("", true)));
                return Ok(response);
            }
            _ => {}
        }
        if request.target.starts_with("/api/v1/") {
            self.authorize(&request)?;
            request.target = request.target.trim_start_matches("/api").into();
            return route(engine, request).await.map(Response::json);
        }
        if request.method != "GET" {
            return Err(ApiError::new(
                404,
                "not_found",
                "browser endpoint not found",
            ));
        }
        let (name, content_type) = match request.target.as_str() {
            "/" | "/index.html" => ("index.html", "text/html; charset=utf-8"),
            "/app.js" => ("app.js", "text/javascript; charset=utf-8"),
            "/domain.js" => ("domain.js", "text/javascript; charset=utf-8"),
            "/markdown.js" => ("markdown.js", "text/javascript; charset=utf-8"),
            "/i18n.js" => ("i18n.js", "text/javascript; charset=utf-8"),
            "/styles.css" => ("styles.css", "text/css; charset=utf-8"),
            "/icon.svg" => ("icon.svg", "image/svg+xml"),
            _ => return Err(ApiError::new(404, "not_found", "browser asset not found")),
        };
        let path = tokio::fs::canonicalize(self.assets.join(name))
            .await
            .map_err(|_| ApiError::new(404, "not_found", "browser asset unavailable"))?;
        if !path.starts_with(&self.assets) || !path.is_file() {
            return Err(forbidden("browser asset escaped its configured root"));
        }
        let metadata = tokio::fs::metadata(&path)
            .await
            .map_err(|_| ApiError::internal())?;
        if metadata.len() > 2_097_152 {
            return Err(ApiError::new(
                413,
                "asset_limit",
                "browser asset exceeded limit",
            ));
        }
        let body = tokio::fs::read(&path)
            .await
            .map_err(|_| ApiError::internal())?;
        if body.len() > 2_097_152 {
            return Err(ApiError::new(
                413,
                "asset_limit",
                "browser asset exceeded limit",
            ));
        }
        Ok(Response {
            status: 200,
            body,
            content_type,
            headers: Vec::new(),
        })
    }
}
