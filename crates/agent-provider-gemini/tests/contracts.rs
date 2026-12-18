use agent_core::{CancellationToken, ModelProvider, RunStatus, Runtime, RuntimeConfig};
use agent_protocol::*;
use agent_provider_gemini::{build_request, model_path, GeminiProvider, GeminiStream};
use agent_provider_http::{Auth, HttpConfig, HttpTransport, SseDecoder, SseEvent};
use agent_tools::ToolRegistry;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const TOOL: &str = include_str!("fixtures/tool.sse");
const FINAL: &str = include_str!("fixtures/final.sse");

fn request() -> ModelRequest {
    ModelRequest {
        model: ModelRef {
            provider: ProviderKind::Gemini,
            connection: "gemini-fixture".into(),
            model: "fixture-model".into(),
        },
        session_id: "fixture-session".into(),
        instructions: Some("Use tools for arithmetic.".into()),
        history: vec![ConversationItem::User {
            text: "100 + 200".into(),
        }],
        tools: vec![ToolDefinition {
            name: "add".into(),
            description: "Add two integers".into(),
            input_schema: json!({"type":"object", "properties":{"a":{"type":"integer"},"b":{"type":"integer"}},"required":["a","b"],"additionalProperties":false}),
        }],
        options: GenerationOptions {
            max_output_tokens: Some(1024),
            parallel_tool_calls: false,
        },
    }
}

fn event(value: Value) -> SseEvent {
    SseEvent {
        data: value.to_string(),
        ..Default::default()
    }
}

fn parse(
    request: &ModelRequest,
    source: &str,
    width: usize,
) -> Result<(ModelTurn, Vec<ModelEvent>), ModelError> {
    let mut decoder = SseDecoder::new(65_536);
    let mut stream = GeminiStream::new(request);
    let mut events = Vec::new();
    for chunk in source.as_bytes().chunks(width) {
        for event in decoder.push(chunk)? {
            stream.event(event, &mut |event| events.push(event))?;
        }
    }
    decoder.finish()?;
    assert!(!events
        .iter()
        .any(|event| matches!(event, ModelEvent::ToolCallReady { .. })));
    let turn = stream.finish(&mut |event| events.push(event))?;
    Ok((turn, events))
}

fn finish_call(
    request: &ModelRequest,
    calls: Value,
    finish: &str,
) -> Result<(ModelTurn, Vec<ModelEvent>), ModelError> {
    let wire = format!(
        "data: {}\n\n",
        json!({"candidates":[{"index":0,"content":{"role":"model","parts":calls},"finishReason":finish}]})
    );
    parse(request, &wire, 1)
}

#[test]
fn fragmented_text_usage_and_empty_signed_part_are_preserved() {
    for width in [1, 2, 7, 4096] {
        let (turn, events) = parse(&request(), FINAL, width).unwrap();
        assert_eq!(turn.text, "结果是 300");
        assert_eq!(turn.stop_reason, StopReason::FinalAnswer);
        assert_eq!(turn.usage.input_tokens, Some(30));
        assert_eq!(turn.usage.output_tokens, Some(6));
        assert_eq!(turn.usage.total(), Some(36));
        assert_eq!(turn.usage.reasoning_tokens, Some(2));
        let payload = &turn.replay.unwrap().payload;
        assert_eq!(payload["content"]["parts"].as_array().unwrap().len(), 3);
        assert_eq!(payload["content"]["parts"][2]["text"], "");
        assert_eq!(
            payload["content"]["parts"][2]["thoughtSignature"],
            "fixture-empty-text-signature-not-real"
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, ModelEvent::UsageUpdated { .. }))
                .count(),
            2
        );
    }
}

