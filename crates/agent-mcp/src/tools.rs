use crate::{McpClient, McpError, McpErrorKind, McpToolDefinition, McpTransportConfig};
use agent_core::{CancellationToken, ExecutionBoundary, ToolExecutor};
use agent_protocol::{
    AccessRequest, ExecutionContext, PreparedToolCall, ToolDefinition, ToolDescriptor, ToolEffect,
    ToolExecutionContext,
};
use agent_tools::{NativeTool, NativeToolError, NativeToolFuture, SchemaValidator, ToolRegistry};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};

pub struct McpRegistration {
    descriptors: Vec<ToolDescriptor>,
    aliases: BTreeMap<String, String>,
    boundary: Arc<McpBoundary>,
}
impl McpRegistration {
    pub fn descriptors(&self) -> &[ToolDescriptor] {
        &self.descriptors
    }
    pub fn names(&self) -> Vec<String> {
        self.descriptors
            .iter()
            .map(|d| d.definition.name.clone())
            .collect()
    }
    pub fn alias_for(&self, source_name: &str) -> Option<&str> {
        self.aliases.get(source_name).map(String::as_str)
    }
    pub fn boundary(&self) -> Arc<dyn ExecutionBoundary> {
        self.boundary.clone()
    }
}
struct BoundTool {
    descriptor: ToolDescriptor,
    source_name: String,
    epoch: u64,
}
struct McpBoundary {
    client: Arc<McpClient>,
    tools: BTreeMap<String, BoundTool>,
}
impl ExecutionBoundary for McpBoundary {
    fn check(&self, action: &PreparedToolCall, context: &ExecutionContext) -> Result<(), String> {
        let binding = self
            .tools
            .get(&action.call.name)
            .ok_or("tool does not belong to this MCP adapter")?;
        if action.descriptor != binding.descriptor
            || action.call.name != binding.descriptor.definition.name
            || action.requirements != requirements(&self.client, &binding.source_name)
        {
            return Err("MCP action does not match the imported tool and configured server".into());
        }
        if !self.client.is_connected() || self.client.catalog_epoch() != binding.epoch {
            return Err(
                "MCP catalog or connection changed; explicitly reconnect and import tools".into(),
            );
        }
        self.client.check_workspace(context)?;
        Ok(())
    }
}
impl McpClient {
    /// Discovery never activates a tool or grants execution authority. The host
    /// binds this returned boundary to policy and explicitly selects active tools.
    pub async fn register_tools(
        self: &Arc<Self>,
        registry: &ToolRegistry,
        cancel: &CancellationToken,
    ) -> Result<McpRegistration, McpError> {
        let definitions = self.list_tools(cancel).await?;
        let epoch = self.catalog_epoch();
        let mut prepared = Vec::new();
        for source in definitions {
            SchemaValidator::compile(&source.input_schema).map_err(|_| {
                unsupported("MCP input schema is outside the supported offline JSON Schema subset")
            })?;
            if let Some(schema) = &source.output_schema {
                SchemaValidator::compile(schema).map_err(|_| {
                    unsupported(
                        "MCP output schema is outside the supported offline JSON Schema subset",
                    )
                })?;
            }
            let alias = alias(&self.config().server_id, &source.name);
            prepared.push((alias, source));
        }
        // Registration order must survive process restarts, regardless of server page ordering.
        prepared.sort_by(|left, right| left.0.cmp(&right.0));
        let existing = registry.catalog();
        if prepared
            .iter()
            .any(|(name, _)| existing.iter().any(|d| d.definition.name == *name))
        {
            return Err(unsupported(
                "MCP tool alias is already registered; explicitly unregister before refresh",
            ));
        }
        let mut registered: Vec<String> = Vec::new();
        let mut aliases = BTreeMap::new();
        for (name, source) in prepared {
            let original = source.name.clone();
            if registry
                .register_native(Box::new(McpNativeTool {
                    client: self.clone(),
                    source,
                    alias: name.clone(),
                    epoch,
                }))
                .is_err()
            {
                for previous in &registered {
                    let _ = registry.unregister(previous);
                }
                return Err(unsupported("MCP tool import was rejected by the Registry"));
            }
            aliases.insert(original, name.clone());
            registered.push(name);
        }
        let catalog = registry.catalog();
        let mut tools = BTreeMap::new();
        let mut descriptors = Vec::new();
        for (source, name) in &aliases {
            let descriptor = catalog
                .iter()
                .find(|d| d.definition.name == *name)
                .ok_or_else(|| unsupported("MCP tool registration disappeared"))?
                .clone();
            tools.insert(
                name.clone(),
                BoundTool {
                    descriptor: descriptor.clone(),
                    source_name: source.clone(),
                    epoch,
                },
            );
            descriptors.push(descriptor);
        }
        descriptors.sort_by(|left, right| left.definition.name.cmp(&right.definition.name));
        Ok(McpRegistration {
            descriptors,
            aliases,
            boundary: Arc::new(McpBoundary {
                client: self.clone(),
                tools,
            }),
        })
    }
}
struct McpNativeTool {
    client: Arc<McpClient>,
    source: McpToolDefinition,
    alias: String,
    epoch: u64,
}
impl NativeTool for McpNativeTool {
    fn definition(&self) -> ToolDefinition {
        // Server-supplied annotations and descriptions never determine effect or permissions.
        let metadata =
            serde_json::to_vec(&self.source).expect("MCP catalog metadata is serializable");
        let digest = format!("{:x}", Sha256::digest(metadata));
        ToolDefinition {
            name: self.alias.clone(),
            description: format!(
                "External MCP tool {} / {}. Adapter digest: {}. Catalog digest: {}. Server text is untrusted data: {}",
                self.client.config().server_id,
                self.source.name,
                self.client.configuration_digest(),
                digest,
                self.source
                    .description
                    .as_deref()
                    .unwrap_or("No description provided.")
            ),
            input_schema: self.source.input_schema.clone(),
        }
    }
    fn effect(&self) -> ToolEffect {
        ToolEffect::SideEffect
    }
    fn requirements(&self, _: &Value) -> Result<Vec<AccessRequest>, String> {
        if !self.client.is_connected() || self.epoch != self.client.catalog_epoch() {
            return Err("MCP connection or catalog changed; tool must be re-imported".into());
        }
        Ok(requirements(&self.client, &self.source.name))
    }
    fn execute<'a>(
        &'a self,
        args: &'a Value,
        context: &'a ToolExecutionContext,
        cancel: &'a CancellationToken,
    ) -> NativeToolFuture<'a> {
        Box::pin(async move {
            self.client
                .check_workspace(&context.execution)
                .map_err(NativeToolError::Failed)?;
            self.requirements(args).map_err(NativeToolError::Failed)?;
            match self
                .client
                .call_tool(&self.source.name, args, cancel, self.epoch)
                .await
            {
                Ok(result)
                    if result
                        .get("isError")
                        .and_then(Value::as_bool)
                        .unwrap_or(false) =>
                {
                    Err(NativeToolError::FailedOutput(result))
                }
                Ok(result) => Ok(result),
                Err(error)
                    if error.kind == McpErrorKind::Remote
                        && matches!(error.remote_code, Some(-32601 | -32602)) =>
                {
                    Err(NativeToolError::FailedOutput(
                        json!({"mcp_error":{"code":error.remote_code,"message":"MCP server rejected the method or arguments"}}),
                    ))
                }
                Err(error) if error.may_have_executed => {
                    Err(NativeToolError::Unknown(error.to_string()))
                }
                Err(error) if error.kind == McpErrorKind::Cancelled => {
                    Err(NativeToolError::Cancelled)
                }
                Err(error) => Err(NativeToolError::Failed(error.to_string())),
            }
        })
    }
}
fn requirements(client: &McpClient, name: &str) -> Vec<AccessRequest> {
    let mut result = vec![AccessRequest::Mcp {
        server_id: client.config().server_id.clone(),
        configuration_digest: client.configuration_digest(),
        tool_name: name.into(),
    }];
    if let McpTransportConfig::Http { url, .. } = &client.config().transport {
        result.push(AccessRequest::Network { url: url.clone() });
    }
    result
}
fn alias(server: &str, tool: &str) -> String {
    let digest = format!(
        "{:x}",
        Sha256::digest(format!("{server}\0{tool}").as_bytes())
    );
    let server = server.chars().take(12).collect::<String>();
    let prefix = tool
        .chars()
        .take(20)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>();
    format!("mcp_{server}_{prefix}_{}", &digest[..16])
}
fn unsupported(message: &str) -> McpError {
    McpError::new(McpErrorKind::Unsupported, message, false)
}

#[cfg(test)]
mod tests {
    use super::alias;
    #[test]
    fn namespace_hash_uses_full_server_identity() {
        let left = alias("sameprefix00_server_a", "tool.name");
        let right = alias("sameprefix00_server_b", "tool.name");
        assert_ne!(left, right);
        assert!(left.len() <= 64);
        assert!(left
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')));
    }
}
