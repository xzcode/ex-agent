//! M10: the M09 loop, wrapped in a small stateful runtime.
use crate::{feedback, registry::{self, ToolRegistry}, retry::ModelFailure, streaming::{self, Answer}};
use reqwest::Client;
use serde_json::{json, Value};
use std::{collections::HashSet, error::Error, time::Instant};

#[derive(Clone, Copy)]
pub struct RuntimeConfig {
    pub max_attempts: u64,
    pub max_retries: u64,
    pub max_tokens: Option<u64>,
    pub max_output_tokens: Option<u64>,
}
impl Default for RuntimeConfig {
    fn default() -> Self {
        Self { max_attempts: 12, max_retries: 2, max_tokens: None, max_output_tokens: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle, Preparing, RequestingModel, RetryWaiting,
    ExecutingTool, FeedingBack, Completed, Stopped, Failed,
}
impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle", Self::Preparing => "preparing",
            Self::RequestingModel => "requesting_model", Self::RetryWaiting => "retry_waiting",
            Self::ExecutingTool => "executing_tool", Self::FeedingBack => "feeding_back",
            Self::Completed => "completed", Self::Stopped => "stopped", Self::Failed => "failed",
        }
    }
}

// Usage is a lower bound: interrupted/failed requests can be billable
// without returning usage. Never convert unknown attempts into "zero cost".
#[derive(Default, Debug)]
struct Stats {
    attempts: u64,
    responses: u64,
    retries: u64,
    tool_attempts: u64,
    tool_successes: u64,
    tool_failures: u64,
    input_tokens: u64,
    output_tokens: u64,
    total_tokens: u64,
    unreported_attempts: u64,
}
impl Stats {
    fn record_usage(&mut self, usage: &Value) -> bool {
        let input = usage["input_tokens"].as_u64();
        let output = usage["output_tokens"].as_u64();
        let total = usage["total_tokens"].as_u64().or_else(|| input?.checked_add(output?));
        if let Some(n) = input { self.input_tokens = self.input_tokens.saturating_add(n); }
        if let Some(n) = output { self.output_tokens = self.output_tokens.saturating_add(n); }
        if let Some(n) = total {
            self.total_tokens = self.total_tokens.saturating_add(n);
            true
        } else {
            self.unreported_attempts += 1;
            false
        }
    }
    fn merge(&mut self, other: &Stats) {
        self.attempts = self.attempts.saturating_add(other.attempts);
        self.responses = self.responses.saturating_add(other.responses);
        self.retries = self.retries.saturating_add(other.retries);
        self.tool_attempts = self.tool_attempts.saturating_add(other.tool_attempts);
        self.tool_successes = self.tool_successes.saturating_add(other.tool_successes);
        self.tool_failures = self.tool_failures.saturating_add(other.tool_failures);
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.total_tokens = self.total_tokens.saturating_add(other.total_tokens);
        self.unreported_attempts = self.unreported_attempts.saturating_add(other.unreported_attempts);
    }
    fn to_json(&self) -> Value {
        json!({
            "model_attempts":self.attempts, "completed_model_responses":self.responses,
            "retries":self.retries, "tool_attempts":self.tool_attempts,
            "tool_successes":self.tool_successes, "tool_failures":self.tool_failures,
            "reported_input_tokens":self.input_tokens, "reported_output_tokens":self.output_tokens,
            "reported_total_tokens":self.total_tokens, "unreported_attempts":self.unreported_attempts
        })
    }
}

pub struct RuntimeEvent {
    pub turn_id: u64,
    pub sequence: u64,
    pub state: State,
    pub kind: &'static str,
    pub data: Value,
}
impl RuntimeEvent {
    pub fn to_json(&self) -> Value {
        json!({"turn_id":self.turn_id,"sequence":self.sequence,
            "state":self.state.as_str(),"kind":self.kind,"data":self.data})
    }
}

pub struct TurnReport {
    turn_id: u64,
    sequence: u64,
    state: State,
    reason: String,
    pub final_answer: Option<String>,
    stats: Stats,
    elapsed_ms: u128,
    config: RuntimeConfig,
}
impl TurnReport {
    fn new(turn_id: u64, config: RuntimeConfig) -> Self {
        Self { turn_id, sequence:0, state:State::Idle, reason:String::new(),final_answer:None,
            stats:Stats::default(), elapsed_ms:0, config }
    }
    fn emit(&mut self, state: State, kind: &'static str, data: Value,
            sink: &mut impl FnMut(&RuntimeEvent)) {
        self.state = state;
        self.sequence += 1;
        sink(&RuntimeEvent { turn_id:self.turn_id,sequence:self.sequence,state,kind,data });
    }
    pub fn to_json(&self) -> Value {
        json!({"turn_id":self.turn_id,"state":self.state.as_str(),"reason":self.reason,
            "elapsed_ms":self.elapsed_ms,"event_count":self.sequence,"stats":self.stats.to_json(),
            "final_answer":self.final_answer,
            "limits":{"max_attempts":self.config.max_attempts,"max_retries":self.config.max_retries,
                "max_tokens":self.config.max_tokens,"max_output_tokens":self.config.max_output_tokens},
            "reported_token_threshold_reached":self.config.max_tokens
                .is_some_and(|limit|self.stats.total_tokens >= limit)})
    }
}

