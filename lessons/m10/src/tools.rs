//! Three concrete local tools and the M06 response-call parser.
use crate::registry::{Tool, ToolDefinition, ToolResult, object_schema};
use serde_json::{json, Value};
use std::error::Error;

#[derive(Debug)]
pub struct ToolCall {
    pub call_id: String,
    pub name: String,
    pub arguments: String,
}

// Extract only from a successful final response, never from a delta or done event.
pub fn extract_call(response: &Value) -> Result<Option<ToolCall>, Box<dyn Error>> {
    if response["status"].as_str() != Some("completed") {
        return Err("Cannot extract tools from an incomplete response.".into());
    }
    let items = response["output"].as_array().ok_or("Missing output array.")?;
    let mut call = None;
    for item in items {
        if item["type"].as_str() != Some("function_call") {
            continue;
        }
        if call.is_some() {
            return Err("M10 supports at most one function call per response.".into());
        }
        if let Some(status) = item["status"].as_str() {
            if status != "completed" {
                return Err("Function call has not completed.".into());
            }
        }
        let required_string = |field: &str| -> Result<String, Box<dyn Error>> {
            item[field].as_str().filter(|s| !s.is_empty()).map(str::to_owned)
                .ok_or_else(|| format!("Invalid function_call field: {field}").into())
        };
        call = Some(ToolCall {
            call_id: required_string("call_id")?,
            name: required_string("name")?,
            arguments: required_string("arguments")?,
        });
    }
    Ok(call)
}

pub struct AddTool;
pub struct MultiplyTool;
pub struct UppercaseTool;

fn integer_parameters() -> Value {
    object_schema(&[("a", "integer", "First integer"), ("b", "integer", "Second integer")])
}

// Keep concrete tools simple. Registry validates shape and types first.
fn pair(args: &Value) -> Result<(i64, i64), Box<dyn Error>> {
    let a = args["a"].as_i64().ok_or("a must be an i64.")?;
    let b = args["b"].as_i64().ok_or("b must be an i64.")?;
    Ok((a, b))
}

impl Tool for AddTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new("add", "Add two signed 64-bit integers.", integer_parameters())
    }

    fn execute(&self, args: &Value) -> ToolResult {
        let (a, b) = pair(args)?;
        let value = a.checked_add(b).ok_or("Integer addition overflow.")?;
        Ok(json!(value))
    }
}

impl Tool for MultiplyTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new("multiply", "Multiply two signed 64-bit integers.", integer_parameters())
    }

    fn execute(&self, args: &Value) -> ToolResult {
        let (a, b) = pair(args)?;
        let value = a.checked_mul(b).ok_or("Integer multiplication overflow.")?;
        Ok(json!(value))
    }
}

impl Tool for UppercaseTool {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition::new("uppercase", "Convert a string to Unicode uppercase.",
            object_schema(&[("text", "string", "Text to convert")]))
    }

    fn execute(&self, args: &Value) -> ToolResult {
        let text = args["text"].as_str().ok_or("text must be a string.")?;
        Ok(json!(text.to_uppercase()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concrete_tools_return_json_values() {
        assert_eq!(AddTool.execute(&json!({"a":100,"b":200})).unwrap(), 300);
        assert_eq!(MultiplyTool.execute(&json!({"a":6,"b":7})).unwrap(), 42);
        assert_eq!(UppercaseTool.execute(&json!({"text":"Rust ß"})).unwrap(), "RUST SS");
        assert!(AddTool.execute(&json!({"a":i64::MAX,"b":1})).is_err());
        assert!(MultiplyTool.execute(&json!({"a":i64::MIN,"b":-1})).is_err());
    }

    #[test]
    fn final_response_extracts_call_without_text() {
        let response = json!({"status":"completed","output":[
            {"type":"reasoning"},
            {"type":"function_call","id":"fc_1","call_id":"call_1","name":"multiply",
                "arguments":"{\"a\":6,\"b\":7}","status":"completed"}
        ]});
        let call = extract_call(&response).unwrap().unwrap();
        assert_eq!(call.call_id, "call_1");
        assert_eq!(call.name, "multiply");
    }

    #[test]
    fn rejects_incomplete_malformed_or_multiple_calls() {
        let good = json!({"type":"function_call","name":"add","call_id":"call_1",
            "arguments":"{\"a\":1,\"b\":2}","status":"completed"});
        assert!(extract_call(&json!({"status":"incomplete","output":[good]})).is_err());
        assert!(extract_call(&json!({"status":"completed","output":[good,good]})).is_err());
        let bad = json!({"type":"function_call","name":"add","arguments":"{}"});
        assert!(extract_call(&json!({"status":"completed","output":[bad]})).is_err());
        let pending = json!({"type":"function_call","name":"add","call_id":"call_1",
            "arguments":"{}","status":"in_progress"});
        assert!(extract_call(&json!({"status":"completed","output":[pending]})).is_err());
        assert!(extract_call(&json!({"status":"completed","output":[]})).unwrap().is_none());
    }
}
