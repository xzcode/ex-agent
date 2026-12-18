//! Gemini Developer API adapter using the raw streamGenerateContent REST API.
//!
//! Raw Parts are retained independently: merging signed and unsigned Parts would
//! change the positional meaning of Gemini's opaque thought signatures.
use agent_core::{CancellationToken, ModelEventSink, ModelFuture, ModelProvider};
use agent_protocol::*;
use agent_provider_http::{HttpTransport, SseEvent, StreamControl};
use serde_json::{json, Map, Value};
use std::{
    collections::{HashSet, VecDeque},
    sync::atomic::{AtomicU64, Ordering},
};

pub const PROTOCOL_VERSION: &str = "gemini-generate-content-v1beta/1";
static NEXT_INVOCATION: AtomicU64 = AtomicU64::new(1);

pub struct GeminiProvider {
    transport: HttpTransport,
    capabilities: ProviderCapabilities,
}

impl GeminiProvider {
    pub fn new(transport: HttpTransport) -> Self {
        Self {
            transport,
            capabilities: ProviderCapabilities {
                parallel_tool_calls: true,
                ..ProviderCapabilities::default()
            },
        }
    }

    /// Model-specific limits may narrow the adapter's protocol capabilities.
    pub fn with_capabilities(mut self, capabilities: ProviderCapabilities) -> Self {
        self.capabilities = capabilities;
        self
    }
}

impl ModelProvider for GeminiProvider {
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
            self.capabilities.validate(request)?;
            let body = build_request(request)?;
            let path = model_path(&request.model.model)?;
            let mut state = GeminiStream::new(request);
            events(ModelEvent::Started);
            let stream_result = self
                .transport
                .stream(
                    &path,
                    &[("alt", "sse")],
                    &[],
                    &body,
                    cancellation,
                    &mut |event| state.event(event, events),
                )
                .await;
            if let Err(mut error) = stream_result {
                if error.usage.is_none() && state.usage().source == UsageSource::Reported {
                    error.usage = Some(Box::new(state.usage()));
                }
                return Err(error);
            }
            if cancellation.is_cancelled() {
                let mut error = ModelError::cancelled();
                error.usage = Some(Box::new(state.usage()));
                return Err(error);
            }
            state.finish(events)
        })
    }
}

/// Only a model ID (optionally prefixed by `models/`) can become a URL segment.
/// Connection configuration owns the host; model text cannot replace it.
pub fn model_path(model: &str) -> Result<String, ModelError> {
    let model = model.strip_prefix("models/").unwrap_or(model);
    if model.is_empty()
        || model.len() > 256
        || model == "."
        || model == ".."
        || !model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(invalid("Gemini model must be a simple model ID"));
    }
    Ok(format!("models/{model}:streamGenerateContent"))
}

#[derive(Debug)]
struct PendingCall {
    id: String,
    name: String,
    wire_id: Option<String>,
}

