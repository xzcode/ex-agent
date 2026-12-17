//! The first custom tool. No registry, reflection or dynamic code execution.
use serde_json::{json, Value};
use std::error::Error;

// This JSON describes the function to the model; it does not execute it.
pub fn add_definition() -> Value {
    json!({
        "type": "function",
        "name": "add",
        "description": "Add two signed 64-bit integers. Use this when the user asks to add two integers.",
        "parameters": {
            "type": "object",
            "properties": {
                "a": {"type":"integer", "description":"First integer"},
                "b": {"type":"integer", "description":"Second integer"}
            },
            "required": ["a", "b"],
            "additionalProperties": false
        },
        "strict": true
    })
}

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
            return Err("M06 supports at most one function call per response.".into());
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

fn add(a: i64, b: i64) -> Option<i64> {
    a.checked_add(b)
}

// The model's output is untrusted input. Only this fixed function is allowed.
pub fn execute_add(call: &ToolCall) -> Result<i64, Box<dyn Error>> {
    if call.name != "add" {
        return Err("Unknown tool; only add is allowed.".into());
    }
    let arguments: Value = serde_json::from_str(&call.arguments)?;
    let obj = arguments.as_object().ok_or("Arguments must be a JSON object.")?;
    if obj.len() != 2 || !obj.contains_key("a") || !obj.contains_key("b") {
        return Err("Expected exactly two fields: a and b.".into());
    }
    let a = arguments["a"].as_i64().ok_or("a must be a signed 64-bit integer.")?;
    let b = arguments["b"].as_i64().ok_or("b must be a signed 64-bit integer.")?;
    add(a, b).ok_or_else(|| "Integer addition overflow.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, args: &str) -> ToolCall {
        ToolCall { call_id: "call_test".into(), name: name.into(), arguments: args.into() }
    }

    #[test]
    fn real_local_calculation() {
        assert_eq!(execute_add(&call("add", r#"{"a":100,"b":200}"#)).unwrap(), 300);
        assert_eq!(execute_add(&call("add", r#"{"a":-4,"b":2}"#)).unwrap(), -2);
    }

    #[test]
    fn invalid_arguments_are_rejected() {
        for args in [
            "not json", "[]", r#"{"a":1}"#, r#"{"a":1,"b":2,"c":3}"#,
            r#"{"a":"1","b":2}"#, r#"{"a":1.5,"b":2}"#,
            r#"{"a":9223372036854775808,"b":2}"#,
            r#"{"a":9223372036854775807,"b":1}"#
        ] {
            assert!(execute_add(&call("add", args)).is_err(), "args={args}");
        }
        assert!(execute_add(&call("shell", r#"{"a":1,"b":2}"#)).is_err());
    }

    #[test]
    fn final_response_extracts_call_without_text() {
        let response = json!({"status":"completed","output":[
            {"type":"reasoning"},
            {"type":"function_call","id":"fc_1","call_id":"call_1","name":"add",
                "arguments":"{\"a\":100,\"b\":200}","status":"completed"}
        ]});
        let extracted = extract_call(&response).unwrap().unwrap();
        assert_eq!(extracted.call_id, "call_1");
        assert_eq!(execute_add(&extracted).unwrap(), 300);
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
