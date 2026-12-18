//! A declared subset of Chat Completions compatibility; never a universal wire shim.
use agent_core::{CancellationToken, ModelEventSink, ModelFuture, ModelProvider};
use agent_protocol::*;
use agent_provider_http::{HttpTransport, SseEvent, StreamControl};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};

pub const PROTOCOL_VERSION: &str = "chat-completions-v1";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaxTokensField {
    #[default]
    MaxCompletionTokens,
    MaxTokens,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ChatCompatibility {
    pub tools: bool,
    pub parallel_tool_calls: bool,
    pub send_parallel_tool_calls: bool,
    pub include_usage: bool,
    pub strict_tools: bool,
    pub require_done: bool,
    pub send_store: bool,
    pub max_tokens_field: MaxTokensField,
    /// Explicit opt-in for the nonstandard assistant `reasoning_content` string.
    pub reasoning_content: bool,
}
impl Default for ChatCompatibility {
    fn default() -> Self {
        Self {
            tools: true,
            parallel_tool_calls: false,
            send_parallel_tool_calls: true,
            include_usage: true,
            strict_tools: false,
            require_done: true,
            send_store: true,
            max_tokens_field: MaxTokensField::MaxCompletionTokens,
            reasoning_content: false,
        }
    }
}
impl ChatCompatibility {
    pub fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            tools: self.tools,
            parallel_tool_calls: self.parallel_tool_calls && self.send_parallel_tool_calls,
            ..Default::default()
        }
    }
}

pub struct ChatProvider {
    transport: HttpTransport,
    compatibility: ChatCompatibility,
}
impl ChatProvider {
    pub fn new(transport: HttpTransport, compatibility: ChatCompatibility) -> Self {
        Self {
            transport,
            compatibility,
        }
    }
    pub fn request_body(&self, request: &ModelRequest) -> Result<Value, ModelError> {
        request_body(request, &self.compatibility)
    }
}
impl ModelProvider for ChatProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        self.compatibility.capabilities()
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
            let body = request_body(request, &self.compatibility)?;
            let mut stream = ChatStream::new(request, self.compatibility.clone());
            self.transport
                .stream(
                    "chat/completions",
                    &[],
                    &[],
                    &body,
                    cancellation,
                    &mut |event| stream.push(event, events),
                )
                .await
                .map_err(|mut error| {
                    if error.usage.is_none() && stream.usage.source == UsageSource::Reported {
                        error.usage = Some(Box::new(stream.usage.clone()));
                    }
                    error
                })?;
            let known_usage = stream.usage.clone();
            let turn = stream.finish().map_err(|mut error| {
                if known_usage.source == UsageSource::Reported {
                    error.usage = Some(Box::new(known_usage));
                }
                error
            })?;
            for call in &turn.calls {
                events(ModelEvent::ToolCallReady { call: call.clone() });
            }
            events(ModelEvent::Finished {
                reason: turn.stop_reason.clone(),
            });
            Ok(turn)
        })
    }
}

