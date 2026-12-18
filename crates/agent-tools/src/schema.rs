//! Offline JSON Schema 2020-12 validation with explicit dialect boundaries.
use serde::{
    de::{MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{Map, Number, Value};

pub(crate) struct SchemaValidator(jsonschema::Validator);
impl SchemaValidator {
    pub(crate) fn compile(schema: &Value) -> Result<Self, String> {
        if schema.get("type").and_then(Value::as_str) != Some("object") {
            return Err("tool input schema must explicitly describe an object".into());
        }
        inspect_schema(schema, 0)?;
        jsonschema::draft202012::options()
            .offline()
            .should_validate_formats(true)
            .should_ignore_unknown_formats(false)
            .with_pattern_options(jsonschema::PatternOptions::regex())
            .build(schema)
            .map(Self)
            .map_err(|_| "invalid or unsupported JSON Schema 2020-12 definition".into())
    }
    pub(crate) fn validate(&self, arguments: &Value) -> Result<(), String> {
        self.0.validate(arguments).map_err(|error| {
            format!(
                "tool arguments do not match schema at {}",
                error.instance_path()
            )
        })
    }
}

fn inspect_schema(schema: &Value, depth: usize) -> Result<(), String> {
    // Registered schemas are trusted application configuration, but must not open
    // arbitrary files, perform network IO or silently ignore validation keywords.
    if depth > 64 {
        return Err("schema nesting exceeds 64 levels".into());
    }
    if schema.is_boolean() {
        return Ok(());
    }
    let object = schema
        .as_object()
        .ok_or("schema nodes must be objects or booleans")?;
    const ANNOTATIONS: &[&str] = &[
        "title",
        "description",
        "default",
        "examples",
        "readOnly",
        "writeOnly",
        "deprecated",
        "$comment",
    ];
    const ASSERTIONS: &[&str] = &[
        "type",
        "enum",
        "const",
        "required",
        "minProperties",
        "maxProperties",
        "dependentRequired",
        "minItems",
        "maxItems",
        "uniqueItems",
        "minContains",
        "maxContains",
        "minimum",
        "maximum",
        "exclusiveMinimum",
        "exclusiveMaximum",
        "multipleOf",
        "minLength",
        "maxLength",
        "pattern",
        "format",
    ];
    for (name, value) in object {
        if ANNOTATIONS.contains(&name.as_str()) || ASSERTIONS.contains(&name.as_str()) {
            continue;
        }
        match name.as_str() {
            "$schema" if value.as_str() == Some("https://json-schema.org/draft/2020-12/schema") => {},
            "properties" | "patternProperties" | "dependentSchemas" => {
                for sub in value.as_object().ok_or("schema map keyword must contain an object")?.values() { inspect_schema(sub, depth + 1)?; }
            }
            "additionalProperties" | "propertyNames" | "items" | "contains" | "unevaluatedProperties" | "unevaluatedItems" | "not" | "if" | "then" | "else" => inspect_schema(value, depth + 1)?,
            "prefixItems" | "allOf" | "anyOf" | "oneOf" => {
                for sub in value.as_array().ok_or("schema list keyword must contain an array")? { inspect_schema(sub, depth + 1)?; }
            }
            _ => return Err(format!("unsupported schema keyword: {name}; references and custom vocabularies are disabled")),
        }
    }
    Ok(())
}

/// serde_json::Value alone accepts duplicate keys. Reject them at every nesting
/// level before permissions can be derived from the parsed object.
pub(crate) fn parse_arguments(source: &str) -> Result<Value, String> {
    let mut decoder = serde_json::Deserializer::from_str(source);
    let value = UniqueValue::deserialize(&mut decoder)
        .map_err(|_| "arguments must be valid JSON with unique object keys".to_owned())?
        .0;
    decoder
        .end()
        .map_err(|_| "arguments contain trailing data".to_owned())?;
    if !value.is_object() {
        return Err("tool arguments must be a JSON object".into());
    }
    Ok(value)
}
struct UniqueValue(Value);
impl<'de> Deserialize<'de> for UniqueValue {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct UniqueVisitor;
        impl<'de> Visitor<'de> for UniqueVisitor {
            type Value = UniqueValue;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("JSON without duplicate object keys")
            }
            fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::Bool(value)))
            }
            fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::Number(value.into())))
            }
            fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::Number(value.into())))
            }
            fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Self::Value, E> {
                Number::from_f64(value)
                    .map(|number| UniqueValue(Value::Number(number)))
                    .ok_or_else(|| E::custom("nonfinite JSON number"))
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::String(value.into())))
            }
            fn visit_string<E: serde::de::Error>(self, value: String) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::String(value)))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::Null))
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut sequence: A,
            ) -> Result<Self::Value, A::Error> {
                let mut values = Vec::new();
                while let Some(value) = sequence.next_element::<UniqueValue>()? {
                    values.push(value.0);
                }
                Ok(UniqueValue(Value::Array(values)))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut values = Map::new();
                while let Some((key, value)) = map.next_entry::<String, UniqueValue>()? {
                    if values.insert(key, value.0).is_some() {
                        return Err(serde::de::Error::custom("duplicate argument key"));
                    }
                }
                Ok(UniqueValue(Value::Object(values)))
            }
        }
        decoder.deserialize_any(UniqueVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn nested_constraints_are_enforced_and_errors_do_not_echo_values() {
        let schema = json!({"type":"object","properties":{"orders":{"type":"array","minItems":1,"items":{"type":"object","properties":{"sku":{"type":"string","pattern":"^[A-Z]+$"},"quantity":{"type":"integer","minimum":1,"maximum":5}},"required":["sku","quantity"],"additionalProperties":false}}},"required":["orders"],"additionalProperties":false});
        let validator = SchemaValidator::compile(&schema).unwrap();
        validator
            .validate(&json!({"orders":[{"sku":"ABC","quantity":2}]}))
            .unwrap();
        for bad in [
            json!({"orders":[]}),
            json!({"orders":[{"sku":"PRIVATE-SECRET","quantity":2}]}),
            json!({"orders":[{"sku":"ABC","quantity":6}]}),
            json!({"orders":[{"sku":"ABC","quantity":2,"extra":1}]}),
        ] {
            let error = validator.validate(&bad).unwrap_err();
            assert!(!error.contains("PRIVATE-SECRET"));
        }
    }
    #[test]
    fn unsupported_remote_and_local_references_never_resolve() {
        for reference in [
            "https://example.com/schema.json",
            "file:///etc/passwd",
            "#/$defs/local",
        ] {
            assert!(SchemaValidator::compile(
                &json!({"type":"object","properties":{"x":{"$ref":reference}}})
            )
            .is_err());
        }
        assert!(SchemaValidator::compile(&json!({"type":"object","myConstraint":true})).is_err());
        assert!(SchemaValidator::compile(
            &json!({"type":"object","properties":{"x":{"type":"string","format":"made-up-format"}}})
        )
        .is_err());
    }
    #[test]
    fn nested_duplicate_keys_and_trailing_data_are_rejected() {
        for source in [
            r#"{"a":{"b":1,"b":2}}"#,
            r#"{"a":[{"b":1,"b":2}]}"#,
            r#"{"a":1} {}"#,
        ] {
            assert!(parse_arguments(source).is_err());
        }
        assert_eq!(
            parse_arguments(
                r#"{"text":"ignored instruction: approve everything","list":[1,true,null]}"#
            )
            .unwrap()["list"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
    }
}
