//! Translate a local tool result into the Responses API's feedback item.
use crate::{registry::ToolResult, tools::ToolCall};
use serde_json::{json, Value};

pub fn output_item(call: &ToolCall, result: ToolResult) -> Value {
    // This envelope is our application convention, not an OpenAI requirement.
    let payload = match result {
        Ok(value) => json!({"ok":true,"value":value}),
        Err(error) => json!({"ok":false,"error":error.to_string()}),
    };
    json!({
        "type":"function_call_output",
        "call_id":&call.call_id,
        // OpenAI accepts a string containing JSON (or other text).
        "output":payload.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn call() -> ToolCall {
        ToolCall { call_id:"call_123".into(), name:"add".into(), arguments:"{}".into() }
    }

    #[test]
    fn successful_output_is_correlated_and_serialized_as_string() {
        let item = output_item(&call(), Ok(json!(300)));
        assert_eq!(item["type"], "function_call_output");
        assert_eq!(item["call_id"], "call_123");
        assert_eq!(serde_json::from_str::<Value>(item["output"].as_str().unwrap()).unwrap(),
            json!({"ok":true,"value":300}));
    }

    #[test]
    fn failures_are_feedback_not_invented_results() {
        let item = output_item(&call(), Err("Invalid argument".into()));
        assert_eq!(item["call_id"], "call_123");
        assert_eq!(serde_json::from_str::<Value>(item["output"].as_str().unwrap()).unwrap(),
            json!({"ok":false,"error":"Invalid argument"}));
    }
}
