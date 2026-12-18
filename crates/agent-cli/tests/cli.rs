use serde_json::Value;
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT_FILE: AtomicU64 = AtomicU64::new(1);

struct ConfigFile(PathBuf);
impl ConfigFile {
    fn new(source: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "ex-agent-cli-test-{}-{}.toml",
            std::process::id(),
            NEXT_FILE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, source).unwrap();
        Self(path)
    }
}
impl Drop for ConfigFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn run(arguments: &[&str], input: &str, config: Option<&ConfigFile>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ex-agent"));
    command.args(arguments);
    if let Some(config) = config {
        command.arg("--config").arg(&config.0);
    }
    // Every executable test is offline. A configuration check must not try to
    // load even this intentionally invalid header value from the environment.
    for variable in [
        "OPENAI_API_KEY",
        "ANTHROPIC_API_KEY",
        "GEMINI_API_KEY",
        "COMPATIBLE_API_KEY",
    ] {
        command.env_remove(variable);
    }
    command.env(
        "EX_AGENT_CLI_FIXTURE_KEY",
        "fixture-secret-never-print\ninvalid-header",
    );
    command.env(
        "EX_AGENT_CLI_HTTP_FIXTURE_KEY",
        "offline-http-fixture-token",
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
                .map(|(_, json)| serde_json::from_str(json).unwrap())
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn canonical_final_answer_is_rendered_when_it_differs_from_streamed_text() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        loop {
            let mut chunk = [0u8; 4096];
            let n = socket.read(&mut chunk).await.unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&chunk[..n]);
            if let Some(pos) = bytes.windows(4).position(|b| b == b"\r\n\r\n") {
                let header = std::str::from_utf8(&bytes[..pos]).unwrap();
                let length: usize = header
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse().unwrap())
                    })
                    .unwrap();
                if bytes.len() >= pos + 4 + length {
                    break;
                }
            }
        }
        let wire: String = [
            serde_json::json!({"type":"response.created","response":{"id":"fixture-cli-response","status":"in_progress"}}),
            serde_json::json!({"type":"response.output_text.delta","item_id":"fixture-cli-message","content_index":0,"delta":"PROVISIONAL_TEXT"}),
            serde_json::json!({"type":"response.completed","response":{"id":"fixture-cli-response","status":"completed","output":[{"id":"fixture-cli-message","type":"message","role":"assistant","status":"completed","content":[{"type":"output_text","text":"AUTHORITATIVE_FINAL","annotations":[]}]}],"usage":{"input_tokens":2,"output_tokens":3,"total_tokens":5}}}),
        ].into_iter().map(|event| format!("data: {event}\n\n")).collect();
        let response = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{wire}", wire.len());
        socket.write_all(response.as_bytes()).await.unwrap();
        socket.shutdown().await.unwrap();
    });
    let config = ConfigFile::new(&format!(
        r#"
default_connection = "localfixture"
[connections.localfixture]
provider = "openai_responses"
model = "fixture-model"
[connections.localfixture.http]
base_url = "http://{address}/v1/"
allow_insecure_localhost = true
api_key_env = "EX_AGENT_CLI_HTTP_FIXTURE_KEY"
"#
    ));
    let output = run(&["--prompt", "hello", "--no-tools"], "", Some(&config));
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        records(&output, "Run report: ")[0]["final_answer"],
        "AUTHORITATIVE_FINAL"
    );
    // The report contains JSON; users also need the authoritative visible answer.
    assert!(
        stdout(&output)
            .lines()
            .any(|line| !line.contains("Run report:") && line.contains("AUTHORITATIVE_FINAL")),
        "{}",
        stdout(&output)
    );
    tokio::time::timeout(std::time::Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
}

