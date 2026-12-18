#![cfg(target_os = "linux")]
use agent_core::{CancellationToken, PermissionPolicy, ToolExecutor};
use agent_executor_local::sha256;
use agent_policy::ApprovalStore;
use agent_protocol::*;
use agent_worker::*;
use serde_json::json;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const TOKEN: &str = "worker-test-token-only-not-a-live-secret-0123456789";
struct Area(PathBuf);
impl Area {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("agent-worker-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn config(&self, name: &str, tools: &[&str]) -> WorkerConfig {
        let root = self.0.join(name);
        std::fs::create_dir(&root).unwrap();
        WorkerConfig {
            worker_id: name.into(),
            workspace: root,
            state_dir: self.0.join(format!("{name}-state")),
            allowed_tools: tools.iter().map(|s| s.to_string()).collect(),
            readonly_runtime_paths: vec![],
        }
    }
}
impl Drop for Area {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn expiry() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        + 60_000
}
fn call(id: &str, name: &str, args: serde_json::Value) -> ToolCall {
    ToolCall {
        id: id.into(),
        name: name.into(),
        arguments: args.to_string(),
    }
}
fn context(environment: &str, workspace: Option<String>) -> ExecutionContext {
    ExecutionContext {
        ids: ExecutionIds {
            session_id: "worker-test-session".into(),
            run_id: 1,
            turn_id: 1,
            step_id: 1,
            attempt_id: 1,
        },
        environment_id: environment.into(),
        workspace,
    }
}
fn remote_config(endpoint: String) -> RemoteConfig {
    RemoteConfig {
        endpoint,
        bearer_token_env: "WORKER_TEST_TOKEN".into(),
        allow_insecure_loopback: true,
        request_timeout_ms: 20_000,
    }
}
async fn server(
    worker: Arc<LocalWorker>,
) -> (
    Arc<RemoteWorker>,
    CancellationToken,
    tokio::task::JoinHandle<Result<(), String>>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/", listener.local_addr().unwrap());
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let task = tokio::spawn(WorkerServer::serve(listener, worker, stop));
    let remote = RemoteWorker::connect_with_token(remote_config(endpoint), TOKEN.into())
        .await
        .unwrap();
    (remote, cancel, task)
}
async fn approved(remote: &RemoteWorker, call: ToolCall) -> (ToolOutcome, String) {
    let prepared = remote
        .prepare(&call, &remote.snapshot(None).unwrap())
        .unwrap();
    let context = context(remote.environment_id(), None);
    let approvals = Arc::new(ApprovalStore::new());
    approvals.grant(&prepared, &context, expiry()).unwrap();
    let policy = remote.policy(approvals).unwrap();
    let execution = ToolExecutionContext {
        authorization: policy.authorize(&prepared, &context),
        execution: context,
    };
    let key = prepared.fingerprint(&execution.execution);
    (
        remote
            .execute(&prepared, &execution, &CancellationToken::new())
            .await,
        key,
    )
}