#[test]
fn call_waits_for_terminal_then_roundtrips_original_parts_and_function_response() {
    let mut request = request();
    let (turn, events) = parse(&request, TOOL, 1).unwrap();
    assert_eq!(turn.text, "");
    assert_eq!(turn.stop_reason, StopReason::ToolCalls);
    assert_eq!(turn.calls.len(), 1);
    assert_eq!(turn.calls[0].id, "call_gemini_add");
    assert_eq!(turn.usage.total(), Some(23));
    assert_eq!(turn.usage.input_tokens, Some(12));
    assert_eq!(turn.usage.output_tokens, Some(11));
    assert_eq!(turn.usage.cached_input_tokens, Some(4));
    assert!(events
        .iter()
        .any(|e| matches!(e, ModelEvent::ReasoningSummaryDelta { .. })));
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, ModelEvent::ToolCallReady { .. }))
            .count(),
        1
    );
    let original = turn.replay.as_ref().unwrap().payload["content"].clone();
    request.history.push(ConversationItem::Assistant {
        turn: Box::new(turn),
    });
    request.history.push(ConversationItem::ToolResult {
        result: ToolResult {
            call_id: "call_gemini_add".into(),
            name: "add".into(),
            is_error: false,
            output: json!(300),
        },
    });
    let body = build_request(&request).unwrap();
    assert_eq!(body["contents"][1], original);
    assert_eq!(
        body["contents"][2]["parts"][0]["functionResponse"],
        json!({"id":"call_gemini_add","name":"add","response":{"result":300}})
    );
    assert_eq!(
        body["tools"][0]["functionDeclarations"][0]["parametersJsonSchema"],
        request.tools[0].input_schema
    );
    assert_eq!(body["generationConfig"]["maxOutputTokens"], 1024);
    assert_eq!(
        body["systemInstruction"]["parts"][0]["text"],
        "Use tools for arithmetic."
    );
    let (final_turn, _) = parse(&request, FINAL, 2).unwrap();
    assert_eq!(final_turn.text, "结果是 300");
}

#[test]
fn idless_calls_have_unique_local_binding_without_invented_wire_id() {
    let mut request = request();
    let reset_request = request.clone();
    let calls = json!([{"functionCall":{"name":"add","args":{"a":1,"b":2}},"thoughtSignature":"fixture-signature"}]);
    let (turn, _) = finish_call(&request, calls.clone(), "STOP").unwrap();
    let id = turn.calls[0].id.clone();
    request.history.push(ConversationItem::Assistant {
        turn: Box::new(turn),
    });
    request.history.push(ConversationItem::ToolResult {
        result: ToolResult {
            call_id: id.clone(),
            name: "add".into(),
            is_error: true,
            output: json!({"message":"fixture error"}),
        },
    });
    let body = build_request(&request).unwrap();
    let response = &body["contents"][2]["parts"][0]["functionResponse"];
    assert!(response.get("id").is_none());
    assert_eq!(response["response"]["error"]["message"], "fixture error");
    let (next, _) = finish_call(&request, calls, "STOP").unwrap();
    assert_ne!(next.calls[0].id, id);
    let (after_reset, _) = finish_call(
        &reset_request,
        json!([{"functionCall":{"name":"add","args":{"a":1,"b":2}}}]),
        "STOP",
    )
    .unwrap();
    assert_ne!(after_reset.calls[0].id, id);
}

#[test]
fn replay_scope_and_call_binding_changes_are_rejected() {
    let base = request();
    let (turn, _) = parse(&base, TOOL, 1).unwrap();
    for mutation in 0..6 {
        let mut request = base.clone();
        let mut turn = turn.clone();
        match mutation {
            0 => request.model.provider = ProviderKind::Anthropic,
            1 => request.model.connection = "different-connection".into(),
            2 => request.model.model = "different-model".into(),
            3 => request.session_id = "different-session".into(),
            4 => turn.replay.as_mut().unwrap().scope.protocol_version = "wrong-version".into(),
            _ => turn.calls[0].name = "wrong-tool".into(),
        }
        request.history.push(ConversationItem::Assistant {
            turn: Box::new(turn),
        });
        request.history.push(ConversationItem::ToolResult {
            result: ToolResult {
                call_id: "call_gemini_add".into(),
                name: "add".into(),
                is_error: false,
                output: json!(300),
            },
        });
        assert!(build_request(&request).is_err(), "mutation {mutation}");
    }
}

