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
    text.split_whitespace()
        .map(|word| {
            let trimmed = word.trim_matches(|character: char| {
                matches!(character, '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']')
            });
            let lower = trimmed.to_ascii_lowercase();
            if lower.starts_with("sk-") || lower.starts_with("bearer=") {
                return word.replace(trimmed, "[REDACTED]");
            }
            if let Some((name, _)) = trimmed.split_once('=') {
                if sensitive_key(name) {
                    return word.replace(trimmed, &format!("{name}=[REDACTED]"));
                }
            }
            word.to_string()
        })
        .collect::<Vec<_>>()
        .join(" ")
}
