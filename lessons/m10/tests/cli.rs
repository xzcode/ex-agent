use serde_json::{json,Value};
use std::{io::Write,process::{Command,Output,Stdio}};

fn run(input:&str,args:&[&str])->Output {
    let mut child=Command::new(env!("CARGO_BIN_EXE_ex-agent-m10"))
        .args(["--demo","--trace","--events"]).args(args)
        .env_remove("OPENAI_API_KEY").env("OPENAI_MODEL","demo-model")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}
fn records(bytes:&[u8],prefix:&str)->Vec<Value>{
    String::from_utf8_lossy(bytes).lines().filter_map(|l| {
        // A piped stdin does not echo the user-entered newline after You>.
        l.strip_prefix(prefix).or_else(|| l.strip_prefix("You> ")?.strip_prefix(prefix))
    })
        .map(|v|serde_json::from_str(v).unwrap()).collect()
}
fn summaries(output:&Output)->Vec<Value>{
    assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
    records(&output.stdout,"Summary: ")
}
fn requests(output:&Output)->Vec<Value>{records(&output.stderr,"request: ")}
fn events(output:&Output)->Vec<Value>{records(&output.stderr,"runtime_event: ")}
fn stat(s:&Value,key:&str)->u64{s["stats"][key].as_u64().unwrap()}

#[test]
fn chain_completes_and_emits_ordered_runtime_events() {
    let o=run("/chain\n/exit\n",&[]);
    let s=summaries(&o); let s=&s[0];
    assert_eq!(s["state"],"completed");
    assert_eq!(s["final_answer"],"[DEMO] 工具返回：600");
    assert_eq!(stat(s,"model_attempts"),3);
    assert_eq!(stat(s,"tool_successes"),2);
    assert_eq!(stat(s,"reported_total_tokens"),124);
    let e=events(&o);
    assert_eq!(e.len() as u64,s["event_count"].as_u64().unwrap());
    assert_eq!(e.first().unwrap()["state"],"preparing");
    assert_eq!(e.last().unwrap()["state"],"completed");
    for (i,event) in e.iter().enumerate(){assert_eq!(event["sequence"],(i+1) as u64);}
    let r=requests(&o);
    assert_eq!(r.len(),3);
    assert_eq!(r[2]["input"][5]["name"],"multiply");
    assert_eq!(r[0]["include"],json!(["reasoning.encrypted_content"]));
    assert!(String::from_utf8_lossy(&o.stdout).contains("工具返回：600"));
}

#[test]
fn retry_after_tool_resends_same_request_not_the_tool() {
    let o=run("/retry-after-tool\n/exit\n",&[]);
    let s=summaries(&o);let s=&s[0];
    assert_eq!(s["state"],"completed");
    assert_eq!(stat(s,"model_attempts"),3);
    assert_eq!(stat(s,"retries"),1);
    assert_eq!(stat(s,"tool_attempts"),1);
    assert_eq!(stat(s,"unreported_attempts"),1);
    assert_eq!(stat(s,"reported_total_tokens"),77);
    let r=requests(&o);
    assert_eq!(r[1],r[2]);
    assert_eq!(String::from_utf8_lossy(&o.stdout).matches("Tool result: 300").count(),1);
    assert!(events(&o).iter().any(|e|e["state"]=="retry_waiting"));
}

#[test]
fn retry_limit_attempt_budget_and_billing_errors_are_separate() {
    let o=run("/retry-exhausted\n/quota\n/exit\n",&["--max-retries","2"]);
    let s=summaries(&o);
    assert_eq!(s[0]["state"],"failed");
    assert_eq!(stat(&s[0],"model_attempts"),3);
    assert_eq!(stat(&s[0],"retries"),2);
    assert_eq!(s[1]["state"],"failed");
    assert_eq!(stat(&s[1],"model_attempts"),1);
    assert_eq!(stat(&s[1],"retries"),0);
    let o=run("/retry-exhausted\n/exit\n",&["--max-steps","2","--max-retries","5"]);
    let s=summaries(&o);
    assert_eq!(s[0]["state"],"stopped");
    assert_eq!(stat(&s[0],"model_attempts"),2);
}

