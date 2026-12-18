use serde_json::{json, Value};
use std::{io::Write, path::Path, process::{Command, Output, Stdio}};

fn run(input: &str, args: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ex-agent-m09"))
        .args(["--demo","--trace"]).args(args)
        .env_remove("OPENAI_API_KEY").env("OPENAI_MODEL","demo-model")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn requests(output: &Output) -> Vec<Value> {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stderr).lines()
        .filter_map(|line| line.strip_prefix("request: "))
        .map(|line| serde_json::from_str(line).unwrap()).collect()
}
fn payload(item: &Value) -> Value {
    serde_json::from_str(item["output"].as_str().unwrap()).unwrap()
}
fn last_input(r: &Value) -> &Value {
    r["input"].as_array().unwrap().last().unwrap()
}

#[test]
fn dependent_tools_make_three_requests_and_preserve_history() {
    let output = run("/chain\nNext\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 4);
    for r in &req {
        assert_eq!(r["tool_choice"], "auto");
        assert_eq!(r["parallel_tool_calls"], false);
        assert_eq!(r["include"], json!(["reasoning.encrypted_content"]));
        assert_eq!(r["tools"], req[0]["tools"]);
        assert_eq!(r["instructions"], req[0]["instructions"]);
    }
    assert_eq!(req[1]["input"][1]["encrypted_content"], "demo-opaque-not-real");
    assert_eq!(req[1]["input"][2]["name"], "add");
    assert_eq!(last_input(&req[1])["call_id"], req[1]["input"][2]["call_id"]);
    assert_eq!(payload(last_input(&req[1])), json!({"ok":true,"value":300}));
    let second_call = &req[2]["input"][5];
    assert_eq!(second_call["name"], "multiply");
    assert_eq!(serde_json::from_str::<Value>(second_call["arguments"].as_str().unwrap()).unwrap(),
        json!({"a":300,"b":2}));
    assert_eq!(payload(last_input(&req[2])), json!({"ok":true,"value":600}));
    assert_eq!(last_input(&req[2])["call_id"], second_call["call_id"]);
    let prior = req[2]["input"].as_array().unwrap();
    let next = req[3]["input"].as_array().unwrap();
    assert_eq!(&next[..prior.len()], prior.as_slice());
    assert_eq!(next[prior.len()]["phase"], "final_answer");
    assert_eq!(next[prior.len()]["content"][0]["text"], "[DEMO] 工具返回：600");
    assert_eq!(last_input(&req[3]), &json!({"role":"user","content":"Next"}));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.matches("Tool result:").count(), 2);
    assert!(stdout.contains("Agent turn finished — 3 model request(s)"));
}

#[test]
fn model_can_correct_invalid_arguments_after_error_feedback() {
    let output = run("/recover\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 3);
    assert_eq!(payload(last_input(&req[1]))["ok"], false);
    assert_eq!(payload(last_input(&req[2])), json!({"ok":true,"value":300}));
    assert_ne!(last_input(&req[1])["call_id"], last_input(&req[2])["call_id"]);
    assert!(String::from_utf8_lossy(&output.stderr).contains("Tool rejected:"));
    assert!(String::from_utf8_lossy(&output.stdout).contains("工具返回：300"));
}

#[test]
fn budget_caps_requests_and_reserves_a_follow_up_before_executing() {
    let output = run("/loop\nNext\n/exit\n", &["--max-steps","3"]);
    let req = requests(&output);
    assert_eq!(req.len(), 4); // 3 for /loop, then one independent turn
    assert_eq!(req[3]["input"], json!([{"role":"user","content":"Next"}]));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.matches("Tool result: 300").count(), 2);
    assert!(stdout.contains("[Incomplete turn — not saved]"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("budget exhausted (3)"));
}

#[test]
fn one_step_budget_allows_text_but_never_executes_pending_tool() {
    let output = run("/tool\nNext\n/exit\n", &["--max-steps","1"]);
    let req = requests(&output);
    assert_eq!(req.len(), 2);
    assert_eq!(req[1]["input"], json!([{"role":"user","content":"Next"}]));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("Tool result:"));
}

#[test]
fn duplicate_call_id_is_not_executed_again() {
    let output = run("/duplicate\nNext\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 3);
    assert_eq!(req[2]["input"], json!([{"role":"user","content":"Next"}]));
    assert_eq!(String::from_utf8_lossy(&output.stdout).matches("Tool result: 300").count(), 1);
    assert!(String::from_utf8_lossy(&output.stderr).contains("Duplicate call_id"));
}

#[test]
fn direct_chat_and_single_tool_remain_supported() {
    let output = run("/tools\nFirst\n/multiply\n/uppercase\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 5);
    let names: Vec<_> = req[0]["tools"].as_array().unwrap().iter()
        .map(|v| v["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["add","multiply","uppercase"]);
    assert_eq!(payload(last_input(&req[2])), json!({"ok":true,"value":42}));
    assert_eq!(payload(last_input(&req[4])), json!({"ok":true,"value":"RUST"}));
    assert_ne!(last_input(&req[2])["call_id"], last_input(&req[4])["call_id"]);
}

#[test]
fn unknown_tool_and_bad_arguments_return_errors_to_model() {
    let output = run("/unknown-tool\n/bad-tool\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 4);
    for i in [1,3] {
        assert_eq!(payload(last_input(&req[i]))["ok"], false);
    }
    assert!(!String::from_utf8_lossy(&output.stdout).contains("Tool result:"));
}

#[test]
fn failures_rollback_without_reexecuting_tools() {
    let output = run("First\n/tool-interrupt\n/feedback-fail\n/fail\n/interrupt\nNext\n/exit\n", &[]);
    let req = requests(&output);
    assert_eq!(req.len(), 7);
    let last = req.last().unwrap()["input"].as_array().unwrap();
    assert_eq!(last.len(), 3);
    assert_eq!(last[0], json!({"role":"user","content":"First"}));
    assert_eq!(last[1]["content"][0]["text"], "[DEMO] 收到：First");
    assert_eq!(last[2], json!({"role":"user","content":"Next"}));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.matches("Tool result: 300").count(), 1);
    assert_eq!(stdout.matches("[Incomplete turn — not saved]").count(), 4);
}

#[test]
fn reset_clears_history_and_retains_instructions() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("prompts/english.txt");
    let output = run("/chain\n/reset\nNext\n", &["--prompt-file",path.to_str().unwrap()]);
    let req = requests(&output);
    assert_eq!(req.len(), 4);
    assert_eq!(req[3]["input"], json!([{"role":"user","content":"Next"}]));
    for r in &req {
        assert_eq!(r["instructions"], include_str!("../prompts/english.txt").trim());
    }
    let output = run("/chain\n/exit\n", &["--no-instructions"]);
    assert!(requests(&output).iter().all(|r| r.get("instructions").is_none()));
}

#[test]
fn invalid_budgets_are_rejected() {
    for args in [vec!["--max-steps","0"], vec!["--max-steps","abc"], vec!["--max-steps"]] {
        let output = run("", &args);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("--max-steps"));
    }
}
