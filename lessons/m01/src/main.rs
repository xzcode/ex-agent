use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::{env, error::Error, time::Duration};

const URL: &str = "https://api.openai.com/v1/responses";
const DEMO: &str = include_str!("../fixtures/response.json");

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    let demo = args.len() == 1 && args[0] == "--demo";
    let prompt = if args.is_empty() || demo {
        "用一句话解释什么是 AI Agent。".to_owned()
    } else {
        args.join(" ")
    };
    let model = env::var("OPENAI_MODEL").unwrap_or_else(|_| "gpt-6-luna".into());
    let request = json!({
        "model": model,
        "input": prompt,
        "store": false
    });

    println!("POST {URL}");
    println!("Request JSON (no credentials):\n{request:#}");

    let body = if demo {
        println!("OFFLINE DEMO — fictional response; no HTTP request.");
        DEMO.to_owned()
    } else {
        let key = env::var("OPENAI_API_KEY")
            .map_err(|_| "Set OPENAI_API_KEY locally, or run with --demo.")?;
        let client = Client::builder().timeout(Duration::from_secs(120)).build()?;
        let response = client
            .post(URL)
            .bearer_auth(key)
            .json(&request)
            .send()?;
        let status = response.status();
        let body = response.text()?;
        println!("HTTP status: {status}");
        if !status.is_success() {
            eprintln!("API error body:\n{body}");
            return Err(format!("HTTP request failed: {status}").into());
        }
        body
    };

    println!("Raw response JSON:\n{body}");
    let response: Value = serde_json::from_str(&body)?;
    if response["status"].as_str() != Some("completed") {
        return Err(format!("Response is not completed: {}", response["status"]).into());
    }
    let text = extract_text(&response);
    if text.is_empty() {
        return Err("Response contains no output_text; inspect the raw JSON.".into());
    }
    println!("\nAssistant:\n{text}");
    println!("\nUsage:\n{:#}", response["usage"]);
    Ok(())
}

// Responses API output is an array; not every item is a text message.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_text_and_skips_non_message_items() {
        let response: Value = serde_json::from_str(DEMO).unwrap();
        assert_eq!(
            extract_text(&response),
            "AI Agent 是可以利用模型和工具自主完成任务的程序。\n它不只是回答问题。"
        );
    }
}
