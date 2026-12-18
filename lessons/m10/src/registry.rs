//! Tool metadata, registration, validation and dynamic dispatch.
//! A teaching subset of JSON Schema, not a general-purpose validator.
use crate::tools::ToolCall;
use serde_json::{json, Map, Value};
use std::{collections::{hash_map::Entry, HashMap, HashSet}, error::Error};

pub type ToolResult = Result<Value, Box<dyn Error>>;

pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

impl ToolDefinition {
    pub fn new(name: &str, description: &str, input_schema: Value) -> Self {
        Self { name: name.into(), description: description.into(), input_schema }
    }
}

// A common interface for different concrete Rust types.
pub trait Tool {
    fn definition(&self) -> ToolDefinition;
    fn execute(&self, args: &Value) -> ToolResult;
}

// Store the metadata once, alongside the implementation.
struct RegisteredTool {
    definition: ToolDefinition,
    implementation: Box<dyn Tool>,
}

#[derive(Default)]
pub struct ToolRegistry {
    tools: HashMap<String, RegisteredTool>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, tool: impl Tool + 'static) -> Result<(), Box<dyn Error>> {
        let definition = tool.definition();
        if definition.name.is_empty() || definition.name.len() > 64 ||
            !definition.name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
            return Err("Tool name must contain 1–64 ASCII letters, digits, underscores or hyphens.".into());
        }
        if definition.description.trim().is_empty() {
            return Err("Tool description must not be empty.".into());
        }
        validate_schema(&definition.input_schema)?;
        match self.tools.entry(definition.name.clone()) {
            Entry::Occupied(entry) => Err(format!("Duplicate tool: {}", entry.key()).into()),
            Entry::Vacant(entry) => {
                entry.insert(RegisteredTool { definition, implementation: Box::new(tool) });
                Ok(())
            }
        }
    }

    pub fn definitions(&self) -> Vec<&ToolDefinition> {
        let mut definitions: Vec<_> = self.tools.values().map(|entry| &entry.definition).collect();
        // HashMap iteration order is unspecified. Stable ordering aids inspection.
        definitions.sort_by(|a, b| a.name.cmp(&b.name));
        definitions
    }

    pub fn execute(&self, call: &ToolCall) -> ToolResult {
        let entry = self.tools.get(&call.name)
            .ok_or_else(|| format!("Unknown tool: {}", call.name))?;
        let args: Value = serde_json::from_str(&call.arguments)?;
        validate_arguments(&entry.definition.input_schema, &args)?;
        entry.implementation.execute(&args)
    }
}

// The internal definition is independent of OpenAI's outer wire format.
// This function is just a small conversion, not a full provider abstraction.
pub fn openai_definition(definition: &ToolDefinition) -> Value {
    json!({
        "type": "function",
        "name": &definition.name,
        "description": &definition.description,
        "parameters": &definition.input_schema,
        "strict": true
    })
}

pub fn object_schema(fields: &[(&str, &str, &str)]) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();
    for &(name, kind, description) in fields {
        properties.insert(name.into(), json!({"type":kind,"description":description}));
        required.push(name);
    }
    json!({
        "type":"object",
        "properties":properties,
        "required":required,
        "additionalProperties":false
    })
}

// Explicitly refuse schemas this lesson cannot validate. Only flat objects,
// all fields required, no extras, with string or signed i64 values.
fn validate_schema(schema: &Value) -> Result<(), Box<dyn Error>> {
    let root = schema.as_object().ok_or("Schema must be an object.")?;
    if root.len() != 4 || schema["type"] != "object" || schema["additionalProperties"] != false {
        return Err("Unsupported schema: expected a strict flat object.".into());
    }
    let properties = schema["properties"].as_object().ok_or("Missing schema properties.")?;
    let required = schema["required"].as_array().ok_or("Missing schema required array.")?;
    let mut names = HashSet::new();
    for name in required {
        let name = name.as_str().ok_or("Required field name must be a string.")?;
        if !properties.contains_key(name) || !names.insert(name) {
            return Err("Invalid or duplicate required field.".into());
        }
    }
    if names.len() != properties.len() {
        return Err("M07 requires every property to be required.".into());
    }
    for property in properties.values() {
        let object = property.as_object().ok_or("Property schema must be an object.")?;
        if !matches!(property["type"].as_str(), Some("integer" | "string"))
            || object.keys().any(|key| key != "type" && key != "description")
            || property.get("description").is_some_and(|value| !value.is_string()) {
            return Err("Unsupported property schema: only integer/string and description.".into());
        }
    }
    Ok(())
}