/// Translate semantic history, using scoped raw replay for model output.
/// Results for parallel calls are grouped in a single ordered user message.
pub fn build_request(request: &ModelRequest) -> Result<Value, ModelError> {
    if request.model.provider != ProviderKind::Gemini {
        return Err(invalid("Gemini adapter received a different provider kind"));
    }
    model_path(&request.model.model)?;
    ProviderCapabilities {
        parallel_tool_calls: true,
        ..ProviderCapabilities::default()
    }
    .validate(request)?;
    let mut contents = Vec::new();
    let mut pending: VecDeque<PendingCall> = VecDeque::new();
    let mut responses: Vec<Value> = Vec::new();
    for item in &request.history {
        match item {
            ConversationItem::User { text } => {
                require_resolved(&pending)?;
                contents.push(json!({"role":"user", "parts":[{"text":text}]}));
            }
            ConversationItem::Assistant { turn } => {
                require_resolved(&pending)?;
                if !turn.calls.is_empty() && turn.stop_reason != StopReason::ToolCalls {
                    return Err(invalid("non-successful Gemini history contains tool calls"));
                }
                let content = if let Some(replay) = &turn.replay {
                    request.validate_replay(replay, PROTOCOL_VERSION)?;
                    let content = replay
                        .payload
                        .get("content")
                        .filter(|v| v.is_object())
                        .ok_or_else(|| invalid("Gemini replay is missing content"))?;
                    if content.get("role").and_then(Value::as_str) != Some("model") {
                        return Err(invalid("Gemini replay has an invalid model role"));
                    }
                    let parts = content
                        .get("parts")
                        .and_then(Value::as_array)
                        .ok_or_else(|| invalid("Gemini replay is missing Parts"))?;
                    let wire_calls: Vec<&Value> = parts
                        .iter()
                        .filter_map(|part| part.get("functionCall"))
                        .collect();
                    if wire_calls.len() != turn.calls.len() {
                        return Err(invalid("Gemini semantic calls do not match replay"));
                    }
                    let mut seen = HashSet::new();
                    for (wire, call) in wire_calls.into_iter().zip(&turn.calls) {
                        let name = wire.get("name").and_then(Value::as_str);
                        let args = wire.get("args").cloned().unwrap_or_else(|| json!({}));
                        let normalized: Value = serde_json::from_str(&call.arguments)
                            .map_err(|_| invalid("Gemini history has invalid call arguments"))?;
                        let wire_id = match wire.get("id") {
                            None => None,
                            Some(Value::String(id)) if !id.is_empty() => Some(id.clone()),
                            _ => return Err(invalid("Gemini replay has an invalid call ID")),
                        };
                        if name != Some(call.name.as_str())
                            || normalized != args
                            || !args.is_object()
                            || call.id.is_empty()
                            || !seen.insert(call.id.clone())
                            || wire_id.as_ref().is_some_and(|id| id != &call.id)
                        {
                            return Err(invalid("Gemini call binding does not match replay"));
                        }
                        pending.push_back(PendingCall {
                            id: call.id.clone(),
                            name: call.name.clone(),
                            wire_id,
                        });
                    }
                    content.clone()
                } else {
                    if !turn.calls.is_empty() {
                        return Err(invalid("Gemini tool history requires its original replay"));
                    }
                    json!({"role":"model", "parts":[{"text":turn.text}]})
                };
                contents.push(content);
            }
            ConversationItem::ToolResult { result } => {
                let call = pending
                    .pop_front()
                    .ok_or_else(|| invalid("Gemini result has no pending function call"))?;
                if call.id != result.call_id || call.name != result.name {
                    return Err(invalid(
                        "Gemini function results must match call order and ID",
                    ));
                }
                let response = if result.is_error {
                    json!({"error":result.output})
                } else {
                    json!({"result":result.output})
                };
                let mut function_response = json!({"name":call.name, "response":response});
                if let Some(id) = call.wire_id {
                    function_response["id"] = Value::String(id);
                }
                responses.push(json!({"functionResponse":function_response}));
                if pending.is_empty() {
                    contents.push(json!({"role":"user", "parts":std::mem::take(&mut responses)}));
                }
            }
        }
    }
    require_resolved(&pending)?;
    if contents.is_empty() {
        return Err(invalid("Gemini request requires conversation content"));
    }
    let mut body = json!({"contents":contents, "generationConfig":{"candidateCount":1}});
    if let Some(instructions) = &request.instructions {
        body["systemInstruction"] = json!({"parts":[{"text":instructions}]});
    }
    if let Some(limit) = request.options.max_output_tokens {
        body["generationConfig"]["maxOutputTokens"] = json!(limit);
    }
    if !request.tools.is_empty() {
        let definitions: Vec<Value> = request
            .tools
            .iter()
            .map(|tool| {
                json!({"name":tool.name, "description":tool.description,
                    "parametersJsonSchema":tool.input_schema})
            })
            .collect();
        body["tools"] = json!([{"functionDeclarations":definitions}]);
        body["toolConfig"] = json!({"functionCallingConfig":{"mode":"AUTO"}});
    }
    Ok(body)
}

fn require_resolved(pending: &VecDeque<PendingCall>) -> Result<(), ModelError> {
    if pending.is_empty() {
        Ok(())
    } else {
        Err(invalid("Gemini request has unresolved function calls"))
    }
}

fn invalid(message: &str) -> ModelError {
    ModelError::new(ErrorKind::InvalidRequest, message)
}

/// Incremental business-event parser; SSE byte framing is shared across adapters.
pub struct GeminiStream {
    scope: ReplayScope,
    synthetic_prefix: String,
    parallel_allowed: bool,
    parts: Vec<Value>,
    chunks: Vec<Value>,
    text: String,
    calls: Vec<ToolCall>,
    seen_calls: HashSet<String>,
    response_id: Option<String>,
    finish_reason: Option<StopReason>,
    usage_metadata: Map<String, Value>,
}

impl GeminiStream {
    pub fn new(request: &ModelRequest) -> Self {
        Self {
            scope: request.replay_scope(PROTOCOL_VERSION),
            // Context can be reset while the Runtime's execution ledger remains.
            // A per-invocation namespace must not depend on history length.
            synthetic_prefix: format!(
                "gemini-{}-{}",
                request.session_id,
                NEXT_INVOCATION.fetch_add(1, Ordering::Relaxed)
            ),
            parallel_allowed: request.options.parallel_tool_calls,
            parts: Vec::new(),
            chunks: Vec::new(),
            text: String::new(),
            calls: Vec::new(),
            seen_calls: HashSet::new(),
            response_id: None,
            finish_reason: None,
            usage_metadata: Map::new(),
        }
    }

