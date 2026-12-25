use agent_core::{CancellationToken, ModelProvider};
use agent_protocol::*;
use agent_provider_http::{Auth, HttpConfig, HttpTransport, SseDecoder, SseEvent, StreamControl};
use agent_provider_openai::{request_body, ResponsesProvider, ResponsesStream};
use serde_json::{json, Value};

const CHAIN: [&str; 3] = [
    include_str!("fixtures/chain-1.sse"),
    include_str!("fixtures/chain-2.sse"),
    include_str!("fixtures/chain-3.sse"),
];
fn request() -> ModelRequest {
    ModelRequest {
        model: ModelRef {
            provider: ProviderKind::OpenAiResponses,
            connection: "fixture".into(),
            model: "fixture-model".into(),
        },
        session_id: "session-fixture".into(),
        instructions: Some("Calculate using pure tools".into()),
        history: vec![ConversationItem::User {
            text: "(100+200)*2".into(),
        }],
        tools: vec![ToolDefinition {
            name: "add".into(),
            description: "Add".into(),
            input_schema: json!({"type":"object","properties":{"a":{"type":"integer"},"b":{"type":"integer"}},"required":["a","b"],"additionalProperties":false}),
        }],
        options: GenerationOptions {
            max_output_tokens: Some(256),
            ..Default::default()
        },
    }
}
fn event(value: Value) -> SseEvent {
    SseEvent {
        data: value.to_string(),
        ..Default::default()
    }
}
fn parse(req: &ModelRequest, source: &str, chunk_size: usize) -> (ModelTurn, Vec<ModelEvent>) {
    let mut decoder = SseDecoder::new(1_048_576);
    let mut stream = ResponsesStream::new(req);
    let mut events = Vec::new();
    let mut terminal = false;
    for bytes in source.as_bytes().chunks(chunk_size) {
        for event in decoder.push(bytes).unwrap() {
            assert!(!terminal);
            terminal = stream.push(event, &mut |e| events.push(e)).unwrap() == StreamControl::Done;
        }
    }
    decoder.finish().unwrap();
    (stream.finish().unwrap(), events)
}

#[test]
fn dependent_tool_fixture_round_trip_preserves_final_reasoning_and_phase() {
    for chunk_size in [1, 7, 4096] {
        let mut req = request();
        let (first, events) = parse(&req, CHAIN[0], chunk_size);
        assert_eq!(first.calls[0].name, "add");
        assert_eq!(first.calls[0].arguments, "{\"a\":100,\"b\":200}");
        assert_eq!(first.usage.total(), Some(15));
        assert_eq!(first.usage.cached_input_tokens, Some(2));
        assert!(events
            .iter()
            .any(|e| matches!(e, ModelEvent::ToolCallReady { .. })));
        let call = first.calls[0].clone();
        req.history.push(ConversationItem::Assistant {
            turn: Box::new(first),
        });
        req.history.push(ConversationItem::ToolResult {
            result: ToolResult {
                call_id: call.id,
                name: call.name,
                is_error: false,
                output: json!(300),
            },
        });
        let body = request_body(&req).unwrap();
        assert_eq!(
            body["input"][1]["encrypted_content"],
            "fixture-opaque-completed"
        );
        assert_eq!(body["input"][3]["call_id"], "call_fixture_1");
        let feedback: Value =
            serde_json::from_str(body["input"][3]["output"].as_str().unwrap()).unwrap();
        assert_eq!(feedback["value"], 300);
        let (second, _) = parse(&req, CHAIN[1], chunk_size);
        assert_eq!(second.calls[0].arguments, "{\"a\":300,\"b\":2}");
        let call = second.calls[0].clone();
        req.history.push(ConversationItem::Assistant {
            turn: Box::new(second),
        });
        req.history.push(ConversationItem::ToolResult {
            result: ToolResult {
                call_id: call.id,
                name: call.name,
                is_error: false,
                output: json!(600),
            },
        });
        let (last, _) = parse(&req, CHAIN[2], chunk_size);
        assert_eq!(last.text, "结果是 600。");
        assert_eq!(last.stop_reason, StopReason::FinalAnswer);
        assert_eq!(
            last.replay.unwrap().payload["output"][0]["phase"],
            "final_answer"
        );
    }
}

#[test]
fn local_done_never_releases_call_before_response_completion() {
    let mut decoder = SseDecoder::new(10_000);
    let events = decoder.push(CHAIN[0].as_bytes()).unwrap();
    let mut stream = ResponsesStream::new(&request());
    let mut emitted = Vec::new();
    for event in events.into_iter().take(8) {
        assert_eq!(
            stream.push(event, &mut |e| emitted.push(e)).unwrap(),
            StreamControl::Continue
        );
    }
    assert!(!emitted
        .iter()
        .any(|e| matches!(e, ModelEvent::ToolCallReady { .. })));
    assert!(stream.finish().is_err());
}

