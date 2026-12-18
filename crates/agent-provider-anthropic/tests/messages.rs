use agent_core::{CancellationToken, ModelProvider};
use agent_protocol::*;
use agent_provider_anthropic::{
    encode_request, AnthropicProvider, MessagesStream, DEFAULT_API_VERSION,
};
use agent_provider_http::{Auth, HttpConfig, HttpTransport, SseDecoder, SseEvent};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const TOOL: &str = include_str!("fixtures/tool.sse");
const TEXT: &str = include_str!("fixtures/text.sse");

fn request() -> ModelRequest {
    ModelRequest {
        model: ModelRef {
            provider: ProviderKind::Anthropic,
            connection: "fixture-connection".into(),
            model: "fixture-claude".into(),
        },
        session_id: "fixture-session".into(),
        instructions: Some("Calculate using pure tools.".into()),
        history: vec![ConversationItem::User {
            text: "100+200".into(),
        }],
        tools: vec![ToolDefinition {
            name: "add".into(),
            description: "Add integers.".into(),
            input_schema: json!({"type":"object","properties":{"a":{"type":"integer"},"b":{"type":"integer"}},"required":["a","b"],"additionalProperties":false}),
        }],
        options: GenerationOptions {
            max_output_tokens: Some(256),
            parallel_tool_calls: false,
        },
    }
}

fn fixture_events(source: &str, chunk_size: usize) -> Vec<SseEvent> {
    let mut decoder = SseDecoder::new(64 * 1024);
    let mut events = Vec::new();
    for chunk in source.as_bytes().chunks(chunk_size) {
        events.extend(decoder.push(chunk).unwrap());
    }
    decoder.finish().unwrap();
    events
}

fn decode(source: &str, chunk_size: usize) -> Result<(ModelTurn, Vec<ModelEvent>), ModelError> {
    let mut parser = MessagesStream::new(&request(), DEFAULT_API_VERSION);
    let mut events = Vec::new();
    for event in fixture_events(source, chunk_size) {
        parser.push(event, &mut |e| events.push(e))?;
    }
    Ok((parser.finish()?, events))
}

#[test]
fn fragmented_utf8_tool_calls_cumulative_usage_and_terminal_boundary() {
    for chunk_size in [1, 2, 7, 47, TOOL.len()] {
        let (turn, events) = decode(TOOL, chunk_size).unwrap();
        assert_eq!(turn.stop_reason, StopReason::ToolCalls);
        assert_eq!(turn.text, "先计算。");
        assert_eq!(turn.calls.len(), 1);
        assert_eq!(turn.calls[0].id, "call_fixture_add");
        assert_eq!(
            serde_json::from_str::<Value>(&turn.calls[0].arguments).unwrap(),
            json!({"a":100,"b":200})
        );
        assert_eq!(turn.usage.input_tokens, Some(20));
        assert_eq!(turn.usage.output_tokens, Some(12));
        assert_eq!(turn.usage.total(), Some(32));
        assert_eq!(turn.usage.cached_input_tokens, Some(7));
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, ModelEvent::ToolCallReady { .. }))
                .count(),
            1
        );
        assert!(matches!(
            events[events.len() - 2],
            ModelEvent::ToolCallReady { .. }
        ));
        assert!(matches!(
            events.last(),
            Some(ModelEvent::Finished {
                reason: StopReason::ToolCalls
            })
        ));
    }
}

#[test]
fn replay_preserves_order_signatures_unknown_metadata_and_feedback() {
    let (turn, _) = decode(TOOL, 3).unwrap();
    let original = turn.replay.as_ref().unwrap().payload["content"].clone();
    assert_eq!(original[0]["signature"], "fixture-signature-not-valid-api");
    assert_eq!(original[0]["fixture_metadata"], "preserve-me");
    assert_eq!(original[1]["type"], "redacted_thinking");
    assert_eq!(original[3]["fixture_metadata"], "preserve-tool-metadata");
    let mut req = request();
    req.history.push(ConversationItem::Assistant {
        turn: Box::new(turn),
    });
    req.history.push(ConversationItem::ToolResult {
        result: ToolResult {
            call_id: "call_fixture_add".into(),
            name: "add".into(),
            is_error: false,
            output: json!({"value":300}),
        },
    });
    let body = encode_request(&req, DEFAULT_API_VERSION).unwrap();
    assert_eq!(body["messages"][1]["content"], original);
    assert_eq!(body["messages"][2]["role"], "user");
    assert_eq!(
        body["messages"][2]["content"][0]["tool_use_id"],
        "call_fixture_add"
    );
    assert_eq!(body["messages"][2]["content"][0]["is_error"], false);
    assert_eq!(body["tool_choice"]["disable_parallel_tool_use"], true);
    assert_eq!(body["max_tokens"], 256);
    assert_eq!(body["system"], "Calculate using pure tools.");
}