#[test]
fn truncated_response_never_promotes_call_to_ready() {
    let mut decoder = SseDecoder::new(65_536);
    let mut stream = GeminiStream::new(&request());
    let mut events = Vec::new();
    for event in decoder
        .push(include_bytes!("fixtures/truncated.sse"))
        .unwrap()
    {
        stream
            .event(event, &mut |event| events.push(event))
            .unwrap();
    }
    decoder.finish().unwrap();
    assert_eq!(
        stream
            .finish(&mut |event| events.push(event))
            .unwrap_err()
            .kind,
        ErrorKind::Protocol
    );
    assert!(!events
        .iter()
        .any(|e| matches!(e, ModelEvent::ToolCallReady { .. })));
}

#[test]
fn unsuccessful_finish_reasons_never_return_executable_calls() {
    for (wire, expected) in [
        ("MAX_TOKENS", StopReason::OutputLimit),
        ("SAFETY", StopReason::Refused),
        ("MALFORMED_FUNCTION_CALL", StopReason::Incomplete),
        ("CONTINUATION", StopReason::Incomplete),
        ("OTHER", StopReason::ProviderOther("OTHER".into())),
    ] {
        let (turn, events) = finish_call(
            &request(),
            json!([{"functionCall":{"name":"add","args":{"a":1,"b":2}}}]),
            wire,
        )
        .unwrap();
        assert_eq!(turn.stop_reason, expected);
        assert!(turn.calls.is_empty());
        assert!(!events
            .iter()
            .any(|e| matches!(e, ModelEvent::ToolCallReady { .. })));
    }
    let (blocked, _) = parse(&request(), include_str!("fixtures/blocked.sse"), 1).unwrap();
    assert_eq!(blocked.stop_reason, StopReason::Refused);
    assert_eq!(blocked.usage.total(), Some(10));
}

#[test]
fn partial_args_and_duplicate_ids_are_rejected() {
    for calls in [
        json!([{"functionCall":{"name":"add","partialArgs":[{"jsonPath":"$.a","numberValue":1}],"willContinue":true}}]),
        json!([{"functionCall":{"name":"add","args":[],"id":"bad"}}]),
        json!([{"functionCall":{"name":"add","args":{},"id":"same"}},{"functionCall":{"name":"add","args":{},"id":"same"}}]),
    ] {
        assert!(finish_call(&request(), calls, "STOP").is_err());
    }
}

