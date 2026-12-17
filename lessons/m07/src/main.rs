mod sse;
mod streaming;
mod tools;
mod registry;

use registry::ToolRegistry;
use tools::{AddTool, MultiplyTool, UppercaseTool};

use reqwest::Client;
use streaming::{demo_stream, ask_model};
use serde_json::{json, Value};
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
    let mut demo = false;
    let mut trace = false;
    let mut prompt_file = None;
    let mut no_instructions = false;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => demo = true,
            "--trace" => trace = true,
            "--prompt-file" => {
                prompt_file = Some(args.next().ok_or("--prompt-file requires a path.")?);
            }
            "--no-instructions" => no_instructions = true,
            "--help" | "-h" => {
                println!("Usage: ex-agent-m07 [--demo] [--trace] [--prompt-file PATH | --no-instructions]");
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
        println!("OFFLINE DEMO — fictional SSE/usage; /tool, /multiply, /uppercase, /unknown-tool, /bad-tool, /tool-interrupt, /fail, /interrupt.");
        None
    } else {
        let key = env::var("OPENAI_API_KEY")
            .map_err(|_| "Set OPENAI_API_KEY locally, or use --demo.")?;
        if key.trim().is_empty() {
            return Err("OPENAI_API_KEY is empty.".into());
        }
        let client = Client::builder().timeout(Duration::from_secs(120)).build()?;
        Some((client, key))
    };

    println!("EX Agent M07 | model: {model} | /tools to list | /reset to clear history | /exit to quit");
    println!("Instructions: {}", if instructions.is_some() { "enabled" } else { "disabled" });
    if trace {
        eprintln!("Trace enabled: request/SSE events may contain private data.");
    }

    // The only place that needs to know the concrete tool implementations.
    let mut registry = ToolRegistry::new();
    registry.register(AddTool)?;
    registry.register(MultiplyTool)?;
    registry.register(UppercaseTool)?;

    // Convert the internal definitions into this provider's wire format.
    let wire_tools: Vec<Value> = registry.definitions()
        .into_iter().map(registry::openai_definition).collect();

    // The client owns the conversation. This history lives only in RAM.
    let mut history: Vec<Value> = Vec::new();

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
            history.clear();
            println!("History cleared.");
            continue;
        }

        if prompt == "/tools" {
            println!("Registered tools:");
            for definition in registry.definitions() {
                println!("  {} — {}", definition.name, definition.description);
            }
            continue;
        }

        // Tentatively add the new user message and send the entire history.
        history.push(json!({"role": "user", "content": prompt}));
        let mut request = json!({"model": model, "input": &history, "store": false, "stream": true,
            "tools": &wire_tools,
            "tool_choice": "auto",
            "parallel_tool_calls": false
        });
        // Resend the same standing instructions on every request.
        // /reset clears history only; it does not change instructions.
        if let Some(text) = &instructions {
            request["instructions"] = json!(text);
        }
        if trace {
            eprintln!("request: {request}");
        }

        print!("Agent> ");
        io::stdout().flush()?;
        let result = match &live {
            Some((client, key)) => ask_model(client, key, &request, trace).await,
            None => demo_stream(prompt, trace),
        };
        println!();

        match result {
            Ok(answer) if answer.call.is_some() => {
                let call = answer.call.as_ref().unwrap();
                println!("Tool request: {} | call_id: {}", call.name, call.call_id);
                match registry.execute(call) {
                    Ok(value) => println!("Tool result: {value}"),
                    Err(error) => eprintln!("Tool rejected: {error}"),
                }
                println!("Usage: {}", answer.usage);
                // M07 deliberately ends here. No function_call_output is sent.
                // An unfinished tool turn must not become a completed text turn.
                history.pop();
                println!("[Tool turn stopped locally — no feedback sent; not saved]");
            }
            Ok(answer) => {
                // Only a completed response can enter the conversation.
                history.push(json!({"role": "assistant", "content": &answer.text}));
                println!("Usage: {}", answer.usage);
            }
            Err(error) => {
                // Already displayed deltas are provisional; don't save them.
                history.pop();
                println!("[Incomplete turn — not saved]");
                eprintln!("Turn failed: {error}");
            }
        }
        // One failed request should not end the entire chat.
    }

    println!("Goodbye.");
    Ok(())
}

