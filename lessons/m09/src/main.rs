mod sse;
mod streaming;
mod tools;
mod registry;
mod feedback;

use registry::ToolRegistry;
use tools::{AddTool, MultiplyTool, UppercaseTool};

use reqwest::Client;
use streaming::{demo_next, ask_model};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    env,
    error::Error,
    fs,
    io::{self, Write},
    time::Duration,
};

const DEFAULT_PROMPT: &str = include_str!("../prompts/default.txt");

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut max_steps = 12_usize;
    let mut demo = false;
    let mut trace = false;
    let mut prompt_file = None;
    let mut no_instructions = false;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => demo = true,
            "--trace" => trace = true,
            "--max-steps" => {
                max_steps = args.next().ok_or("--max-steps requires a positive integer.")?
                    .parse::<usize>().map_err(|_| "--max-steps requires a positive integer.")?;
                if max_steps == 0 {
                    return Err("--max-steps must be greater than zero.".into());
                }
            }
            "--prompt-file" => {
                prompt_file = Some(args.next().ok_or("--prompt-file requires a path.")?);
            }
            "--no-instructions" => no_instructions = true,
            "--help" | "-h" => {
                println!("Usage: ex-agent-m09 [--demo] [--trace] [--max-steps N] [--prompt-file PATH | --no-instructions]");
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
        println!("OFFLINE DEMO — fictional SSE/usage, real local tools. /chain, /recover, /loop, /duplicate, /tool, /multiply, /uppercase, /bad-tool, /unknown-tool, /tool-interrupt, /feedback-fail, /fail, /interrupt.");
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

    println!("EX Agent M09 | model: {model} | /tools to list | /reset to clear history | /exit to quit");
    println!("Max model requests per turn: {max_steps}");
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
    let mut request_number = 0_u64;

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

        // Each user turn can contain an arbitrary sequence of model calls,
        // bounded by a configurable request budget.
        let checkpoint = history.len();
        history.push(json!({"role": "user", "content": prompt}));
        let mut request = json!({
            "model": model, "store": false, "stream": true,
            "include": ["reasoning.encrypted_content"],
            "tools": &wire_tools, "tool_choice": "auto", "parallel_tool_calls": false
        });
        if let Some(text) = &instructions {
            request["instructions"] = json!(text);
        }

        let result: Result<(), Box<dyn Error>> = async {
            let mut seen_calls = HashSet::new();
            // Prevent re-executing a call ID already present in committed history.
            for item in &history[..checkpoint] {
                if item["type"] == "function_call_output" {
                    if let Some(id) = item["call_id"].as_str() {
                        seen_calls.insert(id.to_owned());
                    }
                }
            }

            // The INNER loop is the Agent Loop; the OUTER loop is user input.
            for step in 1..=max_steps {
                request["input"] = json!(&history);
                if trace {
                    eprintln!("request: {request}");
                }
                println!("[Step {step}/{max_steps}] Model request");
                print!("Agent> ");
                io::stdout().flush()?;
                request_number += 1;
                let answer = match &live {
                    Some((client, key)) => ask_model(client, key, &request, trace).await?,
                    None => demo_next(prompt, step, history.last(), trace, request_number)?,
                };
                println!();
                println!("Usage: {}", answer.usage);
                history.extend(answer.output);

                // A completed model response is not a completed agent turn
                // when the response still contains a tool call.
                let Some(call) = answer.call else {
                    println!("[Agent turn finished — {step} model request(s)]");
                    return Ok(());
                };

                // Reserve a subsequent model request to consume the result.
                // Never execute a new tool on the last allowed model request.
                if step == max_steps {
                    return Err(format!(
                        "Model request budget exhausted ({max_steps}); pending tool not executed."
                    ).into());
                }
                if !seen_calls.insert(call.call_id.clone()) {
                    return Err(format!("Duplicate call_id {}; tool not executed again.", call.call_id).into());
                }

                println!("Tool request: {} | call_id: {}", call.name, call.call_id);
                let tool_result = registry.execute(&call);
                match &tool_result {
                    Ok(value) => println!("Tool result: {value}"),
                    Err(error) => eprintln!("Tool rejected: {error}"),
                }
                history.push(feedback::output_item(&call, tool_result));
                // Continue with tool_choice=auto and the updated history.
                // A new call may be a different tool or a corrected attempt.
            }
            Err("Agent loop ended without a final response.".into())
        }.await;

        if let Err(error) = result {
            history.truncate(checkpoint);
            println!("\n[Incomplete turn — not saved]");
            eprintln!("Turn failed: {error}");
        }
        // One failed request should not end the entire chat.
    }

    println!("Goodbye.");
    Ok(())
}