#[test]
fn incomplete_refusal_failure_and_empty_success_are_distinct() {
    let req = request();
    let response = json!({"id":"r","status":"incomplete","output":[{"type":"function_call","status":"completed","call_id":"c","name":"add","arguments":"{}"}],
        "incomplete_details":{"reason":"max_output_tokens"},"usage":{"input_tokens":3,"output_tokens":4,"total_tokens":7}});
    let mut stream = ResponsesStream::new(&req);
    let mut events = Vec::new();
    stream
        .push(
            event(json!({"type":"response.incomplete","response":response})),
            &mut |e| events.push(e),
        )
        .unwrap();
    let turn = stream.finish().unwrap();
    assert_eq!(turn.stop_reason, StopReason::OutputLimit);
    assert!(turn.calls.is_empty());
    assert_eq!(turn.usage.total(), Some(7));
    assert!(!events
        .iter()
        .any(|e| matches!(e, ModelEvent::ToolCallReady { .. })));
    let mut stream = ResponsesStream::new(&req);
    stream.push(event(json!({"type":"response.completed","response":{"id":"r","status":"completed","output":[{"type":"message","status":"completed","content":[{"type":"refusal","refusal":"No"}]}]}})),&mut |_|{}).unwrap();
    assert_eq!(stream.finish().unwrap().stop_reason, StopReason::Refused);
    let mut stream = ResponsesStream::new(&req);
    let error=stream.push(event(json!({"type":"response.failed","response":{"error":{"message":"private-secret"},"usage":{"total_tokens":9}}})),&mut |_|{}).unwrap_err();
    assert_eq!(error.usage.unwrap().total(), Some(9));
    assert!(!error.message.contains("private-secret"));
    assert!(!error.retryable);
    let mut stream = ResponsesStream::new(&req);
    assert!(stream.push(event(json!({"type":"response.completed","response":{"id":"r","status":"completed","output":[]}})),&mut |_|{}).is_err());
}

#[test]
fn rejects_scope_mismatch_and_does_not_mutate_replay() {
    let mut req = request();
    let (turn, _) = parse(&req, CHAIN[0], 7);
    req.history.push(ConversationItem::Assistant {
        turn: Box::new(turn),
    });
    let original = req.clone();
    request_body(&req).unwrap();
    assert_eq!(req, original);
    for scope in ["provider", "connection", "model", "session"] {
        let mut changed = req.clone();
        match scope {
            "provider" => changed.model.provider = ProviderKind::Anthropic,
            "connection" => changed.model.connection = "other".into(),
            "model" => changed.model.model = "other".into(),
            _ => changed.session_id = "other".into(),
        }
        assert!(request_body(&changed).is_err());
    }
}

#[test]
fn missing_usage_remains_unknown_and_invalid_arguments_are_executor_feedback() {
    let mut stream = ResponsesStream::new(&request());
    stream.push(event(json!({"type":"response.completed","response":{"id":"r","status":"completed","output":[{"type":"function_call","call_id":"c","name":"add","arguments":"not JSON"}]}})),&mut |_|{}).unwrap();
    let turn = stream.finish().unwrap();
    assert_eq!(turn.usage.source, UsageSource::Unknown);
    assert_eq!(turn.usage.total(), None);
    assert_eq!(turn.calls[0].arguments, "not JSON");
}

#[test]
fn rejects_same_part_delta_after_done_but_allows_another_part() {
    let mut stream = ResponsesStream::new(&request());
    stream
        .push(
            event(json!({"type":"response.output_text.done","item_id":"m","content_index":0})),
            &mut |_| {},
        )
        .unwrap();
    assert!(stream.push(event(json!({"type":"response.output_text.delta","item_id":"m","content_index":1,"delta":"ok"})),&mut |_|{}).is_ok());
    assert!(stream.push(event(json!({"type":"response.output_text.delta","item_id":"m","content_index":0,"delta":"bad"})),&mut |_|{}).is_err());
}

#[test]
fn request_serializes_outputs_and_cap_without_vendor_fields_in_protocol() {
    let body = request_body(&request()).unwrap();
    assert_eq!(body["stream"], true);
    assert_eq!(body["store"], false);
    assert_eq!(body["max_output_tokens"], 256);
    assert_eq!(body["tools"][0]["type"], "function");
    assert_eq!(body["tools"][0]["name"], "add");
    assert_eq!(body["parallel_tool_calls"], false);
    assert!(body.get("reasoning").is_none());
}