fn validate_arguments(schema: &Value, args: &Value) -> Result<(), Box<dyn Error>> {
    let object = args.as_object().ok_or("Arguments must be a JSON object.")?;
    let properties = schema["properties"].as_object().ok_or("Invalid registered schema.")?;
    // At registration we already ensured every property is required.
    for (name, property) in properties {
        let value = object.get(name).ok_or_else(|| format!("Missing argument: {name}"))?;
        let valid = match property["type"].as_str() {
            Some("integer") => value.as_i64().is_some(),
            Some("string") => value.is_string(),
            _ => false,
        };
        if !valid {
            return Err(format!("Invalid argument {name}: expected {}.", property["type"]).into());
        }
    }
    for name in object.keys() {
        if !properties.contains_key(name) {
            return Err(format!("Unexpected argument: {name}").into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{AddTool, MultiplyTool, UppercaseTool};
    use std::{cell::Cell, rc::Rc};

    fn registry() -> ToolRegistry {
        let mut registry = ToolRegistry::new();
        registry.register(UppercaseTool).unwrap();
        registry.register(MultiplyTool).unwrap();
        registry.register(AddTool).unwrap();
        registry
    }

    fn call(name: &str, arguments: &str) -> ToolCall {
        ToolCall { call_id:"call_test".into(), name:name.into(), arguments:arguments.into() }
    }

    #[test]
    fn dispatches_different_concrete_types_and_return_values() {
        let registry = registry();
        assert_eq!(registry.execute(&call("add", r#"{"a":100,"b":200}"#)).unwrap(), 300);
        assert_eq!(registry.execute(&call("multiply", r#"{"a":6,"b":7}"#)).unwrap(), 42);
        assert_eq!(registry.execute(&call("uppercase", r#"{"text":"Rust"}"#)).unwrap(), "RUST");
    }

    #[test]
    fn duplicate_is_rejected_without_replacing_original() {
        struct Replacement;
        impl Tool for Replacement {
            fn definition(&self) -> ToolDefinition { AddTool.definition() }
            fn execute(&self, _: &Value) -> ToolResult { Ok(json!(999)) }
        }
        let mut registry = registry();
        assert!(registry.register(Replacement).is_err());
        assert_eq!(registry.definitions().len(), 3);
        assert_eq!(registry.execute(&call("add", r#"{"a":1,"b":2}"#)).unwrap(), 3);
    }

    #[test]
    fn stable_definitions_convert_to_openai_wire_format() {
        let registry = registry();
        let definitions = registry.definitions();
        let names: Vec<_> = definitions.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, vec!["add","multiply","uppercase"]);
        let wire = openai_definition(definitions[2]);
        assert_eq!(wire["type"], "function");
        assert_eq!(wire["strict"], true);
        assert_eq!(wire["parameters"], definitions[2].input_schema);
        assert_eq!(wire["parameters"]["properties"]["text"]["type"], "string");
    }

    #[test]
    fn invalid_arguments_unknown_tools_and_overflow_are_rejected() {
        let registry = registry();
        for args in ["bad json","[]","{}",r#"{"a":1}"#,r#"{"a":1,"b":2,"c":3}"#,
                     r#"{"a":"1","b":2}"#,r#"{"a":1.5,"b":2}"#,
                     r#"{"a":9223372036854775808,"b":0}"#,
                     r#"{"a":9223372036854775807,"b":1}"#] {
            assert!(registry.execute(&call("add", args)).is_err(), "{args}");
        }
        assert!(registry.execute(&call("multiply", r#"{"a":9223372036854775807,"b":2}"#)).is_err());
        assert!(registry.execute(&call("uppercase", r#"{"text":123}"#)).is_err());
        assert!(registry.execute(&call("shell", "{}")).is_err());
    }

    #[test]
    fn validation_runs_before_the_implementation() {
        struct Counter(Rc<Cell<u32>>);
        impl Tool for Counter {
            fn definition(&self) -> ToolDefinition {
                ToolDefinition::new("counter", "Test counter", object_schema(&[("text","string","Input")]))
            }
            fn execute(&self, _: &Value) -> ToolResult {
                self.0.set(self.0.get()+1);
                Ok(json!("called"))
            }
        }
        let count = Rc::new(Cell::new(0));
        let mut registry = ToolRegistry::new();
        registry.register(Counter(count.clone())).unwrap();
        assert!(registry.execute(&call("counter", r#"{"text":1}"#)).is_err());
        assert_eq!(count.get(), 0);
        assert_eq!(registry.execute(&call("counter", r#"{"text":"ok"}"#)).unwrap(), "called");
        assert_eq!(count.get(), 1);
    }

    #[test]
    fn rejects_unsupported_schema_at_registration() {
        struct Unsupported;
        impl Tool for Unsupported {
            fn definition(&self) -> ToolDefinition {
                ToolDefinition::new("unsupported","Test unsupported",object_schema(&[("a","array","List")]))
            }
            fn execute(&self, _: &Value) -> ToolResult { Ok(json!(null)) }
        }
        let mut registry = ToolRegistry::new();
        assert!(registry.register(Unsupported).is_err());
        assert!(registry.definitions().is_empty());
    }

    #[test]
    fn optional_fields_and_unhandled_constraints_are_rejected() {
        let mut schema = object_schema(&[("a","integer","Value")]);
        schema["required"] = json!([]);
        assert!(validate_schema(&schema).is_err());
        let mut schema = object_schema(&[("a","integer","Value")]);
        schema["properties"]["a"]["minimum"] = json!(0);
        assert!(validate_schema(&schema).is_err());
    }
}
