//! Host composition: profiles, enforcing adapters and exact-action approvals.
use agent_core::{CancellationToken, ExecutionBoundary, Runtime, ToolExecutor, ToolFuture};
use agent_executor_local::{LocalExecutor, Workspace};
use agent_mcp::{McpClient, McpServerConfig, McpTransportConfig};
use agent_policy::{ApprovalStore, WorkspacePolicy};
use agent_profiles::{
    prepare_profile, register_office_tools, ProfileConfig, ProfileKind, ProfilePlan, TaskContract,
    VerificationReport,
};
use agent_protocol::*;
use agent_tools::ToolRegistry;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

const BUILTINS: &[&str] = &["add", "multiply", "uppercase"];
pub const PROFILE_PLAN_KEY: &str = "profile_plan_v1";

#[derive(Default)]
pub struct SetupOptions {
    pub workspace: Option<String>,
    pub profile: Option<ProfileConfig>,
    /// Restore references from the private checkpoint, never reload writable files on resume.
    pub restored_plan: Option<ProfilePlan>,
    /// Check restored scope before starting a server or creating any capability.
    pub restored_scope: Option<(String, Option<String>)>,
    pub readonly_runtime_paths: Vec<String>,
    /// Only servers explicitly selected by the host are connected.
    pub servers: Vec<McpServerConfig>,
    pub no_tools: bool,
    pub remote_worker: Option<agent_worker::RemoteConfig>,
}

