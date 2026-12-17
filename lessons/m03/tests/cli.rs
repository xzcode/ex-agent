use serde_json::{json, Value};
use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

fn demo(input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ex-agent-m03"))
        .args(["--demo", "--trace"])
        .env_remove("OPENAI_API_KEY")
        .env("OPENAI_MODEL", "demo-model")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    output
}

fn requests(output: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter_map(|line| line.strip_prefix("request: "))
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn second_turn_contains_both_roles_and_current_question() {
    let output = demo("First\n\nSecond\n/exit\nNot sent\n");
    let requests = requests(&output);
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], json!({
        "model": "demo-model", "store": false,
        "input": [{"role": "user", "content": "First"}]
    }));
    assert_eq!(requests[1], json!({
        "model": "demo-model", "store": false,
        "input": [
            {"role": "user", "content": "First"},
            {"role": "assistant", "content": "[DEMO] 收到：First"},
            {"role": "user", "content": "Second"}
        ]
    }));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Goodbye."));
}

#[test]
fn reset_clears_history_and_is_not_sent() {
    let output = demo("Before reset\n/reset\nAfter reset\n/exit\n");
    let requests = requests(&output);
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1]["input"], json!([
        {"role": "user", "content": "After reset"}
    ]));
    assert!(String::from_utf8_lossy(&output.stdout).contains("History cleared."));
}

#[test]
fn failed_turn_rolls_back_only_its_own_message() {
    let output = demo("First\n/fail\nThird\n/exit\n");
    let requests = requests(&output);
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[1]["input"][2]["content"], "/fail");
    assert_eq!(requests[2]["input"], json!([
        {"role": "user", "content": "First"},
        {"role": "assistant", "content": "[DEMO] 收到：First"},
        {"role": "user", "content": "Third"}
    ]));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Simulated demo request failure"));
}

#[test]
fn new_process_has_empty_history_and_eof_exits() {
    let _ = demo("Old session\n/exit\n");
    let output = demo("New session\n");
    let requests = requests(&output);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["input"], json!([
        {"role": "user", "content": "New session"}
    ]));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Goodbye."));
}