pub fn request_body(
    request: &ModelRequest,
    compatibility: &ChatCompatibility,
) -> Result<Value, ModelError> {
    if request.model.provider != ProviderKind::ChatCompletions {
        return Err(ModelError::new(
            ErrorKind::InvalidRequest,
            "Chat provider kind mismatch",
        ));
    }
    compatibility.capabilities().validate(request)?;
    if request.options.parallel_tool_calls && !compatibility.send_parallel_tool_calls {
        return Err(ModelError::new(
            ErrorKind::Unsupported,
            "parallel tool parameter disabled by compatibility profile",
        ));
    }
    let mut messages = Vec::new();
    if let Some(instructions) = &request.instructions {
        messages.push(json!({"role":"system","content":instructions}));
    }
    for item in &request.history {
        match item {
            ConversationItem::User {text}=>messages.push(json!({"role":"user","content":text})),
            ConversationItem::Assistant {turn}=>{
                if let Some(replay)=&turn.replay {
                    request.validate_replay(replay,PROTOCOL_VERSION)?;
                    let message=replay.payload.get("message").filter(|m|m.is_object())
                        .ok_or_else(||protocol("invalid Chat replay message"))?;
                    if message.get("reasoning_content").is_some() && !compatibility.reasoning_content {
                        return Err(ModelError::new(ErrorKind::Unsupported,"reasoning_content replay requires explicit compatibility capability"));
                    }
                    messages.push(message.clone());
                } else {
                    let mut message=json!({"role":"assistant","content":if turn.text.is_empty(){Value::Null}else{json!(turn.text)}});
                    if !turn.calls.is_empty() {message["tool_calls"]=json!(turn.calls.iter().map(|call|json!({
                        "id":call.id,"type":"function","function":{"name":call.name,"arguments":call.arguments}
                    })).collect::<Vec<_>>());}
                    messages.push(message);
                }
            }
            ConversationItem::ToolResult {result}=>messages.push(json!({"role":"tool","tool_call_id":result.call_id,
                "content":serde_json::to_string(&json!({"ok":!result.is_error,"value":result.output})).map_err(|_|protocol("tool output serialization failed"))?})),
        }
    }
    let mut body = json!({"model":request.model.model,"messages":messages,"stream":true,"n":1});
    if compatibility.send_store {
        body["store"] = json!(false);
    }
    if compatibility.include_usage {
        body["stream_options"] = json!({"include_usage":true});
    }
    if !request.tools.is_empty() {
        body["tools"]=json!(request.tools.iter().map(|tool|{
            let mut function=json!({"name":tool.name,"description":tool.description,"parameters":tool.input_schema});
            if compatibility.strict_tools {function["strict"]=json!(true);}
            json!({"type":"function","function":function})
        }).collect::<Vec<_>>());
        body["tool_choice"] = json!("auto");
        if compatibility.send_parallel_tool_calls {
            body["parallel_tool_calls"] = json!(request.options.parallel_tool_calls);
        }
    }
    if let Some(limit) = request.options.max_output_tokens {
        body[match compatibility.max_tokens_field {
            MaxTokensField::MaxCompletionTokens => "max_completion_tokens",
            MaxTokensField::MaxTokens => "max_tokens",
        }] = json!(limit);
    }
    Ok(body)
}

#[derive(Default)]
struct PartialCall {
    id: Option<String>,
    name: String,
    arguments: String,
    started: bool,
}

