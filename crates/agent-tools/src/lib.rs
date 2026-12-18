//! Trusted native pure tools. Files, processes and network actions are deliberately absent.
use agent_core::ToolExecutor;
use agent_protocol::{ToolCall, ToolDefinition, ToolResult};
use serde::{
    de::{MapAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub trait PureTool: Send + Sync {
    fn definition(&self) -> ToolDefinition;
    fn execute(&self, arguments: &Value) -> Result<Value, String>;
}
struct Entry {
    definition: ToolDefinition,
    tool: Box<dyn PureTool>,
}
#[derive(Default)]
pub struct ToolRegistry {
    tools: BTreeMap<String, Entry>,
}
impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with_builtins() -> Self {
        let mut registry = Self::new();
        for operation in [Operation::Add, Operation::Multiply, Operation::Uppercase] {
            registry
                .register(Box::new(Builtin(operation)))
                .expect("static builtin schema is valid");
        }
        registry
    }
    pub fn register(&mut self, tool: Box<dyn PureTool>) -> Result<(), String> {
        let definition = tool.definition();
        if definition.name.is_empty()
            || definition.name.len() > 64
            || !definition
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(
                "tool name must contain 1–64 ASCII letters, digits, underscores or hyphens".into(),
            );
        }
        if definition.description.trim().is_empty() {
            return Err("tool description is required".into());
        }
        validate_schema(&definition.input_schema)?;
        if self.tools.contains_key(&definition.name) {
            return Err("tool name already registered".into());
        }
        self.tools
            .insert(definition.name.clone(), Entry { definition, tool });
        Ok(())
    }
}
impl ToolExecutor for ToolRegistry {
    fn definitions(&self) -> Vec<ToolDefinition> {
        self.tools.values().map(|e| e.definition.clone()).collect()
    }
    fn execute(&self, call: &ToolCall) -> ToolResult {
        let result = (|| {
            let entry = self
                .tools
                .get(&call.name)
                .ok_or_else(|| "tool is not registered".to_owned())?;
            let mut decoder = serde_json::Deserializer::from_str(&call.arguments);
            let arguments = StrictArguments::deserialize(&mut decoder)
                .map_err(|_| "arguments must be a JSON object with unique keys".to_owned())?;
            decoder
                .end()
                .map_err(|_| "arguments contain trailing data".to_owned())?;
            let arguments = Value::Object(arguments.0.into_iter().collect());
            validate_arguments(&entry.definition.input_schema, &arguments)?;
            entry.tool.execute(&arguments)
        })();
        match result {
            Ok(output) => ToolResult {
                call_id: call.id.clone(),
                name: call.name.clone(),
                is_error: false,
                output,
            },
            Err(message) => ToolResult::failure(call, message),
        }
    }
}
struct StrictArguments(BTreeMap<String, Value>);
impl<'de> Deserialize<'de> for StrictArguments {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor;
        impl<'de> Visitor<'de> for ObjectVisitor {
            type Value = StrictArguments;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object with unique keys")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut values = BTreeMap::new();
                while let Some((key, value)) = map.next_entry::<String, Value>()? {
                    if values.insert(key, value).is_some() {
                        return Err(serde::de::Error::custom("duplicate argument key"));
                    }
                }
                Ok(StrictArguments(values))
            }
        }
        deserializer.deserialize_map(ObjectVisitor)
    }
}
fn validate_schema(schema: &Value) -> Result<(), String> {
    let object = schema.as_object().ok_or("schema must be an object")?;
    if object
        .keys()
        .any(|k| !["type", "properties", "required", "additionalProperties"].contains(&k.as_str()))
        || schema["type"] != "object"
        || schema["additionalProperties"] != false
    {
        return Err("only strict flat object schemas are supported in M11–M15".into());
    }
    let properties = schema["properties"]
        .as_object()
        .ok_or("schema properties are required")?;
    let required = schema["required"]
        .as_array()
        .ok_or("schema required array is required")?;
    let required: std::collections::BTreeSet<_> = required
        .iter()
        .map(|v| v.as_str().ok_or("required names must be strings"))
        .collect::<Result<_, _>>()?;
    if required.len() != properties.len()
        || !properties.keys().all(|k| required.contains(k.as_str()))
        || schema["required"].as_array().unwrap().len() != required.len()
    {
        return Err("all properties must be required exactly once".into());
    }
    for property in properties.values() {
        let fields = property
            .as_object()
            .ok_or("property schema must be an object")?;
        if fields
            .keys()
            .any(|k| !["type", "description"].contains(&k.as_str()))
            || !matches!(property["type"].as_str(), Some("integer" | "string"))
        {
            return Err("unsupported property schema; only integer/string types and descriptions are supported".into());
        }
        if let Some(description) = fields.get("description") {
            if !description.is_string() {
                return Err("property description must be a string".into());
            }
        }
    }
    Ok(())
}
fn validate_arguments(schema: &Value, args: &Value) -> Result<(), String> {
    let props = schema["properties"].as_object().unwrap();
    let values = args.as_object().ok_or("arguments must be an object")?;
    if values.len() != props.len() || values.keys().any(|key| !props.contains_key(key)) {
        return Err("arguments contain missing or additional fields".into());
    }
    for (name, property) in props {
        let value = &values[name];
        match property["type"].as_str() {
            Some("integer") if value.as_i64().is_some() => {}
            Some("string") if value.is_string() => {}
            _ => return Err(format!("argument {name} has invalid type or integer range")),
        }
    }
    Ok(())
}
enum Operation {
    Add,
    Multiply,
    Uppercase,
}
struct Builtin(Operation);
impl PureTool for Builtin {
    fn definition(&self) -> ToolDefinition {
        let (name, description, properties, required) = match self.0 {
            Operation::Add => (
                "add",
                "Add two signed 64-bit integers.",
                json!({"a":{"type":"integer"},"b":{"type":"integer"}}),
                json!(["a", "b"]),
            ),
            Operation::Multiply => (
                "multiply",
                "Multiply two signed 64-bit integers.",
                json!({"a":{"type":"integer"},"b":{"type":"integer"}}),
                json!(["a", "b"]),
            ),
            Operation::Uppercase => (
                "uppercase",
                "Convert text to Unicode uppercase.",
                json!({"text":{"type":"string"}}),
                json!(["text"]),
            ),
        };
        ToolDefinition {
            name: name.into(),
            description: description.into(),
            input_schema: json!({"type":"object","properties":properties,"required":required,"additionalProperties":false}),
        }
    }
    fn execute(&self, args: &Value) -> Result<Value, String> {
        match self.0 {
            Operation::Uppercase => {
                Ok(json!({"text": args["text"].as_str().unwrap().to_uppercase()}))
            }
            Operation::Add | Operation::Multiply => {
                let a = args["a"].as_i64().unwrap();
                let b = args["b"].as_i64().unwrap();
                let value = if matches!(self.0, Operation::Add) {
                    a.checked_add(b)
                } else {
                    a.checked_mul(b)
                };
                Ok(json!({"value":value.ok_or("signed 64-bit arithmetic overflow")?}))
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn call(name: &str, args: &str) -> ToolCall {
        ToolCall {
            id: "c1".into(),
            name: name.into(),
            arguments: args.into(),
        }
    }
    #[test]
    fn strict_validation_overflow_unknown_and_unicode() {
        let registry = ToolRegistry::with_builtins();
        for args in [
            r#"{"a":1,"a":2,"b":3}"#,
            r#"{"a":"1","b":2}"#,
            r#"{"a":1,"b":2,"extra":0}"#,
            r#"{"a":1}"#,
            "[]",
            r#"{"a":9223372036854775807,"b":1}"#,
        ] {
            assert!(registry.execute(&call("add", args)).is_error, "{args}");
        }
        assert!(registry.execute(&call("shell", "{}")).is_error);
        assert_eq!(
            registry
                .execute(&call("uppercase", r#"{"text":"Straße 你好"}"#))
                .output["text"],
            "STRASSE 你好"
        );
        assert_eq!(
            registry
                .execute(&call("multiply", r#"{"a":300,"b":2}"#))
                .output["value"],
            600
        );
    }
    #[test]
    fn schema_rejects_unsupported_constraints_and_duplicate_registration() {
        let mut registry = ToolRegistry::with_builtins();
        assert!(registry
            .register(Box::new(Builtin(Operation::Add)))
            .is_err());
        let mut schema = Builtin(Operation::Add).definition().input_schema;
        schema["properties"]["a"]["minimum"] = json!(0);
        assert!(validate_schema(&schema).is_err());
    }
}