#[test]
fn replay_rejects_cross_connection_session_model_or_version() {
    let (turn, _) = decode(TEXT, 5).unwrap();
    for mutation in 0..4 {
        let mut req = request();
        req.history.push(ConversationItem::Assistant {
            turn: Box::new(turn.clone()),
        });
        let version = if mutation == 3 {
            "2023-06-01"
        } else {
            DEFAULT_API_VERSION
        };
        match mutation {
            0 => req.model.connection = "another".into(),
            1 => req.session_id = "another".into(),
            2 => req.model.model = "another".into(),
            _ => {}
        }
        assert_eq!(
            encode_request(&req, version).unwrap_err().kind,
            ErrorKind::InvalidRequest
        );
    }
}

#[test]
fn no_tool_is_ready_when_stream_ends_before_message_stop() {
    let mut parser = MessagesStream::new(&request(), DEFAULT_API_VERSION);
    let mut normalized = Vec::new();
    for event in fixture_events(TOOL, 11)
        .into_iter()
        .filter(|event| event.event.as_deref() != Some("message_stop"))
    {
        parser
            .push(event, &mut |event| normalized.push(event))
            .unwrap();
    }
    assert!(!normalized
        .iter()
        .any(|event| matches!(event, ModelEvent::ToolCallReady { .. })));
    let error = parser.finish().unwrap_err();
    assert_eq!(error.kind, ErrorKind::Protocol);
    assert_eq!(error.usage.unwrap().total(), Some(32));
}

#[test]
fn refusal_truncation_pause_and_unknown_stop_never_release_calls() {
    for (wire, expected) in [
        ("max_tokens", StopReason::OutputLimit),
        ("model_context_window_exceeded", StopReason::OutputLimit),
        ("refusal", StopReason::Refused),
        ("pause_turn", StopReason::Incomplete),
        (
            "future_reason",
            StopReason::ProviderOther("future_reason".into()),
        ),
    ] {
        let source = TOOL.replace(
            "\"stop_reason\":\"tool_use\"",
            &format!("\"stop_reason\":\"{wire}\""),
        );
        let (turn, events) = decode(&source, 13).unwrap();
        assert_eq!(turn.stop_reason, expected);
        assert!(turn.calls.is_empty());
        assert!(!events
            .iter()
            .any(|e| matches!(e, ModelEvent::ToolCallReady { .. })));
        assert_eq!(
            turn.replay.unwrap().payload["content"][3]["type"],
            "tool_use"
        );
    }
    assert!(decode(
        &TOOL.replace(
            "\"stop_reason\":\"tool_use\"",
            "\"stop_reason\":\"end_turn\""
        ),
        17
    )
    .is_err());
}

#[test]
fn malformed_arguments_bad_block_order_and_type_confusion_are_rejected() {
    let malformed = TOOL.replace("\\\"b\\\":200}", "\\\"b\\\":200");
    assert!(decode(&malformed, 9).is_err());
    assert!(decode(&TOOL.replace("\"index\":3", "\"index\":20"), 8).is_err());
    assert!(decode(
        &TOOL.replace("\"type\":\"text_delta\"", "\"type\":\"thinking_delta\""),
        8
    )
    .is_err());
    let mut events = fixture_events(TEXT, 40);
    let stop = events
        .iter()
        .position(|e| e.event.as_deref() == Some("content_block_stop"))
        .unwrap();
    let delta = events
        .iter()
        .find(|e| e.event.as_deref() == Some("content_block_delta"))
        .unwrap()
        .clone();
    events.insert(stop + 1, delta);
    let mut parser = MessagesStream::new(&request(), DEFAULT_API_VERSION);
    assert!(events
        .into_iter()
        .any(|e| parser.push(e, &mut |_| {}).is_err()));
}