pub struct Application {
    pub environment_id: String,
    pub workspace: Option<Arc<Workspace>>,
    pub executor: Arc<dyn ToolExecutor>,
    pub policy: Arc<WorkspacePolicy>,
    pub approvals: Arc<ApprovalStore>,
    pub plan: Option<ProfilePlan>,
    pub initial_active: Vec<String>,
    pub mcp_tools: BTreeMap<String, Vec<String>>,
    clients: Vec<Arc<McpClient>>,
    pub remote_worker: Option<Arc<agent_worker::RemoteWorker>>,
}
impl Application {
    pub async fn assemble(options: SetupOptions) -> Result<Self, String> {
        if options.remote_worker.is_some() {
            return Self::assemble_remote(options).await;
        }
        if options.no_tools && !options.servers.is_empty() {
            return Err("--no-tools cannot connect MCP servers".into());
        }
        if options.profile.is_some() && options.workspace.is_none() {
            return Err("profiles require an explicit --workspace PATH".into());
        }
        if !options.readonly_runtime_paths.is_empty() && options.workspace.is_none() {
            return Err("readonly runtime paths require a workspace".into());
        }
        let workspace = options
            .workspace
            .as_ref()
            .map(Workspace::open)
            .transpose()
            .map_err(|e| e.to_string())?;
        let plan = match (&options.profile, &options.restored_plan) {
            (Some(profile), Some(saved)) if profile.kind == saved.profile => Some(saved.clone()),
            (Some(profile), None) => Some(prepare_profile(workspace.as_ref().unwrap(), profile)?),
            (None, None) => None,
            _ => return Err("saved profile differs from the selected host profile".into()),
        };
        let environment_id = environment_id(&options)?;
        if let Some((saved_environment, saved_workspace)) = &options.restored_scope {
            let current_workspace = workspace
                .as_ref()
                .map(|value| value.root().to_string_lossy().into_owned());
            if saved_environment != &environment_id || saved_workspace != &current_workspace {
                return Err("saved session execution configuration differs; use the original host configuration or a new session".into());
            }
        }
        let registry = Arc::new(if options.no_tools {
            ToolRegistry::new()
        } else {
            ToolRegistry::with_builtins()
        });
        let approvals = Arc::new(ApprovalStore::new());
        let mut boundaries: Vec<Arc<dyn ExecutionBoundary>> = Vec::new();
        let needs_local = options.profile.is_some()
            || options
                .servers
                .iter()
                .any(|s| matches!(s.transport, McpTransportConfig::Stdio { .. }));
        let local = if needs_local && !options.no_tools {
            let workspace = workspace
                .as_ref()
                .ok_or("stdio MCP requires an explicit workspace")?;
            let executor = LocalExecutor::new(
                workspace.clone(),
                options
                    .readonly_runtime_paths
                    .iter()
                    .map(PathBuf::from)
                    .collect(),
            )
            .map_err(|e| e.to_string())?;
            // File access has its own pinned-directory backend. Process dispatch is
            // unavailable when this real launch probe fails; there is no fallback.
            executor.probe().await.map_err(|e| e.to_string())?;
            Some(executor)
        } else {
            None
        };
        if plan.is_some() && !options.no_tools {
            let workspace = workspace.as_ref().unwrap();
            boundaries.push(agent_executor_local::register_tools(
                &registry,
                workspace.clone(),
                local.as_ref().unwrap().clone(),
            )?);
            if plan
                .as_ref()
                .is_some_and(|p| p.profile == ProfileKind::Office)
            {
                boundaries.push(register_office_tools(&registry, workspace.clone())?);
            }
        }
        let mut allowed = if options.no_tools {
            Vec::new()
        } else {
            plan.as_ref().map_or_else(
                || BUILTINS.iter().map(|s| (*s).into()).collect(),
                |p| p.active_tools.clone(),
            )
        };
        let initial_active = allowed.clone();
        let mut clients = Vec::new();
        let mut origins = BTreeSet::new();
        let mut mcp_tools = BTreeMap::new();
        let mut servers = options.servers;
        servers.sort_by(|a, b| a.server_id.cmp(&b.server_id));
        let cancel = CancellationToken::new();
        let assembled = async {
            for server in servers {
                let client = match server.transport {
                    McpTransportConfig::Http { .. } => {
                        McpClient::connect_http(server, &cancel).await
                    }
                    McpTransportConfig::Stdio { .. } => {
                        McpClient::connect_stdio(
                            server,
                            local
                                .as_ref()
                                .ok_or("stdio MCP requires a local sandbox")?
                                .clone(),
                            &cancel,
                        )
                        .await
                    }
                }
                .map_err(|e| e.to_string())?;
                clients.push(client.clone());
                let registered = client
                    .register_tools(&registry, &cancel)
                    .await
                    .map_err(|e| e.to_string())?;
                if let Some(origin) = client.network_origin() {
                    origins.insert(origin);
                }
                let names = registered.names();
                allowed.extend(names.iter().cloned());
                mcp_tools.insert(client.config().server_id.clone(), names);
                boundaries.push(registered.boundary());
            }
            let mut policy = match &workspace {
                Some(workspace) => WorkspacePolicy::new(&environment_id, workspace.root())?,
                None => WorkspacePolicy::pure_only(&environment_id),
            }
            .with_approval_store(approvals.clone())
            .with_network_origins(&origins.into_iter().collect::<Vec<_>>())?;
            for boundary in boundaries {
                policy = policy.with_boundary(boundary);
            }
            let executor = Arc::new(ProfileExecutor::new(registry, allowed)?);
            executor
                .snapshot(Some(&initial_active))
                .map_err(|e| e.to_string())?;
            Ok::<_, String>((policy, executor))
        }
        .await;
        let (policy, executor) = match assembled {
            Ok(parts) => parts,
            Err(error) => {
                for client in &clients {
                    let _ = client.close().await;
                }
                return Err(error);
            }
        };
        Ok(Self {
            environment_id,
            workspace,
            executor,
            policy: Arc::new(policy),
            approvals,
            plan,
            initial_active,
            mcp_tools,
            clients,
            remote_worker: None,
        })
    }
    async fn assemble_remote(options: SetupOptions) -> Result<Self, String> {
        if options.workspace.is_some()
            || !options.servers.is_empty()
            || !options.readonly_runtime_paths.is_empty()
            || options.no_tools
        {
            return Err("remote worker cannot be combined with local workspace/MCP/runtime roots or --no-tools".into());
        }
        let plan = match (&options.profile, &options.restored_plan) {
            (Some(profile), Some(plan)) if profile.kind == plan.profile => Some(plan.clone()),
            (Some(profile), None) => {
                if !profile.skills.is_empty()
                    || !profile.reference_paths.is_empty()
                    || profile.skill_manifest.is_some()
                {
                    return Err("remote worker profile references require a separately supplied remote reference adapter".into());
                }
                Some(agent_profiles::prepare_profile_definition(profile)?)
            }
            (None, None) => None,
            _ => return Err("remote worker profile differs from saved host state".into()),
        };
        let remote = agent_worker::RemoteWorker::connect(options.remote_worker.unwrap()).await?;
        let environment_id = remote.environment_id().to_owned();
        if options
            .restored_scope
            .as_ref()
            .is_some_and(|(environment, workspace)| {
                environment != &environment_id || workspace.is_some()
            })
        {
            return Err("saved session remote worker configuration differs".into());
        }
        let executor = remote.executor();
        let initial_active = plan.as_ref().map_or_else(
            || {
                executor
                    .catalog()
                    .iter()
                    .map(|d| d.definition.name.clone())
                    .collect()
            },
            |p| p.active_tools.clone(),
        );
        executor
            .snapshot(Some(&initial_active))
            .map_err(|e| e.to_string())?;
        let approvals = Arc::new(ApprovalStore::new());
        let policy = remote.policy(approvals.clone())?;
        let executor = Arc::new(ProfileExecutor::new(executor, initial_active.clone())?);
        Ok(Self {
            environment_id,
            workspace: None,
            executor,
            policy,
            approvals,
            plan,
            initial_active,
            mcp_tools: BTreeMap::new(),
            clients: Vec::new(),
            remote_worker: Some(remote),
        })
    }
    pub fn workspace_path(&self) -> Option<String> {
        self.workspace
            .as_ref()
            .map(|workspace| workspace.root().to_string_lossy().into_owned())
    }
    pub fn host_data(&self) -> Result<BTreeMap<String, String>, String> {
        let mut values = BTreeMap::new();
        if let Some(plan) = &self.plan {
            values.insert(
                PROFILE_PLAN_KEY.into(),
                serde_json::to_string(plan).map_err(|_| "cannot persist profile plan")?,
            );
        }
        Ok(values)
    }
    pub fn approve_pending(&self, runtime: &Runtime, expected: &str) -> Result<String, String> {
        let pending = runtime
            .pending_approval()
            .map_err(|e| e.to_string())?
            .ok_or("no action is currently awaiting approval")?;
        let actual = pending.prepared.fingerprint(&pending.execution);
        if expected != actual {
            return Err(
                "approval fingerprint differs from the current action; review /pending again"
                    .into(),
            );
        }
        let expiry = now_ms()
            .checked_add(300_000)
            .ok_or("approval expiry overflow")?;
        let grant = self
            .approvals
            .grant(&pending.prepared, &pending.execution, expiry)?;
        Ok(grant.id().into())
    }
    pub fn verify(
        &self,
        runtime: &Runtime,
        contract: &TaskContract,
    ) -> Result<VerificationReport, String> {
        let workspace = self
            .workspace
            .as_ref()
            .ok_or("verification requires a workspace")?;
        let report = runtime
            .last_report()
            .ok_or("there is no run report to verify")?;
        agent_profiles::verify_task(workspace, contract, report, runtime.tool_journal())
    }
    pub async fn close(&self) {
        for client in &self.clients {
            if let Err(error) = client.close().await {
                eprintln!(
                    "MCP close failed for {}: {error}",
                    client.config().server_id
                );
            }
        }
    }
}