#[test]
fn parallel_calls_require_opt_in_and_results_keep_order() {
    let calls = json!([
        {"functionCall":{"name":"add","args":{"a":1,"b":2}},"thoughtSignature":"fixture-signature"},
        {"functionCall":{"name":"add","args":{"a":3,"b":4}}}
    ]);
    let mut request = request();
    assert_eq!(
        finish_call(&request, calls.clone(), "STOP")
            .unwrap_err()
            .kind,
        ErrorKind::Unsupported
    );
    request.options.parallel_tool_calls = true;
    let (turn, _) = finish_call(&request, calls, "STOP").unwrap();
    let results: Vec<ToolResult> = turn
        .calls
        .iter()
        .enumerate()
        .map(|(n, call)| ToolResult {
            call_id: call.id.clone(),
            name: call.name.clone(),
            is_error: false,
            output: json!(if n == 0 { 3 } else { 7 }),
        })
        .collect();
    request.history.push(ConversationItem::Assistant {
        turn: Box::new(turn),
    });
    assert!(build_request(&request).is_err());
    let mut wrong = request.clone();
    wrong.history.push(ConversationItem::ToolResult {
        result: results[1].clone(),
    });
    assert!(build_request(&wrong).is_err());
    for result in results {
        request
            .history
            .push(ConversationItem::ToolResult { result });
    }
    let body = build_request(&request).unwrap();
    assert_eq!(body["contents"].as_array().unwrap().len(), 3);
    let parts = body["contents"][2]["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0]["functionResponse"]["response"]["result"], 3);
    assert_eq!(parts[1]["functionResponse"]["response"]["result"], 7);
}

#[test]
fn post_terminal_content_and_response_identity_change_fail() {
    let mut stream = GeminiStream::new(&request());
    stream.event(event(json!({"responseId":"first","candidates":[{"content":{"parts":[{"text":"done"}]},"finishReason":"STOP"}]})), &mut |_| {}).unwrap();
    assert!(stream.event(event(json!({"responseId":"first","candidates":[{"content":{"parts":[{"text":"extra"}]}}]})), &mut |_| {}).is_err());
    let mut stream = GeminiStream::new(&request());
    stream
        .event(event(json!({"responseId":"first"})), &mut |_| {})
        .unwrap();
    assert!(stream
        .event(event(json!({"responseId":"second"})), &mut |_| {})
        .is_err());
}

#[test]
fn trailing_usage_is_read_and_unknown_usage_stays_unknown() {
    let mut stream = GeminiStream::new(&request());
    stream.event(event(json!({"candidates":[{"content":{"parts":[{"text":"done"}]},"finishReason":"STOP"}]})), &mut |_| {}).unwrap();
    assert_eq!(stream.usage().source, UsageSource::Unknown);
    assert_eq!(stream.usage().total(), None);
    stream.event(event(json!({"usageMetadata":{"promptTokenCount":10,"toolUsePromptTokenCount":4,"candidatesTokenCount":6,"thoughtsTokenCount":3,"totalTokenCount":23}})), &mut |_| {}).unwrap();
    let turn = stream.finish(&mut |_| {}).unwrap();
    assert_eq!(turn.usage.input_tokens, Some(14));
    assert_eq!(turn.usage.output_tokens, Some(9));
    assert_eq!(turn.usage.total(), Some(23));
}

#[test]
fn partial_usage_cannot_reuse_old_total_or_guess_unreported_thoughts() {
    let mut stream = GeminiStream::new(&request());
    stream.event(event(json!({"usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":2,"totalTokenCount":12}})), &mut |_| {}).unwrap();
    assert_eq!(stream.usage().total(), Some(12));
    stream
        .event(
            event(json!({"usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":20}})),
            &mut |_| {},
        )
        .unwrap();
    assert_eq!(stream.usage().total(), None);
    assert_eq!(stream.usage().output_tokens, None);
    stream.event(event(json!({"usageMetadata":{"promptTokenCount":10,"toolUsePromptTokenCount":0,"candidatesTokenCount":20,"thoughtsTokenCount":4}})), &mut |_| {}).unwrap();
    assert_eq!(stream.usage().total(), Some(34));
}

#[test]
fn model_ids_cannot_change_endpoint_or_add_query() {
    assert_eq!(
        model_path("models/fixture-model").unwrap(),
        "models/fixture-model:streamGenerateContent"
    );
    for model in [
        "",
        "..",
        "../secret",
        "model?key=secret",
        "model#suffix",
        "https://other",
        "model%2fother",
        "model:other",
        "models/a/b",
    ] {
        assert!(model_path(model).is_err(), "{model}");
    }
}

#[test]
fn stream_error_does_not_echo_payload_or_allow_retry_after_partial_data() {
    let mut stream = GeminiStream::new(&request());
    let error = stream.event(event(json!({"error":{"status":"RESOURCE_EXHAUSTED","message":"fixture-sensitive-string"}})), &mut |_| {}).unwrap_err();
    assert_eq!(error.kind, ErrorKind::RateLimit);
    assert!(!error.retryable);
    assert!(!error.to_string().contains("fixture-sensitive-string"));
}

async fn read_request(socket: &mut tokio::net::TcpStream) -> (String, Value) {
    let mut bytes = Vec::new();
    let header_end = loop {
        let mut chunk = [0u8; 4096];
        let n = socket.read(&mut chunk).await.unwrap();
        assert!(n > 0);
        bytes.extend_from_slice(&chunk[..n]);
        if let Some(pos) = bytes.windows(4).position(|b| b == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let header = String::from_utf8(bytes[..header_end].to_vec()).unwrap();
    let length: usize = header
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse().unwrap())
        })
        .unwrap();
    while bytes.len() < header_end + length {
        let mut chunk = [0u8; 4096];
        let n = socket.read(&mut chunk).await.unwrap();
        assert!(n > 0);
        bytes.extend_from_slice(&chunk[..n]);
    }
    (
        header,
        serde_json::from_slice(&bytes[header_end..header_end + length]).unwrap(),
    )
}