#[test]
fn mock_chain_exposes_json_events_and_successful_report() {
    let output = run(&["--demo", "--prompt", "/chain", "--events"], "", None);
    assert!(output.status.success(), "{}", stderr(&output));
    let reports = records(&output, "Run report: ");
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0]["status"], "completed");
    assert_eq!(reports[0]["final_answer"], "结果：600");
    assert_eq!(reports[0]["stats"]["attempts"], 3);
    assert_eq!(reports[0]["stats"]["tool_successes"], 2);
    let events = records(&output, "Event: ");
    assert!(!events.is_empty());
    for (index, event) in events.iter().enumerate() {
        assert_eq!(event["sequence"], (index + 1) as u64);
    }
    assert_eq!(events.last().unwrap()["event"]["kind"], "run_finished");
}

#[test]
fn recovery_and_attempt_budget_produce_distinct_exit_results() {
    let recovered = run(&["--prompt", "/recover"], "", None);
    assert!(recovered.status.success(), "{}", stderr(&recovered));
    let report = &records(&recovered, "Run report: ")[0];
    assert_eq!(report["final_answer"], "错误修正后：300");
    assert_eq!(report["stats"]["tool_failures"], 1);
    assert_eq!(report["stats"]["tool_successes"], 1);

    let stopped = run(&["--prompt", "/chain", "--max-attempts", "2"], "", None);
    assert_eq!(stopped.status.code(), Some(2));
    let report = &records(&stopped, "Run report: ")[0];
    assert_eq!(report["status"], "stopped");
    assert_eq!(report["reason"], "max_attempts");
    assert_eq!(report["stats"]["attempts"], 2);
    assert_eq!(report["stats"]["tool_attempts"], 1);
    assert!(report["final_answer"].is_null());

    let invalid = run(&["--max-attempts", "0", "--prompt", "/chain"], "", None);
    assert_eq!(invalid.status.code(), Some(1));
    assert!(records(&invalid, "Run report: ").is_empty());
}

#[test]
fn interactive_reset_keeps_statistics_but_accepts_new_call_ids() {
    let output = run(&[], "/chain\n/reset\n/chain\n/stats\n/exit\n", None);
    assert!(output.status.success(), "{}", stderr(&output));
    let reports = records(&output, "Run report: ");
    assert_eq!(reports.len(), 2);
    for report in reports {
        assert_eq!(report["final_answer"], "结果：600");
    }
    let stats = records(&output, "Session stats: ");
    assert_eq!(stats[0]["attempts"], 6);
    assert_eq!(stats[0]["tool_successes"], 4);
    assert!(stdout(&output).contains("Context cleared"));
}

const SWITCH_CONFIG: &str = r#"
default_connection = "first"
[connections.first]
provider = "mock"
model = "deterministic"
[connections.second]
provider = "mock"
model = "deterministic"
[connections.textonly]
provider = "mock"
model = "deterministic"
[connections.textonly.capabilities]
streaming = true
tools = false
parallel_tool_calls = false
"#;

#[test]
fn switching_requires_explicit_policy_and_rejects_capability_loss_atomically() {
    let config = ConfigFile::new(SWITCH_CONFIG);
    let output = run(&[], "hello\n/switch second\n/switch second visible\n/chain\n/switch textonly reset\n/chain\n/exit\n", Some(&config));
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("Usage: /switch NAME reset|visible"));
    assert_eq!(stdout(&output).matches("Switched to second.").count(), 1);
    assert!(!stdout(&output).contains("Switched to textonly."));
    assert!(stderr(&output).contains("Switch failed:"));
    let reports = records(&output, "Run report: ");
    assert_eq!(reports.len(), 3);
    for report in &reports {
        assert_eq!(report["status"], "completed");
    }
    assert_eq!(reports[1]["final_answer"], "结果：600");
    assert_eq!(reports[2]["final_answer"], "结果：600");
}