enum Halt { Stopped(String), Failed(String) }

// The runtime owns conversation state and tool registry. It does not read stdin.
pub struct AgentRuntime {
    model: String,
    instructions: Option<String>,
    registry: ToolRegistry,
    wire_tools: Vec<Value>,
    live: Option<(Client, String)>,
    config: RuntimeConfig,
    trace: bool,
    history: Vec<Value>,
    // Kept for this process even after rollback/reset. Not persistent idempotency.
    seen_calls: HashSet<String>,
    request_number: u64,
    turn_number: u64,
    session: Stats,
}

impl AgentRuntime {
    pub fn new(model:String, instructions:Option<String>, registry:ToolRegistry,
               live:Option<(Client,String)>, config:RuntimeConfig, trace:bool) -> Self {
        let wire_tools = registry.definitions().into_iter().map(registry::openai_definition).collect();
        Self { model,instructions,registry,wire_tools,live,config,trace,history:Vec::new(),
            seen_calls:HashSet::new(),request_number:0,turn_number:0,session:Stats::default() }
    }
    pub fn registry(&self) -> &ToolRegistry { &self.registry }
    pub fn reset_history(&mut self) { self.history.clear(); }
    pub fn session_stats(&self) -> Value { self.session.to_json() }

    pub async fn run_turn(&mut self, prompt:&str, mut sink:impl FnMut(&RuntimeEvent)) -> TurnReport {
        self.turn_number += 1;
        let mut report = TurnReport::new(self.turn_number,self.config);
        let started = Instant::now();
        let checkpoint = self.history.len();
        report.emit(State::Preparing,"turn_started",json!({}),&mut sink);
        self.history.push(json!({"role":"user","content":prompt}));

        let (state, reason) = match self.run_loop(prompt,&mut report,&mut sink).await {
            Ok(text) => {
                report.final_answer = Some(text);
                (State::Completed,"model returned no further tool call".to_owned())
            }
            Err(Halt::Stopped(reason)) => (State::Stopped,reason),
            Err(Halt::Failed(reason)) => (State::Failed,reason),
        };
        if state != State::Completed {
            self.history.truncate(checkpoint);
        }
        // Accounting and call IDs are not rolled back with the conversation.
        self.session.merge(&report.stats);
        report.elapsed_ms = started.elapsed().as_millis();
        report.reason = reason;
        let data = json!({"reason":report.reason});
        report.emit(state,"turn_finished",data,&mut sink);
        report
    }

    fn check_next_request(&self, report: &TurnReport) -> Result<(), Halt> {
        if report.stats.attempts >= self.config.max_attempts {
            return Err(Halt::Stopped("Model request budget exhausted; pending tool not executed.".into()));
        }
        // The Responses API requires max_output_tokens >=16. A reported-token
        // threshold is not a hard cost ceiling because input is not reserved.
        if self.config.max_tokens.is_some_and(|limit|
            limit.saturating_sub(report.stats.total_tokens) < 16) {
            return Err(Halt::Stopped("Reported token budget leaves fewer than 16 tokens for another response.".into()));
        }
        Ok(())
    }

