//! Host-controlled authorization for exact prepared actions.
//!
//! Tool descriptions, model prompts and tool output are untrusted text and never
//! become authority. External capabilities require a registered enforcing backend;
//! all side effects additionally require approval of the exact prepared action.
use agent_core::{ExecutionBoundary, PermissionPolicy};
use agent_protocol::{
    AccessRequest, AuthorizationRecord, AuthorizationStatus, ExecutionContext, PreparedToolCall,
    ToolEffect,
};
use std::{
    collections::BTreeSet,
    path::Path,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
mod approvals;
mod isolation;
mod workspace;
pub use approvals::{ApprovalGrant, ApprovalStore};
pub use isolation::{IsolationAttempt, IsolationReport, ProbeStatus};
pub use workspace::WorkspaceBoundary;

/// An exact scheme/host/port origin, separate from workspace permissions.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct NetworkOrigin(String);
impl NetworkOrigin {
    pub fn parse(origin: &str) -> Result<Self, String> {
        let url = checked_url(origin)?;
        if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
            return Err(
                "network allowlist entries must be origins without paths or queries".into(),
            );
        }
        Ok(Self(url.origin().ascii_serialization()))
    }
    pub fn for_url(destination: &str) -> Result<Self, String> {
        Ok(Self(
            checked_url(destination)?.origin().ascii_serialization(),
        ))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
fn checked_url(value: &str) -> Result<url::Url, String> {
    if value.trim() != value || value.contains('\\') || value.chars().any(char::is_control) {
        return Err("invalid network destination".into());
    }
    let url = url::Url::parse(value).map_err(|_| "invalid network destination")?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("only explicit HTTP(S) network origins are supported".into());
    }
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err("network destinations cannot contain credentials or fragments".into());
    }
    Ok(url)
}

pub struct WorkspacePolicy {
    environment_id: String,
    workspace: Option<WorkspaceBoundary>,
    network_origins: BTreeSet<NetworkOrigin>,
    approval_tools: BTreeSet<String>,
    approvals: Arc<ApprovalStore>,
    boundaries: Vec<Arc<dyn ExecutionBoundary>>,
}
impl WorkspacePolicy {
    /// Pure tools may execute in this exact environment. External capabilities
    /// remain disabled until a matching enforcing boundary is registered.
    pub fn pure_only(environment_id: impl Into<String>) -> Self {
        Self {
            environment_id: environment_id.into(),
            workspace: None,
            network_origins: BTreeSet::new(),
            approval_tools: BTreeSet::new(),
            approvals: Arc::new(ApprovalStore::new()),
            boundaries: Vec::new(),
        }
    }
    pub fn new(
        environment_id: impl Into<String>,
        workspace_root: impl AsRef<Path>,
    ) -> Result<Self, String> {
        let environment_id = environment_id.into();
        if environment_id.is_empty() {
            return Err("policy requires an environment identity".into());
        }
        Ok(Self {
            workspace: Some(WorkspaceBoundary::new(workspace_root)?),
            ..Self::pure_only(environment_id)
        })
    }
    /// Register an actual enforcing adapter selected by the trusted host.
    /// Each adapter must bind its registered descriptors and reject unrelated actions.
    pub fn with_boundary(mut self, boundary: Arc<dyn ExecutionBoundary>) -> Self {
        self.boundaries.push(boundary);
        self
    }
    pub fn with_approval_store(mut self, approvals: Arc<ApprovalStore>) -> Self {
        self.approvals = approvals;
        self
    }
    /// A host may require review even for a pure action. This makes the approval
    /// lifecycle usable without exposing any side-effect tool before M21/M22.
    pub fn require_approval_for(mut self, tool_name: impl Into<String>) -> Self {
        self.approval_tools.insert(tool_name.into());
        self
    }
    /// Scope configuration is not execution authority. An allowlisted origin
    /// still needs an enforcing backend and a matching action approval.
    pub fn with_network_origins(mut self, origins: &[String]) -> Result<Self, String> {
        self.network_origins = origins
            .iter()
            .map(|origin| NetworkOrigin::parse(origin))
            .collect::<Result<_, _>>()?;
        Ok(self)
    }
    pub fn workspace(&self) -> Option<&WorkspaceBoundary> {
        self.workspace.as_ref()
    }
    pub fn approval_store(&self) -> &Arc<ApprovalStore> {
        &self.approvals
    }
    pub fn isolation_report(&self) -> &IsolationReport {
        isolation::host_report()
    }

