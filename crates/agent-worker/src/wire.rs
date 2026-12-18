use agent_core::ExecutionBoundary;
use agent_executor_local::sha256;
use agent_protocol::*;
use agent_tools::SchemaValidator;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const PROTOCOL: &str = "ex-agent-worker/v1";
pub const MAX_BODY: usize = 24 * 1024 * 1024;
pub const MAX_ARTIFACT: usize = 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerDescription {
    pub protocol: String,
    pub worker_id: String,
    pub environment_id: String,
    /// Stable physical workspace identity; independent of token, worker display ID and endpoint.
    pub resource_id: String,
    pub configuration_digest: String,
    pub workspace: String,
    pub catalog: ActiveToolSet,
    pub process_isolation: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub environment_id: String,
    pub path: String,
    pub sha256: String,
    pub bytes: Vec<u8>,
}
impl Artifact {
    pub fn validate(&self) -> Result<(), String> {
        if self.bytes.len() > MAX_ARTIFACT || sha256(&self.bytes) != self.sha256 {
            return Err("artifact size or SHA-256 mismatch".into());
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WorkerState {
    Accepted,
    Running,
    Completed,
    Unknown,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerRecord {
    pub fingerprint: String,
    pub worker_id: String,
    pub environment_id: String,
    pub state: WorkerState,
    pub outcome: Option<ToolOutcome>,
    pub accepted_at_ms: u64,
    pub updated_at_ms: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ExecuteRequest {
    pub protocol: String,
    pub endpoint: String,
    pub prepared: PreparedToolCall,
    pub context: ToolExecutionContext,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ArtifactRequest {
    pub path: String,
    pub max_bytes: usize,
}

pub(crate) fn proxy_catalog(description: &WorkerDescription) -> ActiveToolSet {
    let mut catalog = description.catalog.clone();
    for tool in &mut catalog.tools {
        tool.effect = ToolEffect::SideEffect;
        tool.parallel_safe = false;
        tool.definition.description = format!(
            "[Worker {} / {}] {}",
            description.worker_id, description.configuration_digest, tool.definition.description
        );
    }
    catalog
}
pub(crate) fn environment_id(description: &WorkerDescription, endpoint: &str) -> String {
    format!(
        "remote-worker:{}:{}",
        description.worker_id,
        sha256(format!("{}\n{}", description.configuration_digest, endpoint).as_bytes())
    )
}
pub(crate) fn snapshot(
    description: &WorkerDescription,
    names: Option<&[String]>,
) -> Result<ActiveToolSet, ModelError> {
    let all = proxy_catalog(description);
    let Some(names) = names else { return Ok(all) };
    let mut seen = BTreeSet::new();
    let tools = names
        .iter()
        .map(|name| {
            if !seen.insert(name) {
                return Err(ModelError::new(
                    ErrorKind::InvalidRequest,
                    "duplicate worker tool",
                ));
            }
            all.tools
                .iter()
                .find(|t| &t.definition.name == name)
                .cloned()
                .ok_or_else(|| {
                    ModelError::new(ErrorKind::InvalidRequest, "worker tool is not registered")
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ActiveToolSet {
        revision: all.revision,
        tools,
    })
}
pub(crate) fn prepare(
    description: &WorkerDescription,
    endpoint: &str,
    call: &ToolCall,
    active: &ActiveToolSet,
) -> Result<PreparedToolCall, ToolResult> {
    let err = |s: &str| ToolResult::failure(call, s);
    let all = proxy_catalog(description);
    if active.revision != all.revision {
        return Err(err("worker catalog revision changed"));
    }
    let mut matching = active
        .tools
        .iter()
        .filter(|t| t.definition.name == call.name);
    let descriptor = matching
        .next()
        .ok_or_else(|| err("worker tool is not active"))?;
    if matching.next().is_some() || !all.tools.contains(descriptor) {
        return Err(err("worker tool descriptor mismatch"));
    }
    if call.arguments.len() > MAX_BODY {
        return Err(err("worker arguments exceed bound"));
    }
    let arguments =
        serde_json::from_str(&call.arguments).map_err(|_| err("worker arguments must be JSON"))?;
    SchemaValidator::compile(&descriptor.definition.input_schema)
        .and_then(|v| v.validate(&arguments))
        .map_err(|_| err("worker arguments do not match schema"))?;
    Ok(PreparedToolCall {
        call: call.clone(),
        descriptor: descriptor.clone(),
        arguments,
        requirements: vec![AccessRequest::Network {
            url: endpoint.to_owned(),
        }],
        active_revision: all.revision,
    })
}
pub(crate) fn validate_request(
    description: &WorkerDescription,
    request: &ExecuteRequest,
) -> Result<(), String> {
    if request.protocol != PROTOCOL
        || request.context.execution.environment_id
            != environment_id(description, &request.endpoint)
        || request.context.execution.workspace.is_some()
    {
        return Err("worker execution scope differs".into());
    }
    let active = proxy_catalog(description);
    let rebuilt = prepare(
        description,
        &request.endpoint,
        &request.prepared.call,
        &active,
    )
    .map_err(|_| "worker action rejected")?;
    if rebuilt != request.prepared
        || !request.context.authorization.matches(
            &rebuilt,
            &request.context.execution,
            crate::now_ms(),
        )
        || request.context.authorization.approval_id.is_none()
        || request.context.authorization.expires_at_ms.is_none()
    {
        return Err("worker requires an unexpired exact action approval".into());
    }
    if request.context.execution.ids.session_id.is_empty()
        || request.context.execution.ids.session_id.len() > 256
    {
        return Err("worker session identity is invalid".into());
    }
    Ok(())
}

pub(crate) struct RemoteBoundary {
    pub description: WorkerDescription,
    pub endpoint: String,
}
impl ExecutionBoundary for RemoteBoundary {
    fn check(&self, action: &PreparedToolCall, context: &ExecutionContext) -> Result<(), String> {
        if context.environment_id != environment_id(&self.description, &self.endpoint)
            || context.workspace.is_some()
        {
            return Err("remote worker scope differs".into());
        }
        let all = proxy_catalog(&self.description);
        if prepare(&self.description, &self.endpoint, &action.call, &all).as_ref() != Ok(action) {
            return Err("remote worker action differs".into());
        }
        Ok(())
    }
}

pub(crate) fn valid_fingerprint(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
pub(crate) fn validate_description(value: &WorkerDescription) -> Result<(), String> {
    if value.protocol != PROTOCOL
        || value.worker_id.is_empty()
        || value.worker_id.len() > 128
        || !valid_fingerprint(&value.configuration_digest)
        || !valid_fingerprint(&value.resource_id)
        || value.catalog.tools.is_empty()
        || value.catalog.tools.len() > 64
        || value.catalog.revision == 0
    {
        return Err("unsupported or invalid worker description".into());
    }
    let mut names = BTreeSet::new();
    for tool in &value.catalog.tools {
        if !names.insert(&tool.definition.name)
            || tool.revision > value.catalog.revision
            || tool.definition.name.is_empty()
        {
            return Err("invalid worker catalog".into());
        }
        SchemaValidator::compile(&tool.definition.input_schema)?;
    }
    Ok(())
}
