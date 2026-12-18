use crate::{
    config::{McpLimits, McpServerConfig, McpTransportConfig, PROTOCOL_VERSION},
    http::HttpTransport,
    stdio::StdioTransport,
    McpError, McpErrorKind,
};
use agent_core::CancellationToken;
use agent_executor_local::{LocalExecutor, Workspace};
use agent_protocol::ExecutionContext;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, RwLock,
    },
    time::Duration,
};
use tokio::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McpToolDefinition {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
    #[serde(rename = "outputSchema", default)]
    pub output_schema: Option<Value>,
    #[serde(default)]
    pub annotations: Option<Value>,
    #[serde(default)]
    pub execution: Option<Value>,
}
impl McpToolDefinition {
    fn validate(&self) -> Result<(), McpError> {
        if self.name.is_empty()
            || self.name.len() > 128
            || !self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        {
            return Err(McpError::new(
                McpErrorKind::Unsupported,
                "MCP tool name is outside the supported ASCII name subset",
                false,
            ));
        }
        if !self.input_schema.is_object() {
            return Err(protocol("MCP tool inputSchema must be an object"));
        }
        if self
            .output_schema
            .as_ref()
            .is_some_and(|schema| !schema.is_object())
        {
            return Err(protocol("MCP tool outputSchema must be an object"));
        }
        if self
            .execution
            .as_ref()
            .and_then(|e| e.get("taskSupport"))
            .and_then(Value::as_str)
            == Some("required")
        {
            return Err(McpError::new(
                McpErrorKind::Unsupported,
                "MCP tools requiring task-augmented execution are not supported",
                false,
            ));
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct McpServerInfo {
    pub protocol_version: String,
    /// Untrusted display metadata; not used for authorization or system instructions.
    pub server_info: Value,
    pub capabilities: Value,
}

pub struct McpClient {
    config: McpServerConfig,
    configuration_digest: String,
    state: Mutex<ClientState>,
    unusable: Arc<AtomicBool>,
    shutdown: CancellationToken,
    epoch: AtomicU64,
    catalog: RwLock<BTreeMap<String, McpToolDefinition>>,
    workspace: Option<Arc<Workspace>>,
    info: RwLock<Option<McpServerInfo>>,
}
struct ClientState {
    transport: Transport,
    next_id: u64,
    initialized: bool,
}
enum Transport {
    Http(HttpTransport),
    Stdio(StdioTransport),
}
impl McpClient {
    /// The host authorizes connecting to this exact configured endpoint before calling this.
    pub async fn connect_http(
        config: McpServerConfig,
        cancel: &CancellationToken,
    ) -> Result<Arc<Self>, McpError> {
        config.validate()?;
        let transport = HttpTransport::new(&config.transport)?;
        let digest = transport.configuration_digest(&config);
        let client = Self::new(config, Transport::Http(transport), None, digest);
        if let Err(error) = client.initialize(cancel).await {
            let _ = client.close().await;
            return Err(error);
        }
        Ok(client)
    }
    /// Startup runs only through the enforcing local sandbox; no unconfined fallback exists.
    pub async fn connect_stdio(
        config: McpServerConfig,
        executor: Arc<LocalExecutor>,
        cancel: &CancellationToken,
    ) -> Result<Arc<Self>, McpError> {
        config.validate()?;
        let workspace = executor.workspace().clone();
        let (transport, _, digest) = StdioTransport::spawn(&config, executor, cancel).await?;
        let client = Self::new(config, Transport::Stdio(transport), Some(workspace), digest);
        if let Err(error) = client.initialize(cancel).await {
            let _ = client.close().await;
            return Err(error);
        }
        Ok(client)
    }
    fn new(
        config: McpServerConfig,
        transport: Transport,
        workspace: Option<Arc<Workspace>>,
        configuration_digest: String,
    ) -> Arc<Self> {
        Arc::new(Self {
            config,
            configuration_digest,
            state: Mutex::new(ClientState {
                transport,
                next_id: 1,
                initialized: false,
            }),
            unusable: Arc::new(AtomicBool::new(false)),
            shutdown: CancellationToken::new(),
            epoch: AtomicU64::new(1),
            catalog: RwLock::new(BTreeMap::new()),
            workspace,
            info: RwLock::new(None),
        })
    }
    pub fn config(&self) -> &McpServerConfig {
        &self.config
    }
    pub fn configuration_digest(&self) -> String {
        self.configuration_digest.clone()
    }
    pub fn workspace(&self) -> Option<&str> {
        self.workspace
            .as_ref()
            .and_then(|root| root.root().to_str())
    }
    pub(crate) fn check_workspace(&self, context: &ExecutionContext) -> Result<(), String> {
        if let Some(workspace) = &self.workspace {
            workspace.check_scope(context)?;
        }
        Ok(())
    }
    pub fn network_origin(&self) -> Option<String> {
        match &self.config.transport {
            McpTransportConfig::Http { url, .. } => url::Url::parse(url)
                .ok()
                .map(|u| u.origin().ascii_serialization()),
            _ => None,
        }
    }
    pub fn server_info(&self) -> Option<McpServerInfo> {
        self.info.read().ok().and_then(|info| info.clone())
    }
    pub fn is_connected(&self) -> bool {
        !self.unusable.load(Ordering::Acquire)
    }
    pub fn catalog_epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }
    async fn initialize(&self, cancel: &CancellationToken) -> Result<(), McpError> {
        let result=self.rpc("initialize",json!({"protocolVersion":PROTOCOL_VERSION,"capabilities":{},"clientInfo":{"name":"ex-agent","version":env!("CARGO_PKG_VERSION")}}),cancel,true,None).await?;
        if result.get("protocolVersion").and_then(Value::as_str) != Some(PROTOCOL_VERSION) {
            self.unusable.store(true, Ordering::Release);
            return Err(McpError::new(McpErrorKind::Unsupported,"MCP server selected an unsupported protocol version; only 2025-11-25 is implemented",false));
        }
        let capabilities = result
            .get("capabilities")
            .filter(|v| v.is_object())
            .ok_or_else(|| protocol("MCP initialization has no capability object"))?
            .clone();
        if !capabilities.get("tools").is_some_and(Value::is_object) {
            return Err(McpError::new(
                McpErrorKind::Unsupported,
                "MCP server did not advertise tools capability",
                false,
            ));
        }
        let server_info = result
            .get("serverInfo")
            .filter(|v| v.is_object())
            .ok_or_else(|| protocol("MCP initialization has no serverInfo object"))?
            .clone();
        if server_info.get("name").and_then(Value::as_str).is_none()
            || server_info.get("version").and_then(Value::as_str).is_none()
        {
            return Err(protocol("MCP serverInfo is incomplete"));
        }
        let mut state = self.state.lock().await;
        let notification = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        let sent = tokio::select! {biased;
            _=cancel.cancelled()=>Err(cancelled(false)),
            result=tokio::time::timeout(Duration::from_millis(self.config.limits.timeout_ms),state.transport.notify(&notification))=>result.map_err(|_|McpError::new(McpErrorKind::Timeout,"MCP initialization notification timed out",false))?,
        };
        if let Err(error) = sent {
            self.unusable.store(true, Ordering::Release);
            state.transport.stop();
            return Err(error);
        }
        state.initialized = true;
        *self
            .info
            .write()
            .map_err(|_| protocol("MCP metadata state is unavailable"))? = Some(McpServerInfo {
            protocol_version: PROTOCOL_VERSION.into(),
            server_info,
            capabilities,
        });
        Ok(())
    }
    pub async fn list_tools(
        &self,
        cancel: &CancellationToken,
    ) -> Result<Vec<McpToolDefinition>, McpError> {
        let mut cursor = None;
        let mut cursors = BTreeSet::new();
        let mut tools = BTreeMap::new();
        for _ in 0..self.config.limits.max_pages {
            let params = cursor
                .as_ref()
                .map_or_else(|| json!({}), |cursor| json!({"cursor":cursor}));
            let result = self.rpc("tools/list", params, cancel, false, None).await?;
            let page = result
                .get("tools")
                .and_then(Value::as_array)
                .ok_or_else(|| protocol("MCP tools/list has no tools array"))?;
            for raw in page {
                let definition: McpToolDefinition = serde_json::from_value(raw.clone())
                    .map_err(|_| protocol("MCP tool definition is invalid"))?;
                definition.validate()?;
                if tools.insert(definition.name.clone(), definition).is_some() {
                    return Err(protocol("MCP catalog contains duplicate tool names"));
                }
                if tools.len() > self.config.limits.max_tools {
                    return Err(protocol("MCP catalog exceeds the tool limit"));
                }
            }
            match result.get("nextCursor") {
                None => {
                    let mut previous = self
                        .catalog
                        .write()
                        .map_err(|_| protocol("MCP catalog is unavailable"))?;
                    if *previous != tools {
                        self.epoch.fetch_add(1, Ordering::AcqRel);
                        *previous = tools.clone();
                    }
                    return Ok(tools.into_values().collect());
                }
                Some(Value::String(next)) if !next.is_empty() && next.len() <= 8192 => {
                    if !cursors.insert(next.clone()) {
                        return Err(protocol("MCP pagination cursor repeated"));
                    }
                    cursor = Some(next.clone());
                }
                _ => return Err(protocol("MCP pagination cursor is invalid")),
            }
        }
        Err(protocol("MCP tools/list exceeds its page limit"))
    }
    /// Calls a previously discovered tool. Hosts normally use register_tools and Runtime instead.
    pub(crate) async fn call_tool(
        &self,
        name: &str,
        arguments: &Value,
        cancel: &CancellationToken,
        expected_epoch: u64,
    ) -> Result<Value, McpError> {
        let definition = self
            .catalog
            .read()
            .map_err(|_| protocol("MCP catalog is unavailable"))?
            .get(name)
            .cloned()
            .ok_or_else(|| {
                McpError::new(
                    McpErrorKind::Configuration,
                    "MCP tool was not discovered",
                    false,
                )
            })?;
        let validator =
            agent_tools::SchemaValidator::compile(&definition.input_schema).map_err(|_| {
                McpError::new(
                    McpErrorKind::Unsupported,
                    "MCP input schema is outside the supported offline subset",
                    false,
                )
            })?;
        validator.validate(arguments).map_err(|_| {
            McpError::new(
                McpErrorKind::Configuration,
                "MCP arguments do not match the discovered schema",
                false,
            )
        })?;
        let result = self
            .rpc(
                "tools/call",
                json!({"name":name,"arguments":arguments}),
                cancel,
                false,
                Some(expected_epoch),
            )
            .await?;
        validate_result(&result)?;
        if !result
            .get("isError")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            if let Some(schema) = &definition.output_schema {
                let validator = agent_tools::SchemaValidator::compile(schema).map_err(|_| {
                    protocol("MCP output schema is outside the supported offline subset")
                })?;
                let value = result
                    .get("structuredContent")
                    .ok_or_else(|| protocol("MCP output schema requires structuredContent"))?;
                validator.validate(value).map_err(|_| {
                    protocol("MCP structuredContent does not match the advertised output schema")
                })?;
            }
        }
        Ok(result)
    }
    async fn rpc(
        &self,
        method: &str,
        params: Value,
        cancel: &CancellationToken,
        initializing: bool,
        expected_epoch: Option<u64>,
    ) -> Result<Value, McpError> {
        if self.unusable.load(Ordering::Acquire) {
            return Err(McpError::new(McpErrorKind::SessionLost,"MCP connection is closed or has an uncertain in-flight request; reconnect explicitly",false));
        }
        let timeout = Duration::from_millis(self.config.limits.timeout_ms);
        let mut state = tokio::select! {biased;
            _=self.shutdown.cancelled()=>return Err(cancelled(false)),
            _=cancel.cancelled()=>return Err(cancelled(false)),
            locked=tokio::time::timeout(timeout,self.state.lock())=>locked.map_err(|_|McpError::new(McpErrorKind::Timeout,"MCP request queue timed out before dispatch",false))?
        };
        if self.unusable.load(Ordering::Acquire) {
            return Err(McpError::new(
                McpErrorKind::SessionLost,
                "MCP connection is unusable",
                false,
            ));
        }
        if !initializing && !state.initialized {
            return Err(McpError::new(
                McpErrorKind::Protocol,
                "MCP client is not initialized",
                false,
            ));
        }
        if expected_epoch.is_some_and(|expected| expected != self.catalog_epoch()) {
            return Err(McpError::new(
                McpErrorKind::Configuration,
                "MCP catalog changed while this action waited; nothing was dispatched",
                false,
            ));
        }
        let id = format!("ex-{}", state.next_id);
        state.next_id = state
            .next_id
            .checked_add(1)
            .ok_or_else(|| protocol("MCP request IDs exhausted"))?;
        let body = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        if serde_json::to_vec(&body)
            .map_err(|_| protocol("MCP request cannot be serialized"))?
            .len()
            > self.config.limits.max_message_bytes
        {
            return Err(McpError::new(
                McpErrorKind::Configuration,
                "MCP request exceeds its byte limit",
                false,
            ));
        }
        let mut in_flight = InFlight::new(
            self.unusable.clone(),
            &state.transport,
            &id,
            method != "initialize",
        );
        let result = tokio::select! {biased;
            _=self.shutdown.cancelled()=>Err(cancelled(true)),
            _=cancel.cancelled()=>Err(cancelled(true)),
            result=tokio::time::timeout(timeout,state.transport.request(&body,&id,&self.config.limits,&self.epoch))=>result.unwrap_or_else(|_|Err(McpError::new(McpErrorKind::Timeout,"MCP request timed out; its outcome may be unknown",true))),
        };
        if result.is_ok()
            || result
                .as_ref()
                .is_err_and(|e| e.kind == McpErrorKind::Remote)
        {
            in_flight.complete();
        } else {
            self.unusable.store(true, Ordering::Release);
            state.transport.stop();
        }
        result
    }
    pub async fn close(&self) -> Result<(), McpError> {
        self.unusable.store(true, Ordering::Release);
        self.shutdown.cancel();
        self.epoch.fetch_add(1, Ordering::AcqRel);
        let mut state = self.state.lock().await;
        let result = tokio::time::timeout(Duration::from_millis(1000), state.transport.close())
            .await
            .map_err(|_| McpError::new(McpErrorKind::Timeout, "MCP close timed out", false))?;
        result
    }
}
impl Transport {
    async fn request(
        &mut self,
        body: &Value,
        id: &str,
        limits: &McpLimits,
        epoch: &AtomicU64,
    ) -> Result<Value, McpError> {
        match self {
            Self::Http(t) => t.request(body, id, limits, epoch).await,
            Self::Stdio(t) => t.request(body, id, limits, epoch).await,
        }
    }
    async fn notify(&mut self, body: &Value) -> Result<(), McpError> {
        match self {
            Self::Http(t) => t.notify(body).await,
            Self::Stdio(t) => t.notify(body).await,
        }
    }
    fn stop(&mut self) {
        if let Self::Stdio(t) = self {
            t.stop();
        }
    }
    async fn close(&mut self) -> Result<(), McpError> {
        match self {
            Self::Http(t) => t.close().await,
            Self::Stdio(t) => t.close().await,
        }
    }
}
struct InFlight {
    unusable: Arc<AtomicBool>,
    stdio_stop: Option<CancellationToken>,
    http_cancel: Option<(HttpTransport, String)>,
    armed: bool,
}
impl InFlight {
    fn new(unusable: Arc<AtomicBool>, transport: &Transport, id: &str, can_cancel: bool) -> Self {
        let (stdio_stop, http_cancel) = match transport {
            Transport::Stdio(t) => (Some(t.stop_token()), None),
            Transport::Http(t) => (None, can_cancel.then(|| (t.clone(), id.into()))),
        };
        Self {
            unusable,
            stdio_stop,
            http_cancel,
            armed: true,
        }
    }
    fn complete(&mut self) {
        self.armed = false;
    }
}
impl Drop for InFlight {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.unusable.store(true, Ordering::Release);
        if let Some(stop) = &self.stdio_stop {
            stop.cancel();
        }
        if let Some((transport, id)) = self.http_cancel.take() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    transport.cancel(&id).await;
                });
            }
        }
    }
}
fn validate_result(result: &Value) -> Result<(), McpError> {
    if result.get("isError").is_some_and(|v| !v.is_boolean()) {
        return Err(protocol("MCP isError must be a boolean"));
    }
    if result
        .get("structuredContent")
        .is_some_and(|v| !v.is_object())
    {
        return Err(protocol("MCP structuredContent must be an object"));
    }
    let content = result
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| protocol("MCP tool result requires a content array"))?;
    for block in content {
        let valid = match block.get("type").and_then(Value::as_str) {
            Some("text") => block.get("text").is_some_and(Value::is_string),
            Some("image" | "audio") => {
                block.get("data").is_some_and(Value::is_string)
                    && block.get("mimeType").is_some_and(Value::is_string)
            }
            Some("resource_link") => {
                block.get("uri").is_some_and(Value::is_string)
                    && block.get("name").is_some_and(Value::is_string)
            }
            Some("resource") => block.get("resource").is_some_and(|r| {
                r.get("uri").is_some_and(Value::is_string)
                    && (r.get("text").is_some_and(Value::is_string)
                        || r.get("blob").is_some_and(Value::is_string))
            }),
            _ => false,
        };
        if !valid {
            return Err(protocol(
                "MCP tool result contains unsupported or malformed content",
            ));
        }
    }
    if result.get("taskId").is_some()
        || result
            .get("resultType")
            .is_some_and(|v| v.as_str() != Some("complete"))
    {
        return Err(McpError::new(
            McpErrorKind::Unsupported,
            "MCP task or multi-round result is unsupported; outcome requires review",
            true,
        ));
    }
    Ok(())
}
fn protocol(message: &str) -> McpError {
    McpError::new(McpErrorKind::Protocol, message, true)
}
fn cancelled(dispatched: bool) -> McpError {
    McpError::new(McpErrorKind::Cancelled, "MCP request cancelled", dispatched)
}
