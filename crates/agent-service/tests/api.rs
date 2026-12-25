use agent_core::CancellationToken;
use agent_sdk::{Client, CreateSession, Engine, EngineOptions, RunRequest, StartRun};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::net::TcpListener;
const TOKEN: &str = "ex-agent-offline-api-fixture-token-0001";
struct Files(PathBuf);
impl Files {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("ex-agent-api-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
async fn server(
    options: EngineOptions,
) -> (
    Arc<Engine>,
    Client,
    CancellationToken,
    tokio::task::JoinHandle<Result<(), agent_sdk::ApiError>>,
    String,
) {
    let engine = Engine::open(options).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/", listener.local_addr().unwrap());
    let cancel = CancellationToken::new();
    let handle = tokio::spawn(agent_service::serve(
        listener,
        engine.clone(),
        TOKEN.into(),
        cancel.clone(),
    ));
    let client = Client::new(&endpoint, TOKEN, true).unwrap();
    (engine, client, cancel, handle, endpoint)
}
async fn terminal(client: &Client, id: &str) -> agent_sdk::SessionView {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let view = client.session(id).await.unwrap();
            if view.state != "running" {
                return view;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap()
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn typed_http_idempotency_events_auth_and_restart() {
    let files = Files::new();
    let options = EngineOptions {
        state_dir: files.0.join("private"),
        ..Default::default()
    };
    let (engine, client, cancel, handle, endpoint) = server(options.clone()).await;
    assert_eq!(client.health().await.unwrap()["api_version"], 1);
    let denied = reqwest::Client::new()
        .get(format!("{endpoint}v1/health"))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 401);
    let id = "sdk-seq";
    let request = CreateSession {
        id: id.into(),
        workspace: None,
        profile: "basic".into(),
        connection: "mock".into(),
        worker: None,
    };
    assert_eq!(client.create_session(&request).await.unwrap().state, "idle");
    let capabilities = client.session_capabilities(id).await.unwrap();
    assert_eq!(capabilities.status, "loaded");
    assert_eq!(capabilities.tools.len(), 3);
    assert!(capabilities.tools.iter().all(|tool| tool.selected));
    assert!(capabilities.loaded_skills.is_empty());
    let denied = reqwest::Client::new()
        .get(format!("{endpoint}v1/sessions/{id}/capabilities"))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 401);
    assert!(client
        .create_session(&CreateSession {
            profile: "coding".into(),
            ..request.clone()
        })
        .await
        .is_err());
    let run = StartRun {
        request_id: "request-1".into(),
        prompt: "/chain".into(),
    };
    assert!(!client.start_run(id, &run).await.unwrap().already_exists);
    assert!(client.start_run(id, &run).await.unwrap().already_exists);
    assert_eq!(
        client
            .start_run(
                id,
                &StartRun {
                    prompt: "different".into(),
                    ..run.clone()
                }
            )
            .await
            .unwrap_err()
            .status,
        409
    );
    let view = terminal(&client, id).await;
    assert_eq!(view.state, "completed");
    assert!(view.cleanup_confirmed);
    assert!(view.report.unwrap().final_answer.unwrap().contains("600"));
    let mut cursor = 0;
    let mut events = Vec::new();
    loop {
        let page = client.events(id, cursor, 3).await.unwrap();
        for event in &page.events {
            assert_eq!(event.sequence, cursor + 1);
            cursor = event.sequence;
        }
        events.extend(page.events);
        if !page.has_more {
            break;
        }
    }
    assert!(events.len() > 10);
    assert_eq!(
        client.events(id, cursor + 1, 3).await.unwrap_err().status,
        409
    );
    assert_eq!(
        client.create_session(&request).await.unwrap().state,
        "completed"
    );
    assert!(
        Engine::open(options.clone()).is_err(),
        "two hosts must not own the same state directory"
    );
    cancel.cancel();
    handle.await.unwrap().unwrap();
    drop(engine);
    let (engine, client, cancel, handle, _) = server(options).await;
    let unloaded = client.session_capabilities(id).await.unwrap();
    assert_eq!(unloaded.status, "unloaded");
    assert!(unloaded.tools.is_empty());
    assert_eq!(
        client.session_capabilities(id).await.unwrap().status,
        "unloaded"
    );
    let resumed = client.create_session(&request).await.unwrap();
    assert_eq!(
        client.session_capabilities(id).await.unwrap().status,
        "loaded"
    );
    assert_eq!(resumed.state, "completed");
    assert!(client.start_run(id, &run).await.unwrap().already_exists);
    assert_eq!(
        client.events(id, 0, 1000).await.unwrap().events.len(),
        events.len()
    );
    let receipt = client
        .start_run(
            id,
            &StartRun {
                request_id: "request-2".into(),
                prompt: "/recover".into(),
            },
        )
        .await
        .unwrap();
    assert!(!receipt.already_exists);
    assert_eq!(terminal(&client, id).await.report.unwrap().run_id, 2);
    assert_eq!(
        client
            .cancel(
                id,
                &RunRequest {
                    request_id: "wrong".into()
                }
            )
            .await
            .unwrap_err()
            .status,
        409
    );
    cancel.cancel();
    handle.await.unwrap().unwrap();
    drop(engine);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn transport_rejects_smuggling_and_browser_origins() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let files = Files::new();
    let (engine, _, cancel, handle, endpoint) = server(EngineOptions {
        state_dir: files.0.join("private"),
        ..Default::default()
    })
    .await;
    let address = endpoint.trim_start_matches("http://").trim_end_matches('/');
    for headers in [
        format!("Authorization: Bearer {TOKEN}\r\nContent-Length: 0\r\nContent-Length: 0\r\n"),
        format!("Authorization: Bearer {TOKEN}\r\nTransfer-Encoding: chunked\r\n"),
        format!("Authorization: Bearer {TOKEN}\r\nOrigin: https://example.invalid\r\n"),
    ] {
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        stream
            .write_all(
                format!("GET /v1/health HTTP/1.1\r\nHost: localhost\r\n{headers}\r\n").as_bytes(),
            )
            .await
            .unwrap();
        let mut result = Vec::new();
        stream.read_to_end(&mut result).await.unwrap();
        assert!(!String::from_utf8(result)
            .unwrap()
            .starts_with("HTTP/1.1 200"));
    }
    cancel.cancel();
    handle.await.unwrap().unwrap();
    drop(engine);
}

#[test]
fn client_refuses_plaintext_remote_redirect_credentials_and_invalid_endpoint() {
    assert!(Client::new("http://example.invalid/", TOKEN, true).is_err());
    assert!(Client::new("https://user:password@example.invalid/", TOKEN, false).is_err());
    assert!(Client::new("https://example.invalid/?secret=x", TOKEN, false).is_err());
    assert!(Client::new("https://example.invalid/", "short", false).is_err());
}

#[cfg(target_os = "linux")]
mod approval {
    use super::*;
    use agent_sdk::ApprovalRequest;
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    fn stream(id: &str, delta: Value, reason: &str) -> String {
        let chunks = [
            json!({"id":id,"object":"chat.completion.chunk","choices":[{"index":0,"delta":delta,"finish_reason":null}]}),
            json!({"id":id,"object":"chat.completion.chunk","choices":[{"index":0,"delta":{},"finish_reason":reason}]}),
            json!({"id":id,"object":"chat.completion.chunk","choices":[],"usage":{"prompt_tokens":20,"completion_tokens":10,"total_tokens":30}}),
        ];
        format!(
            "{}data: [DONE]\n\n",
            chunks
                .into_iter()
                .map(|c| format!("data: {c}\n\n"))
                .collect::<String>()
        )
    }
    fn write(path: &str) -> String {
        stream(
            "write",
            json!({"role":"assistant","tool_calls":[{"index":0,"id":format!("call-{path}"),"type":"function","function":{"name":"file_write","arguments":json!({"path":path,"content":"API approved content\n"}).to_string()}}]}),
            "tool_calls",
        )
    }
    async fn fixture() -> (
        String,
        Arc<AtomicUsize>,
        tokio::task::JoinHandle<Vec<Value>>,
    ) {
        fixture_replies(vec![
            write("result.txt"),
            stream(
                "final",
                json!({"role":"assistant","content":"Created the verified file."}),
                "stop",
            ),
            write("cancelled.txt"),
        ])
        .await
    }
    async fn fixture_replies(
        replies: Vec<String>,
    ) -> (
        String,
        Arc<AtomicUsize>,
        tokio::task::JoinHandle<Vec<Value>>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1/", listener.local_addr().unwrap());
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let task = tokio::spawn(async move {
            let mut captured = Vec::new();
            for wire in replies {
                let (mut socket, _) =
                    tokio::time::timeout(Duration::from_secs(20), listener.accept())
                        .await
                        .unwrap()
                        .unwrap();
                let mut bytes = Vec::new();
                let mut chunk = [0u8; 4096];
                let offset = loop {
                    let n = socket.read(&mut chunk).await.unwrap();
                    assert!(n > 0);
                    bytes.extend_from_slice(&chunk[..n]);
                    if let Some(i) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                };
                let headers = std::str::from_utf8(&bytes[..offset]).unwrap();
                let len = headers
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().unwrap())
                    })
                    .unwrap();
                while bytes.len() < offset + len {
                    let n = socket.read(&mut chunk).await.unwrap();
                    assert!(n > 0);
                    bytes.extend_from_slice(&chunk[..n]);
                }
                captured.push(serde_json::from_slice(&bytes[offset..offset + len]).unwrap());
                seen.fetch_add(1, Ordering::SeqCst);
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{wire}",wire.len()).as_bytes()).await.unwrap();
                socket.shutdown().await.unwrap();
            }
            captured
        });
        (endpoint, count, task)
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn exact_approval_restart_frozen_references_and_cancel_before_dispatch() {
        let files = Files::new();
        let work = files.0.join("work");
        std::fs::create_dir(&work).unwrap();
        std::fs::write(work.join("AGENTS.md"), "ORIGINAL_API_PROJECT_REFERENCE").unwrap();
        std::fs::create_dir_all(work.join(".agents/review")).unwrap();
        std::fs::write(
            work.join(".agents/skills.toml"),
            "version=1\n[[skills]]\nid='review'\npath='.agents/review/SKILL.md'\n",
        )
        .unwrap();
        std::fs::write(
            work.join(".agents/review/SKILL.md"),
            "PRIVATE_SKILL_FIXTURE_CONTENT",
        )
        .unwrap();
        let (endpoint, count, fixture) = fixture().await;
        let config = files.0.join("model.toml");
        std::fs::write(&config,format!("default_connection=\"fixture\"\n[profile]\nkind=\"coding\"\nskills=[\"review\"]\n[connections.fixture]\nprovider=\"chat_completions\"\nmodel=\"fixture\"\nunauthenticated=true\n[connections.fixture.http]\nbase_url={endpoint:?}\nallow_insecure_localhost=true\n")).unwrap();
        let options = EngineOptions {
            state_dir: files.0.join("private"),
            engine_config: Some(config.to_string_lossy().into()),
            allowed_workspaces: vec![work.to_string_lossy().into()],
            allowed_profiles: vec!["coding".into()],
            allowed_connections: vec!["fixture".into()],
            ..Default::default()
        };
        let (engine, client, cancel, server, _) = server(options.clone()).await;
        let request = CreateSession {
            id: "approve-test".into(),
            workspace: Some(work.to_string_lossy().into()),
            profile: "coding".into(),
            connection: "fixture".into(),
            worker: None,
        };
        client.create_session(&request).await.unwrap();
        let capabilities = client.session_capabilities(&request.id).await.unwrap();
        assert_eq!(capabilities.status, "loaded");
        assert_eq!(capabilities.loaded_skills, vec!["review"]);
        assert_eq!(capabilities.loaded_source_count, 2);
        let serialized = serde_json::to_string(&capabilities).unwrap();
        assert!(!serialized.contains("PRIVATE_SKILL_FIXTURE_CONTENT"));
        assert!(!serialized.contains("SKILL.md"));
        assert!(client
            .catalog()
            .await
            .unwrap()
            .capability_config
            .unwrap()
            .profiles
            .iter()
            .any(|profile| profile.configured_skills == vec!["review"]));
        let run = StartRun {
            request_id: "run1".into(),
            prompt: "Write result.txt".into(),
        };
        client.start_run(&request.id, &run).await.unwrap();
        let pending = terminal(&client, &request.id).await;
        assert_eq!(pending.state, "waiting_approval");
        assert!(!work.join("result.txt").exists());
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let competitor = CreateSession {
            id: "same-resource".into(),
            ..request.clone()
        };
        client.create_session(&competitor).await.unwrap();
        assert_eq!(
            client
                .start_run(
                    &competitor.id,
                    &StartRun {
                        request_id: "blocked".into(),
                        prompt: "Do not execute while resource is owned".into()
                    }
                )
                .await
                .unwrap_err()
                .status,
            409
        );
        let fingerprint = pending.pending.unwrap().fingerprint;
        assert_eq!(
            client
                .approve(
                    &request.id,
                    &ApprovalRequest {
                        request_id: "run1".into(),
                        fingerprint: "0".repeat(64)
                    }
                )
                .await
                .unwrap_err()
                .status,
            409
        );
        assert!(!work.join("result.txt").exists());
        cancel.cancel();
        server.await.unwrap().unwrap();
        drop(engine);
        std::fs::write(work.join("AGENTS.md"), "CHANGED_PROJECT_REFERENCE").unwrap();
        let (engine, client, cancel, server, _) = super::server(options).await;
        assert_eq!(
            client.session(&request.id).await.unwrap().state,
            "waiting_approval"
        );
        assert_eq!(
            client
                .start_run(
                    "same-resource",
                    &StartRun {
                        request_id: "blocked".into(),
                        prompt: "Do not execute while resource is owned".into()
                    }
                )
                .await
                .unwrap_err()
                .status,
            409
        );
        let approval = ApprovalRequest {
            request_id: "run1".into(),
            fingerprint,
        };
        client.approve(&request.id, &approval).await.unwrap();
        client.approve(&request.id, &approval).await.unwrap();
        let completed = terminal(&client, &request.id).await;
        assert_eq!(completed.state, "completed");
        assert!(completed.cleanup_confirmed);
        assert_eq!(
            std::fs::read_to_string(work.join("result.txt")).unwrap(),
            "API approved content\n"
        );
        assert_eq!(count.load(Ordering::SeqCst), 2);
        assert!(
            client
                .start_run(&request.id, &run)
                .await
                .unwrap()
                .already_exists
        );
        let second = CreateSession {
            id: "cancel-test".into(),
            ..request.clone()
        };
        client.create_session(&second).await.unwrap();
        client
            .start_run(
                &second.id,
                &StartRun {
                    request_id: "cancel1".into(),
                    prompt: "Write cancelled.txt".into(),
                },
            )
            .await
            .unwrap();
        assert_eq!(
            terminal(&client, &second.id).await.state,
            "waiting_approval"
        );
        assert_eq!(
            client
                .cancel(
                    &second.id,
                    &RunRequest {
                        request_id: "cancel1".into()
                    }
                )
                .await
                .unwrap()
                .state,
            "cancelled"
        );
        assert!(!work.join("cancelled.txt").exists());
        let captured = fixture.await.unwrap();
        assert_eq!(captured.len(), 3);
        let resumed = captured[1].to_string();
        assert!(resumed.contains("ORIGINAL_API_PROJECT_REFERENCE"));
        assert!(!resumed.contains("CHANGED_PROJECT_REFERENCE"));
        let events = client.events(&request.id, 0, 1000).await.unwrap();
        assert_eq!(
            events
                .events
                .iter()
                .filter(|e| matches!(e.event, agent_core::RuntimeEventKind::ToolStarted { .. }))
                .count(),
            1
        );
        cancel.cancel();
        server.await.unwrap().unwrap();
        drop(engine);
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn api_uses_a_real_remote_worker_with_the_same_runtime_and_approval_chain() {
        use agent_worker::{LocalWorker, RemoteConfig, RemoteWorker, WorkerConfig, WorkerServer};
        let files = Files::new();
        let work = files.0.join("worker-work");
        std::fs::create_dir(&work).unwrap();
        let worker = LocalWorker::open(
            WorkerConfig {
                worker_id: "sdk-worker".into(),
                workspace: work.clone(),
                state_dir: files.0.join("worker-state"),
                allowed_tools: vec!["file_write".into(), "file_read".into()],
                readonly_runtime_paths: Vec::new(),
            },
            TOKEN.into(),
        )
        .await
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let worker_endpoint = format!("http://{}/", listener.local_addr().unwrap());
        let shutdown_worker = CancellationToken::new();
        let worker_task = tokio::spawn(WorkerServer::serve(
            listener,
            worker.clone(),
            shutdown_worker.clone(),
        ));
        let env_name = format!("EX_AGENT_TEST_WORKER_{}", uuid::Uuid::new_v4().simple());
        std::env::set_var(&env_name, TOKEN);
        let (model_endpoint, count, fixture) = fixture().await;
        let config = files.0.join("remote-model.toml");
        std::fs::write(&config,format!("default_connection=\"fixture\"\n[profile]\nkind=\"coding\"\nactive_tools=[\"file_write\",\"file_read\"]\n[connections.fixture]\nprovider=\"chat_completions\"\nmodel=\"fixture\"\nunauthenticated=true\n[connections.fixture.http]\nbase_url={model_endpoint:?}\nallow_insecure_localhost=true\n[workers.build]\nendpoint={worker_endpoint:?}\nbearer_token_env={env_name:?}\nallow_insecure_loopback=true\n")).unwrap();
        let options = EngineOptions {
            state_dir: files.0.join("api-state"),
            engine_config: Some(config.to_string_lossy().into()),
            allowed_workspaces: vec![],
            allowed_profiles: vec!["coding".into()],
            allowed_connections: vec!["fixture".into()],
            allowed_workers: vec!["build".into()],
            ..Default::default()
        };
        let (engine, client, cancel, service, _) = server(options).await;
        let request = CreateSession {
            id: "remote-run".into(),
            workspace: None,
            profile: "coding".into(),
            connection: "fixture".into(),
            worker: Some("build".into()),
        };
        client.create_session(&request).await.unwrap();
        client
            .start_run(
                &request.id,
                &StartRun {
                    request_id: "remote1".into(),
                    prompt: "Write result.txt remotely".into(),
                },
            )
            .await
            .unwrap();
        let pending = terminal(&client, &request.id).await.pending.unwrap();
        assert!(pending.environment_id.starts_with("remote-worker:"));
        assert!(pending.workspace.is_none());
        assert!(!work.join("result.txt").exists());
        client
            .approve(
                &request.id,
                &ApprovalRequest {
                    request_id: "remote1".into(),
                    fingerprint: pending.fingerprint,
                },
            )
            .await
            .unwrap();
        let done = terminal(&client, &request.id).await;
        assert_eq!(done.state, "completed");
        assert!(done.cleanup_confirmed);
        assert_eq!(count.load(Ordering::SeqCst), 2);
        let remote = RemoteWorker::connect(RemoteConfig {
            endpoint: worker_endpoint,
            bearer_token_env: env_name.clone(),
            allow_insecure_loopback: true,
            request_timeout_ms: 5000,
        })
        .await
        .unwrap();
        let artifact = remote.artifact("result.txt", 1024).await.unwrap();
        assert_eq!(artifact.bytes, b"API approved content\n");
        artifact.validate().unwrap();
        let second = CreateSession {
            id: "remote-denied".into(),
            ..request
        };
        client.create_session(&second).await.unwrap();
        client
            .start_run(
                &second.id,
                &StartRun {
                    request_id: "remote2".into(),
                    prompt: "Write cancelled.txt remotely".into(),
                },
            )
            .await
            .unwrap();
        let pending = terminal(&client, &second.id).await.pending.unwrap();
        let denied = client
            .deny(
                &second.id,
                &ApprovalRequest {
                    request_id: "remote2".into(),
                    fingerprint: pending.fingerprint,
                },
            )
            .await
            .unwrap();
        assert_eq!(denied.state, "cancelled");
        assert!(!work.join("cancelled.txt").exists());
        fixture.await.unwrap();
        cancel.cancel();
        service.await.unwrap().unwrap();
        drop(engine);
        shutdown_worker.cancel();
        worker_task.await.unwrap().unwrap();
        std::env::remove_var(env_name);
    }
    async fn cut_execution_ack_proxy(
        upstream: String,
    ) -> (String, CancellationToken, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/", listener.local_addr().unwrap());
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        let task = tokio::spawn(async move {
            loop {
                let (mut socket, _) =
                    tokio::select! {_=stop.cancelled()=>break,r=listener.accept()=>r.unwrap()};
                let upstream = upstream.clone();
                tokio::spawn(async move {
                    let mut bytes = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let offset = loop {
                        let n = socket.read(&mut chunk).await.unwrap();
                        if n == 0 {
                            return;
                        }
                        bytes.extend_from_slice(&chunk[..n]);
                        if let Some(i) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                            break i + 4;
                        }
                    };
                    let headers = std::str::from_utf8(&bytes[..offset]).unwrap().to_owned();
                    let line = headers
                        .lines()
                        .next()
                        .unwrap()
                        .split_whitespace()
                        .collect::<Vec<_>>();
                    let method = reqwest::Method::from_bytes(line[0].as_bytes()).unwrap();
                    let path = line[1].to_owned();
                    let len = headers
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    while bytes.len() < offset + len {
                        let n = socket.read(&mut chunk).await.unwrap();
                        if n == 0 {
                            return;
                        }
                        bytes.extend_from_slice(&chunk[..n]);
                    }
                    let response = reqwest::Client::builder()
                        .no_proxy()
                        .build()
                        .unwrap()
                        .request(
                            method,
                            format!("{}{}", upstream, path.trim_start_matches('/')),
                        )
                        .bearer_auth(TOKEN)
                        .header("Content-Type", "application/json")
                        .body(bytes[offset..offset + len].to_vec())
                        .send()
                        .await
                        .unwrap();
                    let status = response.status().as_u16();
                    let data = response.bytes().await.unwrap();
                    // The real Worker admitted this exact request, but the controller
                    // loses its acknowledgement. No fake result is sent upstream.
                    if path == "/v1/execute" {
                        return;
                    }
                    let header=format!("HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",data.len());
                    let _ = socket.write_all(header.as_bytes()).await;
                    let _ = socket.write_all(&data).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        (endpoint, cancel, task)
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn lost_worker_ack_is_unknown_fences_aliases_after_restart_and_never_claims_cleanup() {
        use agent_worker::{LocalWorker, WorkerConfig, WorkerServer};
        let files = Files::new();
        let work = files.0.join("worker-work");
        std::fs::create_dir(&work).unwrap();
        let worker = LocalWorker::open(
            WorkerConfig {
                worker_id: "unknown-worker".into(),
                workspace: work,
                state_dir: files.0.join("worker-state"),
                allowed_tools: vec!["file_write".into(), "file_read".into()],
                readonly_runtime_paths: Vec::new(),
            },
            TOKEN.into(),
        )
        .await
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let direct = format!("http://{}/", listener.local_addr().unwrap());
        let stop_worker = CancellationToken::new();
        let worker_task = tokio::spawn(WorkerServer::serve(listener, worker, stop_worker.clone()));
        let (proxy, stop_proxy, proxy_task) = cut_execution_ack_proxy(direct.clone()).await;
        let env_name = format!("EX_AGENT_TEST_UNKNOWN_{}", uuid::Uuid::new_v4().simple());
        std::env::set_var(&env_name, TOKEN);
        let (model_endpoint, count, fixture) = fixture_replies(vec![write("uncertain.txt")]).await;
        let config = files.0.join("unknown-model.toml");
        std::fs::write(&config,format!("default_connection=\"fixture\"\n[profile]\nkind=\"coding\"\nactive_tools=[\"file_write\",\"file_read\"]\n[connections.fixture]\nprovider=\"chat_completions\"\nmodel=\"fixture\"\nunauthenticated=true\n[connections.fixture.http]\nbase_url={model_endpoint:?}\nallow_insecure_localhost=true\n[workers.proxy]\nendpoint={proxy:?}\nbearer_token_env={env_name:?}\nallow_insecure_loopback=true\n[workers.direct]\nendpoint={direct:?}\nbearer_token_env={env_name:?}\nallow_insecure_loopback=true\n")).unwrap();
        let options = EngineOptions {
            state_dir: files.0.join("api-state"),
            engine_config: Some(config.to_string_lossy().into()),
            allowed_profiles: vec!["coding".into()],
            allowed_connections: vec!["fixture".into()],
            allowed_workers: vec!["proxy".into(), "direct".into()],
            ..Default::default()
        };
        let (engine, client, cancel, service, _) = server(options.clone()).await;
        let request = CreateSession {
            id: "unknown-run".into(),
            workspace: None,
            profile: "coding".into(),
            connection: "fixture".into(),
            worker: Some("proxy".into()),
        };
        client.create_session(&request).await.unwrap();
        client
            .start_run(
                &request.id,
                &StartRun {
                    request_id: "lost-ack".into(),
                    prompt: "Write uncertain.txt".into(),
                },
            )
            .await
            .unwrap();
        let pending = terminal(&client, &request.id).await.pending.unwrap();
        client
            .approve(
                &request.id,
                &ApprovalRequest {
                    request_id: "lost-ack".into(),
                    fingerprint: pending.fingerprint,
                },
            )
            .await
            .unwrap();
        let unknown = terminal(&client, &request.id).await;
        assert_eq!(unknown.state, "unknown");
        assert!(!unknown.cleanup_confirmed);
        let alias = CreateSession {
            id: "alias-run".into(),
            worker: Some("direct".into()),
            ..request.clone()
        };
        client.create_session(&alias).await.unwrap();
        let alias_run = StartRun {
            request_id: "blocked".into(),
            prompt: "Do not bypass unresolved work through another URL".into(),
        };
        assert_eq!(
            client
                .start_run(&alias.id, &alias_run)
                .await
                .unwrap_err()
                .status,
            409
        );
        assert_eq!(
            client
                .cancel(
                    &request.id,
                    &RunRequest {
                        request_id: "lost-ack".into()
                    }
                )
                .await
                .unwrap_err()
                .status,
            409
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
        fixture.await.unwrap();
        cancel.cancel();
        assert!(service.await.unwrap().is_err());
        drop(engine);
        let (engine, client, cancel, service, _) = server(options).await;
        assert_eq!(client.session(&request.id).await.unwrap().state, "unknown");
        assert_eq!(
            client
                .start_run(&alias.id, &alias_run)
                .await
                .unwrap_err()
                .status,
            409
        );
        cancel.cancel();
        assert!(service.await.unwrap().is_err());
        drop(engine);
        stop_proxy.cancel();
        proxy_task.await.unwrap();
        stop_worker.cancel();
        worker_task.await.unwrap().unwrap();
        std::env::remove_var(env_name);
    }
}
