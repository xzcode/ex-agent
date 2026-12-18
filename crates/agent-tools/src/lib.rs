//! Versioned native tools. Only deterministic pure builtins are installed by default.
//!
//! Native implementations are trusted host code, not a sandbox. Discovery returns
//! candidates; the host explicitly freezes an active set before a model request.
use agent_core::{CancellationToken, ToolExecutor, ToolFuture};
use agent_protocol::{
    AccessRequest, ActiveToolSet, ErrorKind, ModelError, PreparedToolCall, ToolCall,
    ToolDefinition, ToolDescriptor, ToolEffect, ToolExecutionContext, ToolOutcome,
    ToolOutcomeStatus, ToolResult,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, RwLock,
    },
    time::{SystemTime, UNIX_EPOCH},
};
mod schema;
use schema::parse_arguments;
pub use schema::SchemaValidator;

pub trait PureTool: Send + Sync {
    fn definition(&self) -> ToolDefinition;
    fn execute(&self, arguments: &Value) -> Result<Value, String>;
}

pub type NativeToolFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Value, NativeToolError>> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeToolError {
    Failed(String),
    /// A known failed execution whose structured output must be preserved.
    FailedOutput(Value),
    Cancelled,
    /// Execution may have had an external effect; automatic retry is unsafe.
    Unknown(String),
}

/// Definitions and requirements are pure metadata operations. A native tool must
/// accurately declare every external capability. These promises are made by the
/// trusted host implementation, never by model-generated text.
pub trait NativeTool: Send + Sync {
    fn definition(&self) -> ToolDefinition;
    fn effect(&self) -> ToolEffect;
    fn parallel_safe(&self) -> bool {
        false
    }
    fn requirements(&self, _arguments: &Value) -> Result<Vec<AccessRequest>, String> {
        Ok(Vec::new())
    }
    fn execute<'a>(
        &'a self,
        arguments: &'a Value,
        context: &'a ToolExecutionContext,
        cancellation: &'a CancellationToken,
    ) -> NativeToolFuture<'a>;
}

struct PureAdapter {
    tool: Arc<dyn PureTool>,
}
impl NativeTool for PureAdapter {
    fn definition(&self) -> ToolDefinition {
        self.tool.definition()
    }
    fn effect(&self) -> ToolEffect {
        ToolEffect::Pure
    }
    fn parallel_safe(&self) -> bool {
        true
    }
    fn execute<'a>(
        &'a self,
        args: &'a Value,
        _context: &'a ToolExecutionContext,
        cancellation: &'a CancellationToken,
    ) -> NativeToolFuture<'a> {
        Box::pin(async move {
            if cancellation.is_cancelled() {
                return Err(NativeToolError::Cancelled);
            }
            self.tool.execute(args).map_err(NativeToolError::Failed)
        })
    }
}

