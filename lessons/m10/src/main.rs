mod sse;
mod streaming;
mod tools;
mod registry;
mod feedback;
mod runtime;
mod retry;

use registry::ToolRegistry;
use tools::{AddTool, MultiplyTool, UppercaseTool};

use reqwest::Client;
use runtime::{AgentRuntime, RuntimeConfig, RuntimeEvent};

use std::{
    env,
    error::Error,
    fs,
    io::{self, Write},
    time::Duration,
};

const DEFAULT_PROMPT: &str = include_str!("../prompts/default.txt");

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut config = RuntimeConfig::default();
    let mut events = false;
    let mut demo = false;
    let mut trace = false;
    let mut prompt_file = None;
    let mut no_instructions = false;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => demo = true,
            "--trace" => trace = true,
            "--events" => events = true,
            "--max-steps" => {
                config.max_attempts = number_arg(&mut args, "--max-steps")?;
                if config.max_attempts == 0 {
                    return Err("--max-steps must be positive.".into());
                }
            }
            "--max-retries" => config.max_retries = number_arg(&mut args, "--max-retries")?,
            "--max-tokens" => {
                let n = number_arg(&mut args, "--max-tokens")?;
                if n == 0 { return Err("--max-tokens must be positive.".into()); }
                config.max_tokens = Some(n);
            }
            "--max-output-tokens" => {
                let n = number_arg(&mut args, "--max-output-tokens")?;
                if n < 16 { return Err("--max-output-tokens must be at least 16.".into()); }
                config.max_output_tokens = Some(n);
            }
            "--prompt-file" => {
                prompt_file = Some(args.next().ok_or("--prompt-file requires a path.")?);
            }
            "--no-instructions" => no_instructions = true,
            "--help" | "-h" => {
                println!("Usage: ex-agent-m10 [--demo] [--trace] [--events] [--max-steps N] [--max-retries N] [--max-tokens N] [--max-output-tokens N] [--prompt-file PATH | --no-instructions]");
                return Ok(());
            }
            _ => return Err(format!("Unknown argument: {arg}").into()),
        }
    }

    if no_instructions && prompt_file.is_some() {
        return Err("--no-instructions and --prompt-file cannot be combined.".into());
    }
    // Application instructions are configured independently of conversation history.
    let instructions = if no_instructions {
        None
    } else {
        let text = match prompt_file {
            Some(path) => fs::read_to_string(path)?,
            None => DEFAULT_PROMPT.to_owned(),
        };
        let text = text.trim();
        if text.is_empty() {
            return Err("Prompt file is empty.".into());
        }
        Some(text.to_owned())
    };

    let model = env::var("OPENAI_MODEL").unwrap_or_else(|_| "gpt-6-luna".into());

    // Create one HTTP client for the whole session, not one per question.
    // The offline demo does not create a client or read an API key.
    let live = if demo {
        println!("OFFLINE DEMO — fictional model events/usage, real local tools. /chain, /recover, /loop, /duplicate, /retry, /retry-after-tool, /retry-exhausted, /quota, /missing-usage, /incomplete, /tool, /multiply, /uppercase, /bad-tool, /unknown-tool, /tool-interrupt, /feedback-fail, /fail, /interrupt.");
        None
    } else {
        let key = env::var("OPENAI_API_KEY")
            .map_err(|_| "Set OPENAI_API_KEY locally, or use --demo.")?;
        if key.trim().is_empty() {
            return Err("OPENAI_API_KEY is empty.".into());
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(120))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()?;
        Some((client, key))
    };

    println!("EX Agent M10 | model: {model} | /tools | /stats | /reset | /exit");
    println!("Max model attempts per turn: {} (including retries)", config.max_attempts);
    println!("Instructions: {}", if instructions.is_some() { "enabled" } else { "disabled" });
    if trace {
        eprintln!("Trace enabled: request/SSE events may contain private data.");
    }

    // The only place that needs to know the concrete tool implementations.
    let mut registry = ToolRegistry::new();
    registry.register(AddTool)?;
    registry.register(MultiplyTool)?;
    registry.register(UppercaseTool)?;

    let mut runtime = AgentRuntime::new(model, instructions, registry, live, config, trace);

    loop {
        print!("You> ");
        io::stdout().flush()?;

        let mut line = String::new();
        if io::stdin().read_line(&mut line)? == 0 {
            break; // EOF, e.g. Ctrl-D on macOS.
        }
        let prompt = line.trim();

        if prompt == "/exit" {
            break;
        }
        if prompt.is_empty() {
            continue;
        }

        if prompt == "/reset" {
            runtime.reset_history();
            println!("History cleared.");
            continue;
        }

        if prompt == "/tools" {
            println!("Registered tools:");
            for definition in runtime.registry().definitions() {
                println!("  {} — {}", definition.name, definition.description);
            }
            continue;
        }

        if prompt == "/stats" {
            println!("Session stats: {}", runtime.session_stats());
            continue;
        }

        let report = runtime.run_turn(prompt, |event| display_event(event, events)).await;
        println!("Summary: {}", report.to_json());
        // One failed request should not end the entire chat.
    }

    println!("Goodbye.");
    Ok(())
}



fn number_arg(args: &mut impl Iterator<Item=String>, flag: &str) -> Result<u64, Box<dyn Error>> {
    let value = args.next().ok_or_else(|| format!("{flag} requires an integer."))?;
    value.parse::<u64>().map_err(|_| format!("{flag} requires a non-negative integer.").into())
}

// Runtime reports typed states and structured events; the CLI decides how
// to present them. Streaming text is still printed by streaming.rs (M05).
fn display_event(event: &RuntimeEvent, structured: bool) {
    if structured {
        eprintln!("runtime_event: {}", event.to_json());
    }
    match event.kind {
        "model_request" => {
            println!("[Step {} | Attempt {}] Model request", event.data["step"], event.data["attempt"]);
            print!("Agent> ");
            let _ = io::stdout().flush();
        }
        "model_usage" => {
            println!();
            println!("Usage: {}", event.data["usage"]);
        }
        "model_error" => {
            println!();
            eprintln!("Model error: {}", event.data["message"].as_str().unwrap_or("Unknown"));
        }
        "retry_scheduled" => println!("[Retry] delay={} ms{}", event.data["delay_ms"],
            if event.data["demo"] == true { " (demo does not wait)" } else { "" }),
        "tool_started" => println!("Tool request: {} | call_id: {}",
            event.data["name"].as_str().unwrap_or(""), event.data["call_id"].as_str().unwrap_or("")),
        "tool_result" => {
            if event.data["ok"] == true {
                println!("Tool result: {}", event.data["value"]);
            } else {
                eprintln!("Tool rejected: {}", event.data["error"].as_str().unwrap_or("Unknown"));
            }
        }
        "turn_finished" => {
            if event.state == runtime::State::Completed {
                println!("[Agent turn finished — model returned no further tool call]");
            } else {
                println!("[Incomplete turn — not saved]");
                eprintln!("Turn {}: {}", event.state.as_str(), event.data["reason"].as_str().unwrap_or(""));
            }
        }
        _ => {}
    }
}
