//! Interpret SSE JSON events and print text as it arrives.
use crate::sse::SseDecoder;
use crate::retry::ModelFailure;
use crate::tools::{ToolCall, extract_call};
use reqwest::Client;
use serde_json::{json, Value};
use std::{collections::HashMap, error::Error, io::{self, Write}};

const URL: &str = "https://api.openai.com/v1/responses";

pub struct Answer {
    pub text: String,
    pub usage: Value,
    pub call: Option<ToolCall>,
    pub output: Vec<Value>,
}

#[derive(Default)]
struct StreamState {
    provisional: String,
    completed_reasoning: HashMap<String, Value>,
}

impl StreamState {
    // None = the stream is still in progress. Only completed yields an Answer.
    fn event(
        &mut self,
        data: &str,
        mut emit: impl FnMut(&str) -> io::Result<()>,
    ) -> Result<Option<Answer>, Box<dyn Error>> {
        if data == "[DONE]" {
            return Err("Stream ended without response.completed.".into());
        }
        let event: Value = serde_json::from_str(data)?;
        match event["type"].as_str().ok_or("Missing SSE event type.")? {
            "response.output_text.delta" => {
                let delta = event["delta"].as_str().ok_or("Missing text delta.")?;
                self.provisional.push_str(delta);
                emit(delta)?;
            }
            "response.output_item.done" => {
                let item = &event["item"];
                if item["type"] == "reasoning" {
                    if let Some(id) = item["id"].as_str() {
                        self.completed_reasoning.insert(id.to_owned(), item.clone());
                    }
                }
            }
            "response.completed" => {
                let response = &event["response"];
                if response["status"].as_str() != Some("completed") {
                    return Err("Completion event has a non-completed status.".into());
                }
                // Use final response output as authoritative history; do not add
                // output_text.done or final text to the already printed deltas.
                let text = extract_text(response);
                let call = extract_call(response)?;
                let mut output = response["output"].as_array()
                    .ok_or("Missing completed output array.")?.clone();
                // The completed reasoning item is the replay source for
                // streamed encrypted reasoning. Keep original output order.
                for item in &mut output {
                    if item["type"] == "reasoning" {
                        if let Some(done) = item["id"].as_str()
                            .and_then(|id| self.completed_reasoning.get(id)) {
                            if done["encrypted_content"].as_str().is_some_and(|s| !s.is_empty()) {
                                *item = done.clone();
                            }
                        }
                    }
                }
                if text.is_empty() && call.is_none() {
                    return Err("Completed response contains neither text nor function_call.".into());
                }
                if !text.is_empty() && self.provisional != text {
                    emit("\n[Final text] ")?;
                    emit(&text)?;
                }
                return Ok(Some(Answer { text, usage: response["usage"].clone(), call, output }));
            }
            "response.failed" | "response.incomplete" | "error" => {
                return Err(Box::new(ModelFailure::terminal(
                    format!("Terminal SSE event: {}", event["type"]),
                    event["response"]["usage"].as_object().map(|_| event["response"]["usage"].clone())
                )));
            }
            _ => {} // Lifecycle events and tool/other events aren't text deltas.
        }
        Ok(None)
    }
}

pub async fn ask_model(
    client: &Client,
    key: &str,
    request: &Value,
    trace: bool,
) -> Result<Answer, Box<dyn Error>> {
    let mut response = client.post(URL)
        .bearer_auth(key)
        .header("Accept", "text/event-stream")
        .json(request)
        .send()
        .await
        .map_err(|error| -> Box<dyn Error> {
            if error.is_connect() {
                Box::new(ModelFailure::transient("Connection failed before response.", std::time::Duration::ZERO))
            } else {
                Box::new(error)
            }
        })?;
    let status = response.status();
    if !status.is_success() {
        let retry_after = response.headers().get(reqwest::header::RETRY_AFTER)
            .map(|v| v.to_str().unwrap_or("").to_owned());
        let body = response.text().await.unwrap_or_default();
        if trace {
            eprintln!("API error: {}", body.replace(key, "[REDACTED]"));
        }
        return Err(Box::new(ModelFailure::http(status.as_u16(), retry_after.as_deref(), &body)));
    }
    let content_type = response.headers().get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok()).unwrap_or("");
    if !content_type.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("text/event-stream") {
        return Err("Expected Content-Type: text/event-stream.".into());
    }
    if trace {
        eprintln!("HTTP status: {status}");
    }

    let mut decoder = SseDecoder::new();
    let mut state = StreamState::default();
    // chunk().await waits for available response bytes, not an entire answer.
    while let Some(chunk) = response.chunk().await? {
        if let Some(answer) = consume(&mut decoder, &mut state, &chunk, trace, Some(key))? {
            return Ok(answer);
        }
    }
    Err("Interrupted stream: missing response.completed.".into())
}

