use serde_json::Value;
use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

fn demo(input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ex-agent-m02"))
        .args(["--demo", "--trace"])
        .env_remove("OPENAI_API_KEY")
        .env("OPENAI_MODEL", "demo-model")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn consecutive_inputs_are_independent_and_exit_is_not_sent() {
    let output = demo("First question\n\nSecond question\n/exit\nMust not be sent\n");
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("[DEMO] 收到：First question"));
    assert!(stdout.contains("[DEMO] 收到：Second question"));
    assert!(stdout.contains("Goodbye."));
    assert!(!stdout.contains("Must not be sent"));

    let stderr = String::from_utf8(output.stderr).unwrap();
    let requests: Vec<Value> = stderr.lines()
        .filter_map(|line| line.strip_prefix("request: "))
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0], serde_json::json!({
        "model": "demo-model", "input": "First question", "store": false
    }));
    assert_eq!(requests[1], serde_json::json!({
        "model": "demo-model", "input": "Second question", "store": false
    }));
}

#[test]
fn eof_ends_chat_cleanly() {
    let output = demo("One question\n");
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("[DEMO] 收到：One question"));
    assert!(stdout.contains("Goodbye."));
}