pub struct ChatStream {
    scope: ReplayScope,
    compatibility: ChatCompatibility,
    response_id: Option<String>,
    saw_choice: bool,
    finished: Option<String>,
    done: bool,
    text: String,
    refusal: String,
    reasoning: Option<String>,
    calls: BTreeMap<u64, PartialCall>,
    usage: Usage,
    chunks: Vec<Value>,
}
impl ChatStream {
    pub fn new(request: &ModelRequest, compatibility: ChatCompatibility) -> Self {
        Self {
            scope: request.replay_scope(PROTOCOL_VERSION),
            compatibility,
            response_id: None,
            saw_choice: false,
            finished: None,
            done: false,
            text: String::new(),
            refusal: String::new(),
            reasoning: None,
            calls: BTreeMap::new(),
            usage: Usage::default(),
            chunks: Vec::new(),
        }
    }
    pub fn push(
        &mut self,
        event: SseEvent,
        events: &mut ModelEventSink<'_>,
    ) -> Result<StreamControl, ModelError> {
        if self.done {
            return Err(protocol("Chat data after DONE"));
        }
        if event.data.trim().is_empty() {
            return Ok(StreamControl::Continue);
        }
        if event.data.trim() == "[DONE]" {
            if !self.saw_choice || self.finished.is_none() {
                return Err(protocol("Chat DONE before finish_reason"));
            }
            self.done = true;
            return Ok(StreamControl::Done);
        }
        let value: Value =
            serde_json::from_str(&event.data).map_err(|_| protocol("invalid Chat event JSON"))?;
        if value.get("error").is_some_and(|e| !e.is_null()) {
            return Err(ModelError::new(
                ErrorKind::Provider,
                "Chat stream reported failure",
            ));
        }
        if let Some(id) = value.get("id").and_then(Value::as_str) {
            if id.is_empty() {
                return Err(protocol("empty Chat response ID"));
            }
            match &self.response_id {
                Some(expected) if expected != id => {
                    return Err(protocol("Chat response ID changed within stream"))
                }
                None => self.response_id = Some(id.into()),
                _ => {}
            }
        }
        if let Some(usage) = value.get("usage").filter(|u| !u.is_null()) {
            if !usage.is_object() {
                return Err(protocol("invalid Chat usage"));
            }
            self.usage = parse_usage(usage);
            events(ModelEvent::UsageUpdated {
                usage: self.usage.clone(),
            });
        }
        let choices = value
            .get("choices")
            .and_then(Value::as_array)
            .ok_or_else(|| protocol("missing Chat choices"))?;
        if choices.len() > 1 {
            return Err(ModelError::new(
                ErrorKind::Unsupported,
                "multiple Chat choices are not supported",
            ));
        }
        if let Some(choice) = choices.first() {
            if choice.get("index").and_then(Value::as_u64) != Some(0) {
                return Err(ModelError::new(
                    ErrorKind::Unsupported,
                    "only Chat choice index zero is supported",
                ));
            }
            if self.finished.is_some() {
                return Err(protocol("Chat choice arrived after finish_reason"));
            }
            if !self.saw_choice {
                self.saw_choice = true;
                events(ModelEvent::Started);
            }
            let delta = choice
                .get("delta")
                .and_then(Value::as_object)
                .ok_or_else(|| protocol("missing Chat delta"))?;
            self.apply_delta(delta, events)?;
            if let Some(reason) = choice.get("finish_reason").filter(|r| !r.is_null()) {
                self.finished = Some(
                    reason
                        .as_str()
                        .filter(|r| !r.is_empty())
                        .ok_or_else(|| protocol("invalid Chat finish_reason"))?
                        .into(),
                );
            }
        }
        self.chunks.push(value);
        Ok(StreamControl::Continue)
    }
    fn apply_delta(
        &mut self,
        delta: &Map<String, Value>,
        events: &mut ModelEventSink<'_>,
    ) -> Result<(), ModelError> {
        for (key, value) in delta {
            if value.is_null() {
                continue;
            }
            match key.as_str() {
                "role" => {
                    if value.as_str() != Some("assistant") {
                        return Err(protocol("unexpected Chat response role"));
                    }
                }
                "content" => {
                    let text = value
                        .as_str()
                        .ok_or_else(|| protocol("non-text Chat content is unsupported"))?;
                    self.text.push_str(text);
                    events(ModelEvent::TextDelta {
                        item_id: self
                            .response_id
                            .clone()
                            .unwrap_or_else(|| "choice-0".into()),
                        part_index: 0,
                        text: text.into(),
                    });
                }
                "refusal" => self.refusal.push_str(
                    value
                        .as_str()
                        .ok_or_else(|| protocol("invalid Chat refusal"))?,
                ),
                "reasoning_content" if self.compatibility.reasoning_content => {
                    let text = value
                        .as_str()
                        .ok_or_else(|| protocol("invalid reasoning_content delta"))?;
                    self.reasoning
                        .get_or_insert_with(String::new)
                        .push_str(text);
                    // This extension is retained for replay, not relabeled as an authorized reasoning summary.
                }
                "tool_calls" => {
                    if !self.compatibility.tools {
                        return Err(ModelError::new(
                            ErrorKind::Unsupported,
                            "Chat returned disabled tools",
                        ));
                    }
                    for fragment in value
                        .as_array()
                        .ok_or_else(|| protocol("invalid Chat tool_calls"))?
                    {
                        let index = fragment
                            .get("index")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| protocol("missing tool call index"))?;
                        let partial = self.calls.entry(index).or_default();
                        if let Some(kind) = fragment.get("type") {
                            if kind.as_str() != Some("function") {
                                return Err(ModelError::new(
                                    ErrorKind::Unsupported,
                                    "unsupported Chat tool type",
                                ));
                            }
                        }
                        if let Some(id) = fragment.get("id").filter(|i| !i.is_null()) {
                            let id = id
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .ok_or_else(|| protocol("invalid tool call ID"))?;
                            if partial.id.as_deref().is_some_and(|existing| existing != id) {
                                return Err(protocol("tool call ID changed"));
                            }
                            partial.id = Some(id.into());
                        }
                        if let Some(function) = fragment.get("function").filter(|f| !f.is_null()) {
                            let function = function
                                .as_object()
                                .ok_or_else(|| protocol("invalid tool function"))?;
                            if let Some(name) = function.get("name").filter(|n| !n.is_null()) {
                                partial.name.push_str(
                                    name.as_str()
                                        .ok_or_else(|| protocol("invalid tool function name"))?,
                                );
                            }
                            if !partial.started && !partial.name.is_empty() {
                                if let Some(id) = &partial.id {
                                    events(ModelEvent::ToolCallStarted {
                                        id: id.clone(),
                                        name: partial.name.clone(),
                                    });
                                    partial.started = true;
                                }
                            }
                            if let Some(arguments) =
                                function.get("arguments").filter(|a| !a.is_null())
                            {
                                let arguments = arguments
                                    .as_str()
                                    .ok_or_else(|| protocol("invalid tool arguments delta"))?;
                                partial.arguments.push_str(arguments);
                                if let Some(id) = &partial.id {
                                    events(ModelEvent::ToolArgumentsDelta {
                                        id: id.clone(),
                                        chunk: arguments.into(),
                                    });
                                }
                            }
                        }
                    }
                }
                _ => {
                    return Err(ModelError::new(
                        ErrorKind::Unsupported,
                        "undeclared Chat delta extension",
                    ))
                }
            }
        }
        Ok(())
    }
    pub fn finish(self) -> Result<ModelTurn, ModelError> {
        if !self.saw_choice || (self.compatibility.require_done && !self.done) {
            return Err(protocol("Chat stream ended before completion marker"));
        }
        let finish = self
            .finished
            .ok_or_else(|| protocol("Chat stream ended before finish_reason"))?;
        let mut calls = Vec::new();
        let mut ids = HashSet::new();
        let stop_reason = match finish.as_str() {
            "stop" if self.refusal.is_empty() => StopReason::FinalAnswer,
            "stop" | "content_filter" => StopReason::Refused,
            "tool_calls" if self.refusal.is_empty() => StopReason::ToolCalls,
            "tool_calls" => StopReason::Refused,
            "length" => StopReason::OutputLimit,
            "function_call" => {
                return Err(ModelError::new(
                    ErrorKind::Unsupported,
                    "legacy function_call protocol is unsupported",
                ))
            }
            _ => StopReason::ProviderOther(finish),
        };
        let mut wire_calls = Vec::new();
        if stop_reason == StopReason::ToolCalls {
            if self.calls.is_empty() {
                return Err(protocol("tool_calls finish without tool calls"));
            }
            for partial in self.calls.values() {
                let id = partial
                    .id
                    .as_ref()
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| protocol("incomplete tool call ID"))?;
                if partial.name.is_empty() || !ids.insert(id.clone()) {
                    return Err(protocol("invalid or duplicate completed tool call"));
                }
                calls.push(ToolCall {
                    id: id.clone(),
                    name: partial.name.clone(),
                    arguments: partial.arguments.clone(),
                });
                wire_calls.push(json!({"id":id,"type":"function","function":{"name":partial.name,"arguments":partial.arguments}}));
            }
        } else if stop_reason == StopReason::FinalAnswer && !self.calls.is_empty() {
            return Err(protocol("tool calls ended with non-tool finish_reason"));
        }
        if stop_reason == StopReason::FinalAnswer && self.text.is_empty() {
            return Err(protocol("Chat completed without text or calls"));
        }
        let mut message = json!({"role":"assistant","content":if self.text.is_empty(){Value::Null}else{json!(self.text)}});
        if !wire_calls.is_empty() {
            message["tool_calls"] = json!(wire_calls);
        }
        if !self.refusal.is_empty() {
            message["refusal"] = json!(self.refusal);
        }
        if let Some(reasoning) = self.reasoning {
            message["reasoning_content"] = json!(reasoning);
        }
        Ok(ModelTurn {
            text: if self.text.is_empty() {
                self.refusal
            } else {
                self.text
            },
            calls,
            stop_reason,
            usage: self.usage,
            replay: Some(ProviderReplay {
                scope: self.scope,
                payload: json!({"message":message,"chunks":self.chunks}),
            }),
        })
    }
}
fn parse_usage(value: &Value) -> Usage {
    Usage {
        input_tokens: value.get("prompt_tokens").and_then(Value::as_u64),
        output_tokens: value.get("completion_tokens").and_then(Value::as_u64),
        total_tokens: value.get("total_tokens").and_then(Value::as_u64),
        cached_input_tokens: value
            .pointer("/prompt_tokens_details/cached_tokens")
            .and_then(Value::as_u64),
        reasoning_tokens: value
            .pointer("/completion_tokens_details/reasoning_tokens")
            .and_then(Value::as_u64),
        source: UsageSource::Reported,
    }
}
fn protocol(message: &str) -> ModelError {
    ModelError::new(ErrorKind::Protocol, message)
}