#[test]
fn truncated_argument_json_reports_output_limit_after_final_usage() {
    let source = TOOL.replace("\\\"b\\\":200}", "\\\"b\\\":200").replace(
        "\"stop_reason\":\"tool_use\"",
        "\"stop_reason\":\"max_tokens\"",
    );
    let (turn, events) = decode(&source, 7).unwrap();
    assert_eq!(turn.stop_reason, StopReason::OutputLimit);
    assert_eq!(turn.usage.total(), Some(32));
    assert!(turn.calls.is_empty());
    assert!(turn.replay.is_none());
    assert!(!events
        .iter()
        .any(|e| matches!(e, ModelEvent::ToolCallReady { .. })));
}

#[test]
fn error_messages_are_sanitized_and_known_usage_is_kept() {
    let mut parser = MessagesStream::new(&request(), DEFAULT_API_VERSION);
    parser
        .push(fixture_events(TEXT, 99)[0].clone(), &mut |_| {})
        .unwrap();
    let error=parser.push(SseEvent {event:Some("error".into()),data:json!({"type":"error","error":{"type":"overloaded_error","message":"SECRET_TOKEN synthetic private input"}}).to_string(),..Default::default()},&mut|_|{}).unwrap_err();
    assert!(!error.to_string().contains("SECRET_TOKEN"));
    assert!(!error.retryable);
    assert_eq!(error.usage.unwrap().input_tokens, Some(30));
}

#[test]
fn tool_results_are_grouped_and_missing_or_duplicate_results_fail() {
    let mut req = request();
    req.options.parallel_tool_calls = true;
    req.history.push(ConversationItem::Assistant {
        turn: Box::new(ModelTurn {
            text: String::new(),
            calls: vec![
                ToolCall {
                    id: "c1".into(),
                    name: "add".into(),
                    arguments: "{\"a\":1,\"b\":2}".into(),
                },
                ToolCall {
                    id: "c2".into(),
                    name: "add".into(),
                    arguments: "{\"a\":3,\"b\":4}".into(),
                },
            ],
            stop_reason: StopReason::ToolCalls,
            usage: Usage::default(),
            replay: None,
        }),
    });
    assert!(encode_request(&req, DEFAULT_API_VERSION).is_err());
    for (id, failed) in [("c1", false), ("c2", true)] {
        req.history.push(ConversationItem::ToolResult {
            result: ToolResult {
                call_id: id.into(),
                name: "add".into(),
                is_error: failed,
                output: json!({"ok":!failed}),
            },
        });
    }
    let body = encode_request(&req, DEFAULT_API_VERSION).unwrap();
    assert_eq!(body["messages"].as_array().unwrap().len(), 3);
    assert_eq!(body["messages"][2]["content"].as_array().unwrap().len(), 2);
    assert_eq!(body["messages"][2]["content"][1]["is_error"], true);
    req.history.push(req.history.last().unwrap().clone());
    assert!(encode_request(&req, DEFAULT_API_VERSION).is_err());
}

#[test]
fn unknown_notifications_are_ignored_but_unknown_content_deltas_fail() {
    let prefix =
        "event: future_notification\ndata: {\"type\":\"future_notification\",\"ignored\":true}\n\n";
    assert_eq!(
        decode(&(prefix.to_string() + TEXT), 3).unwrap().0.text,
        "300"
    );
    assert_eq!(
        decode(&TEXT.replace("\"text_delta\"", "\"future_delta\""), 3)
            .unwrap_err()
            .kind,
        ErrorKind::Unsupported
    );
}

#[test]
fn malformed_cache_counter_does_not_become_zero_usage() {
    let source = TOOL.replace(
        "\"cache_read_input_tokens\":7",
        "\"cache_read_input_tokens\":-7",
    );
    let (turn, _) = decode(&source, 5).unwrap();
    assert_eq!(turn.usage.input_tokens, None);
    assert_eq!(turn.usage.output_tokens, Some(12));
    assert_eq!(turn.usage.total(), None);
}

#[tokio::test]
async fn cancellation_prevents_a_model_request() {
    let transport = HttpTransport::new(
        HttpConfig {
            base_url: "http://127.0.0.1:9/v1/".into(),
            api_key_env: None,
            allow_insecure_localhost: true,
            timeout_ms: 1000,
            max_event_bytes: 65536,
            max_response_bytes: 1024 * 1024,
        },
        Auth::None,
    )
    .unwrap();
    let provider = AnthropicProvider::new(transport);
    let cancel = CancellationToken::new();
    cancel.cancel();
    let error = provider
        .generate(&request(), &cancel, &mut |_| {})
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled);
}