/// Host configuration, contracts and the audit database must be outside all
/// model-writable paths. Canonicalization also catches symlinked parent paths.
pub fn require_host_path(path: &str, workspace: &Path, label: &str) -> Result<(), String> {
    let mut resolved = PathBuf::from(path);
    if !resolved.is_absolute() {
        resolved = std::env::current_dir()
            .map_err(|_| "cannot resolve host path")?
            .join(resolved);
    }
    let mut suffix = Vec::new();
    while !resolved.exists() {
        let name = resolved
            .file_name()
            .ok_or("invalid host state path")?
            .to_owned();
        suffix.push(name);
        if !resolved.pop() {
            return Err("cannot resolve host state parent".into());
        }
    }
    resolved = resolved
        .canonicalize()
        .map_err(|_| "cannot canonicalize host state path")?;
    for component in suffix.iter().rev() {
        resolved.push(component);
    }
    let mut normalized = PathBuf::new();
    for component in resolved.components() {
        match component {
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            std::path::Component::CurDir => {}
            other => normalized.push(other.as_os_str()),
        }
    }
    resolved = normalized;
    if resolved.starts_with(workspace) {
        return Err(format!(
            "{label} must be outside the writable workspace; select a private host-state directory"
        ));
    }
    Ok(())
}

pub fn read_contract(path: &str, workspace: &Path) -> Result<TaskContract, String> {
    require_host_path(path, workspace, "task contract")?;
    let file = std::fs::File::open(path)
        .map_err(|_| "cannot open the explicitly selected host task contract")?;
    if !file
        .metadata()
        .map_err(|_| "cannot inspect task contract")?
        .is_file()
    {
        return Err("task contract must be a regular file".into());
    }
    let mut source = String::new();
    file.take(262_145)
        .read_to_string(&mut source)
        .map_err(|_| "cannot read UTF-8 task contract")?;
    if source.len() > 262_144 {
        return Err("task contract exceeds its byte limit".into());
    }
    TaskContract::parse_json(&source)
}

