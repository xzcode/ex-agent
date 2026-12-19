use agent_core::CancellationToken;
use agent_sdk::{Engine, EngineOptions};
use agent_service::{BrowserOptions, BrowserState};
use serde::Deserialize;
use std::{
    io::{Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ServiceConfig {
    listen: SocketAddr,
    bearer_token_env: String,
    engine: EngineOptions,
    #[serde(default)]
    browser: Option<BrowserOptions>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct DesktopConfig {
    engine: EngineOptions,
}

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("Service error: {error}");
        std::process::exit(1);
    }
}
fn source(path: &Path) -> Result<String, String> {
    let metadata = std::fs::metadata(path).map_err(|_| "cannot read service config")?;
    if metadata.len() > 1_048_576 {
        return Err("service config exceeds limit".into());
    }
    std::fs::read_to_string(path).map_err(|_| "cannot read service config".into())
}
fn protect_paths(
    options: &EngineOptions,
    config: &Path,
    assets: Option<&Path>,
) -> Result<(), String> {
    for workspace in &options.allowed_workspaces {
        let path = std::fs::canonicalize(workspace).map_err(|_| "workspace unavailable")?;
        agent_sdk::require_service_config_path(
            config.to_str().ok_or("non-UTF8 config path")?,
            &path,
        )
        .map_err(|e| e.to_string())?;
        if let Some(assets) = assets {
            agent_sdk::require_service_config_path(
                assets.to_str().ok_or("non-UTF8 asset path")?,
                &path,
            )
            .map_err(|_| "browser assets must be outside every model-writable workspace")?;
        }
    }
    Ok(())
}
fn signal(shutdown: &CancellationToken) {
    let signal = shutdown.clone();
    tokio::spawn(async move {
        let _ = tokio::signal::ctrl_c().await;
        signal.cancel();
    });
}
async fn desktop(args: &[String]) -> Result<(), String> {
    if args.len() != 5 || args[0] != "--desktop" || args[1] != "--data-dir" || args[3] != "--assets"
    {
        return Err("desktop mode requires --desktop --data-dir PATH --assets PATH".into());
    }
    let data = PathBuf::from(&args[2]);
    let assets = PathBuf::from(&args[4]);
    if !data.is_absolute() || !assets.is_absolute() {
        return Err("desktop data and assets paths must be absolute".into());
    }
    let bootstrap = std::env::var("EX_AGENT_DESKTOP_BOOTSTRAP")
        .map_err(|_| "owned desktop bootstrap environment is required")?;
    std::env::remove_var("EX_AGENT_DESKTOP_BOOTSTRAP");
    agent_sdk::validate_token(&bootstrap).map_err(|e| e.to_string())?;
    if let Ok(metadata) = std::fs::symlink_metadata(&data) {
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err("desktop data must be an owned directory, not a link".into());
        }
    }
    std::fs::create_dir_all(&data).map_err(|_| "cannot create desktop data directory")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700))
            .map_err(|_| "cannot secure desktop data directory")?;
    }
    let config_path = data.join("desktop.toml");
    let mut config = if config_path.exists() {
        if std::fs::symlink_metadata(&config_path)
            .map_err(|_| "cannot inspect desktop config")?
            .file_type()
            .is_symlink()
        {
            return Err("desktop config cannot be a symbolic link".into());
        }
        toml::from_str::<DesktopConfig>(&source(&config_path)?)
            .map_err(|_| "invalid desktop config")?
    } else {
        DesktopConfig::default()
    };
    // This owned launcher never opens a caller-selected state directory from configuration.
    config.engine.state_dir = data.join("state");
    protect_paths(&config.engine, &config_path, Some(&assets))?;
    let engine = Engine::open(config.engine).map_err(|e| e.to_string())?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|_| "cannot bind desktop listener")?;
    let port = listener
        .local_addr()
        .map_err(|_| "cannot inspect desktop listener")?
        .port();
    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let browser = BrowserState::new(
        BrowserOptions {
            origin: format!("http://127.0.0.1:{port}"),
            assets,
        },
        token.clone(),
        Some(bootstrap),
    )
    .map_err(|e| e.to_string())?;
    let shutdown = CancellationToken::new();
    signal(&shutdown);
    let owner = shutdown.clone();
    // An OS thread avoids a blocking Tokio task preventing shutdown after Ctrl-C.
    // EOF is a request to stop, not proof of confirmed Engine cleanup.
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        let mut bytes = [0u8; 256];
        loop {
            match input.read(&mut bytes) {
                Ok(0) | Err(_) => {
                    owner.cancel();
                    break;
                }
                Ok(_) => {}
            }
        }
    });
    println!(
        "EX_AGENT_DESKTOP_READY={}",
        serde_json::json!({"port":port,"pid":std::process::id()})
    );
    std::io::stdout()
        .flush()
        .map_err(|_| "cannot send desktop readiness")?;
    agent_service::serve_with_browser(listener, engine, token, Some(browser), shutdown)
        .await
        .map_err(|e| e.to_string())
}
async fn run() -> Result<(), String> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args == ["--version"] {
        println!("EX Agent Service {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args == ["--help"] {
        println!("ex-agent-service --config /private/service.toml\nex-agent-service --desktop --data-dir /private/app-data --assets /installed/web\nAPI v1 uses loopback HTTP with bearer authentication. Optional same-origin Web hosting uses an HttpOnly session. Configure workspace/profile/connection allowlists in the host file.");
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "--desktop") {
        return desktop(&args).await;
    }
    if args.len() != 2 || args[0] != "--config" {
        return Err("use --config PATH (or --help)".into());
    }
    let config: ServiceConfig =
        toml::from_str(&source(Path::new(&args[1]))?).map_err(|_| "invalid service config")?;
    if !config.listen.ip().is_loopback() {
        return Err("service must listen on loopback".into());
    }
    protect_paths(
        &config.engine,
        Path::new(&args[1]),
        config.browser.as_ref().map(|b| b.assets.as_path()),
    )?;
    let token = std::env::var(&config.bearer_token_env)
        .map_err(|_| "service bearer environment variable is unavailable")?;
    let browser = config
        .browser
        .map(|options| BrowserState::new(options, token.clone(), None))
        .transpose()
        .map_err(|e| e.to_string())?;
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
    signal(&shutdown);
    agent_service::serve_with_browser(listener, engine, token, browser, shutdown)
        .await
        .map_err(|e| e.to_string())
}
