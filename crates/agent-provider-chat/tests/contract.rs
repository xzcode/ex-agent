use agent_core::{CancellationToken, ModelProvider};
use agent_protocol::*;
use agent_provider_chat::{
    request_body, ChatCompatibility, ChatProvider, ChatStream, MaxTokensField,
};
use agent_provider_http::{Auth, HttpConfig, HttpTransport, SseDecoder, SseEvent, StreamControl};
use serde_json::{json, Value};
const CHAIN: [&str; 3] = [
    include_str!("fixtures/chain-1.sse"),
    include_str!("fixtures/chain-2.sse"),
    include_str!("fixtures/chain-3.sse"),
];
fn request() -> ModelRequest {
    ModelRequest {
        model: ModelRef {
            provider: ProviderKind::ChatCompletions,
            connection: "fixture".into(),
            model: "fixture-model".into(),
        },
        session_id: "session-fixture".into(),
        instructions: Some("Use tools".into()),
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
fn chunk(delta: Value, reason: Option<&str>) -> Value {
    json!({"id":"chat-test","choices":[{"index":0,"delta":delta,"finish_reason":reason}]})
}
fn done() -> SseEvent {
    SseEvent {
        data: "[DONE]".into(),
        ..Default::default()
    }
}
fn parse(req: &ModelRequest, source: &str, chunk_size: usize) -> (ModelTurn, Vec<ModelEvent>) {
    let mut decoder = SseDecoder::new(1_048_576);
    let mut stream = ChatStream::new(req, Default::default());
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
fn dependent_tool_fixture_round_trip_and_empty_choices_usage() {
    for chunk_size in [1, 7, 4096] {
        let mut req = request();
        let (first, events) = parse(&req, CHAIN[0], chunk_size);
        assert_eq!(first.stop_reason, StopReason::ToolCalls);
        assert_eq!(first.calls[0].arguments, "{\"a\":100,\"b\":200}");
        assert_eq!(first.usage.total(), Some(15));
        assert_eq!(first.usage.cached_input_tokens, Some(2));
        assert!(events
            .iter()
            .any(|e| matches!(e, ModelEvent::UsageUpdated { .. })));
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
        let body = request_body(&req, &Default::default()).unwrap();
        assert_eq!(body["messages"][2]["tool_calls"][0]["id"], "chat_call_1");
        assert_eq!(body["messages"][3]["tool_call_id"], "chat_call_1");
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
    }
}
#[test]
fn requires_finish_and_done_and_rejects_post_finish_delta() {
    let mut stream = ChatStream::new(&request(), Default::default());
    assert!(stream.push(done(), &mut |_| {}).is_err());
    let mut stream = ChatStream::new(&request(), Default::default());
    stream
        .push(event(chunk(json!({"content":"hello"}), None)), &mut |_| {})
        .unwrap();
    assert!(stream.finish().is_err());
    let mut stream = ChatStream::new(&request(), Default::default());
    stream
        .push(
            event(chunk(json!({"content":"hello"}), Some("stop"))),
            &mut |_| {},
        )
        .unwrap();
    assert!(stream.finish().is_err());
    let mut stream = ChatStream::new(
        &request(),
        ChatCompatibility {
            require_done: false,
            ..Default::default()
        },
    );
    stream
        .push(
            event(chunk(json!({"content":"hello"}), Some("stop"))),
            &mut |_| {},
        )
        .unwrap();
    assert_eq!(stream.finish().unwrap().text, "hello");
    let mut stream = ChatStream::new(&request(), Default::default());
    stream
        .push(
            event(chunk(json!({"content":"hello"}), Some("stop"))),
            &mut |_| {},
        )
        .unwrap();
    assert!(stream
        .push(event(chunk(json!({"content":"later"}), None)), &mut |_| {})
        .is_err());
}
#[test]
fn truncation_refusal_unknown_reason_never_release_partial_calls() {
    for (reason, expected) in [
        ("length", StopReason::OutputLimit),
        ("content_filter", StopReason::Refused),
        (
            "custom-stop",
            StopReason::ProviderOther("custom-stop".into()),
        ),
    ] {
        let mut stream = ChatStream::new(&request(), Default::default());
        stream.push(event(chunk(json!({"tool_calls":[{"index":0,"id":"c","type":"function","function":{"name":"add","arguments":"{"}}]}),Some(reason))),&mut |_|{}).unwrap();
        stream.push(done(), &mut |_| {}).unwrap();
        let turn = stream.finish().unwrap();
        assert_eq!(turn.stop_reason, expected);
        assert!(turn.calls.is_empty());
        assert_eq!(turn.usage.source, UsageSource::Unknown);
    }
}
#[test]
fn unknown_extensions_require_declaration_and_replay_scope_is_exact() {
    let mut stream = ChatStream::new(&request(), Default::default());
    assert!(stream
        .push(
            event(chunk(json!({"reasoning_content":"opaque text"}), None)),
            &mut |_| {}
        )
        .is_err());
    let compatibility = ChatCompatibility {
        reasoning_content: true,
        ..Default::default()
    };
    let mut stream = ChatStream::new(&request(), compatibility.clone());
    stream
        .push(
            event(chunk(
                json!({"reasoning_content":"fixture reasoning","content":"answer"}),
                Some("stop"),
            )),
            &mut |_| {},
        )
        .unwrap();
    stream.push(done(), &mut |_| {}).unwrap();
    let turn = stream.finish().unwrap();
    assert_eq!(
        turn.replay.as_ref().unwrap().payload["message"]["reasoning_content"],
        "fixture reasoning"
    );
    let mut req = request();
    req.history.push(ConversationItem::Assistant {
        turn: Box::new(turn),
    });
    assert!(request_body(&req, &Default::default()).is_err());
    assert!(request_body(&req, &compatibility).is_ok());
    req.model.connection = "different".into();
    assert!(request_body(&req, &compatibility).is_err());
}
#[test]
fn explicit_compatibility_controls_optional_request_fields() {
    let profile = ChatCompatibility {
        include_usage: false,
        send_parallel_tool_calls: false,
        send_store: false,
        max_tokens_field: MaxTokensField::MaxTokens,
        ..Default::default()
    };
    let body = request_body(&request(), &profile).unwrap();
    assert_eq!(body["max_tokens"], 256);
    assert!(body.get("max_completion_tokens").is_none());
    for key in ["stream_options", "parallel_tool_calls", "store"] {
        assert!(body.get(key).is_none());
    }
    assert!(body["tools"][0]["function"].get("strict").is_none());
    assert!(request_body(
        &request(),
        &ChatCompatibility {
            tools: false,
            ..Default::default()
        }
    )
    .is_err());
    let no_parallel_parameter = ChatCompatibility {
        parallel_tool_calls: true,
        send_parallel_tool_calls: false,
        ..Default::default()
    };
    assert!(!no_parallel_parameter.capabilities().parallel_tool_calls);
    let round_trip: ChatCompatibility =
        serde_json::from_value(serde_json::to_value(&profile).unwrap()).unwrap();
    assert_eq!(profile, round_trip);
}
#[test]
fn multiple_choices_and_inconsistent_call_ids_fail() {
    let mut stream = ChatStream::new(&request(), Default::default());
    assert!(stream
        .push(
            event(
                json!({"choices":[{"index":1,"delta":{"content":"bad"},"finish_reason":"stop"}]})
            ),
            &mut |_| {}
        )
        .is_err());
    let mut stream = ChatStream::new(&request(), Default::default());
    stream.push(event(chunk(json!({"tool_calls":[{"index":0,"id":"a","type":"function","function":{"name":"add","arguments":""}}]}),None)),&mut |_|{}).unwrap();
    assert!(stream
        .push(
            event(chunk(
                json!({"tool_calls":[{"index":0,"id":"b","function":{"arguments":"{}"}}]}),
                None
            )),
            &mut |_| {}
        )
        .is_err());
}
#[test]
fn usage_snapshots_replace_and_do_not_double_count_details() {
    let mut stream = ChatStream::new(&request(), Default::default());
    stream
        .push(
            event(chunk(json!({"content":"answer"}), Some("stop"))),
            &mut |_| {},
        )
        .unwrap();
    for total in [10, 15] {
        stream.push(event(json!({"id":"chat-test","choices":[],"usage":{"prompt_tokens":10,"completion_tokens":5,"total_tokens":total,"completion_tokens_details":{"reasoning_tokens":4}}})),&mut |_|{}).unwrap();
    }
    stream.push(done(), &mut |_| {}).unwrap();
    assert_eq!(stream.finish().unwrap().usage.total(), Some(15));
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
    let provider = ChatProvider::new(transport, Default::default());
    let cancel = CancellationToken::new();
    cancel.cancel();
    let error = provider
        .generate(&request(), &cancel, &mut |_| {})
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled);
}

const REQUEST_PATH: &str = "POST /v1/chat/completions ";

// Real loopback HTTP exercises the transport + adapter + shared Runtime together.
// Bodies are synthetic protocol fixtures; no external model request is made.
async fn fixture_server(
    sources: Vec<&'static str>,
) -> (String, tokio::task::JoinHandle<Vec<Value>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        let mut requests = Vec::new();
        for response in sources {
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
    let (base_url, server) = fixture_server(CHAIN.to_vec()).await;
    let transport = HttpTransport::new(
        HttpConfig {
            base_url,
            allow_insecure_localhost: true,
            ..Default::default()
        },
        Auth::None,
    )
    .unwrap();
    let provider = ChatProvider::new(transport, Default::default());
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
    assert_eq!(requests[1]["messages"][3]["tool_call_id"], "chat_call_1");
    assert_eq!(requests[2]["messages"][5]["tool_call_id"], "chat_call_2");
}

#[tokio::test]
async fn truncated_stream_keeps_already_reported_usage() {
    const TRUNCATED: &str = "data: {\"id\":\"chat-test\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"partial\"},\"finish_reason\":\"stop\"}]}\n\ndata: {\"id\":\"chat-test\",\"choices\":[],\"usage\":{\"total_tokens\":7}}\n\n";
    let (base_url, server) = fixture_server(vec![TRUNCATED]).await;
    let transport = HttpTransport::new(
        HttpConfig {
            base_url,
            allow_insecure_localhost: true,
            ..Default::default()
        },
        Auth::None,
    )
    .unwrap();
    let provider = ChatProvider::new(transport, Default::default());
    let error = provider
        .generate(&request(), &CancellationToken::new(), &mut |_| {})
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Protocol);
    assert_eq!(error.usage.unwrap().total(), Some(7));
    assert!(!error.retryable);
    assert_eq!(server.await.unwrap().len(), 1);
}
