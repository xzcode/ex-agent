//! Claude Messages adapter. Only an entire message_stop can release tool calls.
use agent_core::{CancellationToken, ModelEventSink, ModelFuture, ModelProvider};
use agent_protocol::*;
use agent_provider_http::{HttpTransport, SseEvent, StreamControl};
use serde_json::{json, Value};
use std::collections::HashSet;

pub const DEFAULT_API_VERSION: &str = "2026-10-21";

pub struct AnthropicProvider {
    transport: HttpTransport,
    api_version: String,
    capabilities: ProviderCapabilities,
}

impl AnthropicProvider {
    pub fn new(transport: HttpTransport) -> Self {
        Self {
            transport,
            api_version: DEFAULT_API_VERSION.into(),
            capabilities: ProviderCapabilities {
                parallel_tool_calls: true,
                ..ProviderCapabilities::default()
            },
        }
    }

    /// API versions are part of the replay scope; changing one invalidates old replay.
    pub fn with_api_version(mut self, version: &str) -> Result<Self, ModelError> {
        validate_version(version)?;
        self.api_version = version.into();
        Ok(self)
    }

    pub fn with_capabilities(mut self, capabilities: ProviderCapabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    pub fn encode_request(&self, request: &ModelRequest) -> Result<Value, ModelError> {
        self.capabilities.validate(request)?;
        let mut request = request.clone();
        if request.options.max_output_tokens.is_none() {
            request.options.max_output_tokens = Some(
                self.capabilities
                    .max_output_tokens
                    .unwrap_or(4096)
                    .min(4096),
            );
        }
        encode_request(&request, &self.api_version)
    }
}

impl ModelProvider for AnthropicProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities.clone()
    }

    fn generate<'a>(
        &'a self,
        request: &'a ModelRequest,
        cancellation: &'a CancellationToken,
        events: &'a mut ModelEventSink<'_>,
    ) -> ModelFuture<'a> {
        Box::pin(async move {
            if cancellation.is_cancelled() {
                return Err(ModelError::cancelled());
            }
            let body = self.encode_request(request)?;
            let mut parser = MessagesStream::new(request, &self.api_version);
            let result = self
                .transport
                .stream(
                    "messages",
                    &[],
                    &[("anthropic-version", self.api_version.as_str())],
                    &body,
                    cancellation,
                    &mut |event| parser.push(event, events),
                )
                .await;
            if let Err(mut error) = result {
                if error.usage.is_none() {
                    error.usage = parser.reported_usage().map(Box::new);
                }
                return Err(error);
            }
            parser.finish()
        })
    }
}