    pub fn usage(&self) -> Usage {
        let number = |key: &str| self.usage_metadata.get(key).and_then(Value::as_u64);
        // The wire's candidates counter excludes thought tokens. Both generated
        // counters form normalized output; cached input remains only a subset.
        // Missing supplemental counters are not evidence of zero. A reported
        // total that equals every known component proves omitted components are
        // zero; otherwise normalized inclusive counters remain unknown. This
        // also prevents Usage::total() from undercounting an incomplete snapshot.
        let known_total = [
            "promptTokenCount",
            "toolUsePromptTokenCount",
            "candidatesTokenCount",
            "thoughtsTokenCount",
        ]
        .into_iter()
        .try_fold(0u64, |sum, key| sum.checked_add(number(key).unwrap_or(0)));
        let zero_extras_proven =
            number("totalTokenCount").is_some() && number("totalTokenCount") == known_total;
        let input_tokens = number("promptTokenCount").and_then(|n| {
            if number("toolUsePromptTokenCount").is_some() || zero_extras_proven {
                n.checked_add(number("toolUsePromptTokenCount").unwrap_or(0))
            } else {
                None
            }
        });
        let output_tokens = number("candidatesTokenCount").and_then(|n| {
            if number("thoughtsTokenCount").is_some() || zero_extras_proven {
                n.checked_add(number("thoughtsTokenCount").unwrap_or(0))
            } else {
                None
            }
        });
        Usage {
            input_tokens,
            output_tokens,
            total_tokens: number("totalTokenCount"),
            cached_input_tokens: number("cachedContentTokenCount"),
            reasoning_tokens: number("thoughtsTokenCount"),
            source: if self.usage_metadata.is_empty() {
                UsageSource::Unknown
            } else {
                UsageSource::Reported
            },
        }
    }

    fn error(&self, kind: ErrorKind, message: &str) -> ModelError {
        let mut error = ModelError::new(kind, message);
        if self.usage().source == UsageSource::Reported {
            error.usage = Some(Box::new(self.usage()));
        }
        error
    }

