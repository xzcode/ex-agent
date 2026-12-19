use agent_core::{
    CancellationToken, RunReport, RunStatus, Runtime, RuntimeEvent, RuntimeEventKind, SessionStore,
    SwitchPolicy,
};
use agent_executor_local::{LocalExecutor, Workspace};
use agent_host::{application, config};
use agent_profiles::{ProfileConfig, ProfileKind, ProfilePlan, TaskContract};
use agent_protocol::{ConversationItem, ModelEvent, ModelRef, ProviderKind};
use agent_store_sqlite::SqliteStore;
use application::{read_contract, require_host_path, Application, SetupOptions, PROFILE_PLAN_KEY};
use config::Config;
use std::{
    io::{self, IsTerminal, Write},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
mod presentation;

const HELP: &str = "EX Agent M11–M30

Usage: ex-agent [--config PATH] [--connection NAME] [--prompt TEXT] [--events] [--no-tools]
                [--db PATH] [--session ID | --resume ID] [--workspace PATH]
                [--worker NAME] [--profile basic|coding|office] [--skill ID] [--reference PATH]
                [--skill-manifest PATH] [--runtime-root PATH] [--mcp SERVER]
                [--verify HOST_CONTRACT] [--approve-pending FINGERPRINT]
                [--list-sessions | --history | --events-after SEQUENCE | --profile-info]
                [--max-attempts N] [--max-retries N] [--max-tokens N] [--max-output-tokens N]
                [--demo] [--check-config | --check-environment] [--version]

Default is deterministic mock; --demo exercises the original pure-tool scenarios.
Coding and Office need --workspace. File changes and process/MCP calls pause for exact approval.
Keep --config, --db and --verify outside the writable workspace. SQLite uses a private directory.
--verify reads a trusted contract once before execution; exit 3 means a completed answer failed verification.
--session opens or creates a session; --resume resumes a saved pending run.
--approve-pending requires --resume and the exact fingerprint previously displayed by /pending.
Profile references are frozen for the session; use a new session to load changed references or Skills.
--mcp explicitly selects a configured server; its tools are candidates until /activate selects them.
--runtime-root adds a trusted readonly toolchain directory to the Linux sandbox.
--worker selects a host-configured remote Worker; do not combine it with a local workspace.
Remote role profiles use host instructions and tools, without loading local project references.
Read-only archive, configuration and profile inspection do not load provider credentials.

Commands: /status  /connections  /switch NAME reset|visible  /reset  /stats  /tools  /profile
          /resume  /abandon  /pending  /approve FINGERPRINT  /verify HOST_CONTRACT
          /history  /events AFTER [LIMIT]  /discover QUERY  /activate NAME...  /activate none  /exit
/history shows model-visible messages; /events shows durable audit, including failed runs.
Mock scenarios: /chain  /recover  /retry-after-tool  /loop  /duplicate  /quota  /truncated
";
#[derive(Default)]
struct Args {
    config: Option<String>,
    connection: Option<String>,
    prompt: Option<String>,
    events: bool,
    no_tools: bool,
    demo: bool,
    check_config: bool,
    db: Option<String>,
    session: Option<String>,
    resume: Option<String>,
    list_sessions: bool,
    history: bool,
    events_after: Option<u64>,
    workspace: Option<String>,
    worker: Option<String>,
    check_environment: bool,
    profile: Option<String>,
    skills: Vec<String>,
    references: Vec<String>,
    skill_manifest: Option<String>,
    runtime_roots: Vec<String>,
    mcp: Vec<String>,
    profile_info: bool,
    verify: Option<String>,
    approve_pending: Option<String>,
    max_attempts: Option<u64>,
    max_retries: Option<u64>,
    max_tokens: Option<u64>,
    max_output_tokens: Option<u64>,
}
impl Args {
    fn parse() -> Result<Option<Self>, String> {
        let mut args = Self::default();
        let mut input = std::env::args().skip(1);
        while let Some(flag) = input.next() {
            match flag.as_str() {
                "--version" | "-V" => {
                    println!("EX Agent {} (API v1; Worker v1)", env!("CARGO_PKG_VERSION"));
                    return Ok(None);
                }
                "--help" | "-h" => {
                    print!("{HELP}");
                    return Ok(None);
                }
                "--events" => args.events = true,
                "--no-tools" => args.no_tools = true,
                "--demo" => args.demo = true,
                "--check-config" => args.check_config = true,
                "--check-environment" => args.check_environment = true,
                "--list-sessions" => args.list_sessions = true,
                "--history" => args.history = true,
                "--profile-info" => args.profile_info = true,
                "--config" | "--connection" | "--prompt" | "--db" | "--session" | "--resume"
                | "--workspace" | "--profile" | "--skill" | "--reference" | "--skill-manifest"
                | "--runtime-root" | "--mcp" | "--verify" | "--approve-pending" | "--worker" => {
                    let value = input
                        .next()
                        .ok_or_else(|| format!("{flag} needs a value"))?;
                    match flag.as_str() {
                        "--config" => args.config = Some(value),
                        "--connection" => args.connection = Some(value),
                        "--prompt" => args.prompt = Some(value),
                        "--db" => args.db = Some(value),
                        "--session" => args.session = Some(value),
                        "--resume" => args.resume = Some(value),
                        "--workspace" => args.workspace = Some(value),
                        "--worker" => args.worker = Some(value),
                        "--profile" => args.profile = Some(value),
                        "--skill" => args.skills.push(value),
                        "--reference" => args.references.push(value),
                        "--skill-manifest" => args.skill_manifest = Some(value),
                        "--runtime-root" => args.runtime_roots.push(value),
                        "--mcp" => args.mcp.push(value),
                        "--verify" => args.verify = Some(value),
                        _ => args.approve_pending = Some(value),
                    }
                }
                "--max-attempts"
                | "--max-retries"
                | "--max-tokens"
                | "--max-output-tokens"
                | "--events-after" => {
                    let value = input
                        .next()
                        .ok_or_else(|| format!("{flag} needs a value"))?
                        .parse::<u64>()
                        .map_err(|_| format!("{flag} must be a nonnegative integer"))?;
                    match flag.as_str() {
                        "--max-attempts" => args.max_attempts = Some(value),
                        "--max-retries" => args.max_retries = Some(value),
                        "--max-tokens" => args.max_tokens = Some(value),
                        "--max-output-tokens" => args.max_output_tokens = Some(value),
                        _ => args.events_after = Some(value),
                    }
                }
                _ => return Err("unknown option; use --help".into()),
            }
        }
        args.validate()?;
        Ok(Some(args))
    }
    fn validate(&self) -> Result<(), String> {
        if self.worker.is_some()
            && (self.workspace.is_some()
                || !self.mcp.is_empty()
                || !self.runtime_roots.is_empty()
                || self.no_tools
                || self.verify.is_some())
        {
            return Err("--worker cannot be combined with local workspace/MCP/runtime roots/verification or --no-tools".into());
        }
        if self.session.is_some() && self.resume.is_some() {
            return Err("choose --session or --resume".into());
        }
        if self
            .session
            .iter()
            .chain(self.resume.iter())
            .any(|id| id.trim().is_empty() || id.chars().any(char::is_control))
        {
            return Err("session ID must be nonempty and contain no control characters".into());
        }
        if self.db.is_none()
            && (self.session.is_some()
                || self.resume.is_some()
                || self.list_sessions
                || self.history
                || self.events_after.is_some())
        {
            return Err("session and archive commands require --db PATH".into());
        }
        if (self.history || self.events_after.is_some())
            && self.session.is_none()
            && self.resume.is_none()
        {
            return Err("archive queries require --session ID or --resume ID".into());
        }
        let queries = u8::from(self.list_sessions)
            + u8::from(self.history)
            + u8::from(self.events_after.is_some())
            + u8::from(self.check_config)
            + u8::from(self.check_environment)
            + u8::from(self.profile_info);
        if queries > 1
            || (queries > 0
                && (self.prompt.is_some()
                    || self.approve_pending.is_some()
                    || self.verify.is_some()))
        {
            return Err(
                "choose one inspection command, without task execution or verification".into(),
            );
        }
        if self.list_sessions && (self.session.is_some() || self.resume.is_some()) {
            return Err("--list-sessions does not select one session".into());
        }
        if self.approve_pending.is_some() && (self.resume.is_none() || self.prompt.is_some()) {
            return Err("--approve-pending requires --resume without --prompt".into());
        }
        if self
            .profile
            .as_deref()
            .is_some_and(|p| !matches!(p, "basic" | "coding" | "office"))
        {
            return Err("profile must be basic, coding or office".into());
        }
        let distinct = self.mcp.iter().collect::<std::collections::BTreeSet<_>>();
        if distinct.len() != self.mcp.len() {
            return Err("MCP selections must be distinct".into());
        }
        Ok(())
    }
}
#[tokio::main]
async fn main() {
    match execute().await {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("Error: {error}");
            std::process::exit(1);
        }
    }
}
async fn execute() -> Result<i32, String> {
    let Some(args) = Args::parse()? else {
        return Ok(0);
    };
    // Preserve scripts and explicit event streams byte-for-byte at the presentation boundary.
    let human = args.prompt.is_none()
        && !args.events
        && io::stdin().is_terminal()
        && io::stdout().is_terminal();
    // Reject model-writable database paths before SQLite creates any directory,
    // file or WAL sidecar. Archive-only commands never execute workspace tools.
    if !args.list_sessions && !args.history && args.events_after.is_none() {
        if let (Some(path), Some(workspace)) = (&args.db, &args.workspace) {
            let root =
                std::fs::canonicalize(workspace).map_err(|_| "cannot canonicalize workspace")?;
            require_host_path(path, &root, "session database")?;
        }
    }
    let store = if args.check_config || args.check_environment {
        None
    } else {
        args.db
            .as_ref()
            .map(|path| {
                SqliteStore::open(path)
                    .map(Arc::new)
                    .map_err(|error| error.to_string())
            })
            .transpose()?
    };
    if args.list_sessions {
        let sessions = store
            .as_ref()
            .unwrap()
            .list()
            .map_err(|error| error.to_string())?;
        for session in &sessions {
            print_json("Session: ", session)?;
        }
        if sessions.is_empty() {
            println!("No saved sessions.");
        }
        return Ok(0);
    }
    let requested_session = args.resume.as_deref().or(args.session.as_deref());
    let saved = match (&store, requested_session) {
        (Some(store), Some(id)) => store.load(id).map_err(|error| error.to_string())?,
        _ => None,
    };
    if (args.resume.is_some() || args.history || args.events_after.is_some()) && saved.is_none() {
        return Err("saved session not found".into());
    }
    if args.history {
        print_history(&saved.as_ref().unwrap().snapshot.history, false)?;
        return Ok(0);
    }
    if let Some(after) = args.events_after {
        print_events(
            store
                .as_ref()
                .map(|store| store.as_ref() as &dyn SessionStore),
            requested_session.unwrap(),
            after,
            1000,
        )?;
        return Ok(0);
    }
    let saved_host = saved.as_ref().map(|session| &session.snapshot.host_data);
    let mut config = Config::load(args.config.as_deref())?;
    if let Some(value) = args.max_attempts {
        config.runtime.max_attempts = value;
    }
    if let Some(value) = args.max_retries {
        config.runtime.max_retries = value;
    }
    if let Some(value) = args.max_tokens {
        config.runtime.max_reported_tokens = Some(value);
    }
    if let Some(value) = args.max_output_tokens {
        config.runtime.max_output_tokens = Some(value);
    }
    if let Some(profile) = &args.profile {
        config.profile = if profile == "basic" {
            None
        } else {
            Some(ProfileConfig::new(ProfileKind::parse(profile)?))
        };
    } else if config.profile.is_none() {
        config.profile = saved_host
            .and_then(|data| data.get("profile_config_v1"))
            .map(|value| {
                serde_json::from_str(value)
                    .map_err(|_| "saved host profile configuration is invalid")
            })
            .transpose()?;
    }
    if let Some(profile) = &mut config.profile {
        profile.skills.extend(args.skills.iter().cloned());
        profile
            .reference_paths
            .extend(args.references.iter().cloned());
        if let Some(path) = &args.skill_manifest {
            profile.skill_manifest = Some(path.clone());
        }
    } else if !args.skills.is_empty()
        || !args.references.is_empty()
        || args.skill_manifest.is_some()
    {
        return Err("Skills and project references require a Coding or Office profile".into());
    }
    if config.readonly_runtime_paths.is_empty() && args.runtime_roots.is_empty() {
        config.readonly_runtime_paths = saved_host
            .and_then(|data| data.get("runtime_roots_v1"))
            .map(|value| serde_json::from_str(value).map_err(|_| "saved runtime roots are invalid"))
            .transpose()?
            .unwrap_or_default();
    }
    config
        .readonly_runtime_paths
        .extend(args.runtime_roots.iter().cloned());
    config.validate()?;
    if args.check_config {
        if args
            .worker
            .as_ref()
            .is_some_and(|name| !config.workers.contains_key(name))
        {
            return Err("unknown worker".into());
        }
        select_connection(&args, &config, None)?;
        println!("Configuration valid; no credentials loaded and no network request made.");
        return Ok(0);
    }
    let worker_name = args
        .worker
        .clone()
        .or_else(|| saved_host.and_then(|h| h.get("remote_worker_v1")).cloned());
    let remote_worker = worker_name
        .as_ref()
        .map(|name| {
            config
                .workers
                .get(name)
                .cloned()
                .ok_or("selected worker is not configured")
        })
        .transpose()?;
    let workspace = args.workspace.clone().or_else(|| {
        saved
            .as_ref()
            .and_then(|session| session.snapshot.workspace.clone())
    });
    if args.check_environment {
        if let Some(worker) = remote_worker.clone() {
            let app = Application::assemble(SetupOptions {
                remote_worker: Some(worker),
                ..Default::default()
            })
            .await?;
            print_json(
                "Worker: ",
                app.remote_worker.as_ref().unwrap().description(),
            )?;
            return Ok(0);
        }
        let workspace =
            Workspace::open(workspace.as_deref().unwrap_or(".")).map_err(|e| e.to_string())?;
        let executor = LocalExecutor::new(
            workspace.clone(),
            config
                .readonly_runtime_paths
                .iter()
                .map(std::path::PathBuf::from)
                .collect(),
        )
        .map_err(|e| e.to_string())?;
        print_json(
            "Environment: ",
            &serde_json::json!({"workspace": workspace.root(), "sandbox": executor.probe().await.map_err(|e| e.to_string())?}),
        )?;
        return Ok(0);
    }
    let restored_plan: Option<ProfilePlan> = saved_host
        .and_then(|data| data.get(PROFILE_PLAN_KEY))
        .map(|value| serde_json::from_str(value).map_err(|_| "saved profile plan is invalid"))
        .transpose()?;
    if args.profile_info {
        let plan = match restored_plan {
            Some(plan) => plan,
            None => {
                let profile = config
                    .profile
                    .as_ref()
                    .ok_or("select --profile coding or office")?;
                if remote_worker.is_some() {
                    agent_profiles::prepare_profile_definition(profile)?
                } else {
                    let workspace = Workspace::open(
                        workspace
                            .as_ref()
                            .ok_or("profile inspection requires --workspace")?,
                    )
                    .map_err(|e| e.to_string())?;
                    agent_profiles::prepare_profile(&workspace, profile)?
                }
            }
        };
        print_json("Profile: ", &plan)?;
        return Ok(0);
    }
    let mcp_names: Vec<String> = if args.mcp.is_empty() {
        saved_host
            .and_then(|data| data.get("mcp_servers_v1"))
            .map(|value| serde_json::from_str(value).map_err(|_| "saved MCP selection is invalid"))
            .transpose()?
            .unwrap_or_default()
    } else {
        args.mcp.clone()
    };
    let servers = mcp_names
        .iter()
        .map(|name| {
            config
                .mcp_servers
                .get(name)
                .cloned()
                .ok_or_else(|| format!("MCP server {name} is not configured"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    // No tool or MCP server has started yet. The model must never edit its own
    // host authority, durable audit or the independent acceptance contract.
    let protected_workspace = if config.profile.is_some() || !servers.is_empty() {
        workspace
            .as_ref()
            .map(|path| std::fs::canonicalize(path).map_err(|_| "cannot canonicalize workspace"))
            .transpose()?
    } else {
        None
    };
    if let Some(root) = &protected_workspace {
        if let Some(path) = &args.config {
            require_host_path(path, root, "host config")?;
        }
        if let Some(path) = &args.db {
            require_host_path(path, root, "session database")?;
        }
    }
    let frozen_contract = match &args.verify {
        Some(path) => {
            let root = std::fs::canonicalize(
                workspace
                    .as_ref()
                    .ok_or("verification requires a workspace")?,
            )
            .map_err(|_| "cannot canonicalize verification workspace")?;
            Some(read_contract(path, &root)?)
        }
        None => None,
    };
    let selected = select_connection(
        &args,
        &config,
        saved.as_ref().map(|session| &session.snapshot.model),
    )?;
    let selected_config = &config.connections[&selected];
    let selected_model = ModelRef {
        provider: selected_config.provider,
        connection: selected.clone(),
        model: selected_config.model.clone(),
    };
    if saved
        .as_ref()
        .is_some_and(|saved| saved.snapshot.model != selected_model)
    {
        return Err("saved session connection/model does not match; use /switch with an explicit reset or visible policy".into());
    }
    let app = Application::assemble(SetupOptions {
        workspace,
        profile: config.profile.clone(),
        restored_plan,
        restored_scope: saved.as_ref().map(|session| {
            (
                session.snapshot.environment_id.clone(),
                session.snapshot.workspace.clone(),
            )
        }),
        readonly_runtime_paths: config.readonly_runtime_paths.clone(),
        servers,
        no_tools: args.no_tools,
        remote_worker,
    })
    .await?;
    let outcome = async {
        let mut host_data = app.host_data()?;
        if let Some(name) = worker_name {
            host_data.insert("remote_worker_v1".into(), name);
        }
        if let Some(profile) = &config.profile {
            host_data.insert(
                "profile_config_v1".into(),
                serde_json::to_string(profile)
                    .map_err(|_| "cannot persist profile configuration")?,
            );
        }
        if !config.readonly_runtime_paths.is_empty() {
            host_data.insert(
                "runtime_roots_v1".into(),
                serde_json::to_string(&config.readonly_runtime_paths)
                    .map_err(|_| "cannot persist runtime roots")?,
            );
        }
        if !mcp_names.is_empty() {
            host_data.insert(
                "mcp_servers_v1".into(),
                serde_json::to_string(&mcp_names).map_err(|_| "cannot persist MCP selection")?,
            );
        }
        let mut instructions = config.instructions.clone();
        if let Some(plan) = &app.plan {
            instructions = Some(format!(
                "{}\n\n{}",
                instructions.unwrap_or_default(),
                plan.instructions
            ));
            config
                .runtime
                .context
                .pinned_context
                .extend(plan.pinned_context.iter().cloned());
        }
        let (model, provider) = config.build_provider(&selected)?;
        let session = requested_session.map(str::to_owned).unwrap_or_else(|| {
            format!(
                "cli-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            )
        });
        let mut runtime = Runtime::new(
            model,
            session,
            instructions,
            provider,
            app.executor.clone(),
            config.runtime.clone(),
        )
        .map_err(|e| e.to_string())?
        .with_policy(
            app.policy.clone(),
            app.environment_id.clone(),
            app.workspace_path(),
        )
        .map_err(|e| e.to_string())?
        .with_host_data(host_data)
        .map_err(|e| e.to_string())?;
        if let Some(store) = &store {
            runtime
                .attach_store(store.clone())
                .map_err(|e| e.to_string())?;
        }
        if saved.is_none() {
            runtime
                .activate_tools(app.initial_active.clone())
                .map_err(|e| e.to_string())?;
        }
        if human {
            presentation::welcome(&runtime, &app, store.is_some());
        } else {
            println!(
                "Session: {} | storage: {}",
                runtime.session_id(),
                if store.is_some() { "sqlite" } else { "memory" }
            );
            println!(
                "Connection: {} | {:?} | model: {}",
                runtime.model().connection,
                runtime.model().provider,
                runtime.model().model
            );
            if let Some(plan) = &app.plan {
                println!(
                    "Profile: {} | frozen references: {}",
                    plan.profile.name(),
                    plan.sources.len()
                );
            }
        }
        if !app.mcp_tools.is_empty() {
            print_detail("MCP candidates: ", &app.mcp_tools, human)?;
        }
        if let Some(prompt) = &args.prompt {
            if runtime.has_pending_run() {
                return Err(
                    "pending run requires --resume without --prompt, or /resume or /abandon".into(),
                );
            }
            let report = run_prompt(&mut runtime, prompt, args.events, human).await;
            let code = verified_exit_code(&app, &runtime, &report, frozen_contract.as_ref())?;
            return Ok(code);
        }
        let mut exit_code = 0;
        if let Some(fingerprint) = &args.approve_pending {
            let id = app.approve_pending(&runtime, fingerprint)?;
            println!("Exact action approved: {id}");
        }
        if args.resume.is_some() {
            if runtime.has_pending_run() {
                let report = run_action(&mut runtime, None, args.events, human).await;
                exit_code = verified_exit_code(&app, &runtime, &report, frozen_contract.as_ref())?;
            } else if let Some(report) = runtime.last_report() {
                print_report(report, None, args.events, human);
                exit_code = verified_exit_code(&app, &runtime, report, frozen_contract.as_ref())?;
            }
        } else if frozen_contract.is_some() {
            if let Some(report) = runtime.last_report() {
                exit_code = verified_exit_code(&app, &runtime, report, frozen_contract.as_ref())?;
            }
        }
        println!("Type /help for commands. Ctrl-C cancels the current model request or tool.");
        loop {
            if human {
                println!();
            }
            print!("You> ");
            io::stdout().flush().map_err(|_| "cannot flush terminal")?;
            let mut line = String::new();
            if io::stdin()
                .read_line(&mut line)
                .map_err(|_| "cannot read terminal")?
                == 0
            {
                break;
            }
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            // Slash-command validation is intentionally limited to the human terminal.
            // Explicit literal prompts, pipe input and --prompt keep caller-owned text.
            let normalized;
            let line = if human && line.starts_with('/') {
                if let Some((command, rest)) = line.split_once(char::is_whitespace) {
                    normalized = format!("{command} {}", rest.trim_start());
                    normalized.as_str()
                } else {
                    line
                }
            } else {
                line
            };
            if human {
                if let Some(prompt) = line.strip_prefix("/say ") {
                    let report = run_prompt(&mut runtime, prompt, args.events, human).await;
                    exit_code =
                        verified_exit_code(&app, &runtime, &report, frozen_contract.as_ref())?;
                    continue;
                }
                if let Some(error) = presentation::command_error(
                    line,
                    runtime.model().provider == ProviderKind::Mock,
                ) {
                    println!("{error}");
                    continue;
                }
            }
            match line {
                "/exit" | "/quit" => break,
                "/help" if human => {
                    presentation::help(runtime.model().provider == ProviderKind::Mock);
                }
                "/help" => print!("{HELP}"),
                "/status" if human => {
                    presentation::status(&runtime, &app, store.is_some())?;
                }
                "/status" => {
                    print_json("Status: ", &serde_json::json!({
                        "version": env!("CARGO_PKG_VERSION"),
                        "session_id": runtime.session_id(),
                        "model": runtime.model(),
                        "environment_id": app.environment_id,
                        "workspace": app.workspace_path(),
                        "pending_run": runtime.has_pending_run(),
                        "pending_approval": runtime.pending_approval().map_err(|e| e.to_string())?.map(|p| p.authorization.action_fingerprint),
                        "last_report": runtime.last_report(),
                        "stats": runtime.session_stats()
                    }))?;
                }
                "/reset" => match runtime.reset_context() {
                    Ok(()) => println!(
                    "Context cleared; frozen profile, usage and durable audit records retained."
                ),
                    Err(error) => eprintln!("Reset failed: {error}"),
                },
                "/resume" => {
                    let report = run_action(&mut runtime, None, args.events, human).await;
                    exit_code =
                        verified_exit_code(&app, &runtime, &report, frozen_contract.as_ref())?;
                }
                "/pending" => {
                    print_pending(&runtime, human)?;
                }
                _ if line.starts_with("/approve ") => {
                    match app.approve_pending(&runtime, line.trim_start_matches("/approve ").trim())
                    {
                        Ok(id) => {
                            println!("Exact action approved: {id}");
                            let report = run_action(&mut runtime, None, args.events, human).await;
                            exit_code = verified_exit_code(
                                &app,
                                &runtime,
                                &report,
                                frozen_contract.as_ref(),
                            )?;
                        }
                        Err(error) => eprintln!("Approval failed: {error}"),
                    }
                }
                "/abandon" => match runtime.abandon_pending() {
                    Ok(()) => {
                        exit_code = 0;
                        println!("Pending task ended; durable audit records retained.");
                    }
                    Err(error) => eprintln!("Abandon failed: {error}"),
                },
                "/profile" => print_detail("Profile: ", &app.plan, human)?,
                _ if line.starts_with("/verify ") => {
                    let result = app
                        .workspace
                        .as_ref()
                        .ok_or("verification requires a workspace".to_owned())
                        .and_then(|workspace| {
                            read_contract(
                                line.trim_start_matches("/verify ").trim(),
                                workspace.root(),
                            )
                        })
                        .and_then(|contract| app.verify(&runtime, &contract));
                    match result {
                        Ok(result) => {
                            print_json("Verification: ", &result)?;
                            exit_code = if result.passed {
                                0
                            } else if result.run_completed {
                                3
                            } else {
                                2
                            };
                        }
                        Err(error) => {
                            exit_code = 1;
                            eprintln!("Verification failed: {error}");
                        }
                    }
                }
                "/history" => print_history(runtime.history(), human)?,
                "/stats" if human => {
                    presentation::stats("Session usage", runtime.session_stats());
                }
                "/stats" => print_json("Session stats: ", runtime.session_stats())?,
                "/tools" => {
                    for definition in runtime
                        .active_tools()
                        .map_err(|e| e.to_string())?
                        .definitions()
                    {
                        print_detail("Tool: ", &definition, human)?;
                    }
                }
                _ if line == "/discover" || line.starts_with("/discover ") => {
                    for descriptor in
                        runtime.discover_tools(line.strip_prefix("/discover").unwrap().trim())
                    {
                        print_detail("Tool: ", &descriptor, human)?;
                    }
                }
                _ if line == "/activate" || line.starts_with("/activate ") => {
                    let names = line
                        .split_whitespace()
                        .skip(1)
                        .map(str::to_owned)
                        .collect::<Vec<_>>();
                    if names.is_empty() {
                        println!("Usage: /activate NAME... or /activate none");
                        continue;
                    }
                    let names = if names == ["none"] { Vec::new() } else { names };
                    match runtime.activate_tools(names) {
                        Ok(()) => print_detail(
                            "Active tools: ",
                            &runtime
                                .active_tools()
                                .map_err(|e| e.to_string())?
                                .definitions(),
                            human,
                        )?,
                        Err(error) => eprintln!("Activation failed: {error}"),
                    }
                }
                _ if line == "/events" || line.starts_with("/events ") => {
                    let parts = line.split_whitespace().collect::<Vec<_>>();
                    let after = parts.get(1).and_then(|value| value.parse::<u64>().ok());
                    let limit = parts
                        .get(2)
                        .map_or(Some(100), |value| value.parse::<usize>().ok());
                    if !(2..=3).contains(&parts.len())
                        || after.is_none()
                        || !limit.is_some_and(|value| (1..=1000).contains(&value))
                    {
                        println!("Usage: /events AFTER [LIMIT 1..1000]");
                        continue;
                    }
                    if let Err(error) = print_events(
                        store
                            .as_ref()
                            .map(|store| store.as_ref() as &dyn SessionStore),
                        runtime.session_id(),
                        after.unwrap(),
                        limit.unwrap(),
                    ) {
                        eprintln!("Event query failed: {error}");
                    }
                }
                "/connections" => {
                    if human {
                        println!("Connections (* current)");
                    }
                    for (name, connection) in &config.connections {
                        if human {
                            let selected = if name == &runtime.model().connection {
                                "*"
                            } else {
                                " "
                            };
                            println!(
                                "  {selected} {name} · {} · {}",
                                presentation::provider_name(connection.provider),
                                connection.model
                            );
                        } else {
                            println!("{name}: {:?} / {}", connection.provider, connection.model);
                        }
                    }
                }
                _ if line.starts_with("/switch") => {
                    let parts = line.split_whitespace().collect::<Vec<_>>();
                    let policy = match parts.get(2) {
                        Some(&"reset") => Some(SwitchPolicy::Reset),
                        Some(&"visible") => Some(SwitchPolicy::VisibleConversation),
                        _ => None,
                    };
                    if parts.len() != 3 || policy.is_none() {
                        println!("Usage: /switch NAME reset|visible");
                        continue;
                    }
                    let result = config
                        .build_provider(parts[1])
                        .and_then(|(model, provider)| {
                            runtime
                                .switch_provider(model, provider, policy.unwrap())
                                .map_err(|e| e.to_string())
                        });
                    match result {
                        Ok(()) => println!(
                            "Switched to {}. Raw replay and tool transcripts were not transferred.",
                            runtime.model().connection
                        ),
                        Err(error) => eprintln!("Switch failed: {error}"),
                    }
                }
                _ => {
                    let report = run_prompt(&mut runtime, line, args.events, human).await;
                    exit_code =
                        verified_exit_code(&app, &runtime, &report, frozen_contract.as_ref())?;
                }
            }
        }
        if frozen_contract.is_some() && runtime.last_report().is_none() {
            return Err("verification requires a completed or resumed run".into());
        }
        Ok(exit_code)
    }
    .await;
    app.close().await;
    outcome
}
fn select_connection(
    args: &Args,
    config: &Config,
    saved: Option<&ModelRef>,
) -> Result<String, String> {
    let name = if args.demo {
        if args
            .connection
            .as_deref()
            .is_some_and(|name| name != "mock")
        {
            return Err("--demo conflicts with a non-mock connection".into());
        }
        "mock"
    } else {
        args.connection
            .as_deref()
            .or_else(|| saved.map(|model| model.connection.as_str()))
            .unwrap_or(&config.default_connection)
    };
    let selected = config
        .connections
        .get(name)
        .ok_or("unknown selected connection")?;
    if args.demo && selected.provider != ProviderKind::Mock {
        return Err("--demo requires a mock connection".into());
    }
    Ok(name.into())
}
fn verified_exit_code(
    app: &Application,
    runtime: &Runtime,
    report: &RunReport,
    contract: Option<&TaskContract>,
) -> Result<i32, String> {
    if report.status != RunStatus::Completed {
        return Ok(report_exit_code(report));
    }
    if let Some(contract) = contract {
        let result = app.verify(runtime, contract)?;
        print_json("Verification: ", &result)?;
        if !result.passed {
            return Ok(3);
        }
    }
    Ok(0)
}
fn print_pending(runtime: &Runtime, human: bool) -> Result<(), String> {
    match runtime.pending_approval().map_err(|e| e.to_string())? {
        Some(pending) => {
            let fingerprint = pending.prepared.fingerprint(&pending.execution);
            print_detail("Pending approval: ", &pending, human)?;
            println!("Approval fingerprint: {fingerprint}");
            println!("Review the exact tool, arguments and scope, then use /approve {fingerprint} or --resume with --approve-pending {fingerprint}.");
        }
        None => println!("No action is awaiting approval."),
    }
    Ok(())
}
fn report_exit_code(report: &RunReport) -> i32 {
    if report.status == RunStatus::Completed {
        0
    } else {
        2
    }
}
fn print_json<T: serde::Serialize>(prefix: &str, value: &T) -> Result<(), String> {
    println!(
        "{prefix}{}",
        serde_json::to_string(value).map_err(|_| "cannot encode output")?
    );
    Ok(())
}
fn print_detail<T: serde::Serialize>(prefix: &str, value: &T, human: bool) -> Result<(), String> {
    if human {
        println!(
            "{}\n{}",
            prefix.trim_end(),
            serde_json::to_string_pretty(value).map_err(|_| "cannot encode output")?
        );
        Ok(())
    } else {
        print_json(prefix, value)
    }
}
fn print_history(history: &[ConversationItem], human: bool) -> Result<(), String> {
    println!("Current model-visible history; use /events for the durable audit of failed or abandoned tasks.");
    for (index, item) in history.iter().enumerate() {
        let value = match item {
            ConversationItem::User { text } => {
                serde_json::json!({"index": index, "role": "user", "text": text})
            }
            ConversationItem::Assistant { turn } => serde_json::json!({
                "index": index, "role": "assistant", "text": turn.text, "calls": turn.calls,
                "stop_reason": turn.stop_reason, "has_provider_replay": turn.replay.is_some(),
            }),
            ConversationItem::ToolResult { result } => {
                serde_json::json!({"index": index, "role": "tool", "result": result})
            }
        };
        print_detail("History: ", &value, human)?;
    }
    Ok(())
}
fn print_events(
    store: Option<&dyn SessionStore>,
    session: &str,
    after: u64,
    limit: usize,
) -> Result<(), String> {
    let store = store.ok_or("durable events require --db PATH")?;
    let events = store
        .events(session, after, limit)
        .map_err(|error| error.to_string())?;
    for event in &events {
        print_json("Event: ", event)?;
    }
    let cursor = events.last().map_or(after, |event| event.sequence);
    println!(
        "Durable events: {} | next cursor: {cursor} | page limit: {limit}",
        events.len()
    );
    Ok(())
}
#[derive(Default)]
struct StreamedAnswer {
    attempt: Option<(u64, u64)>,
    text: String,
}
impl StreamedAnswer {
    /// Returns whether an earlier attempt's visible output needs a line break.
    fn update(&mut self, step: u64, attempt: u64, delta: Option<&str>) -> bool {
        let changed = self.attempt != Some((step, attempt));
        let break_line = changed && !self.text.is_empty();
        if changed {
            self.attempt = Some((step, attempt));
            self.text.clear();
        }
        if let Some(delta) = delta {
            self.text.push_str(delta);
        }
        break_line
    }
    fn needs_authoritative_answer(&self, events: bool, answer: &str) -> bool {
        events || self.text != answer
    }
}

async fn run_prompt(
    runtime: &mut Runtime,
    prompt: &str,
    events: bool,
    human: bool,
) -> agent_core::RunReport {
    run_action(runtime, Some(prompt), events, human).await
}
async fn run_action(
    runtime: &mut Runtime,
    prompt: Option<&str>,
    events: bool,
    human: bool,
) -> RunReport {
    let cancellation = CancellationToken::new();
    let signal = cancellation.clone();
    let ctrl_c = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            signal.cancel();
        }
    });
    let mut streamed = StreamedAnswer::default();
    let mut line_open = false;
    if human {
        println!("\nWorking · Ctrl-C cancels the current model request or tool.\n");
    }
    let mut sink = |event: RuntimeEvent| {
        let delta = match &event.event {
            RuntimeEventKind::Model {
                event: ModelEvent::TextDelta { text, .. },
            } => Some(text.as_str()),
            _ => None,
        };
        let break_line = streamed.update(event.step, event.attempt, delta);
        if events {
            if let Ok(json) = serde_json::to_string(&event) {
                println!("Event: {json}");
            }
        } else {
            if break_line && line_open {
                println!();
                line_open = false;
            }
            if let Some(text) = delta {
                print!("{text}");
                let _ = io::stdout().flush();
                line_open |= !text.is_empty();
            }
        }
    };
    let report = match prompt {
        Some(prompt) => runtime.run(prompt, &cancellation, &mut sink).await,
        None => runtime.resume(&cancellation, &mut sink).await,
    };
    ctrl_c.abort();
    if line_open {
        println!();
    }
    print_report(&report, Some(&streamed), events, human);
    if report.reason == "approval_required" {
        if let Err(error) = print_pending(runtime, human) {
            eprintln!("Pending action inspection failed: {error}");
        }
    }
    report
}
fn print_report(report: &RunReport, streamed: Option<&StreamedAnswer>, events: bool, human: bool) {
    if let Some(text) = &report.final_answer {
        if streamed.is_none_or(|streamed| streamed.needs_authoritative_answer(events, text)) {
            println!("Assistant: {text}");
        }
    }
    if human {
        presentation::report(report);
    } else if let Ok(json) = serde_json::to_string(&report) {
        println!("Run report: {json}");
    }
}

#[cfg(test)]
mod display_tests {
    use super::StreamedAnswer;

    #[test]
    fn previous_step_commentary_does_not_hide_final_answer() {
        let mut display = StreamedAnswer::default();
        display.update(1, 1, Some("Calculating first."));
        assert!(display.update(2, 2, None));
        assert!(display.needs_authoritative_answer(false, "600"));
        display.update(2, 2, Some("60"));
        display.update(2, 2, Some("0"));
        assert!(!display.needs_authoritative_answer(false, "600"));
        assert!(display.needs_authoritative_answer(true, "600"));
    }

    #[test]
    fn corrected_terminal_text_and_retry_output_are_displayed() {
        let mut display = StreamedAnswer::default();
        display.update(1, 1, Some("provisional"));
        assert!(display.needs_authoritative_answer(false, "authoritative"));
        assert!(display.update(1, 2, None));
        assert!(display.needs_authoritative_answer(false, "provisional"));
        display.update(1, 2, Some("answer"));
        assert!(!display.needs_authoritative_answer(false, "answer"));
    }
}
