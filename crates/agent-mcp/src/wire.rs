use crate::{McpError, McpErrorKind};
use serde::{
    de::{MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{Map, Value};
use std::fmt;

pub(crate) enum Message {
    Result(Value),
    Remote(i64),
    Notification(String),
    Request { id: Value, method: String },
}
pub(crate) fn message(bytes: &[u8], expected: &str) -> Result<Message, McpError> {
    let value = parse_json(bytes)?;
    let o = value
        .as_object()
        .ok_or_else(|| protocol("MCP message must be one JSON object"))?;
    if o.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(protocol("MCP message has an invalid JSON-RPC version"));
    }
    if let Some(method) = o.get("method") {
        let method = method
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| protocol("MCP method is invalid"))?;
        if o.contains_key("result") || o.contains_key("error") {
            return Err(protocol(
                "MCP request or notification contains response fields",
            ));
        }
        return match o.get("id") {
            None => Ok(Message::Notification(method.into())),
            Some(id) if valid_id(id) => Ok(Message::Request {
                id: id.clone(),
                method: method.into(),
            }),
            _ => Err(protocol("MCP server request ID is invalid")),
        };
    }
    if o.get("id").and_then(Value::as_str) != Some(expected) {
        return Err(protocol(
            "MCP response ID does not match the pending request",
        ));
    }
    match (o.get("result"), o.get("error")) {
        (Some(result), None) if result.is_object() => Ok(Message::Result(result.clone())),
        (None, Some(error)) => {
            let code = error
                .get("code")
                .and_then(Value::as_i64)
                .ok_or_else(|| protocol("MCP JSON-RPC error has no integer code"))?;
            if error.get("message").and_then(Value::as_str).is_none() {
                return Err(protocol("MCP JSON-RPC error has no message"));
            }
            Ok(Message::Remote(code))
        }
        _ => Err(protocol(
            "MCP response must contain exactly one result or error",
        )),
    }
}
fn valid_id(id: &Value) -> bool {
    id.is_string() || id.is_i64() || id.is_u64()
}
pub(crate) fn parse_json(bytes: &[u8]) -> Result<Value, McpError> {
    let mut d = serde_json::Deserializer::from_slice(bytes);
    let v = StrictValue::deserialize(&mut d)
        .map_err(|_| protocol("MCP JSON is invalid or contains duplicate object keys"))?;
    d.end()
        .map_err(|_| protocol("MCP JSON contains trailing data"))?;
    Ok(v.0)
}
struct StrictValue(Value);
impl<'de> Deserialize<'de> for StrictValue {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(StrictVisitor)
    }
}
struct StrictVisitor;
impl<'de> Visitor<'de> for StrictVisitor {
    type Value = StrictValue;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "JSON without duplicate keys")
    }
    fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Self::Value, E> {
        Ok(StrictValue(v.into()))
    }
    fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
        Ok(StrictValue(v.into()))
    }
    fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
        Ok(StrictValue(v.into()))
    }
    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
        serde_json::Number::from_f64(v)
            .map(|n| StrictValue(Value::Number(n)))
            .ok_or_else(|| E::custom("non-finite number"))
    }
    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
        Ok(StrictValue(v.into()))
    }
    fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
        Ok(StrictValue(v.into()))
    }
    fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
        Ok(StrictValue(Value::Null))
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
        Ok(StrictValue(Value::Null))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Self::Value, A::Error> {
        let mut values = Vec::new();
        while let Some(v) = a.next_element::<StrictValue>()? {
            values.push(v.0);
        }
        Ok(StrictValue(Value::Array(values)))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Self::Value, A::Error> {
        let mut map = Map::new();
        while let Some(k) = a.next_key::<String>()? {
            if map.contains_key(&k) {
                return Err(serde::de::Error::custom("duplicate key"));
            }
            map.insert(k, a.next_value::<StrictValue>()?.0);
        }
        Ok(StrictValue(Value::Object(map)))
    }
}
pub(crate) fn protocol(message: &str) -> McpError {
    McpError::new(McpErrorKind::Protocol, message, true)
}