struct Entry {
    descriptor: ToolDescriptor,
    validator: SchemaValidator,
    tool: Arc<dyn NativeTool>,
    // Only the three audited builtins have a synchronous compatibility path.
    builtin: Option<Arc<dyn PureTool>>,
    revoked: AtomicBool,
}
#[derive(Default)]
struct RegistryState {
    revision: u64,
    tools: BTreeMap<String, Arc<Entry>>,
}
#[derive(Default)]
pub struct ToolRegistry {
    state: RwLock<RegistryState>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with_builtins() -> Self {
        let registry = Self::new();
        for operation in [Operation::Add, Operation::Multiply, Operation::Uppercase] {
            let tool: Arc<dyn PureTool> = Arc::new(Builtin(operation));
            registry
                .register_entry(Arc::new(PureAdapter { tool: tool.clone() }), Some(tool))
                .expect("static builtin schema is valid");
        }
        registry
    }
    /// Registers trusted pure host code. It still uses the permissioned async path.
    pub fn register(&self, tool: Box<dyn PureTool>) -> Result<(), String> {
        self.register_entry(
            Arc::new(PureAdapter {
                tool: Arc::from(tool),
            }),
            None,
        )
    }
    pub fn register_native(&self, tool: Box<dyn NativeTool>) -> Result<(), String> {
        self.register_entry(Arc::from(tool), None)
    }
    fn register_entry(
        &self,
        tool: Arc<dyn NativeTool>,
        builtin: Option<Arc<dyn PureTool>>,
    ) -> Result<(), String> {
        let definition = tool.definition();
        validate_name(&definition.name)?;
        if definition.description.trim().is_empty() {
            return Err("tool description is required".into());
        }
        let validator = SchemaValidator::compile(&definition.input_schema)?;
        let effect = tool.effect();
        let parallel_safe = tool.parallel_safe();
        let mut state = self
            .state
            .write()
            .map_err(|_| "tool registry is unavailable")?;
        if state.tools.contains_key(&definition.name) {
            return Err("tool name already registered".into());
        }
        let revision = state
            .revision
            .checked_add(1)
            .ok_or("tool registry revision exhausted")?;
        state.revision = revision;
        state.tools.insert(
            definition.name.clone(),
            Arc::new(Entry {
                descriptor: ToolDescriptor {
                    definition,
                    revision,
                    effect,
                    parallel_safe,
                },
                validator,
                tool,
                builtin,
                revoked: AtomicBool::new(false),
            }),
        );
        Ok(())
    }
    /// Revokes future dispatches. Already dispatched execution is not rolled back.
    pub fn unregister(&self, name: &str) -> Result<ToolDescriptor, String> {
        let mut state = self
            .state
            .write()
            .map_err(|_| "tool registry is unavailable")?;
        if !state.tools.contains_key(name) {
            return Err("tool is not registered".into());
        }
        let revision = state
            .revision
            .checked_add(1)
            .ok_or("tool registry revision exhausted")?;
        let entry = state
            .tools
            .remove(name)
            .expect("entry checked under exclusive lock");
        entry.revoked.store(true, Ordering::Release);
        state.revision = revision;
        Ok(entry.descriptor.clone())
    }
    pub fn revision(&self) -> Result<u64, String> {
        self.state
            .read()
            .map(|state| state.revision)
            .map_err(|_| "tool registry is unavailable".into())
    }
    /// Legacy callers may run only the audited pure builtins synchronously.
    /// Runtime code must use ToolExecutor's prepare/authorize/async-execute path.
    pub fn execute(&self, call: &ToolCall) -> ToolResult {
        let result = (|| {
            let entry = self.entry(&call.name)?;
            let builtin = entry
                .builtin
                .as_ref()
                .ok_or("tool requires the async permissioned execution path")?;
            let args = parse_arguments(&call.arguments)?;
            entry.validator.validate(&args)?;
            builtin.execute(&args)
        })();
        result_for(call, result)
    }
    fn entry(&self, name: &str) -> Result<Arc<Entry>, String> {
        self.state
            .read()
            .map_err(|_| "tool registry is unavailable")?
            .tools
            .get(name)
            .cloned()
            .ok_or_else(|| "tool is not registered".into())
    }
    fn prepare_entry(
        call: &ToolCall,
        entry: &Entry,
        active_revision: u64,
    ) -> Result<PreparedToolCall, String> {
        let arguments = parse_arguments(&call.arguments)?;
        entry.validator.validate(&arguments)?;
        let requirements = entry.tool.requirements(&arguments)?;
        match entry.descriptor.effect {
            ToolEffect::Pure if !requirements.is_empty() => {
                return Err("a pure tool cannot request external access".into())
            }
            ToolEffect::ReadOnly | ToolEffect::SideEffect if requirements.is_empty() => {
                return Err("external tool access must be explicitly declared".into())
            }
            ToolEffect::ReadOnly
                if requirements.iter().any(|request| {
                    matches!(
                        request,
                        AccessRequest::WritePath { .. } | AccessRequest::Process { .. }
                    )
                }) =>
            {
                return Err("read-only tools cannot request writes or processes".into())
            }
            _ => {}
        }
        Ok(PreparedToolCall {
            call: call.clone(),
            descriptor: entry.descriptor.clone(),
            arguments,
            requirements,
            active_revision,
        })
    }
}