#[tokio::test]
async fn same_task_runs_locally_and_across_http_with_real_artifact_transfer() {
    let area = Area::new();
    let local = LocalWorker::open(
        area.config("local", &["file_write", "file_read", "artifact_put"]),
        TOKEN.into(),
    )
    .await
    .unwrap();
    let far = LocalWorker::open(
        area.config("remote", &["file_write", "file_read", "artifact_put"]),
        TOKEN.into(),
    )
    .await
    .unwrap();
    let (remote, stop, task) = server(far.clone()).await;
    let write = call(
        "write",
        "file_write",
        json!({"path":"report.md","content":"# Worker\n300\n"}),
    );
    let executor = local.executor();
    let prepared = executor
        .prepare(&write, &executor.snapshot(None).unwrap())
        .unwrap();
    let local_context = context(
        local.environment_id(),
        Some(local.description().workspace.clone()),
    );
    let approvals = Arc::new(ApprovalStore::new());
    approvals
        .grant(&prepared, &local_context, expiry())
        .unwrap();
    let policy = local.policy(approvals).unwrap();
    let result = executor
        .execute(
            &prepared,
            &ToolExecutionContext {
                authorization: policy.authorize(&prepared, &local_context),
                execution: local_context,
            },
            &CancellationToken::new(),
        )
        .await;
    assert_eq!(result.status, ToolOutcomeStatus::Succeeded);
    let (result, key) = approved(&remote, write.clone()).await;
    assert_eq!(result.status, ToolOutcomeStatus::Succeeded);
    let artifact = remote.artifact("report.md", 1024).await.unwrap();
    assert_eq!(
        artifact.bytes,
        std::fs::read(area.0.join("local/report.md")).unwrap()
    );
    assert_eq!(artifact.sha256, sha256(&artifact.bytes));
    // Duplicate transport submission retrieves the existing result and cannot create twice.
    let (duplicate, duplicate_key) = approved(&remote, write).await;
    assert_eq!(duplicate_key, key);
    assert_eq!(duplicate, result);
    assert_eq!(
        remote.query(&key).await.unwrap().unwrap().state,
        WorkerState::Completed
    );
    let bytes = vec![0, 1, 255, 128, 10];
    let (put, _) = approved(
        &remote,
        call(
            "binary",
            "artifact_put",
            json!({"path":"data.bin","sha256":sha256(&bytes),"bytes":bytes}),
        ),
    )
    .await;
    assert_eq!(put.status, ToolOutcomeStatus::Succeeded);
    assert_eq!(
        remote.artifact("data.bin", 32).await.unwrap().bytes,
        vec![0, 1, 255, 128, 10]
    );
    stop.cancel();
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn auth_scope_exact_approval_and_path_boundaries_are_enforced() {
    let area = Area::new();
    let worker = LocalWorker::open(
        area.config("scoped", &["file_write", "file_read"]),
        TOKEN.into(),
    )
    .await
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/", listener.local_addr().unwrap());
    let stop = CancellationToken::new();
    let task = tokio::spawn(WorkerServer::serve(listener, worker.clone(), stop.clone()));
    assert!(RemoteWorker::connect_with_token(
        remote_config(endpoint.clone()),
        "incorrect-worker-bearer-token-123456789".into()
    )
    .await
    .is_err());
    let remote = RemoteWorker::connect_with_token(remote_config(endpoint), TOKEN.into())
        .await
        .unwrap();
    let prepared = remote
        .prepare(
            &call(
                "deny",
                "file_write",
                json!({"path":"no.txt","content":"no"}),
            ),
            &remote.snapshot(None).unwrap(),
        )
        .unwrap();
    let ctx = context(remote.environment_id(), None);
    let approvals = Arc::new(ApprovalStore::new());
    let policy = remote.policy(approvals.clone()).unwrap();
    assert_eq!(
        policy.authorize(&prepared, &ctx).status,
        AuthorizationStatus::ApprovalRequired
    );
    let denied = remote
        .execute(
            &prepared,
            &ToolExecutionContext {
                authorization: policy.authorize(&prepared, &ctx),
                execution: ctx.clone(),
            },
            &CancellationToken::new(),
        )
        .await;
    assert_eq!(denied.status, ToolOutcomeStatus::Denied);
    assert!(remote
        .query(&prepared.fingerprint(&ctx))
        .await
        .unwrap()
        .is_none());
    approvals.grant(&prepared, &ctx, expiry()).unwrap();
    let mut changed = prepared.clone();
    changed.arguments["content"] = json!("tampered");
    assert_eq!(
        remote
            .execute(
                &changed,
                &ToolExecutionContext {
                    authorization: policy.authorize(&prepared, &ctx),
                    execution: ctx.clone()
                },
                &CancellationToken::new()
            )
            .await
            .status,
        ToolOutcomeStatus::Denied
    );
    let mut foreign = ctx.clone();
    foreign.environment_id = "another-worker".into();
    assert_eq!(
        policy.authorize(&prepared, &foreign).status,
        AuthorizationStatus::Denied
    );
    let (outside, _) = approved(
        &remote,
        call(
            "outside",
            "file_write",
            json!({"path":"../escape.txt","content":"no"}),
        ),
    )
    .await;
    assert_ne!(outside.status, ToolOutcomeStatus::Succeeded);
    assert!(!area.0.join("escape.txt").exists());
    assert!(!area.0.join("scoped/no.txt").exists());
    assert!(remote.artifact("../escape.txt", 1024).await.is_err());
    assert!(remote.snapshot(Some(&["shell_run".into()])).is_err());
    stop.cancel();
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn isolated_shell_is_real_and_cancellation_preserves_unknown() {
    let area = Area::new();
    let worker = LocalWorker::open(
        area.config("shell", &["shell_run", "file_read"]),
        TOKEN.into(),
    )
    .await
    .unwrap();
    assert!(worker.description().process_isolation);
    let (remote, stop, task) = server(worker.clone()).await;
    let (result,_)=approved(&remote,call("isolation","shell_run",json!({"program":"/bin/sh","args":["-c","test ! -e /etc/shadow && printf actual > result.txt"],"timeout_ms":5000}))).await;
    assert_eq!(result.status, ToolOutcomeStatus::Succeeded);
    assert_eq!(
        remote.artifact("result.txt", 1024).await.unwrap().bytes,
        b"actual"
    );
    let prepared=remote.prepare(&call("slow","shell_run",json!({"program":"/bin/sh","args":["-c","printf started > slow.txt; sleep 30; printf unsafe >> slow.txt"],"timeout_ms":35000})),&remote.snapshot(None).unwrap()).unwrap();
    let ctx = context(remote.environment_id(), None);
    let approvals = Arc::new(ApprovalStore::new());
    approvals.grant(&prepared, &ctx, expiry()).unwrap();
    let policy = remote.policy(approvals).unwrap();
    let execution = ToolExecutionContext {
        authorization: policy.authorize(&prepared, &ctx),
        execution: ctx,
    };
    let key = prepared.fingerprint(&execution.execution);
    let cancellation = CancellationToken::new();
    let token = cancellation.clone();
    let client = remote.clone();
    let running = tokio::spawn(async move { client.execute(&prepared, &execution, &token).await });
    for _ in 0..100 {
        if area.0.join("shell/slow.txt").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(area.0.join("shell/slow.txt").exists());
    cancellation.cancel();
    assert_eq!(running.await.unwrap().status, ToolOutcomeStatus::Unknown);
    for _ in 0..100 {
        if remote.query(&key).await.unwrap().unwrap().outcome.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let record = remote.query(&key).await.unwrap().unwrap();
    assert_eq!(record.state, WorkerState::Unknown);
    assert_eq!(
        std::fs::read(area.0.join("shell/slow.txt")).unwrap(),
        b"started"
    );
    stop.cancel();
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn journal_is_exclusive_private_and_bound_to_actual_credentials() {
    let area = Area::new();
    let config = area.config("journal", &["file_read"]);
    let worker = LocalWorker::open(config.clone(), TOKEN.into())
        .await
        .unwrap();
    assert!(LocalWorker::open(config.clone(), TOKEN.into())
        .await
        .is_err());
    let original = worker.description().configuration_digest.clone();
    let mut alias_config = config.clone();
    alias_config.worker_id = "alias".into();
    alias_config.state_dir = area.0.join("alias-state");
    let alias = LocalWorker::open(
        alias_config,
        "different-credential-same-physical-workspace-123456789".into(),
    )
    .await
    .unwrap();
    assert_eq!(
        worker.description().resource_id,
        alias.description().resource_id
    );
    assert_ne!(worker.environment_id(), alias.environment_id());
    drop(alias);
    drop(worker);
    let reopened = LocalWorker::open(config.clone(), TOKEN.into())
        .await
        .unwrap();
    assert_eq!(original, reopened.description().configuration_digest);
    drop(reopened);
    assert!(LocalWorker::open(
        config.clone(),
        "rotated-worker-token-needs-new-state-123456789".into()
    )
    .await
    .is_err());
    let mut inside = config;
    inside.state_dir = inside.workspace.join("state");
    let rejected_path = inside.state_dir.clone();
    assert!(LocalWorker::open(inside, TOKEN.into()).await.is_err());
    assert!(!rejected_path.exists());
}

#[test]
fn pure_remote_config_check_never_resolves_credentials_and_rejects_plaintext_remote() {
    let config = RemoteConfig {
        endpoint: "https://worker.example.invalid/".into(),
        bearer_token_env: "ABSENT_WORKER_TOKEN_CHECK_ONLY".into(),
        allow_insecure_loopback: false,
        request_timeout_ms: 1000,
    };
    assert!(config.validate().is_ok());
    for endpoint in [
        "http://worker.example.invalid/",
        "https://token@worker.example.invalid/",
        "https://worker.example.invalid/?token=x",
        "https://worker.example.invalid/private",
    ] {
        let mut invalid = config.clone();
        invalid.endpoint = endpoint.into();
        assert!(invalid.validate().is_err());
    }
}

struct WorkerProcess {
    child: tokio::process::Child,
    address: String,
}
impl WorkerProcess {
    async fn start(config_path: &std::path::Path, address: &str) -> Self {
        use tokio::io::AsyncBufReadExt;
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_ex-agent-worker"))
            .args([
                "--config",
                config_path.to_str().unwrap(),
                "--listen",
                address,
                "--token-env",
                "EX_AGENT_TEST_WORKER_TOKEN",
            ])
            .env("EX_AGENT_TEST_WORKER_TOKEN", TOKEN)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut stdout = tokio::io::BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        let count = tokio::time::timeout(Duration::from_secs(10), stdout.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        assert!(count > 0, "worker did not report readiness");
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        Self {
            child,
            address: value["listening"].as_str().unwrap().into(),
        }
    }
    async fn stop(&mut self) {
        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
    }
    async fn connect(&self) -> Arc<RemoteWorker> {
        RemoteWorker::connect_with_token(
            remote_config(format!("http://{}/", self.address)),
            TOKEN.into(),
        )
        .await
        .unwrap()
    }
}
#[tokio::test]
async fn standalone_worker_kill_reopen_preserves_unknown_without_replaying_side_effect() {
    let area = Area::new();
    let config = area.config("process", &["shell_run", "file_read"]);
    let config_path = area.0.join("worker.json");
    std::fs::write(&config_path, serde_json::to_vec(&config).unwrap()).unwrap();
    let mut process = WorkerProcess::start(&config_path, "127.0.0.1:0").await;
    let address = process.address.clone();
    let remote = process.connect().await;
    let call = call(
        "crash",
        "shell_run",
        json!({"program":"/bin/sh","args":["-c","printf dispatched >> marker.txt; sleep 30; printf bad >> marker.txt"],"timeout_ms":35000}),
    );
    let prepared = remote
        .prepare(&call, &remote.snapshot(None).unwrap())
        .unwrap();
    let ctx = context(remote.environment_id(), None);
    let key = prepared.fingerprint(&ctx);
    let approvals = Arc::new(ApprovalStore::new());
    approvals.grant(&prepared, &ctx, expiry()).unwrap();
    let policy = remote.policy(approvals).unwrap();
    let exec = ToolExecutionContext {
        authorization: policy.authorize(&prepared, &ctx),
        execution: ctx,
    };
    let client = remote.clone();
    let running = tokio::spawn(async move {
        client
            .execute(&prepared, &exec, &CancellationToken::new())
            .await
    });
    for _ in 0..200 {
        if config.workspace.join("marker.txt").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(config.workspace.join("marker.txt").exists());
    process.stop().await;
    assert_eq!(running.await.unwrap().status, ToolOutcomeStatus::Unknown);
    let mut restored = WorkerProcess::start(&config_path, &address).await;
    let client = restored.connect().await;
    let record = client.query(&key).await.unwrap().unwrap();
    assert_eq!(record.state, WorkerState::Unknown);
    let (result, duplicate) = approved(&client, call).await;
    assert_eq!(duplicate, key);
    assert_eq!(result.status, ToolOutcomeStatus::Unknown);
    assert_eq!(
        std::fs::read(config.workspace.join("marker.txt")).unwrap(),
        b"dispatched"
    );
    restored.stop().await;
}