    async fn run_loop(&mut self, prompt:&str, report:&mut TurnReport,
                      sink:&mut impl FnMut(&RuntimeEvent)) -> Result<String, Halt> {
        let mut step = 1_usize;
        loop {
            self.check_next_request(report)?;
            let mut request = json!({
                "model":self.model,"input":&self.history,"store":false,"stream":true,
                "include":["reasoning.encrypted_content"],"tools":&self.wire_tools,
                "tool_choice":"auto","parallel_tool_calls":false
            });
            if let Some(text) = &self.instructions { request["instructions"] = json!(text); }
            let mut output_cap = self.config.max_output_tokens;
            if let Some(limit) = self.config.max_tokens {
                let remaining = limit.saturating_sub(report.stats.total_tokens);
                output_cap = Some(output_cap.map_or(remaining, |cap| cap.min(remaining)));
            }
            if let Some(cap) = output_cap { request["max_output_tokens"] = json!(cap); }

            // Only retry THIS model request. Never restart the whole turn.
            let mut retry_index = 0;
            let answer = loop {
                self.check_next_request(report)?;
                report.stats.attempts += 1;
                if retry_index > 0 { report.stats.retries += 1; }
                self.request_number += 1;
                if self.trace { eprintln!("request: {request}"); }
                report.emit(State::RequestingModel,"model_request",json!({
                    "step":step,"attempt":report.stats.attempts,"retry_index":retry_index,
                    "max_output_tokens":output_cap
                }),sink);

                let result = match &self.live {
                    Some((client,key)) => streaming::ask_model(client,key,&request,self.trace).await,
                    None => demo_attempt(prompt,step,retry_index,self.history.last(),self.trace,self.request_number),
                };
                match result {
                    Ok(answer) => {
                        report.stats.responses += 1;
                        let known = report.stats.record_usage(&answer.usage);
                        report.emit(State::RequestingModel,"model_usage",json!({
                            "usage":answer.usage,"reported_total_tokens":report.stats.total_tokens
                        }),sink);
                        break (answer, known);
                    }
                    Err(error) => {
                        let failure = error.downcast_ref::<ModelFailure>();
                        let usage = failure.and_then(|f| f.usage.as_ref()).cloned().unwrap_or(Value::Null);
                        report.stats.record_usage(&usage);
                        let retry_hint = failure.and_then(|f|f.retry_after);
                        report.emit(State::RequestingModel,"model_error",json!({
                            "message":error.to_string(),"usage":usage,"retryable":retry_hint.is_some()
                        }),sink);
                        let Some(hint) = retry_hint else { return Err(Halt::Failed(error.to_string())); };
                        if retry_index >= self.config.max_retries {
                            return Err(Halt::Failed(format!("Retry limit reached: {error}")));
                        }
                        self.check_next_request(report)?;
                        let delay = crate::retry::backoff(retry_index,hint);
                        report.emit(State::RetryWaiting,"retry_scheduled",json!({
                            "delay_ms":delay.as_millis(),"next_retry":retry_index+1,"demo":self.live.is_none()
                        }),sink);
                        if self.live.is_some() { tokio::time::sleep(delay).await; }
                        retry_index += 1;
                    }
                }
            };

            let (answer, usage_known) = answer;
            self.history.extend(answer.output);
            let Some(call) = answer.call else { return Ok(answer.text); };

            // Do not execute a tool if no next model attempt can consume its result.
            self.check_next_request(report)?;
            if self.config.max_tokens.is_some() && !usage_known {
                return Err(Halt::Stopped("Token usage missing; cannot safely continue a budgeted tool turn.".into()));
            }
            if !self.seen_calls.insert(call.call_id.clone()) {
                return Err(Halt::Stopped(format!("Duplicate call_id {}; tool not executed again.",call.call_id)));
            }
            report.stats.tool_attempts += 1;
            report.emit(State::ExecutingTool,"tool_started",json!({
                "name":call.name,"call_id":call.call_id
            }),sink);
            let result = self.registry.execute(&call);
            let data = match &result {
                Ok(value) => {
                    report.stats.tool_successes += 1;
                    json!({"ok":true,"value":value})
                }
                Err(error) => {
                    report.stats.tool_failures += 1;
                    json!({"ok":false,"error":error.to_string()})
                }
            };
            report.emit(State::ExecutingTool,"tool_result",data,sink);
            self.history.push(feedback::output_item(&call,result));
            report.emit(State::FeedingBack,"feedback_added",json!({"call_id":call.call_id}),sink);
            step += 1;
        }
    }
}

// Offline fault injection uses the same classifier and runtime loop as live
// requests. Only model decisions, HTTP failures and usage are simulated.
fn demo_attempt(prompt:&str,step:usize,retry_index:u64,previous:Option<&Value>,trace:bool,number:u64)
    -> Result<Answer,Box<dyn Error>> {
    let transient = prompt == "/retry-exhausted"
        || (prompt == "/retry" && step == 1 && retry_index == 0)
        || (prompt == "/retry-after-tool" && step == 2 && retry_index == 0);
    if transient {
        return Err(Box::new(ModelFailure::http(503,Some("1"),r#"{"error":{"code":"server_is_overloaded"}}"#)));
    }
    if prompt == "/quota" {
        return Err(Box::new(ModelFailure::http(429,None,r#"{"error":{"code":"credit_balance_exhausted"}}"#)));
    }
    let scenario = if prompt == "/retry-after-tool" { "/tool" } else { prompt };
    streaming::demo_next(scenario,step,previous,trace,number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reported_usage_and_unknown_attempts_are_distinct() {
        let mut stats = Stats::default();
        assert!(stats.record_usage(&json!({"input_tokens":40,"output_tokens":10,"total_tokens":50})));
        assert!(!stats.record_usage(&Value::Null));
        assert!(stats.record_usage(&json!({"input_tokens":20,"output_tokens":5})));
        assert_eq!(stats.total_tokens,75);
        assert_eq!(stats.unreported_attempts,1);
        let mut session = Stats::default();
        session.merge(&stats);
        assert_eq!(session.to_json()["reported_total_tokens"],75);
        assert_eq!(session.to_json()["unreported_attempts"],1);
    }
}
