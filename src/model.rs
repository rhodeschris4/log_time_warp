use anyhow::{anyhow, Result};
use chrono::{DateTime, Utc};
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct Event {
    pub ts: DateTime<Utc>,
    pub kind: String,
    pub route: Option<String>,
    pub status: Option<u16>,
    pub ms: Option<f64>,
    pub msg: Option<String>,
    pub extra: Value,
}

pub fn parse_event_line(line: &str) -> Result<Event> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("empty line"));
    }

    let value: Value = serde_json::from_str(trimmed)?;
    let mut obj = match value {
        Value::Object(map) => map,
        _ => return Err(anyhow!("expected JSON object")),
    };

    let ts_str = obj
        .remove("ts")
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .ok_or_else(|| anyhow!("missing or invalid ts"))?;
    let kind = obj
        .remove("kind")
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .ok_or_else(|| anyhow!("missing or invalid kind"))?;

    let ts = chrono::DateTime::parse_from_rfc3339(&ts_str)
        .map_err(|e| anyhow!("invalid ts: {e}"))?
        .with_timezone(&Utc);

    let route = obj
        .remove("route")
        .and_then(|v| v.as_str().map(|s| s.to_string()));
    let status = obj
        .remove("status")
        .and_then(|v| v.as_u64())
        .and_then(|n| u16::try_from(n).ok());
    let ms = obj.remove("ms").and_then(|v| v.as_f64());
    let msg = obj
        .remove("msg")
        .and_then(|v| v.as_str().map(|s| s.to_string()));

    let extra = Value::Object(obj);

    Ok(Event {
        ts,
        kind,
        route,
        status,
        ms,
        msg,
        extra,
    })
}

pub fn format_extra(extra: &Value) -> String {
    match extra {
        Value::Object(map) if map.is_empty() => String::new(),
        _ => extra.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn parse_timestamp_rfc3339() {
        let line = r#"{"ts":"2024-01-01T00:00:00Z","kind":"request"}"#;
        let event = parse_event_line(line).expect("parse event");
        assert_eq!(event.ts.to_rfc3339(), "2024-01-01T00:00:00+00:00");
    }
}
