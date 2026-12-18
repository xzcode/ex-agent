use agent_core::CancellationToken;
use agent_worker::{LocalWorker, WorkerConfig, WorkerServer};
use std::path::PathBuf;

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("ex-agent-worker: {error}");
        std::process::exit(1);
    }
}
async fn run() -> Result<(), String> {
    let mut config_path = None;
    let mut listen = "127.0.0.1:7812".to_owned();
    let mut token_env = "EX_AGENT_WORKER_TOKEN".to_owned();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => {
                config_path = Some(PathBuf::from(
                    args.next().ok_or("--config requires a private JSON file")?,
                ))
            }
            "--listen" => listen = args.next().ok_or("--listen requires loopback IP:port")?,
            "--token-env" => {
                token_env = args
                    .next()
                    .ok_or("--token-env requires a credential variable name")?
            }
            "--help" | "-h" => {
                println!("ex-agent-worker --config /private/worker.json [--listen 127.0.0.1:7812] [--token-env EX_AGENT_WORKER_TOKEN]\nPrivate JSON fields: worker_id, workspace, state_dir, allowed_tools, readonly_runtime_paths.\nThe listener is loopback only. Use HTTPS termination or an authenticated SSH tunnel between machines.");
                return Ok(());
            }
            _ => return Err("unknown argument; use --help".into()),
        }
    }
    let config_path = config_path
        .ok_or("--config is required")?
        .canonicalize()
        .map_err(|_| "cannot resolve worker config")?;
    let config_bytes = std::fs::read(&config_path).map_err(|_| "cannot read worker config")?;
    if config_bytes.len() > 65536 {
        return Err("worker config exceeds byte bound".into());
    }
    let config: WorkerConfig =
        serde_json::from_slice(&config_bytes).map_err(|_| "invalid worker JSON config")?;
    let workspace = config
        .workspace
        .canonicalize()
        .map_err(|_| "cannot resolve workspace")?;
    if config_path.starts_with(&workspace) {
        return Err("worker host config must remain outside the writable workspace".into());
    }
    let token =
        std::env::var(&token_env).map_err(|_| "worker credential environment is missing")?;
    let address = listen
        .parse::<std::net::SocketAddr>()
        .map_err(|_| "listen must be an explicit loopback IP:port")?;
    if !address.ip().is_loopback() {
        return Err("worker listener must be loopback".into());
    }
    let worker = LocalWorker::open(config, token).await?;
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|_| "worker listener cannot bind")?;
    println!(
        "{}",
        serde_json::json!({"protocol":"ex-agent-worker/v1","listening":listener.local_addr().map_err(|_|"listener unavailable")?.to_string(),"worker_id":worker.description().worker_id,"environment_id":worker.environment_id(),"process_isolation":worker.description().process_isolation})
    );
    let cancellation = CancellationToken::new();
    let stop = cancellation.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        stop.cancel();
    });
    WorkerServer::serve(listener, worker, cancellation).await
}