fn consume(
    decoder: &mut SseDecoder,
    state: &mut StreamState,
    bytes: &[u8],
    trace: bool,
    key: Option<&str>,
) -> Result<Option<Answer>, Box<dyn Error>> {
    for data in decoder.feed(bytes)? {
        if trace {
            let safe = match key {
                Some(key) => data.replace(key, "[REDACTED]"),
                None => data.clone(),
            };
            eprintln!("event: {safe}");
        }
        if let Some(answer) = state.event(&data, |delta| {
            print!("{delta}");
            io::stdout().flush()
        })? {
            return Ok(Some(answer));
        }
    }
    Ok(None)
}

// Offline, deterministic fixture generator. Usage is fictional and deliberately
// labeled; a demo answer isn't a prediction about the actual model.
pub fn demo_next(
    prompt: &str, step: usize, previous: Option<&Value>, trace: bool, number: u64,
) -> Result<Answer, Box<dyn Error>> {
    if step == 1 {
        let scenario = match prompt {
            "/chain" | "/loop" | "/duplicate" | "/missing-usage" => "/tool",
            "/recover" => "/bad-tool",
            other => other,
        };
        let mut events = if matches!(scenario, "/tool" | "/multiply" | "/uppercase" |
            "/unknown-tool" | "/bad-tool" | "/tool-interrupt" | "/feedback-fail") {
            tool_demo_events(scenario, number)
        } else {
            text_demo_events(scenario, &format!("[DEMO] 收到：{prompt}"), number)
        };
        if prompt == "/missing-usage" {
            if let Some(event) = events.last_mut() {
                event["response"]["usage"] = Value::Null;
            }
        }
        if prompt == "/incomplete" {
            events.pop();
            events.push(json!({"type":"response.incomplete","response":{
                "status":"incomplete","usage":{"input_tokens":20,"output_tokens":8,"total_tokens":28}
            }}));
        }
        return replay_demo_events(events, trace);
    }

    let item = previous.filter(|v| v["type"] == "function_call_output")
        .ok_or("Missing previous tool result.")?;
    let payload: Value = serde_json::from_str(
        item["output"].as_str().ok_or("Missing tool output string.")?
    )?;

    if prompt == "/feedback-fail" {
        return replay_demo_events(text_demo_events("/interrupt", "[DEMO] Partial feedback", number), trace);
    }

    // These deterministic scenarios stand in for a model's next decision.
    // The chain's second call depends on the actual first tool result.
    if prompt == "/chain" && step == 2 && payload["ok"] == true {
        let a = payload["value"].as_i64().ok_or("Expected integer from the previous tool.")?;
        let args = json!({"a":a,"b":2}).to_string();
        return replay_demo_events(call_demo_events("multiply", &args, number, false), trace);
    }
    if prompt == "/recover" && step == 2 && payload["ok"] == false {
        return replay_demo_events(tool_demo_events("/tool", number), trace);
    }
    if prompt == "/loop" {
        return replay_demo_events(tool_demo_events("/tool", number), trace);
    }
    if prompt == "/duplicate" {
        // Replay the prior call ID to test duplicate prevention.
        let previous_number = item["call_id"].as_str()
            .and_then(|id| id.strip_prefix("call_demo_"))
            .ok_or("Unexpected demo call ID.")?.parse::<u64>()?;
        return replay_demo_events(tool_demo_events("/tool", previous_number), trace);
    }

    let text = if payload["ok"] == true {
        format!("[DEMO] 工具返回：{}", payload["value"])
    } else {
        format!("[DEMO] 工具失败：{}", payload["error"].as_str().unwrap_or("Unknown error"))
    };
    replay_demo_events(text_demo_events(prompt, &text, number), trace)
}

