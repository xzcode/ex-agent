use serde_json::{json, Value};
use std::{io::Write, path::Path, process::{Command, Output, Stdio}};

fn demo(input: &str, args: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ex-agent-m07"))
        .args(["--demo", "--trace"]).args(args)
        .env_remove("OPENAI_API_KEY").env("OPENAI_MODEL", "demo-model")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    output
}

fn requests(output: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&output.stderr).lines()
        .filter_map(|line| line.strip_prefix("request: "))
        .map(|line| serde_json::from_str(line).unwrap()).collect()
}

#[test]
fn completed_stream_is_saved_once_with_usage() {
    let output = demo("第一题\nSecond\n/exit\n", &[]);
    let requests = requests(&output);
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["stream"], true);
    assert_eq!(requests[1]["input"], json!([
        {"role":"user","content":"第一题"},
        {"role":"assistant","content":"[DEMO] 收到：第一题"},
        {"role":"user","content":"Second"}
    ]));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.matches("[DEMO] 收到：第一题").count(), 1);
    assert_eq!(stdout.matches("Usage: ").count(), 2);
    assert!(stdout.contains("\"total_tokens\":30"));
}

#[test]
fn failed_and_interrupted_streams_are_not_saved() {
    let output = demo("First\n/fail\n/interrupt\nThird\n/exit\n", &[]);
    let requests = requests(&output);
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[3]["input"], json!([
        {"role":"user","content":"First"},
        {"role":"assistant","content":"[DEMO] 收到：First"},
        {"role":"user","content":"Third"}
    ]));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.matches("[Incomplete turn — not saved]").count(), 2);
    assert_eq!(stdout.matches("Usage: ").count(), 2);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("response.failed"));
    assert!(stderr.contains("missing response.completed"));
}

#[test]
fn reset_preserves_instructions_and_eof_exits() {
    let output = demo("First\n/reset\nSecond\n", &[]);
    let requests = requests(&output);
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1]["input"], json!([{"role":"user","content":"Second"}]));
    assert_eq!(requests[0]["instructions"], include_str!("../prompts/default.txt").trim());
    assert_eq!(requests[1]["instructions"], requests[0]["instructions"]);
    assert!(String::from_utf8_lossy(&output.stdout).contains("Goodbye."));
}

#[test]
fn custom_and_disabled_prompts_still_work() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("prompts/english.txt");
    let custom = demo("Hello\n/exit\n", &["--prompt-file", path.to_str().unwrap()]);
    assert_eq!(requests(&custom)[0]["instructions"], include_str!("../prompts/english.txt").trim());
    let disabled = demo("Hello\n/exit\n", &["--no-instructions"]);
    assert!(requests(&disabled)[0].get("instructions").is_none());
}


#[test]
fn tool_schema_is_sent_and_completed_call_executes_once_without_feedback() {
    let output = demo("First\n/tool\nNext\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 3); // no additional model request for tool feedback
    assert_eq!(req[1]["tools"][0]["name"], "add");
    assert_eq!(req[1]["tools"][0]["strict"], true);
    assert_eq!(req[1]["tools"][0]["parameters"]["additionalProperties"], false);
    assert_eq!(req[1]["tool_choice"], "auto");
    assert_eq!(req[1]["parallel_tool_calls"], false);
    assert_eq!(req[2]["input"], json!([
        {"role":"user","content":"First"},
        {"role":"assistant","content":"[DEMO] 收到：First"},
        {"role":"user","content":"Next"}
    ]));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.matches("Tool result: 300").count(), 1);
    assert!(stdout.contains("call_id: call_demo"));
    assert!(stdout.contains("no feedback sent; not saved"));
}

#[test]
fn invalid_arguments_and_interrupted_tool_stream_do_not_execute() {
    let output = demo("/bad-tool\n/tool-interrupt\nNext\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 3);
    assert_eq!(req[2]["input"], json!([{"role":"user","content":"Next"}]));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.contains("Tool result:"));
    assert_eq!(stdout.matches("Tool request:").count(), 1);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Tool rejected:"));
    assert!(stderr.contains("missing response.completed"));
    assert!(stderr.contains("response.function_call_arguments.done"));
}


#[test]
fn all_registered_tools_are_advertised_and_dispatched() {
    let output = demo("/tools\n/tool\n/multiply\n/uppercase\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 3); // /tools is local; no feedback requests.
    let names: Vec<&str> = req[0]["tools"].as_array().unwrap().iter()
        .map(|tool| tool["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["add", "multiply", "uppercase"]);
    for r in &req {
        assert_eq!(r["tools"], req[0]["tools"]);
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Registered tools:"));
    assert!(stdout.contains("Tool result: 300"));
    assert!(stdout.contains("Tool result: 42"));
    assert!(stdout.contains("Tool result: \"RUST\""));
    assert_eq!(stdout.matches("no feedback sent; not saved").count(), 3);
}

#[test]
fn unknown_tool_is_rejected_by_registry() {
    let output = demo("/unknown-tool\nNext\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 2);
    assert_eq!(req[1]["input"], json!([{"role":"user","content":"Next"}]));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Unknown tool: not_registered"));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("Tool result:"));
}
