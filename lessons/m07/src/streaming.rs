//! Interpret SSE JSON events and print text as it arrives.
use crate::sse::SseDecoder;
use crate::tools::{ToolCall, extract_call};
use reqwest::Client;
use serde_json::{json, Value};
use std::{error::Error, io::{self, Write}};

const URL: &str = "https://api.openai.com/v1/responses";

pub struct Answer {
    pub text: String,
    pub usage: Value,
    pub call: Option<ToolCall>,
}

#[derive(Default)]
struct StreamState {
    provisional: String,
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
            "response.completed" => {
                let response = &event["response"];
                if response["status"].as_str() != Some("completed") {
                    return Err("Completion event has a non-completed status.".into());
                }
                // Use final response output as authoritative history; do not add
                // output_text.done or final text to the already printed deltas.
                let text = extract_text(response);
                let call = extract_call(response)?;
                if text.is_empty() && call.is_none() {
                    return Err("Completed response contains neither text nor function_call.".into());
                }
                if !text.is_empty() && self.provisional != text {
                    emit("\n[Final text] ")?;
                    emit(&text)?;
                }
                return Ok(Some(Answer { text, usage: response["usage"].clone(), call }));
            }
            "response.failed" | "response.incomplete" | "error" => {
                return Err(format!("Terminal SSE event: {}", event["type"]).into());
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
        .await?;
    let status = response.status();
    if !status.is_success() {
        if trace {
            let body = response.text().await?;
            eprintln!("API error: {}", body.replace(key, "[REDACTED]"));
        }
        return Err(format!("HTTP {status}; use --trace for details.").into());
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
pub fn demo_stream(prompt: &str, trace: bool) -> Result<Answer, Box<dyn Error>> {
    if matches!(prompt, "/tool" | "/multiply" | "/uppercase" | "/unknown-tool" | "/bad-tool" | "/tool-interrupt") {
        return replay_demo_events(tool_demo_events(prompt), trace);
    }
    let prefix = "[DEMO] 收到：";
    let text = format!("{prefix}{prompt}");
    let mut events = vec![
        json!({"type":"response.created"}),
        json!({"type":"response.output_text.delta","delta":prefix}),
        json!({"type":"response.output_text.delta","delta":prompt}),
        json!({"type":"response.output_text.done","text":text}),
    ];
    if prompt == "/fail" {
        events.push(json!({"type":"response.failed"}));
    } else if prompt != "/interrupt" {
        events.push(json!({
            "type":"response.completed",
            "response":{
                "status":"completed",
                "output":[{"type":"message","content":[{"type":"output_text","text":text}]}],
                "usage":{"input_tokens":20,"output_tokens":10,"total_tokens":30}
            }
        }));
    }
    replay_demo_events(events, trace)
}

fn tool_demo_events(prompt: &str) -> Vec<Value> {
    let (name, parts) = match prompt {
        "/multiply" => ("multiply", [r#"{"a":6,"#, r#""b":7}"#]),
        "/uppercase" => ("uppercase", [r#"{"text":"#, r#""Rust"}"#]),
        "/unknown-tool" => ("not_registered", [r#"{"a":100,"#, r#""b":200}"#]),
        "/bad-tool" => ("add", [r#"{"a":"oops","#, r#""b":200}"#]),
        _ => ("add", [r#"{"a":100,"#, r#""b":200}"#]),
    };
    let arguments = parts.concat();
    let item = json!({
        "type":"function_call", "id":"fc_demo", "call_id":"call_demo",
        "name":name, "arguments":arguments, "status":"completed"
    });
    let mut events = vec![
        json!({"type":"response.created"}),
        json!({"type":"response.output_item.added","output_index":0,
            "item":{"type":"function_call","id":"fc_demo","call_id":"call_demo",
                "name":name,"arguments":"","status":"in_progress"}}),
    ];
    for part in parts {
        events.push(json!({
            "type":"response.function_call_arguments.delta",
            "item_id":"fc_demo","output_index":0,"delta":part
        }));
    }
    events.push(json!({
        "type":"response.function_call_arguments.done",
        "item_id":"fc_demo","output_index":0,"arguments":arguments
    }));
    events.push(json!({"type":"response.output_item.done","output_index":0,"item":item}));
    if prompt != "/tool-interrupt" {
        events.push(json!({
            "type":"response.completed",
            "response":{"status":"completed","output":[item],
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