    pub fn event(
        &mut self,
        event: SseEvent,
        events: &mut ModelEventSink<'_>,
    ) -> Result<StreamControl, ModelError> {
        if event.data.trim().is_empty() {
            return Ok(StreamControl::Continue);
        }
        let value: Value = serde_json::from_str(&event.data)
            .map_err(|_| self.error(ErrorKind::Protocol, "invalid Gemini stream JSON"))?;
        if !value.is_object() {
            return Err(self.error(ErrorKind::Protocol, "Gemini stream event must be an object"));
        }
        if let Some(error) = value.get("error") {
            let kind = match error.get("status").and_then(Value::as_str) {
                Some("UNAUTHENTICATED" | "PERMISSION_DENIED") => ErrorKind::Authentication,
                Some("RESOURCE_EXHAUSTED") => ErrorKind::RateLimit,
                _ => ErrorKind::Provider,
            };
            return Err(self.error(kind, "Gemini stream returned an error"));
        }
        if let Some(id) = value.get("responseId") {
            let id = id
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or_else(|| self.error(ErrorKind::Protocol, "invalid Gemini response ID"))?;
            if self.response_id.as_deref().is_some_and(|prior| prior != id) {
                return Err(
                    self.error(ErrorKind::Protocol, "Gemini response ID changed mid-stream")
                );
            }
            self.response_id = Some(id.into());
        }
        if let Some(usage) = value.get("usageMetadata") {
            let usage = usage.as_object().ok_or_else(|| {
                self.error(
                    ErrorKind::Protocol,
                    "Gemini usageMetadata must be an object",
                )
            })?;
            for key in [
                "promptTokenCount",
                "toolUsePromptTokenCount",
                "candidatesTokenCount",
                "thoughtsTokenCount",
                "totalTokenCount",
                "cachedContentTokenCount",
            ] {
                if let Some(value) = usage.get(key) {
                    if value.as_u64().is_none() {
                        return Err(self.error(ErrorKind::Protocol, "invalid Gemini token count"));
                    }
                }
            }
            // Each usageMetadata is a cumulative snapshot, not an update delta.
            // Retaining a previous total while newer partial counts grow would
            // let a budget use a stale, lower total.
            self.usage_metadata = usage.clone();
            events(ModelEvent::UsageUpdated {
                usage: self.usage(),
            });
        }
        if let Some(reason) = value.pointer("/promptFeedback/blockReason") {
            let reason = reason.as_str().ok_or_else(|| {
                self.error(ErrorKind::Protocol, "invalid Gemini prompt blocking reason")
            })?;
            if reason != "BLOCK_REASON_UNSPECIFIED" && !reason.is_empty() {
                if self.finish_reason.is_some() || !self.parts.is_empty() {
                    return Err(self.error(ErrorKind::Protocol, "conflicting Gemini prompt block"));
                }
                self.finish_reason = Some(StopReason::Refused);
            }
        }
        if let Some(candidates) = value.get("candidates") {
            let candidates = candidates.as_array().ok_or_else(|| {
                self.error(ErrorKind::Protocol, "Gemini candidates must be an array")
            })?;
            if candidates.len() > 1 {
                return Err(self.error(
                    ErrorKind::Unsupported,
                    "multiple Gemini candidates are unsupported",
                ));
            }
            if let Some(candidate) = candidates.first() {
                if !candidate.is_object() {
                    return Err(self.error(ErrorKind::Protocol, "invalid Gemini candidate"));
                }
                if candidate
                    .get("index")
                    .is_some_and(|index| index.as_u64() != Some(0))
                {
                    return Err(self.error(
                        ErrorKind::Unsupported,
                        "only Gemini candidate zero is supported",
                    ));
                }
                if let Some(content) = candidate.get("content") {
                    if !content.is_object()
                        || content
                            .get("role")
                            .is_some_and(|role| role.as_str() != Some("model"))
                    {
                        return Err(self.error(ErrorKind::Protocol, "invalid Gemini model content"));
                    }
                    if let Some(parts) = content.get("parts") {
                        let parts = parts.as_array().ok_or_else(|| {
                            self.error(ErrorKind::Protocol, "Gemini Parts must be an array")
                        })?;
                        if self.finish_reason.is_some() && !parts.is_empty() {
                            return Err(self
                                .error(ErrorKind::Protocol, "Gemini content after finish reason"));
                        }
                        for part in parts {
                            self.part(part, events)?;
                        }
                    }
                }
                if let Some(reason) = candidate.get("finishReason") {
                    let reason = reason.as_str().ok_or_else(|| {
                        self.error(ErrorKind::Protocol, "invalid Gemini finish reason")
                    })?;
                    if !reason.is_empty() && reason != "FINISH_REASON_UNSPECIFIED" {
                        if self.finish_reason.is_some() {
                            return Err(
                                self.error(ErrorKind::Protocol, "duplicate Gemini finish reason")
                            );
                        }
                        self.finish_reason = Some(match reason {
                            "STOP" if self.calls.is_empty() => StopReason::FinalAnswer,
                            "STOP" => StopReason::ToolCalls,
                            "MAX_TOKENS" => StopReason::OutputLimit,
                            "SAFETY"
                            | "RECITATION"
                            | "BLOCKLIST"
                            | "PROHIBITED_CONTENT"
                            | "SPII"
                            | "IMAGE_SAFETY"
                            | "IMAGE_PROHIBITED_CONTENT"
                            | "IMAGE_RECITATION"
                            | "ESCALATION"
                            | "PUP_LIMITED_DISABLED" => StopReason::Refused,
                            "MALFORMED_FUNCTION_CALL"
                            | "MALFORMED_RESPONSE"
                            | "MISSING_THOUGHT_SIGNATURE"
                            | "UNEXPECTED_TOOL_CALL"
                            | "TOO_MANY_TOOL_CALLS"
                            | "CONTINUATION" => StopReason::Incomplete,
                            other => StopReason::ProviderOther(
                                if other.len() <= 64
                                    && other.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
                                {
                                    other.into()
                                } else {
                                    "unrecognized Gemini finish reason".into()
                                },
                            ),
                        });
                    }
                }
            }
        }
        self.chunks.push(value);
        // Gemini can append usage after the candidate finish reason. Do not
        // abandon the transport until EOF; any later content is rejected above.
        Ok(StreamControl::Continue)
    }