#[test]
fn text_only_connection_works_only_with_explicit_no_tools_mode() {
    let config = ConfigFile::new(SWITCH_CONFIG);
    let rejected = run(
        &["--connection", "textonly", "--prompt", "hello"],
        "",
        Some(&config),
    );
    assert_eq!(rejected.status.code(), Some(2));
    let report = &records(&rejected, "Run report: ")[0];
    assert_eq!(report["status"], "failed");
    assert_eq!(report["stats"]["attempts"], 0);

    let accepted = run(
        &[
            "--connection",
            "textonly",
            "--no-tools",
            "--prompt",
            "hello",
        ],
        "",
        Some(&config),
    );
    assert!(accepted.status.success(), "{}", stderr(&accepted));
    assert_eq!(
        records(&accepted, "Run report: ")[0]["stats"]["tool_attempts"],
        0
    );

    let unauthorized = run(&["--no-tools", "--prompt", "/chain"], "", None);
    assert_eq!(unauthorized.status.code(), Some(2));
    let report = &records(&unauthorized, "Run report: ")[0];
    assert_eq!(report["stats"]["tool_successes"], 0);
    assert_eq!(report["stats"]["tool_failures"], 1);
}

#[test]
fn check_config_validates_partial_http_tables_without_reading_keys() {
    let config = ConfigFile::new(
        r#"
default_connection = "gemini"
[connections.gemini]
provider = "gemini"
model = "fixture-model"
[connections.gemini.http]
timeout_ms = 5000
[connections.claude]
provider = "anthropic"
model = "fixture-model"
[connections.claude.http]
timeout_ms = 5000
api_key_env = "EX_AGENT_CLI_FIXTURE_KEY"
"#,
    );
    let output = run(&["--check-config"], "", Some(&config));
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("no credentials loaded and no network request"));
    assert!(!stdout(&output).contains("fixture-secret-never-print"));
    assert!(!stderr(&output).contains("fixture-secret-never-print"));
}

#[test]
fn custom_origin_requires_explicit_credential_variable() {
    let unsafe_config = ConfigFile::new(
        r#"
default_connection = "custom"
[connections.custom]
provider = "chat_completions"
model = "fixture-model"
[connections.custom.http]
base_url = "https://different-provider.example/v1/"
"#,
    );
    let rejected = run(&["--check-config"], "", Some(&unsafe_config));
    assert_eq!(rejected.status.code(), Some(1));
    assert!(!stdout(&rejected).contains("Configuration valid"));
    let explicit = ConfigFile::new(
        r#"
default_connection = "custom"
[connections.custom]
provider = "chat_completions"
model = "fixture-model"
[connections.custom.http]
base_url = "https://different-provider.example/v1/"
api_key_env = "EX_AGENT_CLI_FIXTURE_KEY"
"#,
    );
    let accepted = run(&["--check-config"], "", Some(&explicit));
    assert!(accepted.status.success(), "{}", stderr(&accepted));
}

#[test]
fn malformed_config_and_credential_url_errors_never_echo_fake_secret() {
    for source in [
        "default_connection='x'\n[connections.x]\nprovider='openai_responses'\nmodel='test'\napi_key='fake-secret-do-not-echo'",
        "default_connection='x'\n[connections.x]\nprovider='openai_responses'\nmodel='test'\n[connections.x.http]\nbase_url='https://fake-secret-do-not-echo@example.com/v1/'",
        "default_connection='x'\n[connections.x]\nprovider='openai_responses'\nmodel='test'\n[connections.x.http]\nbase_url='https://example.com/v1/?key=fake-secret-do-not-echo'",
    ] {
        let config = ConfigFile::new(source);
        let output = run(&["--check-config"], "", Some(&config));
        assert_eq!(output.status.code(), Some(1));
        assert!(!stdout(&output).contains("fake-secret-do-not-echo"));
        assert!(!stderr(&output).contains("fake-secret-do-not-echo"));
        assert!(!stderr(&output).contains("fixture-secret-never-print"));
    }
}

#[test]
fn check_config_rejects_unknown_selected_connection_and_demo_conflict() {
    let missing = run(&["--check-config", "--connection", "missing"], "", None);
    assert_eq!(missing.status.code(), Some(1));
    assert!(!stdout(&missing).contains("Configuration valid"));
    let conflict = run(
        &["--demo", "--check-config", "--connection", "not-mock"],
        "",
        None,
    );
    assert_eq!(conflict.status.code(), Some(1));
}