fn text_demo_events(prompt: &str, text: &str, number: u64) -> Vec<Value> {
    let mut events = vec![
        json!({"type":"response.created"}),
    ];
    // Character boundaries are valid UTF-8 here; wire replay deliberately
    // fragments the resulting bytes separately.
    let mid = text.char_indices().nth(text.chars().count() / 2)
        .map(|(i, _)| i).unwrap_or(0);
    for delta in [&text[..mid], &text[mid..]] {
        events.push(json!({"type":"response.output_text.delta","delta":delta}));
    }
    events.push(json!({"type":"response.output_text.done","text":text}));
    if prompt == "/fail" {
        events.push(json!({"type":"response.failed"}));
    } else if prompt != "/interrupt" {
        events.push(json!({
            "type":"response.completed",
            "response":{
                "status":"completed",
                "output":[{
                    "type":"message", "id":format!("msg_demo_{number}"),
                    "role":"assistant", "status":"completed", "phase":"final_answer",
                    "content":[{"type":"output_text","text":text,"annotations":[]}]
                }],
                "usage":{"input_tokens":20,"output_tokens":10,"total_tokens":30}
            }
        }));
    }
    events
}

fn tool_demo_events(prompt: &str, number: u64) -> Vec<Value> {
    let (name, arguments) = match prompt {
        "/multiply" => ("multiply", r#"{"a":6,"b":7}"#),
        "/uppercase" => ("uppercase", r#"{"text":"Rust"}"#),
        "/unknown-tool" => ("not_registered", r#"{"a":100,"b":200}"#),
        "/bad-tool" => ("add", r#"{"a":"oops","b":200}"#),
        _ => ("add", r#"{"a":100,"b":200}"#),
    };
    call_demo_events(name, arguments, number, prompt == "/tool-interrupt")
}

fn call_demo_events(name: &str, arguments: &str, number: u64, interrupted: bool) -> Vec<Value> {
    let id = format!("fc_demo_{number}");
    let call_id = format!("call_demo_{number}");
    let reasoning_id = format!("rs_demo_{number}");
    let reasoning = json!({"type":"reasoning","id":reasoning_id,"summary":[],
        "encrypted_content":"demo-opaque-not-real"});
    let item = json!({
        "type":"function_call", "id":id, "call_id":call_id,
        "name":name, "arguments":arguments, "status":"completed"
    });
    let mut events = vec![
        json!({"type":"response.created"}),
        json!({"type":"response.output_item.done","output_index":0,"item":reasoning}),
        json!({"type":"response.output_item.added","output_index":1,
            "item":{"type":"function_call","id":id,"call_id":call_id,
                "name":name,"arguments":"","status":"in_progress"}}),
    ];
    let mid = arguments.char_indices().nth(arguments.chars().count()/2)
        .map(|(i,_)| i).unwrap_or(0);
    for part in [&arguments[..mid], &arguments[mid..]] {
        events.push(json!({
            "type":"response.function_call_arguments.delta",
            "item_id":id,"output_index":1,"delta":part
        }));
    }
    events.push(json!({
        "type":"response.function_call_arguments.done",
        "item_id":id,"output_index":1,"arguments":arguments
    }));
    events.push(json!({"type":"response.output_item.done","output_index":1,"item":item}));
    if !interrupted {
        events.push(json!({
            "type":"response.completed",
            "response":{"status":"completed","output":[reasoning,item],
                "usage":{"input_tokens":35,"output_tokens":12,"total_tokens":47}}
        }));
    }
    events
}

fn replay_demo_events(events: Vec<Value>, trace: bool) -> Result<Answer, Box<dyn Error>> {
    let mut wire = String::from(": demo keepalive\r\n\r\n");
    for event in events {
        wire.push_str(&format!("event: {}\r\ndata: {event}\r\n\r\n", event["type"].as_str().unwrap()));
    }
    let mut decoder = SseDecoder::new();
    let mut state = StreamState::default();
    // Simulate arbitrary network boundaries, including split Chinese characters.
    for bytes in wire.as_bytes().chunks(7) {
        if let Some(answer) = consume(&mut decoder, &mut state, bytes, trace, None)? {
            return Ok(answer);
        }
    }
    Err("Interrupted stream: missing response.completed.".into())
}

fn extract_text(response: &Value) -> String {
    let mut parts = Vec::new();
    for item in response["output"].as_array().into_iter().flatten() {
        if item["type"].as_str() != Some("message") {
            continue;
        }
        for part in item["content"].as_array().into_iter().flatten() {
            if part["type"].as_str() == Some("output_text") {
                if let Some(text) = part["text"].as_str() {
                    parts.push(text);
                }
            }
        }
    }
    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deltas_print_once_and_only_completed_commits() {
        let mut state = StreamState::default();
        let mut printed = String::new();
        let mut emit = |s: &str| { printed.push_str(s); Ok(()) };
        for event in [
            json!({"type":"response.created"}),
            json!({"type":"response.output_text.delta","delta":"你好"}),
            json!({"type":"response.output_text.delta","delta":" Rust"}),
            json!({"type":"response.output_text.done","text":"你好 Rust"}),
        ] {
            assert!(state.event(&event.to_string(), &mut emit).unwrap().is_none());
        }
        let final_event = json!({
            "type":"response.completed",
            "response":{"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"你好 Rust"}]}],"usage":{"total_tokens":17}}
        });
        let answer = state.event(&final_event.to_string(), &mut emit).unwrap().unwrap();
        assert_eq!(printed, "你好 Rust");
        assert_eq!(answer.text, printed);
        assert_eq!(answer.usage["total_tokens"], 17);
    }

    #[test]
    fn terminal_failures_are_not_answers() {
        for kind in ["response.failed", "response.incomplete", "error"] {
            let event = json!({"type":kind});
            assert!(StreamState::default().event(&event.to_string(), |_| Ok(())).is_err());
        }
        assert!(StreamState::default().event("[DONE]", |_| Ok(())).is_err());
        assert!(StreamState::default().event("not JSON", |_| Ok(())).is_err());
    }

    #[test]
    fn final_response_must_be_completed_and_contain_text() {
        for response in [json!({"status":"incomplete"}), json!({"status":"completed","output":[]})] {
            let event = json!({"type":"response.completed","response":response});
            assert!(StreamState::default().event(&event.to_string(), |_| Ok(())).is_err());
        }
    }

    #[test]
    fn canonical_final_text_is_saved_if_different_from_deltas() {
        let mut state = StreamState::default();
        let mut printed = String::new();
        let event = json!({"type":"response.completed","response":{"status":"completed","output":[{"type":"message","content":[{"type":"output_text","text":"Final"}]}],"usage":null}});
        let answer = state.event(&event.to_string(), |s| { printed.push_str(s); Ok(()) }).unwrap().unwrap();
        assert_eq!(answer.text, "Final");
        assert!(printed.contains("[Final text] Final"));
        assert!(answer.usage.is_null());
    }
}


#[cfg(test)]
mod replay_tests {
    use super::*;

    #[test]
    fn completed_output_keeps_order_and_fills_missing_encrypted_reasoning() {
        let mut state = StreamState::default();
        let done = json!({"type":"response.output_item.done","item":{
            "type":"reasoning","id":"rs_1","summary":[],"encrypted_content":"opaque-demo"
        }});
        assert!(state.event(&done.to_string(), |_| Ok(())).unwrap().is_none());
        let call = json!({"type":"function_call","id":"fc_1","call_id":"call_1",
            "name":"add","arguments":"{\"a\":1,\"b\":2}","status":"completed"});
        let event = json!({"type":"response.completed","response":{
            "status":"completed","output":[
                {"type":"reasoning","id":"rs_1","summary":[]},
                call
            ],"usage":null
        }});
        let answer = state.event(&event.to_string(), |_| Ok(())).unwrap().unwrap();
        assert_eq!(answer.output[0]["encrypted_content"], "opaque-demo");
        assert_eq!(answer.output[1], call);
        assert_eq!(answer.call.unwrap().call_id, "call_1");
    }
}
