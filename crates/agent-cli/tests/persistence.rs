use agent_core::{Runtime, RuntimeConfig, SessionStore};
use agent_policy::WorkspacePolicy;
use agent_protocol::{ModelRef, ProviderKind};
use agent_provider_mock::MockProvider;
use agent_store_sqlite::SqliteStore;
use agent_tools::ToolRegistry;
use serde_json::Value;
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

static NEXT: AtomicU64 = AtomicU64::new(1);
struct Files {
    root: PathBuf,
    database: PathBuf,
}
impl Files {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "ex-agent-cli-durable-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        Self {
            database: root.join("sessions.sqlite"),
            root,
        }
    }
    fn db(&self) -> &str {
        self.database.to_str().unwrap()
    }
    fn config(&self, name: &str, source: &str) -> PathBuf {
        if !self.root.exists() {
            drop(SqliteStore::open(&self.database).unwrap());
        }
        let path = self.root.join(name);
        std::fs::write(&path, source).unwrap();
        path
    }
}
impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn run(args: &[&str], input: &str) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ex-agent"));
    command.args(args);
    for name in ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY"] {
        command.env_remove(name);
    }
    // If a read command accidentally constructs HTTP authentication, this
    // invalid value makes the test fail before any network request is possible.
    command.env(
        "EX_AGENT_READ_ONLY_KEY",
        "fixture-secret-do-not-print\ninvalid-header",
    );
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}
fn text(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}
fn errors(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}
fn records(output: &Output, prefix: &str) -> Vec<Value> {
    text(output)
        .lines()
        .filter_map(|line| {
            line.split_once(prefix)
                .map(|(_, json)| serde_json::from_str(json).unwrap())
        })
        .collect()
}
fn success(output: &Output) {
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        text(output),
        errors(output)
    );
}