impl ToolExecutor for ToolRegistry {
    fn catalog(&self) -> Vec<ToolDescriptor> {
        self.state
            .read()
            .map(|state| {
                state
                    .tools
                    .values()
                    .map(|entry| entry.descriptor.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
    fn snapshot(&self, names: Option<&[String]>) -> Result<ActiveToolSet, ModelError> {
        let state = self.state.read().map_err(|_| {
            ModelError::new(ErrorKind::InvalidRequest, "tool registry is unavailable")
        })?;
        let tools = match names {
            None => state
                .tools
                .values()
                .map(|entry| entry.descriptor.clone())
                .collect(),
            Some(names) => {
                let mut seen = BTreeSet::new();
                names
                    .iter()
                    .map(|name| {
                        if !seen.insert(name) {
                            return Err(ModelError::new(
                                ErrorKind::InvalidRequest,
                                "active tool names must be unique",
                            ));
                        }
                        state
                            .tools
                            .get(name)
                            .map(|entry| entry.descriptor.clone())
                            .ok_or_else(|| {
                                ModelError::new(
                                    ErrorKind::InvalidRequest,
                                    "active tool is not registered",
                                )
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?
            }
        };
        Ok(ActiveToolSet {
            revision: state.revision,
            tools,
        })
    }
    fn prepare(
        &self,
        call: &ToolCall,
        active: &ActiveToolSet,
    ) -> Result<PreparedToolCall, ToolResult> {
        let result = (|| {
            let mut matches = active
                .tools
                .iter()
                .filter(|descriptor| descriptor.definition.name == call.name);
            let expected = matches
                .next()
                .ok_or("tool is not active for this model request")?;
            if matches.next().is_some() {
                return Err("active tool snapshot contains duplicate names".into());
            }
            let entry = self.entry(&call.name)?;
            if &entry.descriptor != expected || expected.revision > active.revision {
                return Err("tool revision has changed since the active snapshot".into());
            }
            Self::prepare_entry(call, &entry, active.revision)
        })();
        result.map_err(|message| ToolResult::failure(call, message))
    }
    fn execute<'a>(
        &'a self,
        prepared: &'a PreparedToolCall,
        context: &'a ToolExecutionContext,
        cancellation: &'a CancellationToken,
    ) -> ToolFuture<'a> {
        Box::pin(async move {
            if cancellation.is_cancelled() {
                return cancelled(&prepared.call, false);
            }
            if !context
                .authorization
                .matches(prepared, &context.execution, now_ms())
            {
                return ToolOutcome::denied(
                    &prepared.call,
                    "authorization is absent, mismatched or expired",
                );
            }
            let entry = match self.entry(&prepared.call.name) {
                Ok(entry) => entry,
                Err(message) => return ToolOutcome::denied(&prepared.call, message),
            };
            if entry.descriptor != prepared.descriptor
                || entry.descriptor.revision > prepared.active_revision
            {
                return ToolOutcome::denied(
                    &prepared.call,
                    "prepared tool revision is no longer current",
                );
            }
            // Never trust a deserialized or modified PreparedToolCall's arguments
            // or requirements. Re-derive the exact action before dispatch.
            if Self::prepare_entry(&prepared.call, &entry, prepared.active_revision).as_ref()
                != Ok(prepared)
            {
                return ToolOutcome::denied(
                    &prepared.call,
                    "prepared action was modified or is no longer valid",
                );
            }
            let side_effect = prepared.descriptor.effect == ToolEffect::SideEffect;
            let dispatched = AtomicBool::new(false);
            let execution = async {
                // This is the dispatch linearization point. Requirements may
                // have taken time, so recheck revocation and expiry afterwards.
                if entry.revoked.load(Ordering::Acquire) {
                    return ToolOutcome::denied(
                        &prepared.call,
                        "prepared tool was revoked before dispatch",
                    );
                }
                if !context
                    .authorization
                    .matches(prepared, &context.execution, now_ms())
                {
                    return ToolOutcome::denied(
                        &prepared.call,
                        "authorization expired before dispatch",
                    );
                }
                dispatched.store(true, Ordering::Relaxed);
                match entry
                    .tool
                    .execute(&prepared.arguments, context, cancellation)
                    .await
                {
                    Ok(output) => ToolOutcome::from_result(result_for(&prepared.call, Ok(output))),
                    Err(NativeToolError::Failed(message)) => {
                        ToolOutcome::from_result(ToolResult::failure(&prepared.call, message))
                    }
                    Err(NativeToolError::FailedOutput(output)) => {
                        ToolOutcome::from_result(ToolResult {
                            call_id: prepared.call.id.clone(),
                            name: prepared.call.name.clone(),
                            is_error: true,
                            output,
                        })
                    }
                    Err(NativeToolError::Cancelled) => cancelled(&prepared.call, side_effect),
                    Err(NativeToolError::Unknown(message)) => ToolOutcome {
                        status: ToolOutcomeStatus::Unknown,
                        result: ToolResult::failure(&prepared.call, message),
                    },
                }
            };
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => cancelled(&prepared.call, side_effect && dispatched.load(Ordering::Relaxed)),
                result = execution => result,
            }
        })
    }
}
fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
    {
        return Err(
            "tool name must contain 1–64 ASCII letters, digits, underscores or hyphens".into(),
        );
    }
    Ok(())
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(u64::MAX)
}
fn result_for(call: &ToolCall, result: Result<Value, String>) -> ToolResult {
    match result {
        Ok(output) => ToolResult {
            call_id: call.id.clone(),
            name: call.name.clone(),
            is_error: false,
            output,
        },
        Err(message) => ToolResult::failure(call, message),
    }
}
fn cancelled(call: &ToolCall, may_have_effect: bool) -> ToolOutcome {
    ToolOutcome {
        status: if may_have_effect {
            ToolOutcomeStatus::Unknown
        } else {
            ToolOutcomeStatus::Cancelled
        },
        result: ToolResult::failure(
            call,
            if may_have_effect {
                "execution cancelled after dispatch; external outcome is unknown"
            } else {
                "tool execution cancelled"
            },
        ),
    }
}

enum Operation {
    Add,
    Multiply,
    Uppercase,
}
struct Builtin(Operation);
impl PureTool for Builtin {
    fn definition(&self) -> ToolDefinition {
        let integer = json!({"type":"integer","minimum":i64::MIN,"maximum":i64::MAX});
        let (name, description, properties, required) = match self.0 {
            Operation::Add => (
                "add",
                "Add two signed 64-bit integers.",
                json!({"a":integer,"b":integer}),
                json!(["a", "b"]),
            ),
            Operation::Multiply => (
                "multiply",
                "Multiply two signed 64-bit integers.",
                json!({"a":integer,"b":integer}),
                json!(["a", "b"]),
            ),
            Operation::Uppercase => (
                "uppercase",
                "Convert text to Unicode uppercase.",
                json!({"text":{"type":"string"}}),
                json!(["text"]),
            ),
        };
        ToolDefinition {
            name: name.into(),
            description: description.into(),
            input_schema: json!({"type":"object","properties":properties,"required":required,"additionalProperties":false}),
        }
    }
    fn execute(&self, args: &Value) -> Result<Value, String> {
        match self.0 {
            Operation::Uppercase => Ok(
                json!({"text":args["text"].as_str().ok_or("text must be a string")?.to_uppercase()}),
            ),
            Operation::Add | Operation::Multiply => {
                let a = args["a"]
                    .as_i64()
                    .ok_or("a must be a signed 64-bit integer")?;
                let b = args["b"]
                    .as_i64()
                    .ok_or("b must be a signed 64-bit integer")?;
                let value = if matches!(self.0, Operation::Add) {
                    a.checked_add(b)
                } else {
                    a.checked_mul(b)
                };
                Ok(json!({"value":value.ok_or("signed 64-bit arithmetic overflow")?}))
            }
        }
    }
}

#[cfg(test)]
mod tests;
