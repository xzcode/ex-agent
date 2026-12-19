//! Human-facing terminal presentation. Runtime and scripted output stay independent.
use agent_core::{RunReport, RunStats, RunStatus, Runtime};
use agent_host::application::Application;
use agent_protocol::ProviderKind;

pub fn provider_name(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::Mock => "Offline mock",
        ProviderKind::OpenAiResponses => "OpenAI Responses",
        ProviderKind::Anthropic => "Anthropic Messages",
        ProviderKind::ChatCompletions => "Chat Completions",
        ProviderKind::Gemini => "Gemini",
    }
}

pub fn welcome(runtime: &Runtime, app: &Application, persistent: bool) {
    println!("\nEX Agent {}\n", env!("CARGO_PKG_VERSION"));
    session(runtime, app, persistent);
    if runtime.model().provider == ProviderKind::Mock {
        println!("\n  Offline demo: model decisions and usage are simulated.");
        println!("  Try /chain for a two-tool calculation or /help for commands.");
    } else {
        println!("\n  Prompts use the configured model connection.");
        println!("  /connections lists choices; /help shows commands.");
    }
}

fn session(runtime: &Runtime, app: &Application, persistent: bool) {
    println!("Session");
    println!("  ID          {}", runtime.session_id());
    println!("  Connection  {}", runtime.model().connection);
    println!("  Provider    {}", provider_name(runtime.model().provider));
    println!("  Model       {}", runtime.model().model);
    println!(
        "  Storage     {}",
        if persistent {
            "SQLite (saved session)"
        } else {
            "Memory only (ends when this process closes)"
        }
    );
    println!("  Environment {}", app.environment_id);
    if let Some(workspace) = app.workspace_path() {
        println!("  Workspace   {workspace}");
    }
    if let Some(plan) = &app.plan {
        println!(
            "  Profile     {} ({} frozen references)",
            plan.profile.name(),
            plan.sources.len()
        );
    }
}

pub fn status(runtime: &Runtime, app: &Application, persistent: bool) -> Result<(), String> {
    session(runtime, app, persistent);
    println!("\nExecution");
    println!(
        "  State       {}",
        if runtime.has_pending_run() {
            "Pending work retained"
        } else {
            "Ready for a new prompt"
        }
    );
    if let Some(pending) = runtime.pending_approval().map_err(|e| e.to_string())? {
        println!("  Approval    {}", pending.authorization.action_fingerprint);
        println!("  Next        /pending shows the complete action before approval");
    }
    if let Some(report) = runtime.last_report() {
        println!(
            "  Last run    #{} · {} · {}",
            report.run_id,
            status_name(&report.status),
            report.reason
        );
    }
    println!();
    stats("Session usage", runtime.session_stats());
    Ok(())
}

pub fn stats(title: &str, stats: &RunStats) {
    println!("{title}");
    println!(
        "  Model requests  {} ({} responses, {} retries)",
        stats.attempts, stats.responses, stats.retries
    );
    println!(
        "  Tool calls      {} ({} succeeded, {} failed)",
        stats.tool_attempts, stats.tool_successes, stats.tool_failures
    );
    if stats.attempts == 0 {
        println!("  Usage           No model requests yet");
    } else {
        println!(
            "  Reported tokens {} input / {} output / {} total",
            stats.reported_input_tokens, stats.reported_output_tokens, stats.reported_total_tokens
        );
        if stats.unreported_attempts > 0 || stats.incomplete_usage_attempts > 0 {
            println!(
                "  Usage coverage  {} unreported requests; {} incomplete reports",
                stats.unreported_attempts, stats.incomplete_usage_attempts
            );
            println!("                  Missing usage is unknown, not zero.");
        }
    }
}

fn status_name(status: &RunStatus) -> &'static str {
    match status {
        RunStatus::Completed => "completed",
        RunStatus::Stopped => "stopped",
        RunStatus::Failed => "failed",
        RunStatus::Refused => "refused",
        RunStatus::Cancelled => "cancelled",
    }
}

pub fn report(report: &RunReport) {
    println!("\nRun #{} · {}", report.run_id, status_name(&report.status));
    println!("  Reason          {}", report.reason);
    println!("  Elapsed         {} ms", report.elapsed_ms);
    stats("Run usage", &report.stats);
    if report.status == RunStatus::Completed {
        println!(
            "  Completion is the model outcome; requested verification is reported separately."
        );
    }
}

pub fn help(mock: bool) {
    println!(
        "\nConversation
  Type a prompt, then Enter. Ctrl-C cancels the current model request or tool.
  /say TEXT                     Send literal text, including a leading slash
  /reset                        Clear model context; retain usage and audit
  /history                      Inspect model-visible conversation

Connection and status
  /status                       Session, model, workspace and pending work
  /connections                  List configured model connections
  /switch NAME reset|visible     Switch explicitly between runs
  /stats                        Session requests, tools and reported usage

Tools and review
  /tools                        Inspect active tools and their schemas
  /discover QUERY               Find tool candidates (does not activate them)
  /activate NAME...              Replace the complete active tool set
  /activate none                 Clear the active tool set
  /profile                      Inspect the frozen profile and references
  /pending                      Review the complete pending action
  /approve FINGERPRINT          Approve that exact action and resume
  /resume                       Resume pending work using runtime checks
  /abandon                      End pending work; retain durable audit
  /verify HOST_CONTRACT         Independently check task artifacts

Audit and help
  /events AFTER [LIMIT]          Read durable events; requires --db (limit 1..1000)
  /help                         Show these commands
  /exit                         Close the CLI

Use ex-agent --help for launch options. --events keeps structured output."
    );
    if mock {
        println!(
            "\nOffline mock scenarios
  /chain  /recover  /retry  /retry-after-tool  /retry-exhausted
  /loop  /duplicate  /quota  /unknown  /refuse  /truncated
  /incomplete  /missing-usage"
        );
    }
}

/// Only called for a human terminal. Piped stdin and --prompt keep their old semantics.
pub fn command_error(line: &str, mock: bool) -> Option<String> {
    let command = line.split_whitespace().next()?;
    if !command.starts_with('/') {
        return None;
    }
    let usage = match command {
        "/help" | "/status" | "/connections" | "/stats" | "/reset" | "/tools" | "/profile"
        | "/resume" | "/abandon" | "/pending" | "/history" | "/exit" | "/quit" => {
            return (line != command).then(|| format!("Usage: {command}"));
        }
        "/say" => "/say TEXT",
        "/approve" => "/approve FINGERPRINT",
        "/verify" => "/verify HOST_CONTRACT",
        "/switch" => "/switch NAME reset|visible",
        "/events" => "/events AFTER [LIMIT 1..1000]",
        "/activate" => "/activate NAME... or /activate none",
        "/discover" => return None,
        _ if mock && is_mock_scenario(line) => return None,
        _ => {
            return Some(format!(
                "Unknown command {command:?}. Use /help for commands.\nTo send this as model input, use /say {line}"
            ));
        }
    };
    (line == command).then(|| format!("Usage: {usage}"))
}

fn is_mock_scenario(line: &str) -> bool {
    matches!(
        line,
        "/chain"
            | "/recover"
            | "/retry"
            | "/retry-after-tool"
            | "/retry-exhausted"
            | "/loop"
            | "/duplicate"
            | "/quota"
            | "/unknown"
            | "/refuse"
            | "/truncated"
            | "/incomplete"
            | "/missing-usage"
    )
}