#[test]
fn sessions_round_trip_across_processes_with_monotonic_events_and_new_tool_ids() {
    let files = Files::new();
    let first = run(
        &[
            "--db",
            files.db(),
            "--session",
            "durable",
            "--prompt",
            "/chain",
            "--events",
        ],
        "",
    );
    success(&first);
    let first_events = records(&first, "Event: ");
    let cursor = first_events.last().unwrap()["sequence"].as_u64().unwrap();
    assert_eq!(
        records(&first, "Run report: ")[0]["stats"]["tool_successes"],
        2
    );

    let second = run(
        &[
            "--db",
            files.db(),
            "--resume",
            "durable",
            "--prompt",
            "/recover",
            "--events",
        ],
        "",
    );
    success(&second);
    let report = &records(&second, "Run report: ")[0];
    assert_eq!(report["run_id"], 2);
    assert_eq!(report["turn_id"], 2);
    assert_eq!(report["final_answer"], "错误修正后：300");
    assert!(records(&second, "Event: ")[0]["sequence"].as_u64().unwrap() > cursor);

    let history = run(
        &["--db", files.db(), "--session", "durable", "--history"],
        "",
    );
    success(&history);
    let history = records(&history, "History: ");
    assert_eq!(
        history
            .iter()
            .filter(|item| item["role"] == "user")
            .map(|item| item["text"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["/chain", "/recover"]
    );
    let events = run(
        &[
            "--db",
            files.db(),
            "--session",
            "durable",
            "--events-after",
            &cursor.to_string(),
        ],
        "",
    );
    success(&events);
    let events = records(&events, "Event: ");
    assert_eq!(events.len(), records(&second, "Event: ").len());
    assert!(events.iter().all(|event| event["run_id"] == 2));

    let idle = run(
        &["--db", files.db(), "--resume", "durable"],
        "/stats\n/exit\n",
    );
    success(&idle);
    assert_eq!(records(&idle, "Run report: ")[0]["run_id"], 2);
    assert_eq!(records(&idle, "Session stats: ")[0]["tool_attempts"], 4);
    let listing = run(&["--db", files.db(), "--list-sessions"], "");
    success(&listing);
    assert_eq!(records(&listing, "Session: ")[0]["run_counter"], 2);
}

#[test]
fn a_timed_out_retry_resumes_same_run_in_a_new_process() {
    let files = Files::new();
    let slow = files.config(
        "pause.toml",
        "[runtime]\nrun_timeout_ms=30\nretry_base_ms=500\n",
    );
    let paused = run(
        &[
            "--db",
            files.db(),
            "--session",
            "pending",
            "--config",
            slow.to_str().unwrap(),
            "--prompt",
            "/retry",
        ],
        "",
    );
    assert_eq!(paused.status.code(), Some(2), "{}", errors(&paused));
    assert_eq!(records(&paused, "Run report: ")[0]["reason"], "run_timeout");
    let still_paused = run(
        &[
            "--db",
            files.db(),
            "--resume",
            "pending",
            "--config",
            slow.to_str().unwrap(),
        ],
        "",
    );
    assert_eq!(still_paused.status.code(), Some(2));
    assert_eq!(
        records(&still_paused, "Run report: ")[0]["reason"],
        "run_timeout"
    );
    let rejected = run(
        &[
            "--db",
            files.db(),
            "--resume",
            "pending",
            "--prompt",
            "new task",
        ],
        "",
    );
    assert_eq!(rejected.status.code(), Some(1));
    assert!(errors(&rejected).contains("pending run"));

    let resumed = run(
        &["--db", files.db(), "--resume", "pending", "--events"],
        "/exit\n",
    );
    success(&resumed);
    let report = &records(&resumed, "Run report: ")[0];
    assert_eq!(report["status"], "completed");
    assert_eq!(report["run_id"], 1);
    assert_eq!(report["turn_id"], 1);
    assert!(report["stats"]["attempts"].as_u64().unwrap() >= 2);
    assert_eq!(
        records(&resumed, "Event: ")[0]["event"]["kind"],
        "run_resumed"
    );
    let stored = SqliteStore::open(&files.database)
        .unwrap()
        .load("pending")
        .unwrap()
        .unwrap();
    assert!(stored.snapshot.current_run.is_none());
    assert_eq!(stored.snapshot.run_counter, 1);
}

#[test]
fn explicit_abandon_keeps_the_failed_task_in_audit_and_allows_the_next_prompt() {
    let files = Files::new();
    let config = files.config(
        "pause.toml",
        "[runtime]\nrun_timeout_ms=30\nretry_base_ms=500\n",
    );
    let paused = run(
        &[
            "--db",
            files.db(),
            "--session",
            "abandon",
            "--config",
            config.to_str().unwrap(),
            "--prompt",
            "/retry",
        ],
        "",
    );
    assert_eq!(paused.status.code(), Some(2));
    let output = run(
        &["--db", files.db(), "--session", "abandon"],
        "/reset\n/abandon\nhello\n/history\n/events 0 1000\n/exit\n",
    );
    success(&output);
    assert!(errors(&output).contains("Reset failed:"));
    assert_eq!(records(&output, "Run report: ")[0]["run_id"], 2);
    assert_eq!(
        records(&output, "History: ")
            .iter()
            .filter(|item| item["role"] == "user")
            .count(),
        1
    );
    let events = records(&output, "Event: ");
    assert!(events
        .iter()
        .any(|event| event["run_id"] == 1 && event["event"]["kind"] == "user_message"));
    assert!(events
        .iter()
        .any(|event| event["run_id"] == 1 && event["event"]["kind"] == "run_finished"));
}

#[test]
fn local_queries_and_interactive_history_do_not_load_real_provider_credentials() {
    let files = Files::new();
    let store = Arc::new(SqliteStore::open(&files.database).unwrap());
    let mut runtime = Runtime::new(
        ModelRef {
            provider: ProviderKind::OpenAiResponses,
            connection: "remote".into(),
            model: "fixture-model".into(),
        },
        "remote-session".into(),
        None,
        Arc::new(MockProvider::new()),
        Arc::new(ToolRegistry::new()),
        RuntimeConfig::default(),
    )
    .unwrap()
    .with_policy(
        Arc::new(WorkspacePolicy::pure_only("cli-pure-v1")),
        "cli-pure-v1".into(),
        None,
    )
    .unwrap();
    runtime.attach_store(store.clone()).unwrap();
    runtime.reset_context().unwrap();
    drop(runtime);
    drop(store);
    let real = files.config("real.toml", "default_connection='remote'\n[connections.remote]\nprovider='openai_responses'\nmodel='fixture-model'\n[connections.remote.http]\napi_key_env='EX_AGENT_READ_ONLY_KEY'\n");
    for args in [
        vec!["--db", files.db(), "--list-sessions"],
        vec![
            "--db",
            files.db(),
            "--session",
            "remote-session",
            "--history",
        ],
        vec![
            "--db",
            files.db(),
            "--session",
            "remote-session",
            "--events-after",
            "0",
        ],
        vec![
            "--db",
            files.db(),
            "--resume",
            "remote-session",
            "--config",
            real.to_str().unwrap(),
        ],
    ] {
        let output = run(&args, "/history\n/stats\n/exit\n");
        success(&output);
        assert!(!text(&output).contains("fixture-secret-do-not-print"));
        assert!(!errors(&output).contains("fixture-secret-do-not-print"));
        assert!(records(&output, "Run report: ").is_empty());
    }
}

#[test]
fn saved_connection_and_tool_activation_survive_restart_and_mismatch_fails() {
    let files = Files::new();
    let config = files.config("connections.toml", "default_connection='first'\n[connections.first]\nprovider='mock'\nmodel='deterministic'\n[connections.second]\nprovider='mock'\nmodel='deterministic'\n");
    let first = run(
        &[
            "--db",
            files.db(),
            "--session",
            "selection",
            "--config",
            config.to_str().unwrap(),
            "--connection",
            "second",
        ],
        "/discover add\n/activate add\nhello\n/exit\n",
    );
    success(&first);
    assert_eq!(records(&first, "Tool: ")[0]["definition"]["name"], "add");
    let restored = run(
        &[
            "--db",
            files.db(),
            "--resume",
            "selection",
            "--config",
            config.to_str().unwrap(),
        ],
        "/tools\n/activate missing\n/tools\n/exit\n",
    );
    success(&restored);
    assert!(text(&restored).contains("Connection: second"));
    assert_eq!(text(&restored).matches("add: ").count(), 2);
    assert!(!text(&restored).contains("multiply: "));
    assert!(errors(&restored).contains("Activation failed:"));
    let mismatch = run(
        &[
            "--db",
            files.db(),
            "--resume",
            "selection",
            "--config",
            config.to_str().unwrap(),
            "--connection",
            "first",
            "--prompt",
            "hello",
        ],
        "",
    );
    assert_eq!(mismatch.status.code(), Some(1));
    assert!(errors(&mismatch).contains("connection/model does not match"));
    let disabled = run(
        &[
            "--db",
            files.db(),
            "--session",
            "selection",
            "--config",
            config.to_str().unwrap(),
        ],
        "/activate none\n/exit\n",
    );
    success(&disabled);
    let snapshot = SqliteStore::open(&files.database)
        .unwrap()
        .load("selection")
        .unwrap()
        .unwrap()
        .snapshot;
    assert_eq!(snapshot.active_tool_names, Some(vec![]));
    assert_eq!(snapshot.run_counter, 1);
}

#[test]
fn environment_check_reports_real_probe_results_without_claiming_enforcement() {
    let files = Files::new();
    drop(SqliteStore::open(&files.database).unwrap());
    let output = run(
        &[
            "--check-environment",
            "--workspace",
            files.root.to_str().unwrap(),
        ],
        "",
    );
    success(&output);
    let report = &records(&output, "Environment: ")[0];
    assert_eq!(report["mode"], "pure_only");
    assert_eq!(report["enforcement_available"], false);
    assert_eq!(
        report["workspace"],
        files.root.canonicalize().unwrap().to_str().unwrap()
    );
    assert!(report["attempts"].is_array());
    assert!(report["reason"]
        .as_str()
        .unwrap()
        .contains("no enforcing isolation backend"));
}