    fn authorize_at(
        &self,
        action: &PreparedToolCall,
        context: &ExecutionContext,
        now_ms: u64,
    ) -> AuthorizationRecord {
        let decision =
            |status, reason: &str, approval: Option<&ApprovalGrant>| AuthorizationRecord {
                status,
                policy_id: "workspace-policy/v2".into(),
                action_fingerprint: action.fingerprint(context),
                environment_id: context.environment_id.clone(),
                approval_id: approval.map(|grant| grant.id().into()),
                expires_at_ms: approval.map(ApprovalGrant::expires_at_ms),
                reason: reason.into(),
            };
        if self.environment_id.is_empty() || context.environment_id != self.environment_id {
            return decision(
                AuthorizationStatus::Denied,
                "execution environment does not match policy",
                None,
            );
        }
        match (&self.workspace, &context.workspace) {
            (Some(boundary), Some(root)) if Path::new(root) == boundary.root() => {}
            (None, None) => {}
            _ => {
                return decision(
                    AuthorizationStatus::Denied,
                    "execution workspace does not match policy",
                    None,
                )
            }
        }
        if action.call.name != action.descriptor.definition.name {
            return decision(
                AuthorizationStatus::Denied,
                "prepared tool identity is inconsistent",
                None,
            );
        }
        if action.descriptor.effect == ToolEffect::Pure && !action.requirements.is_empty() {
            return decision(
                AuthorizationStatus::Denied,
                "pure actions cannot request external capabilities",
                None,
            );
        }
        if action.descriptor.effect != ToolEffect::Pure && action.requirements.is_empty() {
            return decision(
                AuthorizationStatus::Denied,
                "external actions must declare required capabilities",
                None,
            );
        }
        for requirement in &action.requirements {
            let check = match requirement {
                AccessRequest::ReadPath { path } => self
                    .workspace
                    .as_ref()
                    .ok_or_else(|| "no workspace read scope is configured".to_owned())
                    .and_then(|workspace| workspace.resolve(path, false).map(|_| ())),
                AccessRequest::WritePath { path } => {
                    if action.descriptor.effect != ToolEffect::SideEffect {
                        Err("write access requires a side-effect action".into())
                    } else {
                        self.workspace
                            .as_ref()
                            .ok_or_else(|| "no workspace write scope is configured".to_owned())
                            .and_then(|workspace| workspace.resolve(path, true).map(|_| ()))
                    }
                }
                AccessRequest::Network { url } => NetworkOrigin::for_url(url).and_then(|origin| {
                    if self.network_origins.contains(&origin) {
                        Ok(())
                    } else {
                        Err("network origin is outside the configured scope".into())
                    }
                }),
                AccessRequest::Process { program, args } => {
                    if action.descriptor.effect != ToolEffect::SideEffect {
                        Err("process access requires a side-effect action".into())
                    } else if program.is_empty()
                        || program.contains('\0')
                        || args.iter().any(|arg| arg.contains('\0'))
                    {
                        Err("invalid process invocation".into())
                    } else {
                        Ok(())
                    }
                }
                AccessRequest::Mcp {
                    server_id,
                    configuration_digest,
                    tool_name,
                } => {
                    if action.descriptor.effect != ToolEffect::SideEffect
                        || server_id.is_empty()
                        || tool_name.is_empty()
                        || configuration_digest.len() != 64
                        || !configuration_digest.bytes().all(|b| b.is_ascii_hexdigit())
                    {
                        Err("MCP access requires an exact configured server and side-effect authorization".into())
                    } else {
                        Ok(())
                    }
                }
            };
            if let Err(reason) = check {
                return decision(AuthorizationStatus::Denied, &reason, None);
            }
        }
        if action.descriptor.effect != ToolEffect::Pure
            && !self
                .boundaries
                .iter()
                .any(|boundary| boundary.check(action, context).is_ok())
        {
            return decision(
                AuthorizationStatus::Denied,
                "no enforcing isolation backend is bound to this exact action",
                None,
            );
        }
        if action.descriptor.effect == ToolEffect::SideEffect
            || self.approval_tools.contains(&action.call.name)
        {
            return match self.approvals.matching(action, context, now_ms) {
                Ok(Some(grant)) => decision(
                    AuthorizationStatus::Allowed,
                    "exact action approved by trusted host",
                    Some(&grant),
                ),
                Ok(None) => decision(
                    AuthorizationStatus::ApprovalRequired,
                    "this exact prepared action requires host approval",
                    None,
                ),
                Err(_) => decision(
                    AuthorizationStatus::Denied,
                    "approval store is unavailable",
                    None,
                ),
            };
        }
        decision(
            AuthorizationStatus::Allowed,
            "action permitted by the configured environment and execution boundary",
            None,
        )
    }
}
impl PermissionPolicy for WorkspacePolicy {
    fn authorize(
        &self,
        action: &PreparedToolCall,
        context: &ExecutionContext,
    ) -> AuthorizationRecord {
        self.authorize_at(action, context, now_ms())
    }
}
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