    fn part(&mut self, part: &Value, events: &mut ModelEventSink<'_>) -> Result<(), ModelError> {
        if !part.is_object() {
            return Err(self.error(ErrorKind::Protocol, "Gemini Part must be an object"));
        }
        if [
            "inlineData",
            "fileData",
            "executableCode",
            "codeExecutionResult",
            "toolCall",
            "toolResponse",
            "functionResponse",
        ]
        .iter()
        .any(|key| part.get(key).is_some())
        {
            return Err(self.error(
                ErrorKind::Unsupported,
                "Gemini returned an unsupported output modality or hosted tool",
            ));
        }
        if part.get("text").is_some() && part.get("functionCall").is_some() {
            return Err(self.error(
                ErrorKind::Protocol,
                "Gemini Part has conflicting data variants",
            ));
        }
        if part.get("thoughtSignature").is_some_and(|s| !s.is_string()) {
            return Err(self.error(ErrorKind::Protocol, "invalid Gemini thought signature"));
        }
        if let Some(text) = part.get("text") {
            let text = text
                .as_str()
                .ok_or_else(|| self.error(ErrorKind::Protocol, "invalid Gemini text Part"))?;
            let thought = match part.get("thought") {
                None => false,
                Some(Value::Bool(thought)) => *thought,
                _ => return Err(self.error(ErrorKind::Protocol, "invalid Gemini thought flag")),
            };
            if !text.is_empty() {
                let item_id = format!("{}-candidate-0", self.synthetic_prefix);
                if thought {
                    events(ModelEvent::ReasoningSummaryDelta {
                        item_id,
                        text: text.into(),
                    });
                } else {
                    let part_index = u32::try_from(self.parts.len())
                        .map_err(|_| self.error(ErrorKind::Protocol, "too many Gemini Parts"))?;
                    self.text.push_str(text);
                    events(ModelEvent::TextDelta {
                        item_id,
                        part_index,
                        text: text.into(),
                    });
                }
            }
        }
        if let Some(call) = part.get("functionCall") {
            if !call.is_object() {
                return Err(self.error(ErrorKind::Protocol, "invalid Gemini function call"));
            }
            if call.get("partialArgs").is_some()
                || call
                    .get("willContinue")
                    .is_some_and(|v| v != &Value::Bool(false))
            {
                return Err(self.error(
                    ErrorKind::Unsupported,
                    "Gemini partial function arguments are not enabled",
                ));
            }
            let name = call
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    self.error(ErrorKind::Protocol, "Gemini function name is missing")
                })?;
            let arguments = call.get("args").cloned().unwrap_or_else(|| json!({}));
            if !arguments.is_object() {
                return Err(self.error(
                    ErrorKind::Protocol,
                    "Gemini function args must be an object",
                ));
            }
            let id = match call.get("id") {
                Some(Value::String(id)) if !id.is_empty() => id.clone(),
                None => format!("{}-{}", self.synthetic_prefix, self.parts.len()),
                _ => return Err(self.error(ErrorKind::Protocol, "invalid Gemini function ID")),
            };
            if !self.seen_calls.insert(id.clone()) {
                return Err(self.error(ErrorKind::Protocol, "duplicate Gemini function ID"));
            }
            let call = ToolCall {
                id,
                name: name.into(),
                arguments: arguments.to_string(),
            };
            events(ModelEvent::ToolCallStarted {
                id: call.id.clone(),
                name: call.name.clone(),
            });
            events(ModelEvent::ToolArgumentsDelta {
                id: call.id.clone(),
                chunk: call.arguments.clone(),
            });
            self.calls.push(call);
        }
        self.parts.push(part.clone());
        Ok(())
    }

    pub fn finish(self, events: &mut ModelEventSink<'_>) -> Result<ModelTurn, ModelError> {
        let reason = self.finish_reason.clone().ok_or_else(|| {
            self.error(
                ErrorKind::Protocol,
                "Gemini stream ended without a finish reason",
            )
        })?;
        if reason == StopReason::FinalAnswer && self.text.is_empty() {
            return Err(self.error(
                ErrorKind::Protocol,
                "Gemini completed without text or a function call",
            ));
        }
        if reason == StopReason::ToolCalls && !self.parallel_allowed && self.calls.len() > 1 {
            return Err(self.error(
                ErrorKind::Unsupported,
                "Gemini returned multiple calls while parallel calls are disabled",
            ));
        }
        let usage = self.usage();
        let calls = if reason == StopReason::ToolCalls {
            self.calls
        } else {
            Vec::new()
        };
        for call in &calls {
            events(ModelEvent::ToolCallReady { call: call.clone() });
        }
        events(ModelEvent::Finished {
            reason: reason.clone(),
        });
        Ok(ModelTurn {
            text: self.text,
            calls,
            stop_reason: reason,
            usage,
            replay: Some(ProviderReplay {
                scope: self.scope,
                payload: json!({
                    "content":{"role":"model", "parts":self.parts},
                    "chunks":self.chunks,
                    "usageMetadata":self.usage_metadata,
                }),
            }),
        })
    }
}
