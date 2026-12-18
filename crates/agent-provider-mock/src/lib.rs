//! Deterministic scenarios exercise the same runtime as real adapters, without network access.
use agent_core::{CancellationToken, ModelEventSink, ModelFuture, ModelProvider};
use agent_protocol::*;
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
};

#[derive(Default)]
pub struct MockProvider {
    attempts: Mutex<HashMap<String, u64>>,
}
static NEXT_CALL_ID: AtomicU64 = AtomicU64::new(1);
impl MockProvider {
    pub fn new() -> Self {
        Self::default()
    }
}
impl ModelProvider for MockProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::default()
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
            if request.model.provider != ProviderKind::Mock {
                return Err(ModelError::new(
                    ErrorKind::InvalidRequest,
                    "mock provider kind mismatch",
                ));
            }
            events(ModelEvent::Started);
            let user_position = request
                .history
                .iter()
                .rposition(|i| matches!(i, ConversationItem::User { .. }))
                .ok_or_else(|| {
                    ModelError::new(ErrorKind::InvalidRequest, "mock needs a user message")
                })?;
            let prompt = match &request.history[user_position] {
                ConversationItem::User { text } => text.as_str(),
                _ => unreachable!(),
            };
            let results: Vec<_> = request.history[user_position..]
                .iter()
                .filter_map(|i| match i {
                    ConversationItem::ToolResult { result } => Some(result),
                    _ => None,
                })
                .collect();
            let key = format!(
                "{}:{}:{}:{}:{prompt}",
                request.session_id,
                request.model.connection,
                user_position,
                results.len()
            );
            let attempt = {
                let mut map = self
                    .attempts
                    .lock()
                    .map_err(|_| ModelError::new(ErrorKind::Provider, "mock state poisoned"))?;
                let value = map.entry(key).or_insert(0);
                *value += 1;
                *value
            };
            if prompt == "/quota" {
                return Err(ModelError::new(
                    ErrorKind::RateLimit,
                    "mock quota exhausted",
                ));
            }
            if prompt == "/retry-exhausted"
                || ((prompt == "/retry" || prompt == "/retry-after-tool" && results.len() == 1)
                    && attempt == 1)
            {
                let mut error =
                    ModelError::new(ErrorKind::Transport, "mock transient connection failure");
                error.retryable = true;
                return Err(error);
            }
            let mut turn = ModelTurn {
                text: String::new(),
                calls: Vec::new(),
                stop_reason: StopReason::FinalAnswer,
                usage: Usage {
                    input_tokens: Some(20),
                    output_tokens: Some(10),
                    total_tokens: Some(30),
                    source: UsageSource::Reported,
                    ..Default::default()
                },
                replay: None,
            };
            let id = format!("mock-{}", NEXT_CALL_ID.fetch_add(1, Ordering::Relaxed));
            let call = |name: &str, arguments: String| ToolCall {
                id: id.clone(),
                name: name.into(),
                arguments,
            };
            match prompt {
                "/chain" | "/retry-after-tool" => match results.len() {
                    0 => turn.calls.push(call("add", r#"{"a":100,"b":200}"#.into())),
                    1 => {
                        let a = results[0].output["value"].as_i64().ok_or_else(|| {
                            ModelError::new(
                                ErrorKind::Protocol,
                                "mock expected successful add feedback",
                            )
                        })?;
                        turn.calls
                            .push(call("multiply", json!({"a":a,"b":2}).to_string()));
                    }
                    _ => turn.text = format!("结果：{}", results.last().unwrap().output["value"]),
                },
                "/recover" => match results.len() {
                    0 => turn
                        .calls
                        .push(call("add", r#"{"a":"100","b":200}"#.into())),
                    1 if results[0].is_error => {
                        turn.calls.push(call("add", r#"{"a":100,"b":200}"#.into()))
                    }
                    _ => {
                        turn.text =
                            format!("错误修正后：{}", results.last().unwrap().output["value"])
                    }
                },
                "/loop" | "/duplicate" => {
                    let mut c = call("add", r#"{"a":1,"b":1}"#.into());
                    if prompt == "/duplicate" {
                        if let Some(prior) = results.first() {
                            c.id = prior.call_id.clone();
                        }
                    }
                    turn.calls.push(c);
                }
                "/unknown" if results.is_empty() => {
                    turn.calls.push(call("unexposed_tool", "{}".into()))
                }
                "/unknown" => turn.text = "未暴露工具已被拒绝。".into(),
                "/refuse" => turn.stop_reason = StopReason::Refused,
                "/truncated" => turn.stop_reason = StopReason::OutputLimit,
                "/incomplete" => turn.stop_reason = StopReason::Incomplete,
                "/missing-usage" => {
                    turn.usage = Usage::default();
                    turn.calls.push(call("add", r#"{"a":1,"b":2}"#.into()));
                }
                _ => {
                    turn.text =
                        "Mock 演示：使用 /chain、/recover、/retry-after-tool、/loop、/duplicate。"
                            .into()
                }
            }
            if !turn.calls.is_empty() {
                turn.stop_reason = StopReason::ToolCalls;
            }
            for call in &turn.calls {
                events(ModelEvent::ToolCallReady { call: call.clone() });
            }
            if !turn.text.is_empty() {
                events(ModelEvent::TextDelta {
                    item_id: format!("mock-{user_position}"),
                    part_index: 0,
                    text: turn.text.clone(),
                });
            }
            events(ModelEvent::UsageUpdated {
                usage: turn.usage.clone(),
            });
            events(ModelEvent::Finished {
                reason: turn.stop_reason.clone(),
            });
            Ok(turn)
        })
    }
}
