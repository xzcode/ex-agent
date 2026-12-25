use agent_core::{CancellationToken, ModelEventSink, ModelFuture, ModelProvider, RuntimeConfig};
use agent_protocol::*;
use agent_provider_anthropic::AnthropicProvider;
use agent_provider_chat::{ChatCompatibility, ChatProvider};
use agent_provider_gemini::GeminiProvider;
use agent_provider_http::{Auth, HttpConfig, HttpTransport};
use agent_provider_mock::MockProvider;
use agent_provider_openai::ResponsesProvider;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub default_connection: String,
    pub instructions: Option<String>,
    pub runtime: RuntimeConfig,
    pub connections: BTreeMap<String, Connection>,
    pub profile: Option<agent_profiles::ProfileConfig>,
    pub mcp_servers: BTreeMap<String, agent_mcp::McpServerConfig>,
    pub readonly_runtime_paths: Vec<String>,
    pub workers: BTreeMap<String, agent_worker::RemoteConfig>,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            default_connection: "mock".into(),
            instructions: Some(
                "Use the available tools when needed. Report failures accurately.".into(),
            ),
            runtime: RuntimeConfig::default(),
            connections: BTreeMap::from([("mock".into(), Connection::mock())]),
            profile: None,
            mcp_servers: BTreeMap::new(),
            readonly_runtime_paths: Vec::new(),
            workers: BTreeMap::new(),
        }
    }
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    pub provider: ProviderKind,
    pub model: String,
    /// Optional fixed Responses reasoning effort for this named connection.
    pub reasoning_effort: Option<String>,
    pub http: Option<HttpConfig>,
    pub api_version: Option<String>,
    #[serde(default)]
    pub unauthenticated: bool,
    #[serde(default)]
    pub chat: ChatCompatibility,
    pub capabilities: Option<ProviderCapabilities>,
}
impl Connection {
    fn mock() -> Self {
        Self {
            provider: ProviderKind::Mock,
            model: "deterministic".into(),
            reasoning_effort: None,
            http: None,
            api_version: None,
            unauthenticated: false,
            chat: ChatCompatibility::default(),
            capabilities: None,
        }
    }
    fn defaults(&self) -> (&'static str, &'static str) {
        match self.provider {
            ProviderKind::OpenAiResponses | ProviderKind::ChatCompletions => {
                ("https://api.openai.com/v1/", "OPENAI_API_KEY")
            }
            ProviderKind::Anthropic => ("https://api.anthropic.com/v1/", "ANTHROPIC_API_KEY"),
            ProviderKind::Gemini => (
                "https://generativelanguage.googleapis.com/v1beta/",
                "GEMINI_API_KEY",
            ),
            ProviderKind::Mock => ("https://invalid.example/", "UNUSED_MOCK_KEY"),
        }
    }
    fn http_config(&self) -> HttpConfig {
        let (endpoint, env) = self.defaults();
        let mut config = self.http.clone().unwrap_or_default();
        if config.base_url.is_empty() {
            config.base_url = endpoint.into();
        }
        if config.api_key_env.is_none() && !self.unauthenticated {
            config.api_key_env = Some(env.into());
        }
        config
    }
    fn validate(&self) -> Result<(), String> {
        if let Some(effort) = &self.reasoning_effort {
            if self.provider != ProviderKind::OpenAiResponses
                || !agent_provider_openai::valid_reasoning_effort(effort)
            {
                return Err(
                    "reasoning_effort requires an explicit valid OpenAI Responses effort".into(),
                );
            }
        }
        if self.model.trim().is_empty() {
            return Err("connection model must be nonempty".into());
        }
        if self
            .capabilities
            .as_ref()
            .is_some_and(|c| c.max_output_tokens == Some(0))
        {
            return Err("model output capability must be positive".into());
        }
        if self.provider == ProviderKind::Mock {
            if self.http.is_some() || self.unauthenticated || self.api_version.is_some() {
                return Err("mock cannot have HTTP/auth/version settings".into());
            }
            return Ok(());
        }
        let http = self.http_config();
        let url = http.validate().map_err(|e| e.to_string())?;
        let canonical = HttpConfig {
            base_url: self.defaults().0.into(),
            ..Default::default()
        }
        .validate()
        .map_err(|e| e.to_string())?;
        if !self.unauthenticated
            && url.origin() != canonical.origin()
            && self
                .http
                .as_ref()
                .and_then(|h| h.api_key_env.as_ref())
                .is_none()
        {
            return Err("custom endpoint origins require an explicit api_key_env; default provider credentials are not reused".into());
        }
        if self.unauthenticated {
            if self.provider != ProviderKind::ChatCompletions
                || !matches!(
                    url.host_str(),
                    Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
                )
            {
                return Err("unauthenticated mode is limited to explicitly configured local Chat Completions servers".into());
            }
            if http.api_key_env.is_some() {
                return Err(
                    "unauthenticated connection must not specify a credential variable".into(),
                );
            }
        }
        if self.api_version.is_some() && self.provider != ProviderKind::Anthropic {
            return Err("api_version is supported only for Anthropic".into());
        }
        if let Some(version) = &self.api_version {
            if version.len() != 10
                || !version.bytes().enumerate().all(|(i, b)| {
                    if i == 4 || i == 7 {
                        b == b'-'
                    } else {
                        b.is_ascii_digit()
                    }
                })
            {
                return Err("api_version must use YYYY-MM-DD".into());
            }
        }
        if self.provider == ProviderKind::Gemini {
            agent_provider_gemini::model_path(&self.model).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
impl Config {
    pub fn load(path: Option<&str>) -> Result<Self, String> {
        let config = match path {
            Some(path) => {
                let source = std::fs::read_to_string(path)
                    .map_err(|_| "cannot read configuration file".to_owned())?;
                toml::from_str::<Self>(&source).map_err(|error| {
                    let line = error.span().map(|span| source[..span.start].bytes().filter(|b| *b == b'\n').count() + 1).unwrap_or(0);
                    format!("invalid configuration near line {line}; check field names and types (secret values are never printed)")
                })?
            }
            None => Self::default(),
        };
        config.validate()?;
        Ok(config)
    }
    pub fn validate(&self) -> Result<(), String> {
        self.runtime.validate().map_err(|e| e.to_string())?;
        if let Some(profile) = &self.profile {
            profile.validate()?;
        }
        if self
            .readonly_runtime_paths
            .iter()
            .any(|path| !std::path::Path::new(path).is_absolute() || path.contains('\0'))
        {
            return Err("readonly runtime paths must be absolute and NUL-free".into());
        }
        for (name, worker) in &self.workers {
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                return Err("invalid worker name".into());
            }
            worker.validate()?;
        }
        for (name, server) in &self.mcp_servers {
            server
                .validate()
                .map_err(|_| "invalid MCP server configuration")?;
            if name != &server.server_id {
                return Err("MCP map name must match server_id".into());
            }
        }
        if !self.connections.contains_key(&self.default_connection) {
            return Err("default_connection is not configured".into());
        }
        for (name, connection) in &self.connections {
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                return Err(
                    "connection names must use ASCII letters, digits, underscores or hyphens"
                        .into(),
                );
            }
            connection
                .validate()
                .map_err(|message| format!("connection {name}: {message}"))?;
        }
        Ok(())
    }
    pub fn build_provider(&self, name: &str) -> Result<(ModelRef, Arc<dyn ModelProvider>), String> {
        let connection = self.connections.get(name).ok_or("unknown connection")?;
        connection.validate()?;
        if connection.provider == ProviderKind::Mock {
            return self.build_provider_eager(name);
        }
        // Read-only CLI commands can inspect a real-provider session without
        // accessing its credentials. HTTP construction happens at first generate.
        let offered = match connection.provider {
            ProviderKind::ChatCompletions => connection.chat.capabilities(),
            _ => ProviderCapabilities {
                parallel_tool_calls: true,
                ..Default::default()
            },
        };
        Ok((
            ModelRef {
                provider: connection.provider,
                connection: name.into(),
                model: connection.model.clone(),
            },
            Arc::new(DeferredProvider {
                config: self.clone(),
                name: name.into(),
                capabilities: narrow_capabilities(offered, connection.capabilities.as_ref()),
                initialized: OnceLock::new(),
            }),
        ))
    }
    fn build_provider_eager(
        &self,
        name: &str,
    ) -> Result<(ModelRef, Arc<dyn ModelProvider>), String> {
        let connection = self.connections.get(name).ok_or("unknown connection")?;
        connection.validate()?;
        let provider: Arc<dyn ModelProvider> = match connection.provider {
            ProviderKind::Mock => Arc::new(MockProvider::new()),
            kind => {
                let auth = if connection.unauthenticated {
                    Auth::None
                } else {
                    match kind {
                        ProviderKind::Anthropic => Auth::Header("x-api-key".into()),
                        ProviderKind::Gemini => Auth::Header("x-goog-api-key".into()),
                        _ => Auth::Bearer,
                    }
                };
                let transport = HttpTransport::new(connection.http_config(), auth)
                    .map_err(|e| e.to_string())?;
                match kind {
                    ProviderKind::OpenAiResponses => {
                        let mut provider = ResponsesProvider::new(transport);
                        if let Some(effort) = &connection.reasoning_effort {
                            provider = provider
                                .with_reasoning_effort(effort)
                                .map_err(|e| e.to_string())?;
                        }
                        Arc::new(provider)
                    }
                    ProviderKind::ChatCompletions => {
                        Arc::new(ChatProvider::new(transport, connection.chat.clone()))
                    }
                    ProviderKind::Gemini => Arc::new(GeminiProvider::new(transport)),
                    ProviderKind::Anthropic => {
                        let mut provider = AnthropicProvider::new(transport);
                        if let Some(version) = &connection.api_version {
                            provider = provider
                                .with_api_version(version)
                                .map_err(|e| e.to_string())?;
                        }
                        Arc::new(provider)
                    }
                    ProviderKind::Mock => unreachable!(),
                }
            }
        };
        let provider = if let Some(declared) = &connection.capabilities {
            let offered = provider.capabilities();
            let capabilities = ProviderCapabilities {
                streaming: offered.streaming && declared.streaming,
                tools: offered.tools && declared.tools,
                parallel_tool_calls: offered.parallel_tool_calls && declared.parallel_tool_calls,
                max_output_tokens: match (offered.max_output_tokens, declared.max_output_tokens) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (Some(a), None) => Some(a),
                    (None, other) => other,
                },
            };
            Arc::new(LimitedProvider {
                inner: provider,
                capabilities,
            }) as Arc<dyn ModelProvider>
        } else {
            provider
        };
        Ok((
            ModelRef {
                provider: connection.provider,
                connection: name.into(),
                model: connection.model.clone(),
            },
            provider,
        ))
    }
}
fn narrow_capabilities(
    offered: ProviderCapabilities,
    declared: Option<&ProviderCapabilities>,
) -> ProviderCapabilities {
    let Some(declared) = declared else {
        return offered;
    };
    ProviderCapabilities {
        streaming: offered.streaming && declared.streaming,
        tools: offered.tools && declared.tools,
        parallel_tool_calls: offered.parallel_tool_calls && declared.parallel_tool_calls,
        max_output_tokens: match (offered.max_output_tokens, declared.max_output_tokens) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, other) => other,
        },
    }
}
struct DeferredProvider {
    config: Config,
    name: String,
    capabilities: ProviderCapabilities,
    initialized: OnceLock<Result<Arc<dyn ModelProvider>, ModelError>>,
}
impl ModelProvider for DeferredProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities.clone()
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
            self.capabilities.validate(request)?;
            let provider = self.initialized.get_or_init(|| {
                self.config
                    .build_provider_eager(&self.name)
                    .map(|(_, provider)| provider)
                    .map_err(|message| ModelError::new(ErrorKind::InvalidRequest, message))
            });
            match provider {
                Ok(provider) => provider.generate(request, cancellation, events).await,
                Err(error) => Err(error.clone()),
            }
        })
    }
}
struct LimitedProvider {
    inner: Arc<dyn ModelProvider>,
    capabilities: ProviderCapabilities,
}
impl ModelProvider for LimitedProvider {
    fn capabilities(&self) -> ProviderCapabilities {
        self.capabilities.clone()
    }
    fn generate<'a>(
        &'a self,
        request: &'a ModelRequest,
        cancellation: &'a CancellationToken,
        events: &'a mut ModelEventSink<'_>,
    ) -> ModelFuture<'a> {
        Box::pin(async move {
            self.capabilities.validate(request)?;
            self.inner.generate(request, cancellation, events).await
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_http_tables_keep_provider_endpoint_and_credential_pair() {
        for (provider, endpoint, env) in [
            (
                "anthropic",
                "https://api.anthropic.com/v1/",
                "ANTHROPIC_API_KEY",
            ),
            (
                "gemini",
                "https://generativelanguage.googleapis.com/v1beta/",
                "GEMINI_API_KEY",
            ),
        ] {
            let source =
                format!("provider='{provider}'\nmodel='example-model'\n[http]\ntimeout_ms=5000");
            let connection: Connection = toml::from_str(&source).unwrap();
            connection.validate().unwrap();
            assert_eq!(connection.http_config().base_url, endpoint);
            assert_eq!(connection.http_config().api_key_env.as_deref(), Some(env));
            assert_eq!(connection.http_config().timeout_ms, 5000);
        }
    }
    #[test]
    fn custom_origin_cannot_inherit_an_official_provider_key() {
        let source = "provider='openai_responses'\nmodel='example'\n[http]\nbase_url='https://custom.example/v1/'";
        let connection: Connection = toml::from_str(source).unwrap();
        assert!(connection
            .validate()
            .unwrap_err()
            .contains("explicit api_key_env"));
        let explicit: Connection =
            toml::from_str(&format!("{source}\napi_key_env='CUSTOM_KEY'")).unwrap();
        explicit.validate().unwrap();
    }
    #[test]
    fn config_rejects_inline_credentials_and_unknown_fields() {
        assert!(toml::from_str::<Config>("default_connection='x'\n[connections.x]\nprovider='openai_responses'\nmodel='test'\napi_key='secret-value'").is_err());
        let config: Config = toml::from_str(include_str!("../../../config.example.toml")).unwrap();
        config.validate().unwrap();
    }
    #[test]
    fn reasoning_effort_is_explicit_and_only_for_responses_connections() {
        for effort in ["none", "minimal", "low", "medium", "high", "xhigh", "max"] {
            let connection: Connection = toml::from_str(&format!(
                "provider='openai_responses'\nmodel='example'\nreasoning_effort='{effort}'"
            ))
            .unwrap();
            connection.validate().unwrap();
        }
        for (provider, effort) in [
            ("openai_responses", "fake"),
            ("mock", "high"),
            ("anthropic", "low"),
            ("chat_completions", "medium"),
        ] {
            let connection: Connection = toml::from_str(&format!(
                "provider='{provider}'\nmodel='example'\nreasoning_effort='{effort}'"
            ))
            .unwrap();
            assert!(connection
                .validate()
                .unwrap_err()
                .contains("reasoning_effort"));
        }
    }
    #[test]
    fn capability_overrides_only_reduce_provider_support() {
        let mut config = Config::default();
        config.connections.get_mut("mock").unwrap().capabilities = Some(ProviderCapabilities {
            tools: false,
            parallel_tool_calls: true,
            ..Default::default()
        });
        let (_, provider) = config.build_provider("mock").unwrap();
        assert!(!provider.capabilities().tools);
        assert!(!provider.capabilities().parallel_tool_calls);
    }
}
