use agent_core::CancellationToken;
use agent_sdk::{Engine, EngineOptions};
use agent_service::{BrowserOptions, BrowserState};
use reqwest::{
    header::{COOKIE, ORIGIN, SET_COOKIE},
    Client, Response,
};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::net::TcpListener;

const TOKEN: &str = "browser-test-host-access-token-12345678901234567890";
struct Files(PathBuf);
impl Files {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "ex-agent-browser-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir(&root).unwrap();
        let assets = root.join("web");
        std::fs::create_dir(&assets).unwrap();
        std::fs::write(
            assets.join("index.html"),
            "<!doctype html><title>EX Agent</title>",
        )
        .unwrap();
        std::fs::write(assets.join("app.js"), "export const product = 'EX Agent';").unwrap();
        std::fs::write(assets.join("styles.css"), "body{color:#222}").unwrap();
        std::fs::write(assets.join("private.txt"), "not a public asset").unwrap();
        Self(root)
    }
    fn options(&self) -> EngineOptions {
        EngineOptions {
            state_dir: self.0.join("state"),
            max_loaded_sessions: 1,
            ..Default::default()
        }
    }
}
impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
struct Server {
    engine: Arc<Engine>,
    origin: String,
    client: Client,
    stop: CancellationToken,
    job: tokio::task::JoinHandle<Result<(), agent_sdk::ApiError>>,
}
impl Server {
    async fn start(files: &Files, desktop: Option<String>) -> Self {
        let engine = Engine::open(files.options()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let browser = BrowserState::new(
            BrowserOptions {
                origin: origin.clone(),
                assets: files.0.join("web"),
            },
            TOKEN.into(),
            desktop,
        )
        .unwrap();
        let stop = CancellationToken::new();
        let job = tokio::spawn(agent_service::serve_with_browser(
            listener,
            engine.clone(),
            TOKEN.into(),
            Some(browser),
            stop.clone(),
        ));
        Self {
            engine,
            origin,
            stop,
            job,
            client: Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
        }
    }
    async fn login(&self) -> (String, String) {
        let response = self
            .client
            .post(format!("{}/api/auth", self.origin))
            .header(ORIGIN, &self.origin)
            .json(&json!({"token":TOKEN}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let cookie = response.headers()[SET_COOKIE].to_str().unwrap().to_owned();
        assert!(cookie.contains("HttpOnly"));
        assert!(cookie.contains("SameSite=Strict"));
        assert!(!cookie.contains("Domain="));
        let cookie = cookie.split(';').next().unwrap().to_owned();
        let body: Value = response.json().await.unwrap();
        (cookie, body["csrf_token"].as_str().unwrap().into())
    }
    async fn get(&self, path: &str, cookie: &str) -> Response {
        self.client
            .get(format!("{}{path}", self.origin))
            .header(COOKIE, cookie)
            .send()
            .await
            .unwrap()
    }
    async fn post(&self, path: &str, cookie: &str, csrf: &str, value: Value) -> Response {
        self.client
            .post(format!("{}{path}", self.origin))
            .header(ORIGIN, &self.origin)
            .header(COOKIE, cookie)
            .header("X-EX-Agent-CSRF", csrf)
            .json(&value)
            .send()
            .await
            .unwrap()
    }
    async fn close(self) {
        self.stop.cancel();
        self.job.await.unwrap().unwrap();
        drop(self.engine);
    }
}
fn session(id: &str) -> Value {
    json!({"id":id,"workspace":null,"profile":"basic","connection":"mock","worker":null})
}
async fn terminal(server: &Server, cookie: &str, id: &str) -> Value {
    for _ in 0..200 {
        let response = server.get(&format!("/api/v1/sessions/{id}"), cookie).await;
        assert_eq!(response.status(), 200);
        let value: Value = response.json().await.unwrap();
        if value["state"] != "running" {
            return value;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("mock task did not settle");
}

#[tokio::test]
async fn browser_auth_scope_csrf_static_and_two_device_state_are_real() {
    let files = Files::new();
    let server = Server::start(&files, None).await;
    let root = server.get("/", "").await;
    assert_eq!(root.status(), 200);
    assert!(root.headers().contains_key("content-security-policy"));
    assert!(root.text().await.unwrap().contains("EX Agent"));
    assert_eq!(server.get("/private.txt", "").await.status(), 404);
    assert_eq!(server.get("/api/v1/catalog", "").await.status(), 401);
    let bootstrap: Value = server.get("/api/bootstrap", "").await.json().await.unwrap();
    assert_eq!(bootstrap["authenticated"], false);
    assert_eq!(
        server
            .client
            .post(format!("{}/api/auth", server.origin))
            .json(&json!({"token":TOKEN}))
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        server
            .client
            .post(format!("{}/api/auth", server.origin))
            .header(ORIGIN, "https://evil.invalid")
            .json(&json!({"token":TOKEN}))
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    let (cookie1, csrf1) = server.login().await;
    let (cookie2, csrf2) = server.login().await;
    assert_ne!(cookie1, cookie2);
    assert_ne!(csrf1, csrf2);
    let catalog: Value = server
        .get("/api/v1/catalog", &cookie1)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(catalog["connections"][0]["id"], "mock");
    assert_eq!(catalog["product"], "EX Agent");
    assert!(!catalog.to_string().contains(TOKEN));
    assert!(!catalog.to_string().contains("api_key_env"));
    assert_eq!(
        server
            .post("/api/v1/sessions", &cookie1, &csrf2, session("alpha"))
            .await
            .status(),
        403
    );
    assert_eq!(
        server
            .get("/api/v1/sessions/alpha", &cookie2)
            .await
            .status(),
        404
    );
    assert_eq!(
        server
            .post("/api/v1/sessions", &cookie1, &csrf1, session("alpha"))
            .await
            .status(),
        200
    );
    assert_eq!(
        server
            .get("/api/v1/sessions/alpha", &cookie2)
            .await
            .status(),
        200
    );
    assert_eq!(
        server
            .client
            .get(format!("{}/v1/health", server.origin))
            .bearer_auth(TOKEN)
            .header(ORIGIN, &server.origin)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        server
            .client
            .get(format!("{}/v1/health", server.origin))
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(
        server
            .get("/api/v1/sessions/alpha/requests/new", &cookie2)
            .await
            .status(),
        404
    );
    let run = json!({"request_id":"run1","prompt":"/chain"});
    assert_eq!(
        server
            .post("/api/v1/sessions/alpha/runs", &cookie1, &csrf1, run.clone())
            .await
            .status(),
        200
    );
    assert_eq!(
        terminal(&server, &cookie2, "alpha").await["state"],
        "completed"
    );
    let receipt: Value = server
        .get("/api/v1/sessions/alpha/requests/run1", &cookie2)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(
        receipt,
        json!({"session_id":"alpha","request_id":"run1","prompt":"/chain","admitted":true})
    );
    let repeat: Value = server
        .post("/api/v1/sessions/alpha/runs", &cookie1, &csrf1, run)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(repeat["already_exists"], true);
    assert_eq!(
        server
            .post(
                "/api/v1/sessions/alpha/runs",
                &cookie1,
                &csrf1,
                json!({"request_id":"run1","prompt":"changed"})
            )
            .await
            .status(),
        409
    );
    let page: Value = server
        .get("/api/v1/sessions/alpha/events?after=0&limit=100", &cookie2)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(
        page["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["event"]["kind"] == "user_message")
            .count(),
        1
    );
    assert_eq!(
        server
            .post("/api/logout", &cookie1, &csrf1, json!({}))
            .await
            .status(),
        200
    );
    assert_eq!(server.get("/api/v1/catalog", &cookie1).await.status(), 401);
    assert_eq!(server.get("/api/v1/catalog", &cookie2).await.status(), 200);
    server.close().await;
}

#[tokio::test]
async fn metadata_and_receipt_survive_restart_with_conflict_checks_and_bounded_discovery() {
    let files = Files::new();
    let server = Server::start(&files, None).await;
    let (cookie, csrf) = server.login().await;
    assert_eq!(
        server
            .post("/api/v1/sessions", &cookie, &csrf, session("alpha"))
            .await
            .status(),
        200
    );
    assert_eq!(
        server
            .post(
                "/api/v1/sessions/alpha/runs",
                &cookie,
                &csrf,
                json!({"request_id":"one","prompt":"/chain"})
            )
            .await
            .status(),
        200
    );
    assert_eq!(
        terminal(&server, &cookie, "alpha").await["state"],
        "completed"
    );
    let update = json!({"title":" 项目验收 ","archived":true,"expected_revision":0});
    let metadata: Value = server
        .post(
            "/api/v1/sessions/alpha/metadata",
            &cookie,
            &csrf,
            update.clone(),
        )
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(
        metadata,
        json!({"title":"项目验收","archived":true,"revision":1})
    );
    assert_eq!(
        server
            .post("/api/v1/sessions/alpha/metadata", &cookie, &csrf, update)
            .await
            .status(),
        409
    );
    server.close().await;

    let server = Server::start(&files, None).await;
    let (cookie, csrf) = server.login().await;
    // Discovery is read-only: max_loaded_sessions=1 remains available for a different session.
    let page: Value = server
        .get("/api/v1/sessions?after=&limit=1", &cookie)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(page["sessions"][0]["config"]["id"], "alpha");
    assert_eq!(page["sessions"][0]["metadata"], metadata);
    assert_eq!(page["sessions"][0]["last_prompt"], "/chain");
    assert!(page["sessions"][0]["event_cursor"].as_u64().unwrap() > 0);
    assert_eq!(
        server
            .post("/api/v1/sessions", &cookie, &csrf, session("beta"))
            .await
            .status(),
        200
    );
    let page: Value = server
        .get("/api/v1/sessions?after=&limit=1", &cookie)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(page["next_cursor"], "alpha");
    assert_eq!(page["has_more"], true);
    let second: Value = server
        .get("/api/v1/sessions?after=alpha&limit=1", &cookie)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(second["sessions"][0]["config"]["id"], "beta");
    assert_eq!(second["has_more"], false);
    assert_eq!(
        server
            .get("/api/v1/sessions?limit=101", &cookie)
            .await
            .status(),
        400
    );
    assert_eq!(
        server
            .get("/api/v1/sessions?limit=1&limit=2", &cookie)
            .await
            .status(),
        400
    );
    let receipt: Value = server
        .get("/api/v1/sessions/alpha/requests/one", &cookie)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(receipt["prompt"], "/chain");
    assert_eq!(
        server
            .post(
                "/api/v1/sessions/alpha/metadata",
                &cookie,
                &csrf,
                json!({"title":null,"archived":false,"expected_revision":1})
            )
            .await
            .status(),
        200
    );
    server.close().await;
}

#[tokio::test]
async fn native_bootstrap_is_single_use_origin_bound_and_never_a_url_credential() {
    let files = Files::new();
    let nonce = "owned-native-bootstrap-123456789012345678901234567890";
    let server = Server::start(&files, Some(nonce.into())).await;
    let login = server
        .client
        .post(format!("{}/api/desktop-bootstrap", server.origin))
        .header("X-EX-Agent-Bootstrap", nonce)
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(login.status(), 200);
    let cookie = login.headers()[SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let body: Value = login.json().await.unwrap();
    assert!(body["authenticated"].as_bool().unwrap());
    assert!(!body.to_string().contains(nonce));
    assert_eq!(server.get("/api/v1/catalog", &cookie).await.status(), 200);
    assert_eq!(
        server
            .client
            .post(format!("{}/api/desktop-bootstrap", server.origin))
            .header("X-EX-Agent-Bootstrap", nonce)
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        server
            .client
            .post(format!("{}/api/auth", server.origin))
            .header(ORIGIN, &server.origin)
            .json(&json!({"token":TOKEN}))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        server.get(&format!("/?token={nonce}"), "").await.status(),
        404
    );
    assert_eq!(
        server
            .client
            .get(format!("{}/api/bootstrap", server.origin))
            .header("Host", "evil.invalid")
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    server.close().await;
}
