use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentEvent {
    pub event_type: String,
    pub payload: Value,
}

impl AgentEvent {
    pub fn new(event_type: impl Into<String>, payload: Value) -> Self {
        Self {
            event_type: event_type.into(),
            payload: redact_value(payload),
        }
    }

    pub fn redacted(mut self) -> Self {
        self.payload = redact_value(self.payload);
        self
    }
}

fn redact_value(value: Value) -> Value {
    match value {
        Value::Object(values) => Value::Object(
            values
                .into_iter()
                .map(|(key, value)| {
                    let value = if sensitive_key(&key) {
                        Value::String("[REDACTED]".to_string())
                    } else {
                        redact_value(value)
                    };
                    (key, value)
                })
                .collect(),
        ),
        Value::Array(values) => Value::Array(values.into_iter().map(redact_value).collect()),
        Value::String(value) => Value::String(redact_text(&value)),
        value => value,
    }
}

fn sensitive_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase().replace('-', "_");
    matches!(
        key.as_str(),
        "authorization"
            | "cookie"
            | "credentials"
            | "password"
            | "private_key"
            | "secret"
            | "token"
    ) || key.ends_with("_api_key")
        || key.ends_with("_access_key")
        || key.ends_with("_secret")
        || key.ends_with("_token")
}

pub(crate) fn redact_text(text: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        if !matches!(value, Value::String(_)) {
            return serde_json::to_string(&redact_value(value))
                .unwrap_or_else(|_| "[REDACTED]".to_string());
        }
    }
    let mut redact_next = false;
    text.split_whitespace()
        .map(|word| {
            let trimmed = word.trim_matches(|character: char| {
                matches!(character, '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']')
            });
            let lower = trimmed.to_ascii_lowercase();
            if redact_next {
                let keep_redacting = lower == "bearer" || lower == "bearer:";
                redact_next = keep_redacting;
                return word.replace(trimmed, "[REDACTED]");
            }
            if lower.starts_with("sk-") || lower.starts_with("bearer=") {
                return word.replace(trimmed, "[REDACTED]");
            }
            if let Some((name, value)) = trimmed.split_once('=') {
                if sensitive_key(name) {
                    return word.replace(trimmed, &format!("{name}=[REDACTED]"));
                }
                if let Ok(value) = serde_json::from_str::<Value>(value) {
                    if !matches!(value, Value::String(_)) {
                        let redacted = serde_json::to_string(&redact_value(value))
                            .unwrap_or_else(|_| "[REDACTED]".to_string());
                        return word.replace(trimmed, &format!("{name}={redacted}"));
                    }
                }
            }
            if let Some((name, value)) = trimmed.split_once(':') {
                if sensitive_key(name) {
                    if value.is_empty() {
                        redact_next = true;
                        return word.to_string();
                    }
                    return word.replace(trimmed, &format!("{name}:[REDACTED]"));
                }
            }
            if lower == "bearer" || lower == "bearer:" {
                redact_next = true;
                return word.replace(trimmed, "[REDACTED]");
            }
            word.to_string()
        })
        .collect::<Vec<_>>()
        .join(" ")
}