#[tokio::test]
async fn cancellation_is_checked_before_network() {
    let transport = HttpTransport::new(
        HttpConfig {
            base_url: "http://127.0.0.1:1/v1".into(),
            allow_insecure_localhost: true,
            ..Default::default()
        },
        Auth::None,
    )
    .unwrap();
    let provider = ResponsesProvider::new(transport);
    let cancel = CancellationToken::new();
    cancel.cancel();
    let error = provider
        .generate(&request(), &cancel, &mut |_| {})
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled);
}

const REQUEST_PATH: &str = "POST /v1/responses ";

// Real loopback HTTP exercises the transport + adapter + shared Runtime together.
// Bodies are synthetic protocol fixtures; no external model request is made.
async fn fixture_server() -> (String, tokio::task::JoinHandle<Vec<Value>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        let mut requests = Vec::new();
        for response in CHAIN {
            let (mut stream, _) =
                tokio::time::timeout(std::time::Duration::from_secs(10), listener.accept())
                    .await
                    .unwrap()
                    .unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 4096];
            let header_end = loop {
                let n = stream.read(&mut buffer).await.unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buffer[..n]);
                if let Some(pos) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
                assert!(bytes.len() < 100_000);
            };
            let header = std::str::from_utf8(&bytes[..header_end]).unwrap();
            assert!(header.starts_with(REQUEST_PATH));
            let length = header
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().unwrap())
                })
                .unwrap();
            while bytes.len() < header_end + length {
                let n = stream.read(&mut buffer).await.unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buffer[..n]);
            }
            requests.push(serde_json::from_slice(&bytes[header_end..header_end + length]).unwrap());
            let headers=format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",response.len());
            stream.write_all(headers.as_bytes()).await.unwrap();
            for part in response.as_bytes().chunks(17) {
                stream.write_all(part).await.unwrap();
            }
            stream.shutdown().await.unwrap();
        }
        requests
    });
    (base, handle)
}
#[tokio::test]
async fn shared_runtime_completes_dependent_tools_over_local_http() {
    use std::sync::Arc;
    let (base_url, server) = fixture_server().await;
    let transport = HttpTransport::new(
        HttpConfig {
            base_url,
            allow_insecure_localhost: true,
            ..Default::default()
        },
        Auth::None,
    )
    .unwrap();
    let provider = ResponsesProvider::new(transport)
        .with_reasoning_effort("high")
        .unwrap();
    let req = request();
    let mut runtime = agent_core::Runtime::new(
        req.model,
        req.session_id,
        req.instructions,
        Arc::new(provider),
        Arc::new(agent_tools::ToolRegistry::with_builtins()),
        Default::default(),
    )
    .unwrap();
    let report = runtime
        .run("(100+200)*2", &CancellationToken::new(), &mut |_| {})
        .await;
    assert_eq!(
        report.status,
        agent_core::RunStatus::Completed,
        "{}",
        report.reason
    );
    assert_eq!(report.final_answer.as_deref(), Some("结果是 600。"));
    assert_eq!(report.stats.attempts, 3);
    assert_eq!(report.stats.tool_successes, 2);
    assert_eq!(report.stats.reported_total_tokens, 45);
    let requests = server.await.unwrap();
    assert_eq!(requests.len(), 3);
    for body in &requests {
        assert_eq!(body["reasoning"]["effort"], "high");
    }
    assert_eq!(requests[1]["input"][3]["call_id"], "call_fixture_1");
    assert_eq!(
        requests[2]["input"][4]["encrypted_content"],
        "fixture-opaque-completed"
    );
}

#[test]
fn final_reasoning_is_kept_when_item_done_has_no_opaque_content() {
    let req = request();
    let mut stream = ResponsesStream::new(&req);
    let mut decoder = SseDecoder::new(10_000);
    for mut event in decoder.push(CHAIN[0].as_bytes()).unwrap() {
        let mut data: Value = serde_json::from_str(&event.data).unwrap();
        if data["type"] == "response.output_item.done" && data["item"]["type"] == "reasoning" {
            data["item"]["encrypted_content"] = Value::Null;
        }
        if data["type"] == "response.completed" {
            data["response"]["output"][0]["encrypted_content"] = json!("fixture-final-opaque");
        }
        event.data = data.to_string();
        stream.push(event, &mut |_| {}).unwrap();
    }
    assert_eq!(
        stream.finish().unwrap().replay.unwrap().payload["output"][0]["encrypted_content"],
        "fixture-final-opaque"
    );
}