fn validate_version(version: &str) -> Result<(), ModelError> {
    if version.len() != 10
        || !version.bytes().enumerate().all(|(i, byte)| {
            if i == 4 || i == 7 {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
    {
        return Err(ModelError::new(
            ErrorKind::InvalidRequest,
            "Claude API version must use YYYY-MM-DD",
        ));
    }
    Ok(())
}

fn protocol_version(api_version: &str) -> String {
    format!("anthropic-messages/{api_version}/v1")
}

/// Serializes semantic history or exact, scoped Claude content for replay.
pub fn encode_request(request: &ModelRequest, api_version: &str) -> Result<Value, ModelError> {
    validate_version(api_version)?;
    if request.model.provider != ProviderKind::Anthropic {
        return Err(ModelError::new(
            ErrorKind::InvalidRequest,
            "Claude provider kind mismatch",
        ));
    }
    if request.model.model.trim().is_empty() {
        return Err(ModelError::new(
            ErrorKind::InvalidRequest,
            "model must not be empty",
        ));
    }
    let max_tokens = request.options.max_output_tokens.unwrap_or(4096);
    if max_tokens == 0 {
        return Err(ModelError::new(
            ErrorKind::InvalidRequest,
            "max_tokens must be positive",
        ));
    }
    let mut messages: Vec<Value> = Vec::new();
    let mut expected_results = HashSet::<String>::new();
    for item in &request.history {
        match item {
            ConversationItem::User { text } => {
                if !expected_results.is_empty() {
                    return Err(protocol("user input interrupts pending tool results"));
                }
                append_message(
                    &mut messages,
                    "user",
                    vec![json!({"type":"text","text":text})],
                );
            }
            ConversationItem::Assistant { turn } => {
                if !expected_results.is_empty() {
                    return Err(protocol("assistant input interrupts pending tool results"));
                }
                if !matches!(
                    turn.stop_reason,
                    StopReason::FinalAnswer | StopReason::ToolCalls
                ) {
                    return Err(protocol(
                        "incomplete Claude messages cannot be replayed as completed history",
                    ));
                }
                let content = if let Some(replay) = &turn.replay {
                    request.validate_replay(replay, &protocol_version(api_version))?;
                    if replay.payload["role"].as_str() != Some("assistant") {
                        return Err(protocol("invalid Claude replay role"));
                    }
                    replay.payload["content"]
                        .as_array()
                        .ok_or_else(|| protocol("Claude replay content is not an array"))?
                        .clone()
                } else {
                    let mut content = Vec::new();
                    if !turn.text.is_empty() {
                        content.push(json!({"type":"text","text":turn.text}));
                    }
                    for call in &turn.calls {
                        let input: Value = serde_json::from_str(&call.arguments)
                            .map_err(|_| protocol("invalid semantic tool arguments"))?;
                        if !input.is_object() {
                            return Err(protocol("Claude tool input must be an object"));
                        }
                        content.push(
                            json!({"type":"tool_use","id":call.id,"name":call.name,"input":input}),
                        );
                    }
                    content
                };
                for block in &content {
                    if block["type"].as_str() == Some("tool_use") {
                        let id = nonempty_string(block, "id")?;
                        if !expected_results.insert(id.to_string()) {
                            return Err(protocol("duplicate tool call ID in replay"));
                        }
                    }
                }
                append_message(&mut messages, "assistant", content);
            }
            ConversationItem::ToolResult { result } => {
                if !expected_results.remove(&result.call_id) {
                    return Err(protocol("orphan or duplicate Claude tool result"));
                }
                append_message(
                    &mut messages,
                    "user",
                    vec![json!({
                        "type":"tool_result", "tool_use_id":result.call_id,
                        "content":result.output.to_string(), "is_error":result.is_error
                    })],
                );
            }
        }
    }
    if !expected_results.is_empty() {
        return Err(protocol("missing Claude tool results"));
    }
    if messages.is_empty() || messages[0]["role"].as_str() != Some("user") {
        return Err(ModelError::new(
            ErrorKind::InvalidRequest,
            "Claude history must start with user content",
        ));
    }
    let mut body = json!({"model":request.model.model,"messages":messages,"max_tokens":max_tokens,"stream":true});
    if let Some(instructions) = &request.instructions {
        body["system"] = json!(instructions);
    }
    if !request.tools.is_empty() {
        body["tools"] = Value::Array(request.tools.iter().map(|tool| json!({
            "name":tool.name,"description":tool.description,"input_schema":tool.input_schema
        })).collect());
        body["tool_choice"] =
            json!({"type":"auto","disable_parallel_tool_use":!request.options.parallel_tool_calls});
    }
    Ok(body)
}

fn append_message(messages: &mut Vec<Value>, role: &str, mut content: Vec<Value>) {
    // Consecutive tool results must be returned together in the immediate user message.
    if let Some(last) = messages.last_mut() {
        if last["role"].as_str() == Some(role) {
            if let Some(blocks) = last["content"].as_array_mut() {
                blocks.append(&mut content);
                return;
            }
        }
    }
    messages.push(json!({"role":role,"content":content}));
}

struct Block {
    content: Value,
    partial_input: String,
    closed: bool,
}

/// Incremental Claude event accumulator. Complete block data is kept without
/// dropping opaque signatures, redacted blocks, citations or unknown metadata.
pub struct MessagesStream {
    scope: ReplayScope,
    message: Option<Value>,
    blocks: Vec<Block>,
    completed: Option<ModelTurn>,
}

impl MessagesStream {
    pub fn new(request: &ModelRequest, api_version: &str) -> Self {
        Self {
            scope: request.replay_scope(&protocol_version(api_version)),
            message: None,
            blocks: Vec::new(),
            completed: None,
        }
    }

    pub fn reported_usage(&self) -> Option<Usage> {
        let usage = self.message.as_ref()?.get("usage")?;
        Some(normalize_usage(usage))
    }

    pub fn push(
        &mut self,
        event: SseEvent,
        events: &mut ModelEventSink<'_>,
    ) -> Result<StreamControl, ModelError> {
        let result = self.push_inner(event, events);
        result.map_err(|mut error| {
            if error.usage.is_none() {
                error.usage = self.reported_usage().map(Box::new);
            }
            error
        })
    }

    fn push_inner(
        &mut self,
        event: SseEvent,
        events: &mut ModelEventSink<'_>,
    ) -> Result<StreamControl, ModelError> {
        if self.completed.is_some() {
            return Err(protocol("Claude data received after message_stop"));
        }
        let value: Value =
            serde_json::from_str(&event.data).map_err(|_| protocol("invalid Claude SSE JSON"))?;
        let kind = nonempty_string(&value, "type")?;
        if let Some(name) = &event.event {
            if !name.is_empty() && name != "message" && name != kind {
                return Err(protocol("Claude SSE event/type mismatch"));
            }
        }
        match kind {
            "ping" => {}
            "error" => {
                // Never copy server messages or request fragments into normal logs.
                return Err(ModelError::new(
                    ErrorKind::Provider,
                    "Claude stream reported an error; partial response discarded",
                ));
            }
            "message_start" => {
                if self.message.is_some() {
                    return Err(protocol("duplicate Claude message_start"));
                }
                let message = value
                    .get("message")
                    .filter(|m| m.is_object())
                    .ok_or_else(|| protocol("Claude message_start has no message"))?;
                nonempty_string(message, "id")?;
                if message["role"].as_str() != Some("assistant")
                    || message["type"].as_str() != Some("message")
                    || !message["content"].as_array().is_some_and(Vec::is_empty)
                {
                    return Err(protocol("invalid Claude message_start structure"));
                }
                self.message = Some(message.clone());
                events(ModelEvent::Started);
                if let Some(usage) = self.reported_usage() {
                    events(ModelEvent::UsageUpdated { usage });
                }
            }
            "content_block_start" => {
                self.require_started()?;
                let index = index(&value)?;
                if index != self.blocks.len() {
                    return Err(protocol(
                        "non-contiguous or duplicate Claude content block index",
                    ));
                }
                let block = value
                    .get("content_block")
                    .filter(|block| block.is_object())
                    .ok_or_else(|| protocol("missing Claude content block"))?
                    .clone();
                let kind = nonempty_string(&block, "type")?;
                if kind == "tool_use" {
                    let id = nonempty_string(&block, "id")?.to_string();
                    let name = nonempty_string(&block, "name")?.to_string();
                    if !block["input"].is_object() {
                        return Err(protocol("Claude tool input must be an object"));
                    }
                    events(ModelEvent::ToolCallStarted { id, name });
                } else if kind == "text" {
                    let text = block["text"]
                        .as_str()
                        .ok_or_else(|| protocol("invalid initial Claude text"))?;
                    if !text.is_empty() {
                        events(ModelEvent::TextDelta {
                            item_id: self.message_id()?,
                            part_index: index as u32,
                            text: text.into(),
                        });
                    }
                }
                self.blocks.push(Block {
                    content: block,
                    partial_input: String::new(),
                    closed: false,
                });
            }
            "content_block_delta" => {
                self.require_started()?;
                let index = index(&value)?;
                let item_id = self.message_id()?;
                let block = self
                    .blocks
                    .get_mut(index)
                    .ok_or_else(|| protocol("delta for missing Claude block"))?;
                if block.closed {
                    return Err(protocol("delta after Claude block_stop"));
                }
                let delta = value
                    .get("delta")
                    .filter(|d| d.is_object())
                    .ok_or_else(|| protocol("missing Claude block delta"))?;
                match nonempty_string(delta, "type")? {
                    "text_delta" => {
                        require_kind(&block.content, "text")?;
                        let text = string(delta, "text")?;
                        append_string(&mut block.content, "text", text)?;
                        events(ModelEvent::TextDelta {
                            item_id,
                            part_index: index as u32,
                            text: text.into(),
                        });
                    }
                    "thinking_delta" => {
                        require_kind(&block.content, "thinking")?;
                        let text = string(delta, "thinking")?;
                        append_string(&mut block.content, "thinking", text)?;
                        events(ModelEvent::ReasoningSummaryDelta {
                            item_id: format!("{item_id}:{index}"),
                            text: text.into(),
                        });
                    }
                    "signature_delta" => {
                        require_kind(&block.content, "thinking")?;
                        append_string(
                            &mut block.content,
                            "signature",
                            string(delta, "signature")?,
                        )?;
                    }
                    "input_json_delta" => {
                        let kind = block.content["type"].as_str();
                        if kind != Some("tool_use") && kind != Some("server_tool_use") {
                            return Err(protocol("input delta for non-tool Claude block"));
                        }
                        if block.partial_input.is_empty()
                            && !block.content["input"]
                                .as_object()
                                .is_some_and(|map| map.is_empty())
                        {
                            return Err(protocol("ambiguous initial Claude tool input and deltas"));
                        }
                        let chunk = string(delta, "partial_json")?;
                        block.partial_input.push_str(chunk);
                        if kind == Some("tool_use") {
                            events(ModelEvent::ToolArgumentsDelta {
                                id: nonempty_string(&block.content, "id")?.into(),
                                chunk: chunk.into(),
                            });
                        }
                    }
                    "citations_delta" => {
                        require_kind(&block.content, "text")?;
                        let citation = delta
                            .get("citation")
                            .filter(|c| c.is_object())
                            .ok_or_else(|| protocol("invalid Claude citation delta"))?
                            .clone();
                        if block.content.get("citations").is_none() {
                            block.content["citations"] = json!([]);
                        }
                        block.content["citations"]
                            .as_array_mut()
                            .ok_or_else(|| protocol("invalid Claude citations array"))?
                            .push(citation);
                    }
                    _ => {
                        return Err(ModelError::new(
                            ErrorKind::Unsupported,
                            "unsupported Claude content delta; cannot preserve replay losslessly",
                        ))
                    }
                }
            }
            "content_block_stop" => {
                self.require_started()?;
                let block = self
                    .blocks
                    .get_mut(index(&value)?)
                    .ok_or_else(|| protocol("stop for missing Claude block"))?;
                if block.closed {
                    return Err(protocol("duplicate Claude block_stop"));
                }
                // Wait for stop_reason: token truncation may close a block whose
                // argument JSON is still incomplete. It must report OutputLimit.
                block.closed = true;
            }
            "message_delta" => {
                self.require_closed_blocks()?;
                let message = self
                    .message
                    .as_mut()
                    .ok_or_else(|| protocol("Claude delta before message_start"))?;
                let delta = value
                    .get("delta")
                    .and_then(Value::as_object)
                    .ok_or_else(|| protocol("missing Claude message delta"))?;
                for (key, value) in delta {
                    if matches!(key.as_str(), "content" | "role" | "type" | "id") {
                        return Err(protocol("Claude message delta changed immutable structure"));
                    }
                    message[key] = value.clone();
                }
                if let Some(usage) = value.get("usage") {
                    let incoming = usage
                        .as_object()
                        .ok_or_else(|| protocol("invalid Claude usage delta"))?;
                    if message.get("usage").is_none() {
                        message["usage"] = json!({});
                    }
                    let accumulated = message["usage"]
                        .as_object_mut()
                        .ok_or_else(|| protocol("invalid Claude usage structure"))?;
                    // These counters are cumulative; replacing fields avoids double counting.
                    for (key, count) in incoming {
                        accumulated.insert(key.clone(), count.clone());
                    }
                }
                if let Some(usage) = self.reported_usage() {
                    events(ModelEvent::UsageUpdated { usage });
                }
            }
            "message_stop" => {
                self.require_closed_blocks()?;
                let mut message = self
                    .message
                    .clone()
                    .ok_or_else(|| protocol("Claude stop before message_start"))?;
                let successful = matches!(
                    message["stop_reason"].as_str(),
                    Some("tool_use" | "end_turn" | "stop_sequence")
                );
                let mut replayable = true;
                let mut content = Vec::new();
                for block in &self.blocks {
                    let mut complete = block.content.clone();
                    if !block.partial_input.is_empty() {
                        match serde_json::from_str::<Value>(&block.partial_input) {
                            Ok(input) if input.is_object() => complete["input"] = input,
                            _ if successful => {
                                return Err(protocol("invalid completed Claude tool JSON"))
                            }
                            _ => replayable = false,
                        }
                    }
                    content.push(complete);
                }
                message["content"] = Value::Array(content);
                let mut turn = normalize_message(message, self.scope.clone())?;
                if !replayable {
                    turn.replay = None;
                }
                if turn.stop_reason == StopReason::ToolCalls {
                    for call in &turn.calls {
                        events(ModelEvent::ToolCallReady { call: call.clone() });
                    }
                }
                events(ModelEvent::Finished {
                    reason: turn.stop_reason.clone(),
                });
                self.completed = Some(turn);
                return Ok(StreamControl::Done);
            }
            // New top-level notifications may be ignored. Unknown block deltas cannot.
            _ => {}
        }
        Ok(StreamControl::Continue)
    }

    fn require_started(&self) -> Result<(), ModelError> {
        if self.message.is_none() {
            return Err(protocol("Claude content before message_start"));
        }
        Ok(())
    }
    fn require_closed_blocks(&self) -> Result<(), ModelError> {
        self.require_started()?;
        if self.blocks.iter().any(|block| !block.closed) {
            return Err(protocol("Claude message ended with an open content block"));
        }
        Ok(())
    }
    fn message_id(&self) -> Result<String, ModelError> {
        Ok(nonempty_string(
            self.message
                .as_ref()
                .ok_or_else(|| protocol("missing Claude message"))?,
            "id",
        )?
        .to_string())
    }
    pub fn finish(self) -> Result<ModelTurn, ModelError> {
        let usage = self.reported_usage();
        self.completed.ok_or_else(|| {
            let mut error = protocol("Claude stream ended before message_stop");
            error.usage = usage.map(Box::new);
            error
        })
    }
}

fn normalize_message(message: Value, scope: ReplayScope) -> Result<ModelTurn, ModelError> {
    let stop = nonempty_string(&message, "stop_reason")?;
    let stop_reason = match stop {
        "end_turn" | "stop_sequence" => StopReason::FinalAnswer,
        "tool_use" => StopReason::ToolCalls,
        "max_tokens" | "model_context_window_exceeded" => StopReason::OutputLimit,
        "refusal" => StopReason::Refused,
        "pause_turn" => StopReason::Incomplete,
        other => StopReason::ProviderOther(other.into()),
    };
    let mut text = String::new();
    let mut calls = Vec::new();
    let mut ids = HashSet::new();
    for block in message["content"]
        .as_array()
        .ok_or_else(|| protocol("Claude content is not an array"))?
    {
        match block["type"].as_str() {
            Some("text") => text.push_str(string(block, "text")?),
            Some("tool_use") => {
                let id = nonempty_string(block, "id")?.to_string();
                if !ids.insert(id.clone()) {
                    return Err(protocol("duplicate Claude tool ID"));
                }
                if !block["input"].is_object() {
                    return Err(protocol("Claude tool input must be an object"));
                }
                calls.push(ToolCall {
                    id,
                    name: nonempty_string(block, "name")?.to_string(),
                    arguments: block["input"].to_string(),
                });
            }
            _ => {}
        }
    }
    if stop_reason == StopReason::ToolCalls && calls.is_empty() {
        return Err(protocol("Claude tool_use stop has no client calls"));
    }
    if stop_reason == StopReason::FinalAnswer && !calls.is_empty() {
        return Err(protocol(
            "Claude final answer contains unfinished tool calls",
        ));
    }
    // Calls in truncated/refused/unknown messages remain only in opaque replay,
    // never in the executable semantic call list.
    if stop_reason != StopReason::ToolCalls {
        calls.clear();
    }
    Ok(ModelTurn {
        text,
        calls,
        stop_reason,
        usage: normalize_usage(&message["usage"]),
        replay: Some(ProviderReplay {
            scope,
            payload: message,
        }),
    })
}

fn normalize_usage(value: &Value) -> Usage {
    let base_input = value["input_tokens"].as_u64();
    // Claude's cache counters are disjoint from input_tokens. Normalize the full
    // input count once; cached_input_tokens is then just a subset of that total.
    let cached = value["cache_read_input_tokens"].as_u64();
    let created = value["cache_creation_input_tokens"].as_u64();
    let cache_counts_valid = ["cache_read_input_tokens", "cache_creation_input_tokens"]
        .iter()
        .all(|key| {
            value
                .get(key)
                .is_none_or(|count| count.is_null() || count.as_u64().is_some())
        });
    let input = if cache_counts_valid {
        base_input.and_then(|base| {
            base.checked_add(cached.unwrap_or(0))?
                .checked_add(created.unwrap_or(0))
        })
    } else {
        None
    };
    let output = value["output_tokens"].as_u64();
    let total = input.and_then(|i| i.checked_add(output?));
    Usage {
        input_tokens: input,
        output_tokens: output,
        total_tokens: total,
        cached_input_tokens: cached,
        reasoning_tokens: None,
        source: if input.is_some() || output.is_some() {
            UsageSource::Reported
        } else {
            UsageSource::Unknown
        },
    }
}

fn protocol(message: &'static str) -> ModelError {
    ModelError::new(ErrorKind::Protocol, message)
}
fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str, ModelError> {
    value[key]
        .as_str()
        .ok_or_else(|| protocol("missing or invalid Claude string field"))
}
fn nonempty_string<'a>(value: &'a Value, key: &str) -> Result<&'a str, ModelError> {
    let text = string(value, key)?;
    if text.is_empty() {
        return Err(protocol("empty Claude identifier"));
    }
    Ok(text)
}
fn index(value: &Value) -> Result<usize, ModelError> {
    value["index"]
        .as_u64()
        .and_then(|i| u32::try_from(i).ok())
        .map(|i| i as usize)
        .ok_or_else(|| protocol("invalid Claude content index"))
}
fn require_kind(value: &Value, kind: &str) -> Result<(), ModelError> {
    if value["type"].as_str() != Some(kind) {
        return Err(protocol("Claude content/delta type mismatch"));
    }
    Ok(())
}
fn append_string(value: &mut Value, key: &str, addition: &str) -> Result<(), ModelError> {
    if value.get(key).is_none() {
        value[key] = json!("");
    }
    match &mut value[key] {
        Value::String(text) => text.push_str(addition),
        _ => return Err(protocol("invalid Claude string accumulator")),
    }
    Ok(())
}
