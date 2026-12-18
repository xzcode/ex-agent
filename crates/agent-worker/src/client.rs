use crate::{wire::*, Artifact, WorkerDescription, WorkerRecord};
use agent_core::{CancellationToken, ToolExecutor, ToolFuture};
use agent_policy::{ApprovalStore, WorkspacePolicy};
use agent_protocol::*;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{sync::Arc, time::Duration};
use url::Url;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteConfig {
    pub endpoint: String,
    pub bearer_token_env: String,
    #[serde(default)]
    pub allow_insecure_loopback: bool,
    #[serde(default = "default_timeout")]
    pub request_timeout_ms: u64,
}
fn default_timeout() -> u64 {
    180_000
}
impl RemoteConfig {
    /// Pure validation: reads neither credentials nor the network.
    pub fn validate(&self) -> Result<(), String> {
        checked_endpoint(&self.endpoint, self.allow_insecure_loopback)?;
        if self.bearer_token_env.is_empty()
            || self.bearer_token_env.len() > 128
            || !self
                .bearer_token_env
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            || self.request_timeout_ms == 0
            || self.request_timeout_ms > 3_600_000
        {
            return Err("invalid worker credential environment name or request duration".into());
        }
        Ok(())
    }
}
pub struct RemoteWorker {
    description: WorkerDescription,
    endpoint: String,
    environment_id: String,
    client: reqwest::Client,
    bearer: String,
    timeout_ms: u64,
}
impl RemoteWorker {
    pub async fn connect(config: RemoteConfig) -> Result<Arc<Self>, String> {
        config.validate()?;
        let bearer = std::env::var(&config.bearer_token_env)
            .map_err(|_| "worker credential environment is missing")?;
        Self::connect_with_token(config, bearer).await
    }
    /// Trusted embedding hosts can resolve a credential without an environment variable.
    pub async fn connect_with_token(
        config: RemoteConfig,
        bearer: String,
    ) -> Result<Arc<Self>, String> {
        let endpoint = checked_endpoint(&config.endpoint, config.allow_insecure_loopback)?;
        if bearer.len() < 32
            || bearer.len() > 4096
            || bearer
                .bytes()
                .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
            || config.request_timeout_ms == 0
            || config.request_timeout_ms > 3_600_000
        {
            return Err("invalid worker credential or request duration".into());
        }
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_millis(config.request_timeout_ms.min(30_000)))
            .build()
            .map_err(|_| "cannot create worker HTTP client")?;
        let response = client
            .get(format!("{endpoint}v1/description"))
            .bearer_auth(&bearer)
            .send()
            .await
            .map_err(|_| "worker connection failed")?;
        let description: WorkerDescription = read_json(response).await?;
        validate_description(&description)?;
        let environment_id = environment_id(&description, &endpoint);
        Ok(Arc::new(Self {
            description,
            endpoint,
            environment_id,
            client,
            bearer,
            timeout_ms: config.request_timeout_ms,
        }))
    }
    pub fn description(&self) -> &WorkerDescription {
        &self.description
    }
    pub fn environment_id(&self) -> &str {
        &self.environment_id
    }
    pub fn executor(self: &Arc<Self>) -> Arc<dyn ToolExecutor> {
        self.clone()
    }
    pub fn policy(&self, approvals: Arc<ApprovalStore>) -> Result<Arc<WorkspacePolicy>, String> {
        let origin = Url::parse(&self.endpoint)
            .map_err(|_| "invalid worker endpoint")?
            .origin()
            .ascii_serialization();
        Ok(Arc::new(
            WorkspacePolicy::pure_only(self.environment_id())
                .with_approval_store(approvals)
                .with_boundary(Arc::new(RemoteBoundary {
                    description: self.description.clone(),
                    endpoint: self.endpoint.clone(),
                }))
                .with_network_origins(&[origin])?,
        ))
    }
    pub async fn query(&self, fingerprint: &str) -> Result<Option<WorkerRecord>, String> {
        if !valid_fingerprint(fingerprint) {
            return Err("invalid worker fingerprint".into());
        }
        let response = self
            .client
            .get(format!("{}v1/executions/{fingerprint}", self.endpoint))
            .bearer_auth(&self.bearer)
            .send()
            .await
            .map_err(|_| "worker status query failed")?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let record: WorkerRecord = read_json(response).await?;
        self.validate_record(&record, fingerprint)?;
        Ok(Some(record))
    }
    pub async fn cancel(&self, fingerprint: &str) -> Result<Option<WorkerRecord>, String> {
        if !valid_fingerprint(fingerprint) {
            return Err("invalid worker fingerprint".into());
        }
        let response = self
            .client
            .post(format!(
                "{}v1/executions/{fingerprint}/cancel",
                self.endpoint
            ))
            .bearer_auth(&self.bearer)
            .body(Vec::new())
            .send()
            .await
            .map_err(|_| "worker cancellation request failed; execution may continue")?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let record: WorkerRecord = read_json(response).await?;
        self.validate_record(&record, fingerprint)?;
        Ok(Some(record))
    }
    pub async fn artifact(&self, path: &str, max_bytes: usize) -> Result<Artifact, String> {
        if max_bytes == 0 || max_bytes > MAX_ARTIFACT {
            return Err("artifact byte bound is invalid".into());
        }
        let response = self
            .client
            .post(format!("{}v1/artifact", self.endpoint))
            .bearer_auth(&self.bearer)
            .json(&ArtifactRequest {
                path: path.into(),
                max_bytes,
            })
            .send()
            .await
            .map_err(|_| "worker artifact transfer failed")?;
        let artifact: Artifact = read_json(response).await?;
        artifact.validate()?;
        if artifact.environment_id != self.description.environment_id
            || artifact.bytes.len() > max_bytes
        {
            return Err("worker artifact environment or byte bound differs".into());
        }
        Ok(artifact)
    }
    fn validate_record(&self, record: &WorkerRecord, fingerprint: &str) -> Result<(), String> {
        if record.fingerprint != fingerprint
            || record.worker_id != self.description.worker_id
            || record.environment_id != self.environment_id
        {
            return Err("worker response identity differs".into());
        }
        Ok(())
    }
    async fn dispatch(
        &self,
        prepared: &PreparedToolCall,
        context: &ToolExecutionContext,
        cancellation: &CancellationToken,
    ) -> ToolOutcome {
        if cancellation.is_cancelled() {
            return crate::cancelled(&prepared.call);
        }
        let active = proxy_catalog(&self.description);
        if prepare(&self.description, &self.endpoint, &prepared.call, &active).as_ref()
            != Ok(prepared)
            || context.execution.environment_id != self.environment_id
            || context.execution.workspace.is_some()
            || !context
                .authorization
                .matches(prepared, &context.execution, crate::now_ms())
            || context.authorization.approval_id.is_none()
        {
            return ToolOutcome::denied(
                &prepared.call,
                "remote worker action lacks exact host authorization",
            );
        }
        let fingerprint = prepared.fingerprint(&context.execution);
        let request = ExecuteRequest {
            protocol: PROTOCOL.into(),
            endpoint: self.endpoint.clone(),
            prepared: prepared.clone(),
            context: context.clone(),
        };
        let mut guard = CancelOnDrop {
            client: self.client.clone(),
            url: format!("{}v1/executions/{fingerprint}/cancel", self.endpoint),
            bearer: self.bearer.clone(),
            armed: true,
        };
        let post = self
            .client
            .post(format!("{}v1/execute", self.endpoint))
            .bearer_auth(&self.bearer)
            .json(&request)
            .send();
        let response = tokio::select! {biased;_=cancellation.cancelled()=>return crate::unknown(&prepared.call,"worker dispatch interrupted; inspect the execution fingerprint before proceeding"),result=post=>match result{Ok(r)=>r,Err(_)=>return crate::unknown(&prepared.call,"worker dispatch response unavailable; query its fingerprint, never resubmit automatically")}};
        let mut record: WorkerRecord = match read_json(response).await {
            Ok(record) => record,
            Err(_) => {
                return crate::unknown(
                    &prepared.call,
                    "worker dispatch acknowledgement is invalid or unavailable",
                )
            }
        };
        if self.validate_record(&record, &fingerprint).is_err() {
            return crate::unknown(&prepared.call, "worker dispatch identity mismatch");
        }
        let deadline = tokio::time::Instant::now() + Duration::from_millis(self.timeout_ms);
        loop {
            if let Some(outcome) = record.outcome {
                if outcome.result.call_id != prepared.call.id
                    || outcome.result.name != prepared.call.name
                {
                    return crate::unknown(&prepared.call, "worker outcome tool identity mismatch");
                }
                guard.armed = false;
                return outcome;
            }
            tokio::select! {biased;
                _=cancellation.cancelled()=>{
                    let _=self.cancel(&fingerprint).await;
                    return crate::unknown(&prepared.call,"worker cancellation requested; inspect the persisted outcome");
                },
                _=tokio::time::sleep_until(deadline)=>return crate::unknown(&prepared.call,"worker execution deadline reached; inspect the persisted outcome"),
                _=tokio::time::sleep(Duration::from_millis(50))=>{}
            }
            record =
                match self.query(&fingerprint).await {
                    Ok(Some(record)) => record,
                    _ => return crate::unknown(
                        &prepared.call,
                        "worker status unavailable after dispatch; no tool replay was attempted",
                    ),
                };
        }
    }
}
impl ToolExecutor for RemoteWorker {
    fn catalog(&self) -> Vec<ToolDescriptor> {
        proxy_catalog(&self.description).tools
    }
    fn snapshot(&self, names: Option<&[String]>) -> Result<ActiveToolSet, ModelError> {
        snapshot(&self.description, names)
    }
    fn prepare(
        &self,
        call: &ToolCall,
        active: &ActiveToolSet,
    ) -> Result<PreparedToolCall, ToolResult> {
        prepare(&self.description, &self.endpoint, call, active)
    }
    fn execute<'a>(
        &'a self,
        call: &'a PreparedToolCall,
        context: &'a ToolExecutionContext,
        cancellation: &'a CancellationToken,
    ) -> ToolFuture<'a> {
        Box::pin(self.dispatch(call, context, cancellation))
    }
}
struct CancelOnDrop {
    client: reqwest::Client,
    url: String,
    bearer: String,
    armed: bool,
}
impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if self.armed {
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                let request = self
                    .client
                    .post(&self.url)
                    .bearer_auth(&self.bearer)
                    .body(Vec::new());
                runtime.spawn(async move {
                    let _ = request.send().await;
                });
            }
        }
    }
}
fn checked_endpoint(value: &str, allow_loopback: bool) -> Result<String, String> {
    if value.trim() != value || value.contains('\\') || value.chars().any(char::is_control) {
        return Err("invalid worker endpoint".into());
    }
    let url = Url::parse(value).map_err(|_| "invalid worker endpoint")?;
    let loopback = url.host_str().is_some_and(|host| {
        host == "localhost"
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    });
    if !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query().is_some()
        || url.path() != "/"
        || url.host_str().is_none()
        || !(url.scheme() == "https" || (url.scheme() == "http" && allow_loopback && loopback))
    {
        return Err(
            "worker endpoint requires HTTPS origin, or explicitly allowed loopback HTTP".into(),
        );
    }
    Ok(url.to_string())
}
pub(crate) async fn read_json<T: DeserializeOwned>(
    mut response: reqwest::Response,
) -> Result<T, String> {
    if !response.status().is_success() {
        return Err("worker rejected the request".into());
    }
    if response
        .content_length()
        .is_some_and(|n| n > MAX_BODY as u64)
    {
        return Err("worker response exceeds bound".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "worker response interrupted")?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_BODY {
            return Err("worker response exceeds bound".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "worker response is invalid JSON".into())
}
