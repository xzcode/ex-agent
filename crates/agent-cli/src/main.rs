mod config;
use agent_core::{
    CancellationToken, RunStatus, Runtime, RuntimeEvent, RuntimeEventKind, SwitchPolicy,
    ToolExecutor,
};
use agent_protocol::ModelEvent;
use agent_tools::ToolRegistry;
use config::Config;
use std::{
    io::{self, Write},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

const HELP: &str = "EX Agent M11–M15\n\nUsage: ex-agent [--config PATH] [--connection NAME] [--prompt TEXT] [--events] [--no-tools]\n                [--max-attempts N] [--max-retries N] [--max-tokens N] [--max-output-tokens N]\n                [--demo] [--check-config]\n\nDefault is deterministic mock; a configured non-mock connection makes real HTTP requests.\nCommands: /connections  /switch NAME reset|visible  /reset  /stats  /tools  /exit\nMock scenarios: /chain  /recover  /retry-after-tool  /loop  /duplicate  /quota  /truncated\n";
#[derive(Default)]
struct Args {
    config: Option<String>,
    connection: Option<String>,
    prompt: Option<String>,
    events: bool,
    no_tools: bool,
    demo: bool,
    check_config: bool,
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
                "--config" | "--connection" | "--prompt" => {
                    let value = input
                        .next()
                        .ok_or_else(|| format!("{flag} needs a value"))?;
                    match flag.as_str() {
                        "--config" => args.config = Some(value),
                        "--connection" => args.connection = Some(value),
                        _ => args.prompt = Some(value),
                    }
                }
                "--max-attempts" | "--max-retries" | "--max-tokens" | "--max-output-tokens" => {
                    let value = input
                        .next()
                        .ok_or_else(|| format!("{flag} needs a value"))?
                        .parse::<u64>()
                        .map_err(|_| format!("{flag} must be a nonnegative integer"))?;
                    match flag.as_str() {
                        "--max-attempts" => args.max_attempts = Some(value),
                        "--max-retries" => args.max_retries = Some(value),
                        "--max-tokens" => args.max_tokens = Some(value),
                        _ => args.max_output_tokens = Some(value),
                    }
                }
                _ => return Err("unknown option; use --help".into()),
            }
        }
        Ok(Some(args))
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
            .unwrap_or(&config.default_connection)
    };
    let selected_config = config
        .connections
        .get(selected)
        .ok_or("unknown selected connection")?;
    if args.demo && selected_config.provider != agent_protocol::ProviderKind::Mock {
        return Err("--demo requires a mock connection".into());
    }
    if args.check_config {
        println!("Configuration valid; no credentials loaded and no network request made.");
        return Ok(0);
    }
    let (model, provider) = config.build_provider(selected)?;
    if args.demo && model.provider != agent_protocol::ProviderKind::Mock {
        return Err("--demo requires a mock connection".into());
    }
    let registry = Arc::new(if args.no_tools {
        ToolRegistry::new()
    } else {
        ToolRegistry::with_builtins()
    });
    let session = format!(
        "cli-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "system clock unavailable")?
            .as_nanos()
    );
    let mut runtime = Runtime::new(
        model,
        session,
        config.instructions.clone(),
        provider,
        registry.clone(),
        config.runtime.clone(),
    )
    .map_err(|e| e.to_string())?;
    println!(
        "Connection: {} | {:?} | model: {}",
        runtime.model().connection,
        runtime.model().provider,
        runtime.model().model
    );
    if let Some(prompt) = &args.prompt {
        let report = run_prompt(&mut runtime, prompt, args.events).await;
        return Ok(if report.status == RunStatus::Completed {
            0
        } else {
            2
        });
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
            "/reset" => {
                runtime.reset_context();
                println!("Context cleared; usage and tool execution records retained.");
            }
            "/stats" => println!(
                "Session stats: {}",
                serde_json::to_string(runtime.session_stats())
                    .map_err(|_| "cannot encode statistics")?
            ),
            "/tools" => {
                for definition in registry.definitions() {
                    println!("{}: {}", definition.name, definition.description);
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
                run_prompt(&mut runtime, line, args.events).await;
            }
        }
    }
    Ok(0)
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
    let cancellation = CancellationToken::new();
    let signal = cancellation.clone();
    let ctrl_c = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            signal.cancel();
        }
    });
    let mut streamed = StreamedAnswer::default();
    let mut line_open = false;
    let report = runtime
        .run(prompt, &cancellation, &mut |event: RuntimeEvent| {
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
        })
        .await;
    ctrl_c.abort();
    if line_open {
        println!();
    }
    if let Some(text) = &report.final_answer {
        if streamed.needs_authoritative_answer(events, text) {
            println!("Assistant: {text}");
        }
    }
    if let Ok(json) = serde_json::to_string(&report) {
        println!("Run report: {json}");
    }
    report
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
