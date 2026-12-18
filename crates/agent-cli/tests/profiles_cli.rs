#![cfg(target_os = "linux")]

use agent_core::{JournalState, SessionStore};
use agent_store_sqlite::SqliteStore;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Output, Stdio},
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

static NEXT: AtomicU64 = AtomicU64::new(1);
const SESSION: &str = "profile-cli-recovery";
const CONTENT: &str = "Verified artifact from the resumed native tool.\n";
const ORIGINAL_PROJECT: &str = "ORIGINAL_PROJECT_REFERENCE_4c91";
const CHANGED_PROJECT: &str = "CHANGED_PROJECT_REFERENCE_31b8";
const ORIGINAL_SKILL: &str = "ORIGINAL_SELECTED_SKILL_b5a7";
const CHANGED_SKILL: &str = "CHANGED_SELECTED_SKILL_c4d2";

struct Files {
    root: PathBuf,
    workspace: PathBuf,
    host: PathBuf,
    database: PathBuf,
}
impl Files {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "ex-agent-profile-cli-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let workspace = root.join("work");
        let host = root.join("host");
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&workspace)
            .unwrap();
        fs::DirBuilder::new().mode(0o700).create(&host).unwrap();
        Self {
            database: host.join("sessions.sqlite"),
            root,
            workspace,
            host,
        }
    }
    fn config(&self, base_url: &str) -> PathBuf {
        let path = self.host.join("fixture.toml");
        fs::write(
            &path,
            format!(
                "default_connection=\"fixture\"\n[connections.fixture]\nprovider=\"chat_completions\"\nmodel=\"fixture-model\"\n[connections.fixture.http]\nbase_url={base_url:?}\nallow_insecure_localhost=true\napi_key_env=\"EX_AGENT_PROFILE_CLI_HTTP_KEY\"\n"
            ),
        )
        .unwrap();
        path
    }
}
impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn path(path: &Path) -> &str {
    path.to_str().unwrap()
}
fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
async fn run(arguments: &[&str]) -> Output {
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_ex-agent"));
    command.args(arguments).kill_on_drop(true);
    for variable in [
        "OPENAI_API_KEY",
        "ANTHROPIC_API_KEY",
        "GEMINI_API_KEY",
        "COMPATIBLE_API_KEY",
    ] {
        command.env_remove(variable);
    }
    command.env(
        "EX_AGENT_PROFILE_CLI_HTTP_KEY",
        "offline-loopback-fixture-key",
    );
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(20), child.wait_with_output())
        .await
        .expect("CLI fixture exceeded its bounded runtime")
        .unwrap()
}
fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}
fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}
fn records(output: &Output, prefix: &str) -> Vec<Value> {
    stdout(output)
        .lines()
        .filter_map(|line| {
            line.split_once(prefix)
                .map(|(_, source)| serde_json::from_str(source).unwrap())
        })
        .collect()
}
fn assert_exit(output: &Output, expected: i32) {
    assert_eq!(
        output.status.code(),
        Some(expected),
        "stdout: {}\nstderr: {}",
        stdout(output),
        stderr(output)
    );
}
fn stream_response(id: &str, delta: Value, reason: &str) -> String {
    let chunks = [
        json!({"id":id,"object":"chat.completion.chunk","choices":[{"index":0,"delta":delta,"finish_reason":null}]}),
        json!({"id":id,"object":"chat.completion.chunk","choices":[{"index":0,"delta":{},"finish_reason":reason}]}),
        json!({"id":id,"object":"chat.completion.chunk","choices":[],"usage":{"prompt_tokens":20,"completion_tokens":10,"total_tokens":30}}),
    ];
    let mut wire = chunks
        .into_iter()
        .map(|chunk| format!("data: {chunk}\n\n"))
        .collect::<String>();
    wire.push_str("data: [DONE]\n\n");
    wire
}
async fn fixture_server() -> (
    String,
    tokio::task::JoinHandle<Vec<Value>>,
    Arc<AtomicUsize>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/v1/", listener.local_addr().unwrap());
    let count = Arc::new(AtomicUsize::new(0));
    let observed = count.clone();
    let responses = [
        stream_response(
            "fixture-write",
            json!({"role":"assistant","tool_calls":[{"index":0,"id":"write-output","type":"function","function":{"name":"file_write","arguments":json!({"path":"result.txt","content":CONTENT}).to_string()}}]}),
            "tool_calls",
        ),
        stream_response(
            "fixture-final",
            json!({"role":"assistant","content":"The native file write completed."}),
            "stop",
        ),
    ];
    let server = tokio::spawn(async move {
        let mut requests = Vec::new();
        for response in responses {
            let (mut socket, _) = tokio::time::timeout(Duration::from_secs(15), listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 4096];
            let header_end = loop {
                let count = socket.read(&mut buffer).await.unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
                if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    break end + 4;
                }
                assert!(bytes.len() < 65_536);
            };
            let headers = std::str::from_utf8(&bytes[..header_end]).unwrap();
            assert!(headers.starts_with("POST /v1/chat/completions "));
            let length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .unwrap();
            assert!(length < 2 * 1024 * 1024);
            while bytes.len() < header_end + length {
                let count = socket.read(&mut buffer).await.unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
            }
            requests.push(serde_json::from_slice(&bytes[header_end..header_end + length]).unwrap());
            observed.fetch_add(1, Ordering::SeqCst);
            let header = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", response.len());
            socket.write_all(header.as_bytes()).await.unwrap();
            for part in response.as_bytes().chunks(23) {
                socket.write_all(part).await.unwrap();
            }
            socket.shutdown().await.unwrap();
        }
        requests
    });
    (base_url, server, count)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exact_approval_resumes_in_a_new_process_with_frozen_sources_and_independent_verification()
{
    let files = Files::new();
    fs::write(files.workspace.join("AGENTS.md"), ORIGINAL_PROJECT).unwrap();
    fs::create_dir_all(files.workspace.join(".agents/skills/review")).unwrap();
    fs::write(
        files.workspace.join(".agents/skills.toml"),
        "version=1\n[[skills]]\nid=\"review\"\npath=\".agents/skills/review/SKILL.md\"\n",
    )
    .unwrap();
    fs::write(
        files.workspace.join(".agents/skills/review/SKILL.md"),
        ORIGINAL_SKILL,
    )
    .unwrap();
    let contract = files.host.join("acceptance.json");
    fs::write(&contract, json!({"artifacts":[{"path":"result.txt","format":"text","sha256":sha256(CONTENT.as_bytes()),"required_text":["Verified artifact"]}]}).to_string()).unwrap();
    let (base_url, server, count) = fixture_server().await;
    let config = files.config(&base_url);
    let first = run(&[
        "--config",
        path(&config),
        "--profile",
        "coding",
        "--skill",
        "review",
        "--workspace",
        path(&files.workspace),
        "--db",
        path(&files.database),
        "--session",
        SESSION,
        "--prompt",
        "Create result.txt with the requested verified artifact.",
    ])
    .await;
    assert_exit(&first, 2);
    let first_report = &records(&first, "Run report: ")[0];
    assert_eq!(first_report["reason"], "approval_required");
    assert!(!files.workspace.join("result.txt").exists());
    assert_eq!(count.load(Ordering::SeqCst), 1);
    let pending = records(&first, "Pending approval: ");
    assert_eq!(pending.len(), 1, "{}", stdout(&first));
    assert_eq!(pending[0]["prepared"]["call"]["name"], "file_write");
    assert_eq!(
        pending[0]["prepared"]["arguments"],
        json!({"path":"result.txt","content":CONTENT})
    );
    let fingerprint = stdout(&first)
        .lines()
        .find_map(|line| {
            line.strip_prefix("Approval fingerprint: ")
                .map(str::to_owned)
        })
        .unwrap();
    assert_eq!(fingerprint.len(), 64);
    let original_host_data = SqliteStore::open(&files.database)
        .unwrap()
        .load(SESSION)
        .unwrap()
        .unwrap()
        .snapshot
        .host_data;
    assert!(original_host_data["profile_plan_v1"].contains(ORIGINAL_PROJECT));
    assert!(original_host_data["profile_plan_v1"].contains(ORIGINAL_SKILL));

    fs::write(files.workspace.join("AGENTS.md"), CHANGED_PROJECT).unwrap();
    fs::write(
        files.workspace.join(".agents/skills/review/SKILL.md"),
        CHANGED_SKILL,
    )
    .unwrap();
    let wrong_fingerprint = "0".repeat(64);
    let rejected = run(&[
        "--config",
        path(&config),
        "--db",
        path(&files.database),
        "--resume",
        SESSION,
        "--approve-pending",
        &wrong_fingerprint,
    ])
    .await;
    assert_exit(&rejected, 1);
    assert!(stderr(&rejected).contains("fingerprint"));
    assert!(!files.workspace.join("result.txt").exists());
    assert_eq!(
        count.load(Ordering::SeqCst),
        1,
        "bad approval must not request another model turn"
    );

    // Profile, workspace and selected Skill are restored from host-owned state.
    let resumed = run(&[
        "--config",
        path(&config),
        "--db",
        path(&files.database),
        "--resume",
        SESSION,
        "--approve-pending",
        &fingerprint,
        "--verify",
        path(&contract),
    ])
    .await;
    assert_exit(&resumed, 0);
    let final_report = &records(&resumed, "Run report: ")[0];
    assert_eq!(final_report["status"], "completed");
    assert_eq!(final_report["run_id"], first_report["run_id"]);
    assert_eq!(final_report["stats"]["tool_successes"], 1);
    assert_eq!(records(&resumed, "Verification: ")[0]["passed"], true);
    assert_eq!(
        fs::read_to_string(files.workspace.join("result.txt")).unwrap(),
        CONTENT
    );
    let requests = tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        let source = request["messages"].to_string();
        assert!(source.contains(ORIGINAL_PROJECT), "{source}");
        assert!(source.contains(ORIGINAL_SKILL), "{source}");
        assert!(!source.contains(CHANGED_PROJECT));
        assert!(!source.contains(CHANGED_SKILL));
    }
    let tool_names = requests[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert!(tool_names.contains(&"file_write"));
    assert!(!tool_names.contains(&"office_write_csv"));
    assert!(requests[1]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["role"] == "tool" && item["tool_call_id"] == "write-output"));
    let store = SqliteStore::open(&files.database).unwrap();
    assert_eq!(
        store.load(SESSION).unwrap().unwrap().snapshot.host_data,
        original_host_data
    );
    let journal = store.journal(SESSION).unwrap();
    assert_eq!(journal.len(), 1);
    assert_eq!(journal[0].state, JournalState::Succeeded);
    assert!(journal[0]
        .authorization
        .as_ref()
        .unwrap()
        .approval_id
        .is_some());
    drop(store);

    // A persisted Completed report cannot conceal a subsequently modified file.
    fs::write(files.workspace.join("result.txt"), "tampered output").unwrap();
    let tampered = run(&[
        "--config",
        path(&config),
        "--db",
        path(&files.database),
        "--resume",
        SESSION,
        "--verify",
        path(&contract),
    ])
    .await;
    assert_exit(&tampered, 3);
    assert_eq!(records(&tampered, "Run report: ")[0]["status"], "completed");
    assert_eq!(records(&tampered, "Verification: ")[0]["passed"], false);
    assert_eq!(count.load(Ordering::SeqCst), 2);

    // --session opens an existing run without resuming it. An explicit verifier
    // must still run even when stdin is immediately EOF and no new task starts.
    let inspected = run(&[
        "--config",
        path(&config),
        "--db",
        path(&files.database),
        "--session",
        SESSION,
        "--verify",
        path(&contract),
    ])
    .await;
    assert_exit(&inspected, 3);
    assert_eq!(records(&inspected, "Verification: ")[0]["passed"], false);
    assert_eq!(count.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn model_writable_host_database_config_and_contract_are_rejected_before_execution() {
    let files = Files::new();
    let unsafe_database = files.workspace.join("unsafe.sqlite");
    let unsafe_config = files.workspace.join("unsafe.toml");
    let unsafe_contract = files.workspace.join("unsafe.json");
    fs::write(&unsafe_config, "default_connection=\"mock\"\n").unwrap();
    fs::write(
        &unsafe_contract,
        r#"{"artifacts":[{"path":"report.md","format":"markdown"}]}"#,
    )
    .unwrap();
    for (flag, unsafe_path) in [
        ("--db", &unsafe_database),
        ("--config", &unsafe_config),
        ("--verify", &unsafe_contract),
    ] {
        let rejected = run(&[
            "--profile",
            "office",
            "--workspace",
            path(&files.workspace),
            flag,
            path(unsafe_path),
            "--prompt",
            "Do not start a model request.",
        ])
        .await;
        assert_exit(&rejected, 1);
        assert!(
            stderr(&rejected).contains("outside the writable workspace"),
            "{}",
            stderr(&rejected)
        );
        assert!(records(&rejected, "Run report: ").is_empty());
        assert!(
            !unsafe_database.exists(),
            "rejected host state must not be created in the workspace"
        );
    }

    let traversal = files.root.join("missing/../work/traversal.sqlite");
    let rejected = run(&[
        "--profile",
        "coding",
        "--workspace",
        path(&files.workspace),
        "--db",
        path(&traversal),
        "--prompt",
        "Must not execute.",
    ])
    .await;
    assert_exit(&rejected, 1);
    assert!(!files.workspace.join("traversal.sqlite").exists());
    assert!(
        !files.root.join("missing").exists(),
        "path validation must precede database directory creation"
    );

    let alias = files.host.join("workspace-alias");
    std::os::unix::fs::symlink(&files.workspace, &alias).unwrap();
    let alias_database = alias.join("aliased.sqlite");
    let rejected = run(&[
        "--profile",
        "coding",
        "--workspace",
        path(&files.workspace),
        "--db",
        path(&alias_database),
        "--prompt",
        "Must not execute.",
    ])
    .await;
    assert_exit(&rejected, 1);
    assert!(!files.workspace.join("aliased.sqlite").exists());
    assert_eq!(
        fs::metadata(&files.workspace).unwrap().permissions().mode() & 0o777,
        0o700
    );
}
