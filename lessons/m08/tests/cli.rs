use serde_json::{json, Value};
use std::{io::Write, path::Path, process::{Command, Output, Stdio}};

fn demo(input: &str, args: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ex-agent-m08"))
        .args(["--demo","--trace"]).args(args)
        .env_remove("OPENAI_API_KEY").env("OPENAI_MODEL","demo-model")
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

fn payload(item: &Value) -> Value {
    serde_json::from_str(item["output"].as_str().unwrap()).unwrap()
}

#[test]
fn tool_round_replays_all_items_and_returns_real_result() {
    let output = demo("/tool\nNext\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 3);
    assert_eq!(req[0]["tool_choice"], "auto");
    assert_eq!(req[1]["tool_choice"], "none");
    assert_eq!(req[2]["tool_choice"], "auto");
    assert_eq!(req[0]["tools"], req[1]["tools"]);
    assert_eq!(req[0]["instructions"], req[1]["instructions"]);
    assert_eq!(req[1]["input"][0], req[0]["input"][0]);
    assert_eq!(req[1]["input"][1]["type"], "reasoning");
    assert_eq!(req[1]["input"][1]["encrypted_content"], "demo-opaque-not-real");
    assert_eq!(req[1]["input"][2]["type"], "function_call");
    assert_eq!(req[1]["input"][2]["name"], "add");
    let result = &req[1]["input"][3];
    assert_eq!(result["type"], "function_call_output");
    assert_eq!(result["call_id"], req[1]["input"][2]["call_id"]);
    assert_eq!(payload(result), json!({"ok":true,"value":300}));
    // Next user turn includes the complete original tool exchange and answer.
    let second_input = req[1]["input"].as_array().unwrap();
    let third_input = req[2]["input"].as_array().unwrap();
    assert_eq!(&third_input[..4], second_input.as_slice());
    assert_eq!(third_input[4]["type"], "message");
    assert_eq!(third_input[4]["phase"], "final_answer");
    assert_eq!(third_input[4]["content"][0]["text"], "[DEMO] 工具返回：300");
    assert_eq!(third_input[5], json!({"role":"user","content":"Next"}));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.matches("Tool result: 300").count(), 1);
    assert!(stdout.contains("[DEMO] 工具返回：300"));
}

#[test]
fn all_tools_and_distinct_call_ids() {
    let output = demo("/tools\n/multiply\n/uppercase\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 4);
    let names: Vec<_> = req[0]["tools"].as_array().unwrap().iter()
        .map(|v| v["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["add","multiply","uppercase"]);
    let one = req[1]["input"].as_array().unwrap().last().unwrap();
    let two = req[3]["input"].as_array().unwrap().last().unwrap();
    assert_eq!(payload(one), json!({"ok":true,"value":42}));
    assert_eq!(payload(two), json!({"ok":true,"value":"RUST"}));
    assert_ne!(one["call_id"], two["call_id"]);
}

#[test]
fn invalid_or_unknown_tool_returns_structured_error_to_model() {
    let output = demo("/bad-tool\n/unknown-tool\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 4);
    for i in [1,3] {
        let items = req[i]["input"].as_array().unwrap();
        let result = items.last().unwrap();
        assert_eq!(result["call_id"], items[items.len()-2]["call_id"]);
        assert_eq!(payload(result)["ok"], false);
        assert!(payload(result)["error"].is_string());
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.matches("[DEMO] 工具失败：").count(), 2);
    assert!(!stdout.contains("Tool result:"));
}

#[test]
fn interrupted_first_response_never_executes_or_sends_feedback() {
    let output = demo("/tool-interrupt\nNext\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 2);
    assert_eq!(req[1]["input"], json!([{"role":"user","content":"Next"}]));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("Tool result:"));
}

#[test]
fn failed_follow_up_rolls_back_entire_turn_but_does_not_repeat_tool() {
    let output = demo("First\n/feedback-fail\nNext\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 4);
    assert_eq!(req[3]["input"].as_array().unwrap().len(), 3);
    assert_eq!(req[3]["input"][0], json!({"role":"user","content":"First"}));
    assert_eq!(req[3]["input"][1]["content"][0]["text"], "[DEMO] 收到：First");
    assert_eq!(req[3]["input"][2], json!({"role":"user","content":"Next"}));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.matches("Tool result: 300").count(), 1);
    assert!(stdout.contains("[Incomplete turn — not saved]"));
}

#[test]
fn unexpected_second_tool_call_is_not_executed() {
    let output = demo("/feedback-call\nNext\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 3);
    assert_eq!(req[2]["input"], json!([{"role":"user","content":"Next"}]));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.matches("Tool result:").count(), 1);
    assert!(!stdout.contains("Tool result: 42"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Unexpected second tool call"));
}

#[test]
fn ordinary_chat_uses_one_request_per_turn_and_keeps_raw_message() {
    let output = demo("第一题\nSecond\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 2);
    assert_eq!(req[1]["input"][1]["type"], "message");
    assert_eq!(req[1]["input"][1]["role"], "assistant");
    assert_eq!(req[1]["input"][1]["content"][0]["text"], "[DEMO] 收到：第一题");
    assert_eq!(req[1]["input"][1]["phase"], "final_answer");
}

#[test]
fn reset_preserves_instructions_and_custom_prompt_options() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("prompts/english.txt");
    let output = demo("/tool\n/reset\nNext\n", &["--prompt-file", path.to_str().unwrap()]);
    let req = requests(&output);
    assert_eq!(req.len(), 3);
    assert_eq!(req[2]["input"], json!([{"role":"user","content":"Next"}]));
    for r in &req {
        assert_eq!(r["instructions"], include_str!("../prompts/english.txt").trim());
    }
    assert!(String::from_utf8_lossy(&output.stdout).contains("Goodbye."));
    let output = demo("/tool\n/exit\n", &["--no-instructions"]);
    assert!(requests(&output).iter().all(|r| r.get("instructions").is_none()));
}

#[test]
fn failed_or_interrupted_text_streams_do_not_pollute_history() {
    let output = demo("/fail\n/interrupt\nNext\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 3);
    assert_eq!(req[2]["input"], json!([{"role":"user","content":"Next"}]));
    assert_eq!(String::from_utf8_lossy(&output.stdout).matches("[Incomplete turn — not saved]").count(), 2);
}