#[test]
fn zero_retries_disables_retry_and_midstream_failure_is_never_retried() {
    let o=run("/retry\n/interrupt\n/feedback-fail\n/exit\n",&["--max-retries","0"]);
    let s=summaries(&o);
    assert_eq!(stat(&s[0],"model_attempts"),1);
    assert_eq!(stat(&s[0],"retries"),0);
    assert_eq!(stat(&s[1],"model_attempts"),1);
    assert_eq!(stat(&s[2],"tool_attempts"),1);
    let o=run("/interrupt\n/exit\n",&["--max-retries","5"]);
    let s=summaries(&o);
    assert_eq!(s[0]["state"],"failed");
    assert_eq!(stat(&s[0],"model_attempts"),1);
}

#[test]
fn budget_stops_before_pending_tool_and_clamps_output_cap() {
    let o=run("/chain\n/exit\n",&["--max-tokens","100","--max-output-tokens","80"]);
    let s=summaries(&o);let s=&s[0];
    assert_eq!(s["state"],"stopped");
    assert_eq!(stat(s,"model_attempts"),2);
    assert_eq!(stat(s,"tool_attempts"),1);
    assert_eq!(stat(s,"reported_total_tokens"),94);
    let r=requests(&o);
    assert_eq!(r[0]["max_output_tokens"],80);
    assert_eq!(r[1]["max_output_tokens"],53);
    let o=run("/tool\n/exit\n",&["--max-tokens","10"]);
    let s=summaries(&o);
    assert_eq!(s[0]["state"],"stopped");
    assert_eq!(stat(&s[0],"model_attempts"),0);
}

#[test]
fn missing_usage_is_not_zero_and_terminal_usage_is_preserved() {
    let o=run("/missing-usage\n/incomplete\n/exit\n",&["--max-tokens","100"]);
    let s=summaries(&o);
    assert_eq!(s[0]["state"],"stopped");
    assert_eq!(stat(&s[0],"unreported_attempts"),1);
    assert_eq!(stat(&s[0],"tool_attempts"),0);
    assert_eq!(s[1]["state"],"failed");
    assert_eq!(stat(&s[1],"reported_total_tokens"),28);
    assert_eq!(stat(&s[1],"unreported_attempts"),0);
}

#[test]
fn final_answer_may_cross_reported_threshold_without_more_actions() {
    let o=run("Hello\n/exit\n",&["--max-tokens","20"]);
    let s=summaries(&o);
    assert_eq!(s[0]["state"],"completed");
    assert_eq!(s[0]["reported_token_threshold_reached"],true);
    assert_eq!(stat(&s[0],"reported_total_tokens"),30);
    assert_eq!(requests(&o).len(),1);
}

#[test]
fn errors_feedback_and_recovery_still_work() {
    let o=run("/recover\n/exit\n",&[]);
    let s=summaries(&o);let s=&s[0];
    assert_eq!(s["state"],"completed");
    assert_eq!(stat(s,"tool_attempts"),2);
    assert_eq!(stat(s,"tool_successes"),1);
    assert_eq!(stat(s,"tool_failures"),1);
    assert_eq!(stat(s,"model_attempts"),3);
}

#[test]
fn duplicate_and_attempt_limit_stop_and_rollback_but_stats_survive_reset() {
    let o=run("/duplicate\n/loop\n/reset\nNext\n/stats\n/exit\n",&["--max-steps","3"]);
    let s=summaries(&o);
    assert_eq!(s[0]["state"],"stopped");
    assert_eq!(stat(&s[0],"tool_attempts"),1);
    assert_eq!(s[1]["state"],"stopped");
    assert_eq!(stat(&s[1],"tool_attempts"),2);
    assert_eq!(s[2]["state"],"completed");
    let r=requests(&o);
    assert_eq!(r.last().unwrap()["input"],json!([{"role":"user","content":"Next"}]));
    let session=records(&o.stdout,"Session stats: ");
    assert_eq!(session[0]["model_attempts"],6);
    assert_eq!(session[0]["tool_attempts"],3);
}

#[test]
fn invalid_configuration_is_rejected() {
    for args in [vec!["--max-steps","0"],vec!["--max-retries","-1"],
        vec!["--max-tokens","0"],vec!["--max-output-tokens","15"],vec!["--max-steps"]] {
        assert!(!run("",&args).status.success(),"{args:?}");
    }
}
