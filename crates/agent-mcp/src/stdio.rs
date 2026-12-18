use crate::{
    config::{McpLimits, McpServerConfig, McpTransportConfig},
    http::{check_notification, remote, server_reply},
    wire::{self, Message},
    McpError, McpErrorKind,
};
use agent_core::CancellationToken;
use agent_executor_local::{LocalExecutor, ProcessSpec};
use serde_json::Value;
use std::{
    sync::{atomic::AtomicU64, Arc},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdin, ChildStdout},
    task::JoinHandle,
};

/// Owns only pipes and the lifecycle task; that task owns the enforcing sandbox
/// guard. Dropping a pending RPC stops the entire sandbox, including descendants.
pub(crate) struct StdioTransport {
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    stop: CancellationToken,
    driver: Option<JoinHandle<()>>,
    stderr: JoinHandle<()>,
}
impl StdioTransport {
    pub(crate) async fn spawn(
        config: &McpServerConfig,
        executor: Arc<LocalExecutor>,
        cancel: &CancellationToken,
    ) -> Result<(Self, String, String), McpError> {
        let McpTransportConfig::Stdio { program, args, .. } = &config.transport else {
            return Err(McpError::new(
                McpErrorKind::Configuration,
                "MCP stdio configuration required",
                false,
            ));
        };
        if cancel.is_cancelled() {
            return Err(McpError::new(
                McpErrorKind::Cancelled,
                "MCP startup cancelled",
                false,
            ));
        }
        let workspace = executor
            .workspace()
            .root()
            .to_str()
            .ok_or_else(|| {
                McpError::new(
                    McpErrorKind::Configuration,
                    "MCP workspace must be UTF-8",
                    false,
                )
            })?
            .to_owned();
        let environment = config.environment()?;
        let configuration_digest = config.resolved_digest(
            Some(&workspace),
            &serde_json::to_vec(&environment)
                .expect("explicit process environment is serializable"),
        );
        let spec = ProcessSpec {
            program: program.clone(),
            args: args.clone(),
            cwd: ".".into(),
            env: environment,
            stdin: None,
            timeout_ms: config.limits.timeout_ms.min(5_000),
            max_output_bytes: config.limits.max_response_bytes.min(16 * 1024 * 1024),
            pty: false,
        };
        let mut sandbox = tokio::select! { biased;
            _ = cancel.cancelled() => return Err(McpError::new(McpErrorKind::Cancelled, "MCP startup cancelled", false)),
            child = executor.spawn_stdio(spec) => child.map_err(|_| McpError::new(McpErrorKind::Configuration, "MCP sandboxed server could not start; no unconfined fallback is permitted", false))?,
        };
        let input = sandbox
            .child
            .stdin
            .take()
            .ok_or_else(|| transport("MCP sandbox has no stdin pipe"))?;
        let output = sandbox
            .child
            .stdout
            .take()
            .ok_or_else(|| transport("MCP sandbox has no stdout pipe"))?;
        let mut error_output = sandbox
            .child
            .stderr
            .take()
            .ok_or_else(|| transport("MCP sandbox has no stderr pipe"))?;
        // stderr is not protocol data. Drain it without retaining or logging
        // server-controlled bytes or accidentally exposing environment secrets.
        let stderr = tokio::spawn(async move {
            let mut bytes = [0u8; 4096];
            loop {
                match error_output.read(&mut bytes).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        });
        let stop = CancellationToken::new();
        let driver_stop = stop.clone();
        let driver = tokio::spawn(async move {
            tokio::select! { biased;
                _ = driver_stop.cancelled() => {},
                _ = sandbox.child.wait() => {},
            }
            // SandboxChild's Drop kills the process group and cleans the root.
            drop(sandbox);
        });
        Ok((
            Self {
                input: Some(input),
                output: BufReader::new(output),
                stop,
                driver: Some(driver),
                stderr,
            },
            workspace,
            configuration_digest,
        ))
    }
    pub(crate) fn stop_token(&self) -> CancellationToken {
        self.stop.clone()
    }
    pub(crate) fn stop(&self) {
        self.stop.cancel();
    }
    pub(crate) async fn notify(&mut self, body: &Value) -> Result<(), McpError> {
        let mut bytes = serde_json::to_vec(body)
            .map_err(|_| wire::protocol("MCP message cannot be serialized"))?;
        bytes.push(b'\n');
        let input = self
            .input
            .as_mut()
            .ok_or_else(|| transport("MCP server stdin is closed"))?;
        input
            .write_all(&bytes)
            .await
            .map_err(|_| transport("MCP server stdin disconnected"))?;
        input
            .flush()
            .await
            .map_err(|_| transport("MCP server stdin could not flush"))
    }
    pub(crate) async fn request(
        &mut self,
        body: &Value,
        id: &str,
        limits: &McpLimits,
        epoch: &AtomicU64,
    ) -> Result<Value, McpError> {
        self.notify(body).await?;
        let mut bytes = 0usize;
        let mut notifications = 0usize;
        loop {
            let line = self.line(limits.max_message_bytes).await?;
            bytes = bytes
                .checked_add(line.len() + 1)
                .ok_or_else(|| wire::protocol("MCP response size overflow"))?;
            if bytes > limits.max_response_bytes {
                return Err(wire::protocol("MCP response exceeds its byte limit"));
            }
            match wire::message(&line, id)? {
                Message::Result(result) => return Ok(result),
                Message::Remote(code) => return Err(remote(code)),
                Message::Notification(method) => {
                    check_notification(&method, epoch);
                    notifications += 1;
                }
                Message::Request { id, method } => {
                    notifications += 1;
                    self.notify(&server_reply(id, &method)).await?;
                }
            }
            if notifications > limits.max_notifications {
                return Err(wire::protocol(
                    "MCP response contains too many server messages",
                ));
            }
        }
    }
    async fn line(&mut self, max: usize) -> Result<Vec<u8>, McpError> {
        // read_until / lines may allocate unboundedly before discovering a newline.
        let mut line = Vec::new();
        loop {
            let chunk = self
                .output
                .fill_buf()
                .await
                .map_err(|_| transport("MCP server stdout disconnected"))?;
            if chunk.is_empty() {
                return Err(transport(
                    "MCP server exited before a complete response; outcome is unknown",
                ));
            }
            let newline = chunk.iter().position(|byte| *byte == b'\n');
            let take = newline.map_or(chunk.len(), |position| position + 1);
            if take > max.saturating_add(1).saturating_sub(line.len()) {
                return Err(wire::protocol("MCP stdio message exceeds its byte limit"));
            }
            line.extend_from_slice(&chunk[..take]);
            self.output.consume(take);
            if newline.is_some() {
                line.pop();
                return Ok(line);
            }
        }
    }
    pub(crate) async fn close(&mut self) -> Result<(), McpError> {
        if let Some(mut input) = self.input.take() {
            let _ = input.shutdown().await;
        }
        if let Some(mut driver) = self.driver.take() {
            if tokio::time::timeout(Duration::from_millis(400), &mut driver)
                .await
                .is_err()
            {
                self.stop.cancel();
                driver.abort();
                let _ = driver.await;
            }
        }
        self.stderr.abort();
        Ok(())
    }
}
impl Drop for StdioTransport {
    fn drop(&mut self) {
        self.stop.cancel();
        if let Some(driver) = &self.driver {
            driver.abort();
        }
        self.stderr.abort();
    }
}
fn transport(message: &str) -> McpError {
    McpError::new(McpErrorKind::Transport, message, true)
}
