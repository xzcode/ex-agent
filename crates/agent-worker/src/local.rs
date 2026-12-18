use crate::{journal::Journal, wire::*, Artifact, WorkerDescription, WorkerRecord, WorkerState};
use agent_core::{CancellationToken, ExecutionBoundary, PermissionPolicy, ToolExecutor};
use agent_executor_local::{register_tools, sha256, LocalExecutor, Workspace, WriteCondition};
use agent_policy::{ApprovalStore, WorkspacePolicy};
use agent_protocol::*;
use agent_tools::{NativeTool, NativeToolError, NativeToolFuture, SchemaValidator, ToolRegistry};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tokio::sync::{Mutex as AsyncMutex, Semaphore};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerConfig {
    pub worker_id: String,
    pub workspace: PathBuf,
    pub state_dir: PathBuf,
    pub allowed_tools: Vec<String>,
    #[serde(default)]
    pub readonly_runtime_paths: Vec<PathBuf>,
}
pub struct LocalWorker {
    description: WorkerDescription,
    workspace: Arc<Workspace>,
    registry: Arc<ToolRegistry>,
    boundaries: Vec<Arc<dyn ExecutionBoundary>>,
    journal: Arc<Journal>,
    bearer: String,
    serial: AsyncMutex<()>,
    pending: Mutex<BTreeMap<String, CancellationToken>>,
    admission: Arc<Semaphore>,
}
impl LocalWorker {
    pub async fn open(config: WorkerConfig, bearer_token: String) -> Result<Arc<Self>, String> {
        if config.worker_id.is_empty()
            || config.worker_id.len() > 128
            || !config
                .worker_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err("worker_id must be a bounded ASCII identifier".into());
        }
        if bearer_token.len() < 32
            || bearer_token.len() > 4096
            || bearer_token
                .bytes()
                .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
        {
            return Err("worker bearer must contain 32 to 4096 non-whitespace bytes".into());
        }
        let workspace = Workspace::open(&config.workspace).map_err(|e| e.to_string())?;
        let executor = LocalExecutor::new(workspace.clone(), config.readonly_runtime_paths.clone())
            .map_err(|e| e.to_string())?;
        let probe = executor.probe().await.map_err(|e| e.to_string())?;
        let registry = Arc::new(ToolRegistry::with_builtins());
        let mut boundaries: Vec<Arc<dyn ExecutionBoundary>> =
            vec![register_tools(&registry, workspace.clone(), executor)?];
        boundaries.push(agent_profiles::register_office_tools(
            &registry,
            workspace.clone(),
        )?);
        registry.register_native(Box::new(ArtifactPut {
            workspace: workspace.clone(),
        }))?;
        let artifact_descriptor = registry
            .catalog()
            .into_iter()
            .find(|t| t.definition.name == "artifact_put")
            .ok_or("artifact tool registration failed")?;
        boundaries.push(Arc::new(ArtifactBoundary {
            workspace: workspace.clone(),
            descriptor: artifact_descriptor,
        }));
        let allowed: BTreeSet<_> = config.allowed_tools.iter().cloned().collect();
        if allowed.is_empty()
            || allowed.len() != config.allowed_tools.len()
            || allowed.iter().any(|name| {
                !registry
                    .catalog()
                    .iter()
                    .any(|t| &t.definition.name == name)
            })
        {
            return Err(
                "worker allowed_tools must explicitly select registered unique tools".into(),
            );
        }
        if !probe.available
            && allowed
                .iter()
                .any(|s| matches!(s.as_str(), "shell_run" | "git_status" | "git_diff"))
        {
            return Err(
                "worker process isolation is unavailable; selected process tools cannot be enabled"
                    .into(),
            );
        }
        for tool in registry.catalog() {
            if !allowed.contains(&tool.definition.name) {
                registry.unregister(&tool.definition.name)?;
            }
        }
        let catalog = registry
            .snapshot(None)
            .map_err(|_| "worker catalog unavailable")?;
        let root = workspace.root().to_string_lossy().into_owned();
        let resource_id = physical_resource_id(workspace.root())?;
        let config_bytes = serde_json::to_vec(&(
            PROTOCOL,
            &config.worker_id,
            &root,
            &resource_id,
            &catalog,
            &config.readonly_runtime_paths,
            &bearer_token,
        ))
        .map_err(|_| "cannot fingerprint worker configuration")?;
        let digest = sha256(&config_bytes);
        let description = WorkerDescription {
            protocol: PROTOCOL.into(),
            worker_id: config.worker_id,
            environment_id: format!("local-worker:{digest}"),
            resource_id,
            configuration_digest: digest,
            workspace: root,
            catalog,
            process_isolation: probe.available,
        };
        let journal = Arc::new(Journal::open(
            &config.state_dir,
            workspace.root(),
            &description,
            &config.readonly_runtime_paths,
        )?);
        Ok(Arc::new(Self {
            description,
            workspace,
            registry,
            boundaries,
            journal,
            bearer: bearer_token,
            serial: AsyncMutex::new(()),
            pending: Mutex::new(BTreeMap::new()),
            admission: Arc::new(Semaphore::new(32)),
        }))
    }
    pub fn description(&self) -> &WorkerDescription {
        &self.description
    }
    pub fn environment_id(&self) -> &str {
        &self.description.environment_id
    }
    pub fn executor(&self) -> Arc<dyn ToolExecutor> {
        self.registry.clone()
    }
    pub fn policy(&self, approvals: Arc<ApprovalStore>) -> Result<Arc<WorkspacePolicy>, String> {
        let mut policy = WorkspacePolicy::new(self.environment_id(), self.workspace.root())?
            .with_approval_store(approvals);
        for boundary in &self.boundaries {
            policy = policy.with_boundary(boundary.clone());
        }
        Ok(Arc::new(policy))
    }
    pub fn query(&self, fingerprint: &str) -> Result<Option<WorkerRecord>, String> {
        if !valid_fingerprint(fingerprint) {
            return Err("invalid worker execution fingerprint".into());
        }
        self.journal.get(fingerprint)
    }
    pub fn cancel(&self, fingerprint: &str) -> Result<Option<WorkerRecord>, String> {
        if !valid_fingerprint(fingerprint) {
            return Err("invalid worker execution fingerprint".into());
        }
        if let Some(token) = self
            .pending
            .lock()
            .map_err(|_| "worker dispatch map unavailable")?
            .get(fingerprint)
        {
            token.cancel();
        }
        self.query(fingerprint)
    }
    pub fn artifact(&self, path: &str, max_bytes: usize) -> Result<Artifact, String> {
        if !self.description.catalog.contains("file_read") {
            return Err("worker does not permit artifact reads".into());
        }
        if max_bytes == 0 || max_bytes > MAX_ARTIFACT {
            return Err("artifact byte bound is invalid".into());
        }
        let path = self.workspace.relative(path).map_err(|e| e.to_string())?;
        let bytes = self
            .workspace
            .read_bytes(&path, max_bytes)
            .map_err(|e| e.to_string())?;
        Ok(Artifact {
            environment_id: self.environment_id().into(),
            path,
            sha256: sha256(&bytes),
            bytes,
        })
    }
    pub(crate) fn authenticated(&self, supplied: &str) -> bool {
        let mut diff = self.bearer.len() ^ supplied.len();
        for (a, b) in self.bearer.bytes().zip(supplied.bytes()) {
            diff |= usize::from(a ^ b);
        }
        diff == 0
    }
    pub(crate) async fn submit(
        self: &Arc<Self>,
        request: ExecuteRequest,
    ) -> Result<WorkerRecord, String> {
        validate_request(&self.description, &request)?;
        let local = self
            .registry
            .prepare(&request.prepared.call, &self.description.catalog)
            .map_err(|_| "worker local tool preparation failed")?;
        let local_context = ExecutionContext {
            ids: request.context.execution.ids.clone(),
            environment_id: self.environment_id().into(),
            workspace: Some(self.description.workspace.clone()),
        };
        if local.descriptor.effect != ToolEffect::Pure
            && !self
                .boundaries
                .iter()
                .any(|b| b.check(&local, &local_context).is_ok())
        {
            return Err("worker cannot enforce this action's local capabilities".into());
        }
        let permit = self
            .admission
            .clone()
            .try_acquire_owned()
            .map_err(|_| "worker queue capacity reached")?;
        let (record, new) =
            self.journal
                .insert(&request, &self.description, &local, &local_context)?;
        if !new {
            return Ok(record);
        }
        let cancellation = CancellationToken::new();
        self.pending
            .lock()
            .map_err(|_| "worker dispatch map unavailable")?
            .insert(record.fingerprint.clone(), cancellation.clone());
        let worker = self.clone();
        let fingerprint = record.fingerprint.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let mut guard = DispatchGuard {
                worker: worker.clone(),
                fingerprint: fingerprint.clone(),
                call: request.prepared.call.clone(),
                done: false,
            };
            let _serial = worker.serial.lock().await;
            let outcome = if cancellation.is_cancelled() {
                crate::cancelled(&local.call)
            } else {
                let approvals = Arc::new(ApprovalStore::new());
                let expiry = request.context.authorization.expires_at_ms.unwrap_or(0);
                let outcome = match approvals
                    .grant(&local, &local_context, expiry)
                    .and_then(|_| worker.policy(approvals))
                {
                    Ok(policy) => {
                        let authorization = policy.authorize(&local, &local_context);
                        if authorization.status != AuthorizationStatus::Allowed {
                            ToolOutcome::denied(
                                &local.call,
                                "worker local policy denied this exact action",
                            )
                        } else {
                            let execution = ToolExecutionContext {
                                execution: local_context,
                                authorization,
                            };
                            if worker.journal.dispatch(&fingerprint, &execution).is_err() {
                                return;
                            }
                            ToolExecutor::execute(
                                worker.registry.as_ref(),
                                &local,
                                &execution,
                                &cancellation,
                            )
                            .await
                        }
                    }
                    Err(_) => {
                        ToolOutcome::denied(&local.call, "worker approval expired before dispatch")
                    }
                };
                outcome
            };
            let state = if outcome.status == ToolOutcomeStatus::Unknown {
                WorkerState::Unknown
            } else {
                WorkerState::Completed
            };
            if worker
                .journal
                .update(&fingerprint, state, Some(outcome))
                .is_ok()
            {
                guard.done = true;
            }
        });
        Ok(record)
    }
    pub async fn shutdown(&self) -> Result<(), String> {
        self.admission.close();
        for token in self
            .pending
            .lock()
            .map_err(|_| "worker dispatch map unavailable")?
            .values()
        {
            token.cancel();
        }
        for _ in 0..100 {
            if self
                .pending
                .lock()
                .map_err(|_| "worker dispatch map unavailable")?
                .is_empty()
            {
                return Ok(());
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Err("worker shutdown remains unresolved; inspect persisted execution outcomes".into())
    }
}
struct DispatchGuard {
    worker: Arc<LocalWorker>,
    fingerprint: String,
    call: ToolCall,
    done: bool,
}
impl Drop for DispatchGuard {
    fn drop(&mut self) {
        if !self.done {
            let _ = self.worker.journal.update(
                &self.fingerprint,
                WorkerState::Unknown,
                Some(crate::unknown(
                    &self.call,
                    "worker dispatch interrupted; outcome is unresolved",
                )),
            );
        }
        if let Ok(mut map) = self.worker.pending.lock() {
            map.remove(&self.fingerprint);
        }
    }
}
struct ArtifactPut {
    workspace: Arc<Workspace>,
}
impl NativeTool for ArtifactPut {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition{name:"artifact_put".into(),description:"Write bounded binary artifact bytes inside the workspace, verifying SHA-256 and the previous file hash when replacing.".into(),input_schema:json!({"type":"object","properties":{"path":{"type":"string","minLength":1,"maxLength":4096},"bytes":{"type":"array","maxItems":MAX_ARTIFACT,"items":{"type":"integer","minimum":0,"maximum":255}},"sha256":{"type":"string","pattern":"^[0-9a-f]{64}$"},"expected_sha256":{"type":"string","pattern":"^[0-9a-f]{64}$"}},"required":["path","bytes","sha256"],"additionalProperties":false})}
    }
    fn effect(&self) -> ToolEffect {
        ToolEffect::SideEffect
    }
    fn requirements(&self, args: &Value) -> Result<Vec<AccessRequest>, String> {
        Ok(vec![AccessRequest::WritePath {
            path: args
                .get("path")
                .and_then(Value::as_str)
                .ok_or("artifact path missing")?
                .into(),
        }])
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
            let bytes: Vec<u8> = serde_json::from_value(args["bytes"].clone())
                .map_err(|_| NativeToolError::Failed("invalid artifact bytes".into()))?;
            if bytes.len() > MAX_ARTIFACT || args["sha256"].as_str() != Some(&sha256(&bytes)) {
                return Err(NativeToolError::Failed("artifact SHA-256 mismatch".into()));
            }
            let path = args["path"]
                .as_str()
                .ok_or_else(|| NativeToolError::Failed("artifact path missing".into()))?;
            let condition = args["expected_sha256"]
                .as_str()
                .map(|s| WriteCondition::MatchSha256(s.into()))
                .unwrap_or(WriteCondition::CreateOnly);
            let change = self
                .workspace
                .write_atomic(path, &bytes, condition)
                .map_err(|e| {
                    if e.is_unknown() {
                        NativeToolError::Unknown(e.to_string())
                    } else {
                        NativeToolError::Failed(e.to_string())
                    }
                })?;
            serde_json::to_value(change)
                .map_err(|_| NativeToolError::Unknown("cannot encode artifact write result".into()))
        })
    }
}
struct ArtifactBoundary {
    workspace: Arc<Workspace>,
    descriptor: ToolDescriptor,
}
impl ExecutionBoundary for ArtifactBoundary {
    fn check(&self, action: &PreparedToolCall, context: &ExecutionContext) -> Result<(), String> {
        self.workspace.check_scope(context)?;
        if action.descriptor != self.descriptor || action.call.name != "artifact_put" {
            return Err("artifact descriptor differs".into());
        }
        SchemaValidator::compile(&self.descriptor.definition.input_schema)?
            .validate(&action.arguments)?;
        let args: Value = serde_json::from_str(&action.call.arguments)
            .map_err(|_| "invalid artifact arguments")?;
        let path = args["path"].as_str().ok_or("artifact path missing")?;
        if args != action.arguments
            || action.requirements != vec![AccessRequest::WritePath { path: path.into() }]
        {
            return Err("artifact action differs".into());
        }
        self.workspace.relative(path).map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn physical_resource_id(path: &std::path::Path) -> Result<String, String> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata =
            std::fs::metadata(path).map_err(|_| "cannot inspect worker workspace identity")?;
        // Missing machine-id deliberately over-constrains coincident paths/identities
        // across hosts instead of splitting aliases of one local resource.
        let machine = std::fs::read_to_string("/etc/machine-id")
            .ok()
            .filter(|value| {
                value.trim().len() == 32 && value.trim().bytes().all(|b| b.is_ascii_hexdigit())
            })
            .map(|value| value.trim().to_owned())
            .unwrap_or_default();
        let data = serde_json::to_vec(&(
            "ex-agent-physical-workspace/v1",
            machine,
            path,
            metadata.dev(),
            metadata.ino(),
        ))
        .map_err(|_| "cannot encode worker workspace identity")?;
        Ok(sha256(&data))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        Err("physical execution worker requires Linux".into())
    }
}