fn environment_id(options: &SetupOptions) -> Result<String, String> {
    if options.profile.is_none()
        && options.servers.is_empty()
        && options.readonly_runtime_paths.is_empty()
    {
        return Ok("cli-pure-v1".into());
    }
    let mut servers = options
        .servers
        .iter()
        .map(|server| (&server.server_id, server.digest()))
        .collect::<Vec<_>>();
    servers.sort_by_key(|(name, _)| *name);
    let encoded = serde_json::to_vec(&(&options.profile, &options.readonly_runtime_paths, servers))
        .map_err(|_| "cannot bind execution configuration")?;
    let digest = format!("{:x}", Sha256::digest(encoded));
    let label = options.profile.as_ref().map_or("basic", |p| p.kind.name());
    Ok(format!("cli-profile-{label}-v1:{digest}"))
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u64::MAX as u128) as u64
}

/// Roles can activate only their host-selected capabilities, including explicit
/// MCP candidates. An instruction file cannot widen this catalog.
struct ProfileExecutor {
    registry: Arc<dyn ToolExecutor>,
    allowed: BTreeSet<String>,
}
impl ProfileExecutor {
    fn new(registry: Arc<dyn ToolExecutor>, names: Vec<String>) -> Result<Self, String> {
        registry.snapshot(Some(&names)).map_err(|e| e.to_string())?;
        Ok(Self {
            registry,
            allowed: names.into_iter().collect(),
        })
    }
}
impl ToolExecutor for ProfileExecutor {
    fn catalog(&self) -> Vec<ToolDescriptor> {
        self.registry
            .catalog()
            .into_iter()
            .filter(|d| self.allowed.contains(&d.definition.name))
            .collect()
    }
    fn snapshot(&self, names: Option<&[String]>) -> Result<ActiveToolSet, ModelError> {
        let all = self.allowed.iter().cloned().collect::<Vec<_>>();
        let names = names.unwrap_or(&all);
        if names.iter().any(|name| !self.allowed.contains(name)) {
            return Err(ModelError::new(
                ErrorKind::InvalidRequest,
                "tool is outside the host profile catalog",
            ));
        }
        self.registry.snapshot(Some(names))
    }
    fn prepare(
        &self,
        call: &ToolCall,
        active: &ActiveToolSet,
    ) -> Result<PreparedToolCall, ToolResult> {
        if !self.allowed.contains(&call.name) {
            return Err(ToolResult::failure(
                call,
                "tool is outside the host profile catalog",
            ));
        }
        self.registry.prepare(call, active)
    }
    fn execute<'a>(
        &'a self,
        prepared: &'a PreparedToolCall,
        context: &'a ToolExecutionContext,
        cancellation: &'a CancellationToken,
    ) -> ToolFuture<'a> {
        if !self.allowed.contains(&prepared.call.name) {
            return Box::pin(async {
                ToolOutcome::denied(&prepared.call, "tool is outside the host profile catalog")
            });
        }
        ToolExecutor::execute(self.registry.as_ref(), prepared, context, cancellation)
    }
}
