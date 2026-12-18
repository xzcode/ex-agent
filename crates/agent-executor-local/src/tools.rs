use crate::{
    sha256, unified_diff, LocalError, LocalExecutor, ProcessSpec, Workspace, WriteCondition,
};
use agent_core::{CancellationToken, ExecutionBoundary, ToolExecutor};
use agent_protocol::{
    AccessRequest, ExecutionContext, PreparedToolCall, ToolDefinition, ToolDescriptor, ToolEffect,
    ToolExecutionContext,
};
use agent_tools::{NativeTool, NativeToolError, NativeToolFuture, SchemaValidator, ToolRegistry};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};
#[derive(Clone, Copy)]
enum Operation {
    Read,
    List,
    Search,
    Write,
    Patch,
    Diff,
    Shell,
    GitStatus,
    GitDiff,
}
impl Operation {
    fn name(self) -> &'static str {
        match self {
            Self::Read => "file_read",
            Self::List => "file_list",
            Self::Search => "file_search",
            Self::Write => "file_write",
            Self::Patch => "file_patch",
            Self::Diff => "file_diff",
            Self::Shell => "shell_run",
            Self::GitStatus => "git_status",
            Self::GitDiff => "git_diff",
        }
    }
    fn process(self) -> bool {
        matches!(self, Self::Shell | Self::GitStatus | Self::GitDiff)
    }
}
struct LocalTool {
    operation: Operation,
    workspace: Arc<Workspace>,
    executor: Arc<LocalExecutor>,
}
pub struct LocalBoundary {
    workspace: Arc<Workspace>,
    executor: Arc<LocalExecutor>,
    tools: BTreeMap<String, BoundLocalTool>,
}
struct BoundLocalTool {
    operation: Operation,
    descriptor: ToolDescriptor,
    validator: SchemaValidator,
}
impl ExecutionBoundary for LocalBoundary {
    fn check(&self, action: &PreparedToolCall, context: &ExecutionContext) -> Result<(), String> {
        self.workspace.check_scope(context)?;
        let registered = self
            .tools
            .get(&action.call.name)
            .ok_or("tool is not registered with this local executor")?;
        if registered.descriptor != action.descriptor {
            return Err("tool does not match this executor registration".into());
        }
        registered.validator.validate(&action.arguments)?;
        let arguments: Value = serde_json::from_str(&action.call.arguments)
            .map_err(|_| "tool call arguments are not JSON")?;
        if arguments != action.arguments {
            return Err("prepared arguments do not match the original call".into());
        }
        if requirements(registered.operation, &action.arguments)? != action.requirements {
            return Err("prepared requirements do not match the registered operation".into());
        }
        for access in &action.requirements {
            if let AccessRequest::ReadPath { path } | AccessRequest::WritePath { path } = access {
                self.workspace
                    .relative(path)
                    .map_err(|error| error.to_string())?;
            }
        }
        if registered.operation.process() {
            if !self.executor.is_available() {
                return Err("complete process isolation has not passed its probe".into());
            }
            let spec = process_spec(registered.operation, &action.arguments)
                .map_err(|error| error.to_string())?;
            self.workspace
                .relative(&spec.cwd)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}
pub fn register_tools(
    registry: &ToolRegistry,
    workspace: Arc<Workspace>,
    executor: Arc<LocalExecutor>,
) -> Result<Arc<LocalBoundary>, String> {
    if workspace.root() != executor.workspace().root() {
        return Err("executor workspace mismatch".into());
    }
    let operations = [
        Operation::Read,
        Operation::List,
        Operation::Search,
        Operation::Write,
        Operation::Patch,
        Operation::Diff,
        Operation::Shell,
        Operation::GitStatus,
        Operation::GitDiff,
    ];
    for operation in operations {
        registry.register_native(Box::new(LocalTool {
            operation,
            workspace: workspace.clone(),
            executor: executor.clone(),
        }))?;
    }
    let catalog: BTreeMap<_, _> = registry
        .catalog()
        .into_iter()
        .map(|tool| (tool.definition.name.clone(), tool))
        .collect();
    let mut tools = BTreeMap::new();
    for operation in operations {
        let descriptor = catalog
            .get(operation.name())
            .ok_or("local tool registration disappeared")?
            .clone();
        let validator = SchemaValidator::compile(&descriptor.definition.input_schema)?;
        tools.insert(
            operation.name().into(),
            BoundLocalTool {
                operation,
                descriptor,
                validator,
            },
        );
    }
    Ok(Arc::new(LocalBoundary {
        workspace,
        executor,
        tools,
    }))
}
impl NativeTool for LocalTool {
    fn definition(&self) -> ToolDefinition {
        let path = json!({"type":"string","minLength":1,"maxLength":4096});
        let text = json!({"type":"string","maxLength":1048576});
        let hash = json!({"type":"string","pattern":"^[0-9a-f]{64}$"});
        let (description,properties,required)=match self.operation{
            Operation::Read=>("Read a single-link UTF-8 file inside the workspace and report its SHA-256.",json!({"path":path,"max_bytes":{"type":"integer","minimum":1,"maximum":1048576}}),json!(["path"])),
            Operation::List=>("List a workspace directory without following symbolic links or crossing mounts.",json!({"path":path,"max_entries":{"type":"integer","minimum":1,"maximum":10000}}),json!(["path"])),
            Operation::Search=>("Search literal text in workspace source files; results include file and line number.",json!({"path":path,"needle":{"type":"string","minLength":1,"maxLength":4096},"max_results":{"type":"integer","minimum":1,"maximum":1000}}),json!(["path","needle"])),
            Operation::Write=>("Atomically create a workspace file, or replace it only with its expected SHA-256; returns a diff.",json!({"path":path,"content":text,"expected_sha256":hash}),json!(["path","content"])),
            Operation::Patch=>("Apply exact unique text replacements guarded by expected file SHA-256; ambiguous replacements fail.",json!({"path":path,"expected_sha256":hash,"replacements":{"type":"array","minItems":1,"maxItems":100,"items":{"type":"object","properties":{"old":{"type":"string","minLength":1,"maxLength":1048576},"new":text},"required":["old","new"],"additionalProperties":false}}}),json!(["path","expected_sha256","replacements"])),
            Operation::Diff=>("Show a unified diff between a workspace file and proposed text without writing.",json!({"path":path,"new_content":text}),json!(["path","new_content"])),
            Operation::Shell=>("Run an exact program/argument vector in a Linux filesystem and network sandbox. Workspace writes need approval; optional real PTY and stdin are supported.",json!({"program":path,"args":{"type":"array","maxItems":256,"items":text},"cwd":path,"env":{"type":"object","maxProperties":64,"additionalProperties":{"type":"string","maxLength":1048576}},"stdin":{"type":["string","null"],"maxLength":1048576},"timeout_ms":{"type":"integer","minimum":1,"maximum":120000},"max_output_bytes":{"type":"integer","minimum":1,"maximum":16777216},"pty":{"type":"boolean"}}),json!(["program","args"])),
            Operation::GitStatus=>("Read Git status in the isolated workspace with hooks, fsmonitor and optional locks disabled.",json!({"cwd":path}),json!([])),
            Operation::GitDiff=>("Read Git diff in the isolated workspace with external diff, textconv and hooks disabled.",json!({"cwd":path}),json!([])),
        };
        ToolDefinition {
            name: self.operation.name().into(),
            description: description.into(),
            input_schema: json!({"type":"object","properties":properties,"required":required,"additionalProperties":false}),
        }
    }
    fn effect(&self) -> ToolEffect {
        if matches!(
            self.operation,
            Operation::Write
                | Operation::Patch
                | Operation::Shell
                | Operation::GitStatus
                | Operation::GitDiff
        ) {
            ToolEffect::SideEffect
        } else {
            ToolEffect::ReadOnly
        }
    }
    fn parallel_safe(&self) -> bool {
        !matches!(
            self.operation,
            Operation::Write
                | Operation::Patch
                | Operation::Shell
                | Operation::GitStatus
                | Operation::GitDiff
        )
    }
    fn requirements(&self, args: &Value) -> Result<Vec<AccessRequest>, String> {
        requirements(self.operation, args)
    }
    fn execute<'a>(
        &'a self,
        args: &'a Value,
        context: &'a ToolExecutionContext,
        cancellation: &'a CancellationToken,
    ) -> NativeToolFuture<'a> {
        Box::pin(async move {
            self.workspace
                .check_scope(&context.execution)
                .map_err(NativeToolError::Failed)?;
            if cancellation.is_cancelled() {
                return Err(NativeToolError::Cancelled);
            }
            if self.operation.process() {
                let spec = process_spec(self.operation, args).map_err(native_error)?;
                let result = self
                    .executor
                    .run(spec, cancellation)
                    .await
                    .map_err(native_error)?;
                if result.timed_out || result.cancelled {
                    return Err(NativeToolError::Unknown(
                        "process was interrupted after dispatch; workspace effects require review"
                            .into(),
                    ));
                }
                let succeeded = result.exit_code == Some(0);
                let output = serde_json::to_value(result)
                    .map_err(|_| NativeToolError::Failed("cannot encode process result".into()))?;
                return if succeeded {
                    Ok(output)
                } else {
                    Err(NativeToolError::FailedOutput(output))
                };
            }
            let workspace = self.workspace.clone();
            let args = args.clone();
            let operation = self.operation;
            tokio::task::spawn_blocking(move || run_file(operation, &workspace, &args))
                .await
                .map_err(|_| {
                    if matches!(operation, Operation::Write | Operation::Patch) {
                        NativeToolError::Unknown("file operation task interrupted".into())
                    } else {
                        NativeToolError::Failed("file operation task interrupted".into())
                    }
                })?
                .map_err(native_error)
        })
    }
}
fn requirements(operation: Operation, args: &Value) -> Result<Vec<AccessRequest>, String> {
    if operation.process() {
        let spec = process_spec(operation, args).map_err(|error| error.to_string())?;
        return Ok(vec![
            AccessRequest::Process {
                program: spec.program,
                args: spec.args,
            },
            AccessRequest::WritePath { path: ".".into() },
        ]);
    }
    let path = string(args, "path")
        .map_err(|error| error.to_string())?
        .to_owned();
    Ok(vec![
        if matches!(operation, Operation::Write | Operation::Patch) {
            AccessRequest::WritePath { path }
        } else {
            AccessRequest::ReadPath { path }
        },
    ])
}
fn process_spec(operation: Operation, args: &Value) -> Result<ProcessSpec, LocalError> {
    if matches!(operation, Operation::Shell) {
        let spec = serde_json::from_value(args.clone())
            .map_err(|_| LocalError::Invalid("invalid process arguments".into()))?;
        crate::process::validate_spec(&spec)?;
        return Ok(spec);
    }
    let git = if std::path::Path::new("/usr/bin/git").is_file() {
        "/usr/bin/git"
    } else {
        "/usr/local/bin/git"
    };
    let mut command = vec![
        "--no-optional-locks".into(),
        "-c".into(),
        "core.hooksPath=/dev/null".into(),
        "-c".into(),
        "core.fsmonitor=false".into(),
        "-c".into(),
        "safe.directory=/workspace".into(),
    ];
    if matches!(operation, Operation::GitStatus) {
        command.extend([
            "status".into(),
            "--porcelain=v1".into(),
            "--untracked-files=normal".into(),
        ]);
    } else {
        command.extend([
            "diff".into(),
            "--no-ext-diff".into(),
            "--no-textconv".into(),
            "--".into(),
        ]);
    }
    Ok(ProcessSpec {
        program: git.into(),
        args: command,
        cwd: args
            .get("cwd")
            .and_then(Value::as_str)
            .unwrap_or(".")
            .into(),
        ..Default::default()
    })
}
fn run_file(
    operation: Operation,
    workspace: &Workspace,
    args: &Value,
) -> Result<Value, LocalError> {
    let path = string(args, "path")?;
    match operation {
        Operation::Read => {
            let bytes = workspace.read_bytes(
                path,
                args.get("max_bytes")
                    .and_then(Value::as_u64)
                    .unwrap_or(1048576) as usize,
            )?;
            let content = String::from_utf8(bytes.clone())
                .map_err(|_| LocalError::Invalid("file is not UTF-8".into()))?;
            Ok(json!({"path":path,"content":content,"sha256":sha256(&bytes),"bytes":bytes.len()}))
        }
        Operation::List => Ok(
            json!({"entries":workspace.list(path,args.get("max_entries").and_then(Value::as_u64).unwrap_or(1000) as usize)?}),
        ),
        Operation::Search => Ok(
            json!({"matches":workspace.search(path,string(args,"needle")?,args.get("max_results").and_then(Value::as_u64).unwrap_or(100) as usize)?}),
        ),
        Operation::Write => {
            let condition = args
                .get("expected_sha256")
                .and_then(Value::as_str)
                .map(|hash| WriteCondition::MatchSha256(hash.into()))
                .unwrap_or(WriteCondition::CreateOnly);
            Ok(json!(workspace.write_atomic(
                path,
                string(args, "content")?.as_bytes(),
                condition
            )?))
        }
        Operation::Patch => {
            let mut content = workspace.read_text(path, 1048576)?;
            let expected = string(args, "expected_sha256")?;
            if sha256(content.as_bytes()) != expected {
                return Err(LocalError::Denied(
                    "file SHA-256 precondition failed".into(),
                ));
            }
            for replacement in args
                .get("replacements")
                .and_then(Value::as_array)
                .ok_or_else(|| LocalError::Invalid("replacements required".into()))?
            {
                let old = string(replacement, "old")?;
                let new = string(replacement, "new")?;
                if old.is_empty() || content.matches(old).count() != 1 {
                    return Err(LocalError::Denied(
                        "patch old text must match exactly once".into(),
                    ));
                }
                if content.len().saturating_add(new.len()) > 4 * 1024 * 1024 {
                    return Err(LocalError::Invalid("patched text exceeds limit".into()));
                }
                content = content.replacen(old, new, 1);
            }
            Ok(json!(workspace.write_atomic(
                path,
                content.as_bytes(),
                WriteCondition::MatchSha256(expected.into())
            )?))
        }
        Operation::Diff => {
            let old = workspace.read_bytes(path, 1048576)?;
            Ok(
                json!({"path":path,"sha256":sha256(&old),"diff":unified_diff(path,&old,string(args,"new_content")?.as_bytes())}),
            )
        }
        _ => Err(LocalError::Invalid("not a file operation".into())),
    }
}
fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str, LocalError> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| LocalError::Invalid("required string argument is missing".into()))
}
fn native_error(error: LocalError) -> NativeToolError {
    if error.is_unknown() {
        NativeToolError::Unknown(error.to_string())
    } else {
        NativeToolError::Failed(error.to_string())
    }
}