async fn serve_fixtures(fixtures: Vec<String>) -> (String, tokio::task::JoinHandle<Vec<Value>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/v1/", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        let mut requests = Vec::new();
        for fixture in fixtures {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            let (header_end, content_length) = loop {
                let mut buffer = [0u8; 2048];
                let count = socket.read(&mut buffer).await.unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
                assert!(bytes.len() < 1024 * 1024);
                if let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                    let headers = std::str::from_utf8(&bytes[..end]).unwrap();
                    assert!(headers.starts_with("POST /v1/messages HTTP/1.1"));
                    assert!(headers
                        .to_ascii_lowercase()
                        .contains(&format!("anthropic-version: {DEFAULT_API_VERSION}")));
                    let length: usize = headers
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse().unwrap())
                        })
                        .unwrap();
                    break (end + 4, length);
                }
            };
            while bytes.len() < header_end + content_length {
                let mut buffer = [0u8; 2048];
                let count = socket.read(&mut buffer).await.unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
            }
            requests.push(
                serde_json::from_slice(&bytes[header_end..header_end + content_length]).unwrap(),
            );
            let headers = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", fixture.len());
            socket.write_all(headers.as_bytes()).await.unwrap();
            for chunk in fixture.as_bytes().chunks(31) {
                socket.write_all(chunk).await.unwrap();
            }
        }
        requests
    });
    (base_url, task)
}

fn runtime(base_url: String) -> agent_core::Runtime {
    let transport = HttpTransport::new(
        HttpConfig {
            base_url,
            api_key_env: None,
            allow_insecure_localhost: true,
            timeout_ms: 2000,
            max_event_bytes: 65536,
            max_response_bytes: 1024 * 1024,
        },
        Auth::None,
    )
    .unwrap();
    let req = request();
    agent_core::Runtime::new(
        req.model,
        req.session_id,
        req.instructions,
        Arc::new(AnthropicProvider::new(transport)),
        Arc::new(agent_tools::ToolRegistry::with_builtins()),
        agent_core::RuntimeConfig {
            max_output_tokens: Some(256),
            ..Default::default()
        },
    )
    .unwrap()
}

#[tokio::test]
async fn same_runtime_executes_real_registry_and_replays_exact_message_over_http() {
    let (base_url, server) = serve_fixtures(vec![TOOL.into(), TEXT.into()]).await;
    let mut runtime = runtime(base_url);
    let report = tokio::time::timeout(
        Duration::from_secs(5),
        runtime.run("100+200", &CancellationToken::new(), &mut |_| {}),
    )
    .await
    .unwrap();
    assert_eq!(report.status, agent_core::RunStatus::Completed);
    assert_eq!(report.final_answer.as_deref(), Some("300"));
    assert_eq!(report.stats.attempts, 2);
    assert_eq!(report.stats.tool_attempts, 1);
    assert_eq!(report.stats.tool_successes, 1);
    assert_eq!(report.stats.reported_total_tokens, 66);
    let bodies = tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(bodies.len(), 2);
    assert_eq!(
        bodies[1]["messages"][1]["content"],
        decode(TOOL, 1).unwrap().0.replay.unwrap().payload["content"]
    );
    let feedback: Value = serde_json::from_str(
        bodies[1]["messages"][2]["content"][0]["content"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(feedback["value"], 300);
    assert_eq!(
        bodies[1]["messages"][2]["content"][0]["tool_use_id"],
        "call_fixture_add"
    );
}

#[tokio::test]
async fn incomplete_http_message_never_executes_a_locally_completed_tool() {
    let partial = TOOL
        .split("event: message_stop")
        .next()
        .unwrap()
        .to_string();
    let (base_url, server) = serve_fixtures(vec![partial]).await;
    let mut runtime = runtime(base_url);
    let report = tokio::time::timeout(
        Duration::from_secs(5),
        runtime.run("100+200", &CancellationToken::new(), &mut |_| {}),
    )
    .await
    .unwrap();
    assert_eq!(report.status, agent_core::RunStatus::Failed);
    assert_eq!(report.stats.tool_attempts, 0);
    assert_eq!(report.stats.attempts, 1);
    assert_eq!(report.stats.reported_total_tokens, 32);
    assert_eq!(server.await.unwrap().len(), 1);
}
