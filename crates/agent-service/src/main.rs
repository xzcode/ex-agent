use agent_core::CancellationToken;
use agent_sdk::{Engine, EngineOptions};
use serde::Deserialize;
use std::net::SocketAddr;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ServiceConfig {
    listen: SocketAddr,
    bearer_token_env: String,
    engine: EngineOptions,
}
#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("Service error: {error}");
        std::process::exit(1);
    }
}
async fn run() -> Result<(), String> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args == ["--version"] {
        println!("EX Agent Service {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args == ["--help"] {
        println!("ex-agent-service --config /private/service.toml\nAPI v1; loopback HTTP with bearer authentication. Configure workspace/profile/connection allowlists in the host file.");
        return Ok(());
    }
    if args.len() != 2 || args[0] != "--config" {
        return Err("use --config PATH (or --help)".into());
    }
    let source = std::fs::read_to_string(&args[1]).map_err(|_| "cannot read service config")?;
    if source.len() > 1_048_576 {
        return Err("service config exceeds limit".into());
    }
    let config: ServiceConfig = toml::from_str(&source).map_err(|_| "invalid service config")?;
    if !config.listen.ip().is_loopback() {
        return Err("service must listen on loopback".into());
    }
    for workspace in &config.engine.allowed_workspaces {
        let path = std::fs::canonicalize(workspace).map_err(|_| "workspace unavailable")?;
        agent_sdk::require_service_config_path(&args[1], &path).map_err(|e| e.to_string())?;
    }
    let token = std::env::var(&config.bearer_token_env)
        .map_err(|_| "service bearer environment variable is unavailable")?;
    let engine = Engine::open(config.engine).map_err(|e| e.to_string())?;
    let listener = tokio::net::TcpListener::bind(config.listen)
        .await
        .map_err(|_| "cannot bind service address")?;
    println!(
        "EX Agent API v1 listening on {}",
        listener
            .local_addr()
            .map_err(|_| "cannot inspect address")?
    );
    let shutdown = CancellationToken::new();
    let signal = shutdown.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        signal.cancel();
    });
    agent_service::serve(listener, engine, token, shutdown)
        .await
        .map_err(|e| e.to_string())
}
