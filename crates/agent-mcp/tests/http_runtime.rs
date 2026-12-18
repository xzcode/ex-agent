mod support;
use agent_core::{
    CancellationToken, ModelEventSink, ModelFuture, ModelProvider, PermissionPolicy, Runtime,
    RuntimeConfig, ToolExecutor,
};
use agent_mcp::{McpClient, McpErrorKind, McpTransportConfig, PROTOCOL_VERSION};
use agent_protocol::*;
use agent_tools::ToolRegistry;
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};
use support::*;

#[tokio::test]
async fn initialize_pagination_exact_approval_and_structured_result_share_registry() {
    let server = Server::start(|request| {
        if request.body["method"] == "tools/list" {
            let result = if request.body["params"]["cursor"] == "second" {
                json!({"tools":[definition("alpha")]})
            } else {
                json!({"tools":[definition("sum.values")],"nextCursor":"second"})
            };
            Reply::json(json!({"jsonrpc":"2.0","id":request.body["id"],"result":result}))
        } else {
            standard(request)
        }
    })
    .await;
    let (client, registry, registration) = connected(&server).await;
    assert_eq!(registration.names().len(), 2);
    assert!(registration
        .descriptors()
        .iter()
        .all(|d| d.effect == ToolEffect::SideEffect && !d.parallel_safe));
    assert!(registration.names().windows(2).all(|w| w[0] < w[1]));
    assert_eq!(
        client.server_info().unwrap().protocol_version,
        PROTOCOL_VERSION
    );
    let policy = policy(&client, &registration);
    let (action, unapproved) = prepared(&client, &registry, &registration, &policy, false);
    assert_eq!(
        unapproved.authorization.status,
        AuthorizationStatus::ApprovalRequired
    );
    let denied = ToolExecutor::execute(
        registry.as_ref(),
        &action,
        &unapproved,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(denied.status, ToolOutcomeStatus::Denied);
    assert_eq!(server.calls(), 0);
    let (action, approved) = prepared(&client, &registry, &registration, &policy, true);
    let outcome = ToolExecutor::execute(
        registry.as_ref(),
        &action,
        &approved,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(outcome.status, ToolOutcomeStatus::Succeeded);
    assert_eq!(outcome.result.output["structuredContent"]["value"], 7);
    assert_eq!(outcome.result.output["content"][0]["text"], "结果 ✓");
    assert_eq!(server.calls(), 1);
    let mut forged = action.clone();
    if let AccessRequest::Mcp {
        configuration_digest,
        ..
    } = &mut forged.requirements[0]
    {
        *configuration_digest = "0".repeat(64);
    }
    assert_eq!(
        policy.authorize(&forged, &approved.execution).status,
        AuthorizationStatus::Denied
    );
    forged = action.clone();
    forged.descriptor.effect = ToolEffect::ReadOnly;
    assert_eq!(
        policy.authorize(&forged, &approved.execution).status,
        AuthorizationStatus::Denied
    );
    client.close().await.unwrap();
    let requests = server.requests();
    assert_eq!(requests[0].body["params"]["capabilities"], json!({}));
    assert_eq!(requests[1].body["method"], "notifications/initialized");
    for request in &requests {
        assert_eq!(request.headers["mcp-protocol-version"], PROTOCOL_VERSION);
        if request.body["method"] != "initialize" {
            assert_eq!(request.headers["mcp-session-id"], "fixture-session");
        }
    }
    assert!(requests
        .iter()
        .all(|r| !r.headers.contains_key("authorization")));
}

#[tokio::test]
async fn fragmented_sse_accepts_priming_and_handles_ping_without_client_capabilities() {
    let server=Server::start(|request|{
        if request.body["method"]=="tools/call" {
            let result=String::from_utf8(standard(request).body).unwrap();
            Reply::sse(format!("id: prime\ndata:\n\n: keepalive\n\ndata: {{\"jsonrpc\":\"2.0\",\"id\":\"server-ping\",\"method\":\"ping\"}}\n\ndata: {{\"jsonrpc\":\"2.0\",\"id\":\"server-read\",\"method\":\"roots/list\"}}\n\nevent: message\ndata: {result}\n\n"))
        }else{standard(request)}
    }).await;
    let (client, registry, registration) = connected(&server).await;
    let policy = policy(&client, &registration);
    let (action, context) = prepared(&client, &registry, &registration, &policy, true);
    let outcome = ToolExecutor::execute(
        registry.as_ref(),
        &action,
        &context,
        &CancellationToken::new(),
    )
    .await;
    assert_eq!(outcome.status, ToolOutcomeStatus::Succeeded);
    assert_eq!(outcome.result.output["content"][0]["text"], "结果 ✓");
    let requests = server.requests();
    assert!(requests
        .iter()
        .any(|r| r.body["id"] == "server-ping" && r.body["result"] == json!({})));
    assert!(requests
        .iter()
        .any(|r| r.body["id"] == "server-read" && r.body["error"]["code"] == -32601));
    client.close().await.unwrap();
}

#[tokio::test]
async fn tool_error_preserves_content_and_invalid_success_output_becomes_unknown() {
    for invalid in [false, true] {
        let server=Server::start(move |request|if request.body["method"]=="tools/call" {Reply::json(json!({"jsonrpc":"2.0","id":request.body["id"],"result":{"content":[{"type":"text","text":"review this failure"}],"structuredContent":{"reason":"bad input"},"isError":!invalid}}))}else{standard(request)}).await;
        let (client, registry, registration) = connected(&server).await;
        let policy = policy(&client, &registration);
        let (action, context) = prepared(&client, &registry, &registration, &policy, true);
        let result = ToolExecutor::execute(
            registry.as_ref(),
            &action,
            &context,
            &CancellationToken::new(),
        )
        .await;
        if invalid {
            assert_eq!(result.status, ToolOutcomeStatus::Unknown);
        } else {
            assert_eq!(result.status, ToolOutcomeStatus::Failed);
            assert_eq!(
                result.result.output["structuredContent"]["reason"],
                "bad input"
            );
            assert_eq!(
                result.result.output["content"][0]["text"],
                "review this failure"
            );
        }
        assert_eq!(server.calls(), 1);
        client.close().await.unwrap();
    }
}

#[tokio::test]
async fn timeout_disconnect_and_expired_session_never_replay_a_tool() {
    for mode in 0..3 {
        let server = Server::start(move |request| {
            if request.body["method"] == "tools/call" {
                let mut reply = standard(request);
                match mode {
                    0 => reply.delay = Duration::from_millis(500),
                    1 => reply.disconnect = true,
                    _ => reply = Reply::empty(404),
                }
                reply
            } else {
                standard(request)
            }
        })
        .await;
        let mut config = server.config();
        config.limits.timeout_ms = 100;
        let cancel = CancellationToken::new();
        let client = McpClient::connect_http(config, &cancel).await.unwrap();
        let registry = ToolRegistry::new();
        let registration = client.register_tools(&registry, &cancel).await.unwrap();
        let policy = policy(&client, &registration);
        let (action, context) = prepared(&client, &registry, &registration, &policy, true);
        let outcome = ToolExecutor::execute(&registry, &action, &context, &cancel).await;
        assert_eq!(outcome.status, ToolOutcomeStatus::Unknown, "mode {mode}");
        assert!(!client.is_connected());
        assert_eq!(server.calls(), 1);
        let repeated = ToolExecutor::execute(&registry, &action, &context, &cancel).await;
        assert_eq!(repeated.status, ToolOutcomeStatus::Denied);
        assert_eq!(server.calls(), 1);
    }
}

#[tokio::test]
async fn dropping_outer_execution_future_revokes_client_and_sends_best_effort_cancel() {
    let server = Server::start(|request| {
        let mut reply = standard(request);
        if request.body["method"] == "tools/call" {
            reply.delay = Duration::from_secs(1);
        }
        reply
    })
    .await;
    let (client, registry, registration) = connected(&server).await;
    let policy = policy(&client, &registration);
    let (action, context) = prepared(&client, &registry, &registration, &policy, true);
    let registry_task = registry.clone();
    let task = tokio::spawn(async move {
        ToolExecutor::execute(
            registry_task.as_ref(),
            &action,
            &context,
            &CancellationToken::new(),
        )
        .await
    });
    tokio::time::timeout(Duration::from_secs(1), async {
        while server.calls() == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    task.abort();
    let _ = task.await;
    assert!(!client.is_connected());
    tokio::time::timeout(Duration::from_secs(1), async {
        while !server
            .requests()
            .iter()
            .any(|r| r.body["method"] == "notifications/cancelled")
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(server.calls(), 1);
}

#[tokio::test]
async fn protocol_guards_reject_versions_cycles_ids_duplicate_json_and_remote_schema_refs() {
    for mode in 0..5 {
        let server=Server::start(move|request|{
            if mode==0 && request.body["method"]=="initialize" {let mut reply=standard(request);let mut body:Value=serde_json::from_slice(&reply.body).unwrap();body["result"]["protocolVersion"]="2026-07-28".into();reply.body=serde_json::to_vec(&body).unwrap();return reply;}
            if request.body["method"]=="tools/list" {match mode{
                1=>return Reply::json(json!({"jsonrpc":"2.0","id":request.body["id"],"result":{"tools":[],"nextCursor":"same"}})),
                2=>return Reply::json(json!({"jsonrpc":"2.0","id":"wrong","result":{"tools":[]}})),
                3=>{let mut reply=Reply::json(json!({}));reply.body=format!("{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{{\"tools\":[]}},\"result\":{{\"tools\":[]}}}}",request.body["id"]).into_bytes();return reply;},
                4=>{let mut tool=definition("sum.values");tool["inputSchema"]["$ref"]="https://untrusted.invalid/schema".into();return Reply::json(json!({"jsonrpc":"2.0","id":request.body["id"],"result":{"tools":[tool]}}));},_=>{},
            }}standard(request)
        }).await;
        let cancel = CancellationToken::new();
        let client = McpClient::connect_http(server.config(), &cancel).await;
        if mode == 0 {
            assert_eq!(client.err().unwrap().kind, McpErrorKind::Unsupported);
            assert!(server
                .requests()
                .iter()
                .any(|request| request.method == "DELETE"));
        } else {
            let registry = ToolRegistry::new();
            assert!(client
                .unwrap()
                .register_tools(&registry, &cancel)
                .await
                .is_err());
            assert!(registry.catalog().is_empty());
        }
        assert_eq!(server.calls(), 0);
    }
}

#[tokio::test]
async fn list_changed_revokes_imported_descriptors_and_output_schema_changes_bind_snapshots() {
    let changed = Arc::new(AtomicUsize::new(0));
    let handler_changed = changed.clone();
    let server=Server::start(move|request|{
        if request.body["method"]=="tools/call" {let result=String::from_utf8(standard(request).body).unwrap();return Reply::sse(format!("data: {{\"jsonrpc\":\"2.0\",\"method\":\"notifications/tools/list_changed\"}}\n\ndata: {result}\n\n"));}
        if request.body["method"]=="tools/list" && handler_changed.load(Ordering::SeqCst)>0{let mut tool=definition("sum.values");tool["outputSchema"]["properties"]["value"]["minimum"]=0.into();return Reply::json(json!({"jsonrpc":"2.0","id":request.body["id"],"result":{"tools":[tool]}}));}standard(request)
    }).await;
    let (client, registry, registration) = connected(&server).await;
    let policy = policy(&client, &registration);
    let (action, context) = prepared(&client, &registry, &registration, &policy, true);
    let snapshot = registry.snapshot(None).unwrap();
    assert_eq!(
        ToolExecutor::execute(
            registry.as_ref(),
            &action,
            &context,
            &CancellationToken::new()
        )
        .await
        .status,
        ToolOutcomeStatus::Succeeded
    );
    assert_eq!(
        policy.authorize(&action, &context.execution).status,
        AuthorizationStatus::Denied
    );
    assert!(registry.prepare(&action.call, &snapshot).is_err());
    changed.store(1, Ordering::SeqCst);
    let (_, new_registry, new_registration) = connected(&server).await;
    assert_eq!(registration.names(), new_registration.names());
    assert_ne!(registration.descriptors(), new_registration.descriptors());
    assert!(new_registry.prepare(&action.call, &snapshot).is_err());
    assert_eq!(server.calls(), 1);
}

#[tokio::test]
async fn credential_is_explicit_origin_bound_and_redirects_are_never_followed() {
    let sink = Server::start(standard).await;
    let redirect = sink.url.clone();
    let server = Server::start(move |_| {
        let mut reply = Reply::empty(307);
        reply.headers.push(("Location".into(), redirect.clone()));
        reply
    })
    .await;
    let name = format!("EX_AGENT_MCP_TEST_{}", uuid::Uuid::new_v4().simple());
    std::env::set_var(&name, "fixture-token-not-a-real-secret");
    let mut config = server.config();
    if let McpTransportConfig::Http {
        bearer_token_env, ..
    } = &mut config.transport
    {
        *bearer_token_env = Some(name.clone());
    }
    let result = McpClient::connect_http(config, &CancellationToken::new()).await;
    std::env::remove_var(&name);
    assert!(result.is_err());
    assert!(sink.requests().is_empty());
    assert_eq!(server.requests().len(), 1);
    assert_eq!(
        server.requests()[0].headers["authorization"],
        "Bearer fixture-token-not-a-real-secret"
    );
    assert!(!format!("{:?}", result.err().unwrap()).contains("fixture-token"));
}

struct FixtureModel {
    alias: String,
    requests: AtomicUsize,
}

#[tokio::test]
async fn credential_rotation_invalidates_old_pending_snapshot_without_persisting_secrets() {
    let server = Server::start(standard).await;
    let name = format!("EX_AGENT_MCP_ROTATE_{}", uuid::Uuid::new_v4().simple());
    let mut config = server.config();
    if let McpTransportConfig::Http {
        bearer_token_env, ..
    } = &mut config.transport
    {
        *bearer_token_env = Some(name.clone());
    }
    let cancel = CancellationToken::new();
    std::env::set_var(&name, "fixture-credential-account-one");
    let old = McpClient::connect_http(config.clone(), &cancel)
        .await
        .unwrap();
    let old_registry = ToolRegistry::new();
    let old_import = old.register_tools(&old_registry, &cancel).await.unwrap();
    let old_policy = policy(&old, &old_import);
    let (action, context) = prepared(&old, &old_registry, &old_import, &old_policy, true);
    let snapshot = old_registry.snapshot(None).unwrap();
    std::env::set_var(&name, "fixture-credential-account-two");
    let new = McpClient::connect_http(config, &cancel).await.unwrap();
    std::env::remove_var(&name);
    let new_registry = ToolRegistry::new();
    let new_import = new.register_tools(&new_registry, &cancel).await.unwrap();
    assert_ne!(old.configuration_digest(), new.configuration_digest());
    assert_eq!(old_import.names(), new_import.names());
    assert!(new_registry.prepare(&action.call, &snapshot).is_err());
    assert!(new_import
        .boundary()
        .check(&action, &context.execution)
        .is_err());
    let saved = serde_json::to_string(&action).unwrap();
    assert!(!saved.contains("fixture-credential-account"));
    assert_eq!(server.calls(), 0);
    old.close().await.unwrap();
    new.close().await.unwrap();
}
impl ModelProvider for FixtureModel {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::default()
    }
    fn generate<'a>(
        &'a self,
        request: &'a ModelRequest,
        _: &'a CancellationToken,
        _: &'a mut ModelEventSink<'_>,
    ) -> ModelFuture<'a> {
        Box::pin(async move {
            self.requests.fetch_add(1, Ordering::SeqCst);
            let output = request.history.iter().find_map(|item| {
                if let ConversationItem::ToolResult { result } = item {
                    Some(result)
                } else {
                    None
                }
            });
            if let Some(result) = output {
                assert_eq!(result.output["structuredContent"]["value"], 7);
                Ok(ModelTurn {
                    text: "MCP result received".into(),
                    calls: vec![],
                    stop_reason: StopReason::FinalAnswer,
                    usage: Usage::default(),
                    replay: None,
                })
            } else {
                assert!(request
                    .tools
                    .iter()
                    .any(|definition| definition.name == self.alias));
                Ok(ModelTurn {
                    text: String::new(),
                    calls: vec![ToolCall {
                        id: "runtime-call".into(),
                        name: self.alias.clone(),
                        arguments: r#"{"n":7}"#.into(),
                    }],
                    stop_reason: StopReason::ToolCalls,
                    usage: Usage::default(),
                    replay: None,
                })
            }
        })
    }
}
#[tokio::test]
async fn runtime_pauses_for_exact_action_then_returns_real_mcp_result_to_model() {
    let server = Server::start(standard).await;
    let (client, registry, registration) = connected(&server).await;
    let model = Arc::new(FixtureModel {
        alias: registration.alias_for("sum.values").unwrap().into(),
        requests: AtomicUsize::new(0),
    });
    let policy = Arc::new(policy(&client, &registration));
    let mut runtime = Runtime::new(
        ModelRef {
            provider: ProviderKind::Mock,
            connection: "fixture-model".into(),
            model: "scripted".into(),
        },
        "runtime-mcp".into(),
        None,
        model.clone(),
        registry,
        RuntimeConfig::default(),
    )
    .unwrap()
    .with_policy(policy.clone(), "mcp-test".into(), None)
    .unwrap();
    let cancel = CancellationToken::new();
    let mut events = Vec::new();
    let paused = runtime
        .run("call the configured MCP tool", &cancel, &mut |event| {
            events.push(event)
        })
        .await;
    assert_eq!(paused.status, agent_core::RunStatus::Stopped);
    assert_eq!(paused.reason, "approval_required");
    assert_eq!(server.calls(), 0);
    let pending = runtime.pending_approval().unwrap().unwrap();
    policy
        .approval_store()
        .grant(&pending.prepared, &pending.execution, now_ms() + 30_000)
        .unwrap();
    let completed = runtime
        .resume(&cancel, &mut |event| events.push(event))
        .await;
    assert_eq!(completed.status, agent_core::RunStatus::Completed);
    assert_eq!(
        completed.final_answer.as_deref(),
        Some("MCP result received")
    );
    assert_eq!(server.calls(), 1);
    assert_eq!(model.requests.load(Ordering::SeqCst), 2);
    let events = serde_json::to_string(&events).unwrap();
    assert!(events.contains("authorization_checked"));
    assert!(events.contains("tool_finished"));
    client.close().await.unwrap();
}

struct WorkspaceFixture(std::path::PathBuf, std::path::PathBuf);
impl WorkspaceFixture {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("ex-agent-mcp-fixture-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("server.py"), include_str!("fixtures/server.py")).unwrap();
        let canary = root.with_extension("outside");
        std::fs::write(&canary, "host-only-fixture-canary").unwrap();
        Self(root, canary)
    }
}
impl Drop for WorkspaceFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        let _ = std::fs::remove_file(&self.1);
    }
}
async fn stdio_client(root: &WorkspaceFixture, mode: &str, ambient: &str) -> Arc<McpClient> {
    use agent_executor_local::{LocalExecutor, Workspace};
    let executor = LocalExecutor::new(Workspace::open(&root.0).unwrap(), vec![]).unwrap();
    let config = agent_mcp::McpServerConfig {
        server_id: "sandboxed_fixture".into(),
        transport: McpTransportConfig::Stdio {
            program: "/usr/bin/python3".into(),
            args: vec![
                "-u".into(),
                "/workspace/server.py".into(),
                mode.into(),
                ambient.into(),
                root.1.to_str().unwrap().into(),
            ],
            env_vars: vec![],
        },
        limits: agent_mcp::McpLimits {
            timeout_ms: 2_000,
            max_message_bytes: 4096,
            max_response_bytes: 8192,
            ..Default::default()
        },
    };
    // This gate is deliberately not skipped on unsupported hosts: the fixture
    // must actually run under isolation, or CI reports the missing prerequisite.
    McpClient::connect_stdio(config, executor, &CancellationToken::new())
        .await
        .unwrap()
}

#[tokio::test]
async fn real_sandboxed_stdio_process_uses_same_permissioned_registry_and_confined_environment() {
    let root = WorkspaceFixture::new();
    let ambient = format!("EX_AGENT_MCP_AMBIENT_{}", uuid::Uuid::new_v4().simple());
    std::env::set_var(&ambient, "host-only-fixture-value");
    let client = stdio_client(&root, "normal", &ambient).await;
    std::env::remove_var(&ambient);
    let registry = ToolRegistry::new();
    let registration = client
        .register_tools(&registry, &CancellationToken::new())
        .await
        .unwrap();
    let policy = policy(&client, &registration);
    let (action, unapproved) = prepared(&client, &registry, &registration, &policy, false);
    assert_eq!(
        ToolExecutor::execute(&registry, &action, &unapproved, &CancellationToken::new())
            .await
            .status,
        ToolOutcomeStatus::Denied
    );
    assert!(!root.0.join("effects.txt").exists());
    let (action, context) = prepared(&client, &registry, &registration, &policy, true);
    let result =
        ToolExecutor::execute(&registry, &action, &context, &CancellationToken::new()).await;
    assert_eq!(result.status, ToolOutcomeStatus::Succeeded);
    assert_eq!(result.result.output["content"][0]["text"], "分片 ✓\n下一行");
    let checks: Value =
        serde_json::from_str(result.result.output["content"][1]["text"].as_str().unwrap()).unwrap();
    assert_eq!(
        checks,
        json!({"outside_absent":true,"ambient_absent":true,"network_denied":true})
    );
    let mut other = context.execution.clone();
    other.workspace = Some("/tmp".into());
    assert_eq!(
        policy.authorize(&action, &other).status,
        AuthorizationStatus::Denied
    );
    assert_eq!(
        std::fs::read_to_string(root.0.join("effects.txt")).unwrap(),
        "called\n"
    );
    client.close().await.unwrap();
    assert!(!client.is_connected());
}

#[tokio::test]
async fn stdio_partial_oversized_and_timeout_outcomes_are_unknown_without_reexecution() {
    for mode in ["oversized", "timeout"] {
        let root = WorkspaceFixture::new();
        let client = stdio_client(&root, mode, "UNUSED_FIXTURE_AMBIENT").await;
        let registry = ToolRegistry::new();
        let registration = client
            .register_tools(&registry, &CancellationToken::new())
            .await
            .unwrap();
        let policy = policy(&client, &registration);
        let (action, context) = prepared(&client, &registry, &registration, &policy, true);
        let result =
            ToolExecutor::execute(&registry, &action, &context, &CancellationToken::new()).await;
        assert_eq!(result.status, ToolOutcomeStatus::Unknown, "{mode}");
        assert!(!client.is_connected());
        let second =
            ToolExecutor::execute(&registry, &action, &context, &CancellationToken::new()).await;
        assert_eq!(second.status, ToolOutcomeStatus::Denied);
        assert_eq!(
            std::fs::read_to_string(root.0.join("effects.txt")).unwrap(),
            "called\n"
        );
        client.close().await.unwrap();
    }
}

#[tokio::test]
async fn failed_stdio_initialization_closes_child_before_returning_error() {
    use agent_executor_local::{LocalExecutor, Workspace};
    let root = WorkspaceFixture::new();
    let executor = LocalExecutor::new(Workspace::open(&root.0).unwrap(), vec![]).unwrap();
    let config = agent_mcp::McpServerConfig {
        server_id: "failed_init".into(),
        transport: McpTransportConfig::Stdio {
            program: "/usr/bin/python3".into(),
            args: vec![
                "-u".into(),
                "/workspace/server.py".into(),
                "badversion".into(),
                "UNUSED_FIXTURE_ENV".into(),
                root.1.to_str().unwrap().into(),
            ],
            env_vars: vec![],
        },
        limits: agent_mcp::McpLimits {
            timeout_ms: 2_000,
            ..Default::default()
        },
    };
    let error = McpClient::connect_stdio(config, executor, &CancellationToken::new())
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind, McpErrorKind::Unsupported);
    assert_eq!(
        std::fs::read_to_string(root.0.join("exited.txt")).unwrap(),
        "stdin closed\n"
    );
    assert!(!root.0.join("effects.txt").exists());
}
