use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::{
    env,
    error::Error,
    fs,
    io::{self, Write},
    time::Duration,
};

const URL: &str = "https://api.openai.com/v1/responses";
const DEFAULT_PROMPT: &str = include_str!("../prompts/default.txt");

fn main() -> Result<(), Box<dyn Error>> {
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
                println!("Usage: ex-agent-m04 [--demo] [--trace] [--prompt-file PATH | --no-instructions]");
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
        println!("OFFLINE DEMO — local echo, no model requests; /fail simulates an error.");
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

    println!("EX Agent M04 | model: {model} | /reset to clear history | /exit to quit");
    println!("Instructions: {}", if instructions.is_some() { "enabled" } else { "disabled" });
    if trace {
        eprintln!("Trace enabled: request/response bodies may contain private data.");
    }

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

        // Tentatively add the new user message and send the entire history.
        history.push(json!({"role": "user", "content": prompt}));
        let mut request = json!({"model": model, "input": &history, "store": false});
        // Resend the same standing instructions on every request.
        // /reset clears history only; it does not change instructions.
        if let Some(text) = &instructions {
            request["instructions"] = json!(text);
        }
        if trace {
            eprintln!("request: {request}");
        }

        let result = match &live {
            Some((client, key)) => ask_model(client, key, &request, trace),
            None if prompt == "/fail" => Err("Simulated demo request failure.".into()),
            None => Ok(format!("[DEMO] 收到：{prompt}")),
        };

        match result {
            Ok(answer) => {
                // Only successful turns become part of the conversation.
                history.push(json!({"role": "assistant", "content": &answer}));
                println!("Agent> {answer}\n");
            }
            Err(error) => {
                // Undo the tentative user message, preserving earlier turns.
                history.pop();
                eprintln!("Turn failed: {error}");
            }
        }
        // One failed request should not end the entire chat.
    }

    println!("Goodbye.");
    Ok(())
}

// Reuse the text-only HTTP and JSON parsing logic from M02.
fn ask_model(
    client: &Client,
    key: &str,
    request: &Value,
    trace: bool,
) -> Result<String, Box<dyn Error>> {
    let response = client.post(URL).bearer_auth(key).json(request).send()?;
    let status = response.status();
    let body = response.text()?;
    if trace {
        eprintln!("HTTP status: {status}");
        eprintln!("response: {}", body.replace(key, "[REDACTED]"));
    }
    if !status.is_success() {
        return Err(format!("HTTP {status}; use --trace to inspect the response.").into());
    }

    let response: Value = serde_json::from_str(&body)?;
    if response["status"].as_str() != Some("completed") {
        return Err(format!("Response is not completed: {}", response["status"]).into());
    }

    let text = extract_text(&response);
    if text.is_empty() {
        return Err("Response contains no output_text.".into());
    }
    Ok(text)
}

fn extract_text(response: &Value) -> String {
    let mut parts = Vec::new();
    for item in response["output"].as_array().into_iter().flatten() {
        if item["type"].as_str() != Some("message") {
            continue;
        }
        for part in item["content"].as_array().into_iter().flatten() {
            if part["type"].as_str() == Some("output_text") {
                if let Some(text) = part["text"].as_str() {
                    parts.push(text);
                }
            }
        }
    }
    parts.join("\n")
}
