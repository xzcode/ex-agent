use crate::{McpError, McpErrorKind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const PROTOCOL_VERSION: &str = "2025-11-25";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct McpServerConfig {
    pub server_id: String,
    pub transport: McpTransportConfig,
    #[serde(default)]
    pub limits: McpLimits,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum McpTransportConfig {
    Stdio {
        program: String,
        #[serde(default)]
        args: Vec<String>,
        /// Names only. Values are read locally and never serialized into an action.
        #[serde(default)]
        env_vars: Vec<String>,
    },
    Http {
        url: String,
        #[serde(default)]
        bearer_token_env: Option<String>,
        #[serde(default)]
        allow_insecure_loopback: bool,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct McpLimits {
    pub timeout_ms: u64,
    pub max_message_bytes: usize,
    pub max_response_bytes: usize,
    pub max_tools: usize,
    pub max_pages: usize,
    pub max_notifications: usize,
}
impl Default for McpLimits {
    fn default() -> Self {
        Self {
            timeout_ms: 30_000,
            max_message_bytes: 1_048_576,
            max_response_bytes: 8_388_608,
            max_tools: 256,
            max_pages: 32,
            max_notifications: 128,
        }
    }
}
impl McpServerConfig {
    pub fn validate(&self) -> Result<(), McpError> {
        if self.server_id.is_empty()
            || self.server_id.len() > 32
            || !self
                .server_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        {
            return Err(configuration(
                "MCP server ID must contain 1–32 ASCII letters, digits, underscores or hyphens",
            ));
        }
        let l = &self.limits;
        if l.timeout_ms == 0
            || l.timeout_ms > 3_600_000
            || l.max_message_bytes < 256
            || l.max_message_bytes > 64 * 1024 * 1024
            || l.max_response_bytes < l.max_message_bytes
            || l.max_response_bytes > 256 * 1024 * 1024
            || l.max_tools == 0
            || l.max_tools > 10_000
            || l.max_pages == 0
            || l.max_pages > 1_000
            || l.max_notifications == 0
            || l.max_notifications > 10_000
        {
            return Err(configuration(
                "MCP limits are zero, inconsistent or outside supported bounds",
            ));
        }
        match &self.transport {
            McpTransportConfig::Http {
                url,
                bearer_token_env,
                allow_insecure_loopback,
            } => {
                endpoint(url, *allow_insecure_loopback)?;
                if let Some(name) = bearer_token_env {
                    check_env_name(name)?;
                }
            }
            McpTransportConfig::Stdio {
                program,
                args,
                env_vars,
            } => {
                if !std::path::Path::new(program).is_absolute()
                    || program.contains('\0')
                    || args.iter().any(|a| a.contains('\0'))
                {
                    return Err(configuration(
                        "MCP stdio requires an absolute program path and NUL-free arguments",
                    ));
                }
                let mut seen = std::collections::BTreeSet::new();
                for name in env_vars {
                    check_env_name(name)?;
                    if !seen.insert(name) {
                        return Err(configuration("MCP environment names must be unique"));
                    }
                    let upper = name.to_ascii_uppercase();
                    if matches!(
                        upper.as_str(),
                        "PATH"
                            | "HOME"
                            | "SHELL"
                            | "ENV"
                            | "BASH_ENV"
                            | "PYTHONPATH"
                            | "PYTHONHOME"
                            | "NODE_OPTIONS"
                            | "PERL5OPT"
                            | "PERL5LIB"
                            | "RUBYOPT"
                            | "RUBYLIB"
                            | "GIT_CONFIG"
                            | "GIT_CONFIG_SYSTEM"
                            | "GIT_CONFIG_GLOBAL"
                            | "GIT_CONFIG_COUNT"
                    ) || upper.starts_with("LD_")
                        || upper.starts_with("DYLD_")
                        || upper.starts_with("GIT_CONFIG_KEY_")
                        || upper.starts_with("GIT_CONFIG_VALUE_")
                    {
                        return Err(configuration("MCP environment cannot override executable, loader or startup configuration"));
                    }
                }
            }
        }
        Ok(())
    }
    /// Includes all host configuration and limits, but never resolved secret values.
    pub fn digest(&self) -> String {
        let bytes = serde_json::to_vec(&(PROTOCOL_VERSION, self))
            .expect("MCP configuration is serializable");
        format!("{:x}", Sha256::digest(bytes))
    }
    /// Only this final digest leaves the adapter. Secret bytes and independent
    /// credential fingerprints are never placed in descriptors or logs.
    pub(crate) fn resolved_digest(&self, workspace: Option<&str>, secret_bytes: &[u8]) -> String {
        let public = serde_json::to_vec(&(PROTOCOL_VERSION, self, workspace))
            .expect("MCP configuration binding is serializable");
        let mut digest = Sha256::new();
        digest.update(b"ex-agent:mcp-resolved-adapter:v1\0");
        digest.update((public.len() as u64).to_be_bytes());
        digest.update(public);
        digest.update((secret_bytes.len() as u64).to_be_bytes());
        digest.update(secret_bytes);
        format!("{:x}", digest.finalize())
    }
    pub(crate) fn environment(&self) -> Result<BTreeMap<String, String>, McpError> {
        let McpTransportConfig::Stdio { env_vars, .. } = &self.transport else {
            return Ok(BTreeMap::new());
        };
        env_vars
            .iter()
            .map(|name| {
                let value = std::env::var(name).map_err(|_| {
                    configuration("configured MCP environment variable is absent or not UTF-8")
                })?;
                if value.contains('\0') {
                    return Err(configuration("configured MCP environment value is invalid"));
                }
                Ok((name.clone(), value))
            })
            .collect()
    }
}
pub(crate) fn endpoint(value: &str, allow_insecure_loopback: bool) -> Result<url::Url, McpError> {
    if value.trim() != value || value.contains('\\') || value.chars().any(char::is_control) {
        return Err(configuration("invalid MCP HTTP endpoint"));
    }
    let url = url::Url::parse(value).map_err(|_| configuration("invalid MCP HTTP endpoint"))?;
    if url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(configuration(
            "MCP endpoint must not contain credentials, query or fragment",
        ));
    }
    let loopback = match url.host() {
        Some(url::Host::Ipv4(a)) => a.is_loopback(),
        Some(url::Host::Ipv6(a)) => a.is_loopback(),
        Some(url::Host::Domain("localhost")) => true,
        _ => false,
    };
    if url.scheme() != "https" && !(url.scheme() == "http" && allow_insecure_loopback && loopback) {
        return Err(configuration(
            "MCP requires HTTPS, or explicitly enabled loopback HTTP",
        ));
    }
    Ok(url)
}
fn check_env_name(name: &str) -> Result<(), McpError> {
    let mut bytes = name.bytes();
    if !bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        || !bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(configuration(
            "invalid MCP credential/environment variable name",
        ));
    }
    Ok(())
}
fn configuration(message: &str) -> McpError {
    McpError::new(McpErrorKind::Configuration, message, false)
}