#[tokio::test]
async fn raw_http_tool_feedback_roundtrip_uses_same_provider_and_header_auth() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let mut captured = Vec::new();
        for fixture in [TOOL, FINAL] {
            let (mut socket, _) = listener.accept().await.unwrap();
            captured.push(read_request(&mut socket).await);
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", fixture.len(), fixture);
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.shutdown().await.unwrap();
        }
        captured
    });
    // This unique environment variable is test-local and contains no real key.
    std::env::set_var("EX_AGENT_GEMINI_FIXTURE_KEY", "fixture-test-token");
    let transport = HttpTransport::new(
        HttpConfig {
            base_url: format!("http://{address}/v1beta/"),
            api_key_env: Some("EX_AGENT_GEMINI_FIXTURE_KEY".into()),
            allow_insecure_localhost: true,
            timeout_ms: 5000,
            ..Default::default()
        },
        Auth::Header("x-goog-api-key".into()),
    )
    .unwrap();
    std::env::remove_var("EX_AGENT_GEMINI_FIXTURE_KEY");
    let provider = GeminiProvider::new(transport);
    let request = request();
    let cancellation = CancellationToken::new();
    let mut runtime = Runtime::new(
        request.model,
        request.session_id,
        request.instructions,
        Arc::new(provider),
        Arc::new(ToolRegistry::with_builtins()),
        RuntimeConfig::default(),
    )
    .unwrap();
    let report = runtime.run("100 + 200", &cancellation, &mut |_| {}).await;
    assert_eq!(report.status, RunStatus::Completed);
    assert_eq!(report.final_answer.as_deref(), Some("结果是 300"));
    assert_eq!(report.stats.attempts, 2);
    assert_eq!(report.stats.tool_attempts, 1);
    assert_eq!(report.stats.tool_successes, 1);
    assert_eq!(report.stats.reported_total_tokens, 59);
    let captured = server.await.unwrap();
    for (header, _) in &captured {
        assert!(header.starts_with(
            "POST /v1beta/models/fixture-model:streamGenerateContent?alt=sse HTTP/1.1"
        ));
        assert!(header
            .to_ascii_lowercase()
            .contains("x-goog-api-key: fixture-test-token"));
        assert!(!header.lines().next().unwrap().contains("key="));
    }
    assert_eq!(
        captured[1].1["contents"][2]["parts"][0]["functionResponse"]["response"]["result"]["value"],
        300
    );
    assert_eq!(
        captured[1].1["contents"][1]["parts"][1]["thoughtSignature"],
        "fixture-opaque-signature-not-real"
    );
}

#[tokio::test]
async fn cancellation_after_function_chunk_prevents_ready_event() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_request(&mut socket).await;
        socket
            .write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        socket
            .write_all(include_bytes!("fixtures/truncated.sse"))
            .await
            .unwrap();
        // The client cancels on ToolCallStarted; no timer or terminal is needed.
        let mut byte = [0u8; 1];
        let _ = socket.read(&mut byte).await;
    });
    let provider = GeminiProvider::new(
        HttpTransport::new(
            HttpConfig {
                base_url: format!("http://{address}/v1beta/"),
                allow_insecure_localhost: true,
                timeout_ms: 5000,
                ..Default::default()
            },
            Auth::None,
        )
        .unwrap(),
    );
    let cancellation = CancellationToken::new();
    let mut ready = false;
    let error = provider
        .generate(&request(), &cancellation, &mut |event| {
            if matches!(event, ModelEvent::ToolCallStarted { .. }) {
                cancellation.cancel();
            }
            ready |= matches!(event, ModelEvent::ToolCallReady { .. });
        })
        .await
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(!ready);
    server.await.unwrap();
}
