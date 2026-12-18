mod config;
use agent_core::{
    CancellationToken, RunReport, RunStatus, Runtime, RuntimeEvent, RuntimeEventKind, SessionStore,
    SwitchPolicy,
};
use agent_policy::{IsolationReport, WorkspacePolicy};
use agent_protocol::{ConversationItem, ModelEvent, ModelRef, ProviderKind};
use agent_store_sqlite::SqliteStore;
use agent_tools::ToolRegistry;
use config::Config;
use std::{
    io::{self, Write},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const ENVIRONMENT_ID: &str = "cli-pure-v1";
const HELP: &str = "EX Agent M16–M20\n\nUsage: ex-agent [--config PATH] [--connection NAME] [--prompt TEXT] [--events] [--no-tools]\n                [--db PATH] [--session ID | --resume ID] [--workspace PATH]\n                [--list-sessions | --history | --events-after SEQUENCE]\n                [--max-attempts N] [--max-retries N] [--max-tokens N] [--max-output-tokens N]\n                [--demo] [--check-config | --check-environment]\n\nDefault is deterministic mock. A real connection loads credentials only for a model request.\nPersistence requires --db; use a private directory (0700 on Unix).\n--session opens or creates a session; --resume requires one already saved and resumes a pending run.\nAn idle --resume displays the last report, then accepts interactive commands.\n--list-sessions, --history and --events-after are local queries and do not load provider credentials.\n--workspace sets the canonical execution scope. Only pure tools are enabled; it grants no file/process/network authority.\n\nCommands: /connections  /switch NAME reset|visible  /reset  /stats  /tools\n          /resume  /abandon  /history  /events AFTER [LIMIT]\n          /discover QUERY  /activate NAME...  /activate none  /exit\n/history shows current model-visible messages; /events shows the durable audit, including failed runs.\nFailed or abandoned task data is not automatically carried into the next task.\nMock scenarios: /chain  /recover  /retry-after-tool  /loop  /duplicate  /quota  /truncated\n";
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
    check_environment: bool,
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
                "--config" | "--connection" | "--prompt" | "--db" | "--session" | "--resume"
                | "--workspace" => {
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
                        _ => args.workspace = Some(value),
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
        let query_count = u8::from(self.list_sessions)
            + u8::from(self.history)
            + u8::from(self.events_after.is_some())
            + u8::from(self.check_config)
            + u8::from(self.check_environment);
        if query_count > 1 || (query_count > 0 && self.prompt.is_some()) {
            return Err("choose one inspection command, without --prompt".into());
        }
        if self.list_sessions && (self.session.is_some() || self.resume.is_some()) {
            return Err("--list-sessions does not select one session".into());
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
    if args.check_environment {
        let policy = execution_policy(args.workspace.as_deref())?;
        let report = IsolationReport::probe(Duration::from_secs(2));
        print_json(
            "Environment: ",
            &serde_json::json!({
                "environment_id": ENVIRONMENT_ID, "mode": "pure_only",
                "workspace": policy.workspace().map(|workspace| workspace.root().display().to_string()),
                "attempts": report.attempts(), "enforcement_available": report.enforcement_available(),
                "reason": report.reason(),
            }),
        )?;
        return Ok(0);
    }
    let store = if args.check_config {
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
        print_history(&saved.as_ref().unwrap().snapshot.history)?;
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
    config.validate()?;
    let selected = if args.demo {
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
            .or_else(|| {
                saved
                    .as_ref()
                    .map(|session| session.snapshot.model.connection.as_str())
            })
            .unwrap_or(&config.default_connection)
    };
    let selected_config = config
        .connections
        .get(selected)
        .ok_or("unknown selected connection")?;
    if args.demo && selected_config.provider != ProviderKind::Mock {
        return Err("--demo requires a mock connection".into());
    }
    if args.check_config {
        println!("Configuration valid; no credentials loaded and no network request made.");
        return Ok(0);
    }
    let selected_model = ModelRef {
        provider: selected_config.provider,
        connection: selected.into(),
        model: selected_config.model.clone(),
    };
    if saved
        .as_ref()
        .is_some_and(|saved| saved.snapshot.model != selected_model)
    {
        return Err("saved session connection/model does not match; use /switch with an explicit reset or visible policy".into());
    }
    let workspace = args.workspace.as_deref().or_else(|| {
        saved
            .as_ref()
            .and_then(|saved| saved.snapshot.workspace.as_deref())
    });
    let policy = execution_policy(workspace)?;
    let workspace = policy
        .workspace()
        .map(|workspace| workspace.root().to_string_lossy().into_owned());
    let (model, provider) = config.build_provider(selected)?;
    if args.demo && model.provider != ProviderKind::Mock {
        return Err("--demo requires a mock connection".into());
    }
    let registry = Arc::new(if args.no_tools {
        ToolRegistry::new()
    } else {
        ToolRegistry::with_builtins()
    });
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
        config.instructions.clone(),
        provider,
        registry,
        config.runtime.clone(),
    )
    .map_err(|e| e.to_string())?
    .with_policy(Arc::new(policy), ENVIRONMENT_ID.into(), workspace)
    .map_err(|e| e.to_string())?;
    if let Some(store) = &store {
        runtime
            .attach_store(store.clone())
            .map_err(|error| error.to_string())?;
        if saved.is_none() {
            runtime.reset_context().map_err(|error| error.to_string())?;
        }
    }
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
    if let Some(prompt) = &args.prompt {
        if runtime.has_pending_run() {
            return Err(
                "pending run requires --resume without --prompt, or /resume or /abandon".into(),
            );
        }
        let report = run_prompt(&mut runtime, prompt, args.events).await;
        return Ok(if report.status == RunStatus::Completed {
            0
        } else {
            2
        });
    }
    let mut exit_code = 0;
    if args.resume.is_some() {
        if runtime.has_pending_run() {
            let report = run_action(&mut runtime, None, args.events).await;
            exit_code = report_exit_code(&report);
        } else if let Some(report) = runtime.last_report() {
            print_report(report, None, args.events);
        }
    }
    println!("Type /help for commands. Ctrl-C cancels the current model request.");
    loop {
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
        match line {
            "/exit" | "/quit" => break,
            "/help" => print!("{HELP}"),
            "/reset" => match runtime.reset_context() {
                Ok(()) => println!("Context cleared; usage and durable audit records retained."),
                Err(error) => eprintln!("Reset failed: {error}"),
            },
            "/resume" => {
                let report = run_action(&mut runtime, None, args.events).await;
                exit_code = report_exit_code(&report);
            }
            "/abandon" => match runtime.abandon_pending() {
                Ok(()) => {
                    exit_code = 0;
                    println!("Pending task ended; durable audit records retained.");
                }
                Err(error) => eprintln!("Abandon failed: {error}"),
            },
            "/history" => {
                print_history(runtime.history())?;
            }
            "/stats" => println!(
                "Session stats: {}",
                serde_json::to_string(runtime.session_stats())
                    .map_err(|_| "cannot encode statistics")?
            ),
            "/tools" => {
                for definition in runtime
                    .active_tools()
                    .map_err(|error| error.to_string())?
                    .definitions()
                {
                    println!("{}: {}", definition.name, definition.description);
                }
            }
            _ if line == "/discover" || line.starts_with("/discover ") => {
                let query = line.strip_prefix("/discover").unwrap().trim();
                for descriptor in runtime.discover_tools(query) {
                    print_json("Tool: ", &descriptor)?;
                }
            }
            _ if line == "/activate" || line.starts_with("/activate ") => {
                let names: Vec<String> =
                    line.split_whitespace().skip(1).map(str::to_owned).collect();
                if names.is_empty() {
                    println!("Usage: /activate NAME... or /activate none");
                    continue;
                }
                let names = if names == ["none"] { Vec::new() } else { names };
                match runtime.activate_tools(names) {
                    Ok(()) => println!(
                        "Active tools: {}",
                        runtime
                            .active_tools()
                            .map_err(|error| error.to_string())?
                            .definitions()
                            .iter()
                            .map(|definition| definition.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    Err(error) => eprintln!("Activation failed: {error}"),
                }
            }
            _ if line == "/events" || line.starts_with("/events ") => {
                let parts: Vec<_> = line.split_whitespace().collect();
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
                for (name, connection) in &config.connections {
                    println!("{name}: {:?} / {}", connection.provider, connection.model);
                }
            }
            _ if line.starts_with("/switch") => {
                let parts: Vec<_> = line.split_whitespace().collect();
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
                let report = run_prompt(&mut runtime, line, args.events).await;
                exit_code = report_exit_code(&report);
            }
        }
    }
    Ok(exit_code)
}
fn report_exit_code(report: &RunReport) -> i32 {
    if report.status == RunStatus::Completed {
        0
    } else {
        2
    }
}
fn execution_policy(workspace: Option<&str>) -> Result<WorkspacePolicy, String> {
    match workspace {
        Some(workspace) => WorkspacePolicy::new(ENVIRONMENT_ID, workspace),
        None => Ok(WorkspacePolicy::pure_only(ENVIRONMENT_ID)),
    }
}
fn print_json<T: serde::Serialize>(prefix: &str, value: &T) -> Result<(), String> {
    println!(
        "{prefix}{}",
        serde_json::to_string(value).map_err(|_| "cannot encode output")?
    );
    Ok(())
}
fn print_history(history: &[ConversationItem]) -> Result<(), String> {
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
        print_json("History: ", &value)?;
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

async fn run_prompt(runtime: &mut Runtime, prompt: &str, events: bool) -> agent_core::RunReport {
    run_action(runtime, Some(prompt), events).await
}
async fn run_action(runtime: &mut Runtime, prompt: Option<&str>, events: bool) -> RunReport {
    let cancellation = CancellationToken::new();
    let signal = cancellation.clone();
    let ctrl_c = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            signal.cancel();
        }
    });
    let mut streamed = StreamedAnswer::default();
    let mut line_open = false;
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
    print_report(&report, Some(&streamed), events);
    report
}
fn print_report(report: &RunReport, streamed: Option<&StreamedAnswer>, events: bool) {
    if let Some(text) = &report.final_answer {
        if streamed.is_none_or(|streamed| streamed.needs_authoritative_answer(events, text)) {
            println!("Assistant: {text}");
        }
    }
    if let Ok(json) = serde_json::to_string(&report) {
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
