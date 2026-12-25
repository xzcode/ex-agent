//! Raw OpenAI Responses adapter. Completion, not local item `done`, releases tools.
use agent_core::{CancellationToken, ModelEventSink, ModelFuture, ModelProvider};
use agent_protocol::*;
use agent_provider_http::{HttpTransport, SseEvent, StreamControl};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub const PROTOCOL_VERSION: &str = "openai-responses-v1";

/// Valid wire values; actual model support is chosen by the host operator.
pub fn valid_reasoning_effort(value: &str) -> bool {
    matches!(
        value,
        "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
    )
}

pub struct ResponsesProvider {
    transport: HttpTransport,
    reasoning_effort: Option<String>,
}
impl ResponsesProvider {
    pub fn new(transport: HttpTransport) -> Self {
        Self {
            transport,
            reasoning_effort: None,
        }
    }
    pub fn with_reasoning_effort(mut self, effort: &str) -> Result<Self, ModelError> {
        if !valid_reasoning_effort(effort) {
            return Err(ModelError::new(
                ErrorKind::InvalidRequest,
                "invalid Responses reasoning effort",
            ));
        }
        self.reasoning_effort = Some(effort.into());
        Ok(self)
    }
    pub fn request_body(&self, request: &ModelRequest) -> Result<Value, ModelError> {
        let mut body = request_body(request)?;
        if let Some(effort) = &self.reasoning_effort {
            body["reasoning"] = json!({"effort": effort});
        }
        Ok(body)
    }
}
impl ModelProvider for ResponsesProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            parallel_tool_calls: true,
            ..Default::default()
        }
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
            self.capabilities().validate(request)?;
            let body = self.request_body(request)?;
            let mut stream = ResponsesStream::new(request);
            self.transport
                .stream("responses", &[], &[], &body, cancellation, &mut |event| {
                    stream.push(event, events)
                })
                .await?;
            stream.finish()
        })
    }
}

pub fn request_body(request: &ModelRequest) -> Result<Value, ModelError> {
    if request.model.provider != ProviderKind::OpenAiResponses {
        return Err(ModelError::new(
            ErrorKind::InvalidRequest,
            "Responses provider kind mismatch",
        ));
    }
    ProviderCapabilities {
        parallel_tool_calls: true,
        ..Default::default()
    }
    .validate(request)?;
    let mut input = Vec::new();
    for item in &request.history {
        match item {
            ConversationItem::User { text } => input.push(json!({"role":"user","content":text})),
            ConversationItem::Assistant { turn } => {
                if let Some(replay) = &turn.replay {
                    request.validate_replay(replay, PROTOCOL_VERSION)?;
                    let output = replay.payload.get("output").and_then(Value::as_array)
                        .ok_or_else(|| protocol("invalid Responses replay output"))?;
                    input.extend(output.iter().cloned());
                } else {
                    if !turn.text.is_empty() { input.push(json!({"role":"assistant","content":turn.text})); }
                    for call in &turn.calls {
                        input.push(json!({"type":"function_call","call_id":call.id,"name":call.name,"arguments":call.arguments}));
                    }
                }
            }
            ConversationItem::ToolResult { result } => input.push(json!({
                "type":"function_call_output", "call_id":result.call_id,
                "output":serde_json::to_string(&json!({"ok":!result.is_error,"value":result.output}))
                    .map_err(|_| protocol("tool output serialization failed"))?
            })),
        }
    }
    let tools: Vec<_> = request
        .tools
        .iter()
        .map(|tool| {
            json!({
                "type":"function","name":tool.name,"description":tool.description,
                "parameters":tool.input_schema,"strict":false
            })
        })
        .collect();
    let mut body = json!({"model":request.model.model,"input":input,"stream":true,"store":false,
        "include":["reasoning.encrypted_content"],"parallel_tool_calls":request.options.parallel_tool_calls});
    if !tools.is_empty() {
        body["tools"] = json!(tools);
        body["tool_choice"] = json!("auto");
    }
    if let Some(instructions) = &request.instructions {
        body["instructions"] = json!(instructions);
    }
    if let Some(limit) = request.options.max_output_tokens {
        body["max_output_tokens"] = json!(limit);
    }
    Ok(body)
}

