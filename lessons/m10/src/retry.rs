//! Retry only known temporary pre-stream failures; never replay consumed SSE.
use serde_json::Value;
use std::{error::Error, fmt, time::{Duration, SystemTime, UNIX_EPOCH}};

#[derive(Debug)]
pub struct ModelFailure {
    message: String,
    // Some means retryable, with a minimum delay. None means do not retry.
    pub retry_after: Option<Duration>,
    pub usage: Option<Value>,
}
impl ModelFailure {
    pub fn transient(message: impl Into<String>, hint:Duration) -> Self {
        Self { message:message.into(),retry_after:Some(hint),usage:None }
    }
    pub fn terminal(message: impl Into<String>, usage:Option<Value>) -> Self {
        Self { message:message.into(),retry_after:None,usage }
    }
    pub fn http(status:u16, retry_after:Option<&str>, body:&str) -> Self {
        let data:Value = serde_json::from_str(body).unwrap_or(Value::Null);
        let code = data["error"]["code"].as_str().unwrap_or("");
        // A 429 can be a billing failure, not a temporary rate limit.
        let retryable = match status {
            429 => matches!(code,"rate_limit_exceeded"|"slow_down"),
            500|502|503|504 => true,
            _ => false,
        };
        if !retryable {
            let reason = match code {
                "insufficient_quota"|"credit_balance_exhausted"|"project_spend_limit_exceeded"|
                "organization_spend_limit_exceeded"|"api_key_spend_limit_exceeded"|
                "organization_usage_limit_exceeded" => format!("HTTP {status}: {code}"),
                _ => format!("HTTP {status}; not classified as retryable"),
            };
            return Self::terminal(reason,None);
        }
        let hint = match retry_after {
            None => Duration::ZERO,
            Some(value) => match value.trim().parse::<u64>() {
                Ok(seconds) if seconds <= 60 => Duration::from_secs(seconds),
                _ => return Self::terminal(format!(
                    "HTTP {status}; Retry-After unsupported or exceeds the 60s teaching policy; no retry"),None),
            },
        };
        Self::transient(format!("HTTP {status}: temporary failure"),hint)
    }
}
impl fmt::Display for ModelFailure {
    fn fmt(&self,f:&mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(&self.message) }
}
impl Error for ModelFailure {}

pub fn backoff(retry_index:u64, hint:Duration) -> Duration {
    // Small exponential backoff + jitter, without another crate.
    let millis = 250 * (1_u64 << retry_index.min(4));
    let jitter = SystemTime::now().duration_since(UNIX_EPOCH)
        .unwrap_or_default().subsec_nanos() as u64 % 100;
    Duration::from_millis(millis+jitter).max(hint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transient_http_and_rate_limit_errors_are_distinguished_from_quota() {
        for status in [500,502,503,504] {
            assert!(ModelFailure::http(status,None,"").retry_after.is_some());
        }
        for code in ["rate_limit_exceeded","slow_down"] {
            let body = serde_json::json!({"error":{"code":code}}).to_string();
            assert!(ModelFailure::http(429,None,&body).retry_after.is_some());
        }
        for code in ["insufficient_quota","credit_balance_exhausted","project_spend_limit_exceeded","unknown"] {
            let body = serde_json::json!({"error":{"code":code}}).to_string();
            assert!(ModelFailure::http(429,None,&body).retry_after.is_none());
        }
        for status in [400,401,403,404] {
            assert!(ModelFailure::http(status,None,"").retry_after.is_none());
        }
    }

    #[test]
    fn retry_after_is_respected_or_request_is_not_retried() {
        let failure = ModelFailure::http(503,Some("10"),"");
        assert_eq!(failure.retry_after,Some(Duration::from_secs(10)));
        assert!(backoff(0,failure.retry_after.unwrap())>=Duration::from_secs(10));
        for header in ["61","invalid","Wed, 21 Oct 2026 07:28:00 GMT"] {
            assert!(ModelFailure::http(503,Some(header),"").retry_after.is_none());
        }
        assert!(backoff(1,Duration::ZERO)>=Duration::from_millis(500));
    }
}