pub struct ResponsesStream {
    scope: ReplayScope,
    response_id: Option<String>,
    started: bool,
    done_items: HashMap<String, Value>,
    item_calls: HashMap<String, (String, String)>,
    done_arguments: HashSet<String>,
    done_parts: HashSet<(String, u32)>,
    result: Option<ModelTurn>,
}
impl ResponsesStream {
    pub fn new(request: &ModelRequest) -> Self {
        Self {
            scope: request.replay_scope(PROTOCOL_VERSION),
            response_id: None,
            started: false,
            done_items: HashMap::new(),
            item_calls: HashMap::new(),
            done_arguments: HashSet::new(),
            done_parts: HashSet::new(),
            result: None,
        }
    }
    pub fn push(
        &mut self,
        event: SseEvent,
        events: &mut ModelEventSink<'_>,
    ) -> Result<StreamControl, ModelError> {
        if self.result.is_some() {
            return Err(protocol("event after terminal Responses event"));
        }
        if event.data.trim().is_empty() {
            return Ok(StreamControl::Continue);
        }
        let value: Value = serde_json::from_str(&event.data)
            .map_err(|_| protocol("invalid Responses event JSON"))?;
        let kind = string(&value, "type")?;
        if let Some(event_type) = &event.event {
            if event_type != kind && event_type != "message" {
                return Err(protocol("SSE event type mismatch"));
            }
        }
        if let Some(id) = value.get("response_id").and_then(Value::as_str) {
            self.check_response_id(id)?;
        }
        match kind {
            "response.created" => {
                self.check_response_id(string(&value["response"], "id")?)?;
                if self.started {
                    return Err(protocol("duplicate response.created"));
                }
                self.started = true;
                events(ModelEvent::Started);
            }
            "response.output_item.added" => {
                let item = &value["item"];
                let id = string(item, "id")?;
                if self.done_items.contains_key(id) || self.item_calls.contains_key(id) {
                    return Err(protocol("duplicate output item"));
                }
                if item.get("type").and_then(Value::as_str) == Some("function_call") {
                    let call_id = string(item, "call_id")?.to_owned();
                    let name = string(item, "name")?.to_owned();
                    self.item_calls
                        .insert(id.into(), (call_id.clone(), name.clone()));
                    events(ModelEvent::ToolCallStarted { id: call_id, name });
                }
            }
            "response.output_text.delta" | "response.refusal.delta" => {
                let id = string(&value, "item_id")?.to_owned();
                let part = part_index(&value)?;
                if self.done_items.contains_key(&id)
                    || self.done_parts.contains(&(id.clone(), part))
                {
                    return Err(protocol("text delta after part completion"));
                }
                events(ModelEvent::TextDelta {
                    item_id: id,
                    part_index: part,
                    text: string_allow_empty(&value, "delta")?.into(),
                });
            }
            "response.output_text.done" | "response.refusal.done" => {
                self.done_parts
                    .insert((string(&value, "item_id")?.into(), part_index(&value)?));
            }
            "response.reasoning_summary_text.delta" => {
                let id = string(&value, "item_id")?.to_owned();
                if self.done_items.contains_key(&id) {
                    return Err(protocol("reasoning delta after item completion"));
                }
                events(ModelEvent::ReasoningSummaryDelta {
                    item_id: id,
                    text: string_allow_empty(&value, "delta")?.into(),
                });
            }
            "response.function_call_arguments.delta" => {
                let id = string(&value, "item_id")?;
                if self.done_arguments.contains(id) || self.done_items.contains_key(id) {
                    return Err(protocol("arguments delta after completion"));
                }
                let (call_id, _) = self
                    .item_calls
                    .get(id)
                    .ok_or_else(|| protocol("arguments delta without call start"))?;
                events(ModelEvent::ToolArgumentsDelta {
                    id: call_id.clone(),
                    chunk: string_allow_empty(&value, "delta")?.into(),
                });
            }
            "response.function_call_arguments.done" => {
                let id = string(&value, "item_id")?;
                if !self.item_calls.contains_key(id) {
                    return Err(protocol("arguments done without call start"));
                }
                self.done_arguments.insert(id.into());
            }
            "response.output_item.done" => {
                let item = &value["item"];
                let id = string(item, "id")?.to_owned();
                if self.done_items.insert(id, item.clone()).is_some() {
                    return Err(protocol("duplicate output item completion"));
                }
            }
            "response.completed" | "response.incomplete" => {
                let response = &value["response"];
                self.check_response_id(string(response, "id")?)?;
                let complete = kind == "response.completed";
                if response.get("status").and_then(Value::as_str)
                    != Some(if complete { "completed" } else { "incomplete" })
                {
                    return Err(protocol("Responses terminal status mismatch"));
                }
                let mut output = response
                    .get("output")
                    .and_then(Value::as_array)
                    .cloned()
                    .ok_or_else(|| protocol("missing Responses output"))?;
                // The API's item-done reasoning may contain the final opaque bytes while
                // response.completed carries only a reduced snapshot. Preserve that item.
                for item in &mut output {
                    if item.get("type").and_then(Value::as_str) == Some("reasoning") {
                        if let Some(done) = item
                            .get("id")
                            .and_then(Value::as_str)
                            .and_then(|id| self.done_items.get(id))
                        {
                            if done.get("type").and_then(Value::as_str) != Some("reasoning") {
                                return Err(protocol("output item type changed"));
                            }
                            if done
                                .get("encrypted_content")
                                .and_then(Value::as_str)
                                .is_some_and(|opaque| !opaque.is_empty())
                            {
                                *item = done.clone();
                            }
                        }
                    }
                }
                let usage = parse_usage(response.get("usage"));
                let (text, calls, refused) = extract_output(&output, complete)?;
                let reason = if !complete {
                    match response
                        .pointer("/incomplete_details/reason")
                        .and_then(Value::as_str)
                    {
                        Some("max_output_tokens") => StopReason::OutputLimit,
                        Some("content_filter") => StopReason::Refused,
                        _ => StopReason::Incomplete,
                    }
                } else if refused {
                    StopReason::Refused
                } else if !calls.is_empty() {
                    StopReason::ToolCalls
                } else {
                    StopReason::FinalAnswer
                };
                if complete && !refused && calls.is_empty() && text.is_empty() {
                    return Err(protocol("completed response contains no supported output"));
                }
                let calls = if reason == StopReason::ToolCalls {
                    calls
                } else {
                    Vec::new()
                };
                for call in &calls {
                    events(ModelEvent::ToolCallReady { call: call.clone() });
                }
                events(ModelEvent::UsageUpdated {
                    usage: usage.clone(),
                });
                events(ModelEvent::Finished {
                    reason: reason.clone(),
                });
                self.result = Some(ModelTurn {
                    text,
                    calls,
                    stop_reason: reason,
                    usage,
                    replay: Some(ProviderReplay {
                        scope: self.scope.clone(),
                        payload: json!({"output":output}),
                    }),
                });
                return Ok(StreamControl::Done);
            }
            "response.failed" | "error" => {
                let mut error =
                    ModelError::new(ErrorKind::Provider, "Responses stream reported failure");
                error.usage = value
                    .get("response")
                    .and_then(|r| r.get("usage"))
                    .filter(|u| !u.is_null())
                    .map(|u| Box::new(parse_usage(Some(u))));
                return Err(error);
            }
            _ => {} // Additive progress/metadata events are not authority to execute.
        }
        Ok(StreamControl::Continue)
    }
    pub fn finish(self) -> Result<ModelTurn, ModelError> {
        self.result
            .ok_or_else(|| protocol("Responses stream ended before terminal response"))
    }
    fn check_response_id(&mut self, id: &str) -> Result<(), ModelError> {
        match &self.response_id {
            Some(expected) if expected != id => Err(protocol("response ID changed within stream")),
            None => {
                self.response_id = Some(id.into());
                Ok(())
            }
            _ => Ok(()),
        }
    }
}
fn extract_output(
    output: &[Value],
    complete: bool,
) -> Result<(String, Vec<ToolCall>, bool), ModelError> {
    let mut text = String::new();
    let mut calls = Vec::new();
    let mut refused = false;
    let mut ids = HashSet::new();
    for item in output {
        match item.get("type").and_then(Value::as_str) {
            Some("message") => {
                if complete
                    && matches!(item.get("status").and_then(Value::as_str),Some(status) if status!="completed")
                {
                    return Err(protocol("unfinished message in completed response"));
                }
                for part in item
                    .get("content")
                    .and_then(Value::as_array)
                    .ok_or_else(|| protocol("invalid message content"))?
                {
                    match part.get("type").and_then(Value::as_str) {
                        Some("output_text") => text.push_str(string_allow_empty(part, "text")?),
                        Some("refusal") => {
                            refused = true;
                            text.push_str(string_allow_empty(part, "refusal")?);
                        }
                        _ => {
                            return Err(ModelError::new(
                                ErrorKind::Unsupported,
                                "unsupported Responses message content",
                            ))
                        }
                    }
                }
            }
            Some("function_call") if complete => {
                if matches!(item.get("status").and_then(Value::as_str),Some(status) if status!="completed")
                {
                    return Err(protocol("unfinished tool call in completed response"));
                }
                let id = string(item, "call_id")?.to_owned();
                if !ids.insert(id.clone()) {
                    return Err(protocol("duplicate function call ID"));
                }
                calls.push(ToolCall {
                    id,
                    name: string(item, "name")?.into(),
                    arguments: string_allow_empty(item, "arguments")?.into(),
                });
            }
            Some("function_call") | Some("reasoning") => {}
            _ => {
                return Err(ModelError::new(
                    ErrorKind::Unsupported,
                    "unsupported Responses output item",
                ))
            }
        }
    }
    Ok((text, calls, refused))
}
fn parse_usage(value: Option<&Value>) -> Usage {
    let Some(value) = value.filter(|v| v.is_object()) else {
        return Usage::default();
    };
    Usage {
        input_tokens: value.get("input_tokens").and_then(Value::as_u64),
        output_tokens: value.get("output_tokens").and_then(Value::as_u64),
        total_tokens: value.get("total_tokens").and_then(Value::as_u64),
        cached_input_tokens: value
            .pointer("/input_tokens_details/cached_tokens")
            .and_then(Value::as_u64),
        reasoning_tokens: value
            .pointer("/output_tokens_details/reasoning_tokens")
            .and_then(Value::as_u64),
        source: UsageSource::Reported,
    }
}
fn protocol(message: &str) -> ModelError {
    ModelError::new(ErrorKind::Protocol, message)
}
fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str, ModelError> {
    string_allow_empty(value, key).and_then(|s| {
        if s.is_empty() {
            Err(protocol("missing nonempty event field"))
        } else {
            Ok(s)
        }
    })
}
fn string_allow_empty<'a>(value: &'a Value, key: &str) -> Result<&'a str, ModelError> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| protocol("missing string event field"))
}
fn part_index(value: &Value) -> Result<u32, ModelError> {
    value
        .get("content_index")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| protocol("invalid content index"))
}
