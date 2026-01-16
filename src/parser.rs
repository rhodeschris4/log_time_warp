use crate::cli::{LogFormat, ReplayArgs, SummaryArgs};
use crate::model::{parse_event_line, Event};
use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, NaiveDateTime, Utc};
use regex::Regex;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct EventParser {
    format: LogFormat,
    regex: Option<Regex>,
    ts_format: Option<String>,
    kind_default: String,
}

impl EventParser {
    pub fn for_replay(args: &ReplayArgs) -> Result<Self> {
        Self::new(args.format, args.regex.clone(), args.ts_format.clone(), args.kind_default.clone())
    }

    pub fn for_summary(args: &SummaryArgs) -> Result<Self> {
        Self::new(args.format, args.regex.clone(), args.ts_format.clone(), args.kind_default.clone())
    }

    pub fn jsonl_default() -> Self {
        Self {
            format: LogFormat::Jsonl,
            regex: None,
            ts_format: None,
            kind_default: "log".to_string(),
        }
    }

    pub fn new(
        format: LogFormat,
        regex: Option<String>,
        ts_format: Option<String>,
        kind_default: String,
    ) -> Result<Self> {
        let regex = match format {
            LogFormat::Jsonl => None,
            LogFormat::Regex => {
                let pattern = regex.ok_or_else(|| anyhow!("--regex is required for --format regex"))?;
                Some(Regex::new(&pattern).context("invalid --regex pattern")?)
            }
        };
        Ok(Self {
            format,
            regex,
            ts_format,
            kind_default,
        })
    }

    pub fn parse_line(&self, line: &str) -> Result<Event> {
        match self.format {
            LogFormat::Jsonl => parse_event_line(line),
            LogFormat::Regex => self.parse_regex(line.trim_end()),
        }
    }

    fn parse_regex(&self, line: &str) -> Result<Event> {
        let regex = self.regex.as_ref().ok_or_else(|| anyhow!("regex parser not configured"))?;
        let caps = regex
            .captures(line)
            .ok_or_else(|| anyhow!("line did not match regex"))?;

        let ts_raw = caps
            .name("ts")
            .map(|m| m.as_str())
            .ok_or_else(|| anyhow!("regex must capture a 'ts' group"))?;
        let ts = self.parse_ts(ts_raw)?;

        let kind = caps
            .name("kind")
            .map(|m| m.as_str().to_string())
            .unwrap_or_else(|| self.kind_default.clone());

        let route = caps.name("route").map(|m| m.as_str().to_string());
        let status = caps
            .name("status")
            .and_then(|m| m.as_str().parse::<u16>().ok());
        let ms = caps
            .name("ms")
            .and_then(|m| m.as_str().parse::<f64>().ok());
        let msg = caps.name("msg").map(|m| m.as_str().to_string());

        let mut extra = serde_json::Map::new();
        for name in regex.capture_names().flatten() {
            if matches!(name, "ts" | "kind" | "route" | "status" | "ms" | "msg") {
                continue;
            }
            if let Some(value) = caps.name(name).map(|m| m.as_str()) {
                extra.insert(name.to_string(), Value::String(value.to_string()));
            }
        }

        Ok(Event {
            ts,
            kind,
            route,
            status,
            ms,
            msg,
            extra: Value::Object(extra),
        })
    }

    fn parse_ts(&self, raw: &str) -> Result<DateTime<Utc>> {
        if let Some(fmt) = &self.ts_format {
            if let Ok(dt) = DateTime::parse_from_str(raw, fmt) {
                return Ok(dt.with_timezone(&Utc));
            }
            let naive = NaiveDateTime::parse_from_str(raw, fmt)
                .with_context(|| format!("invalid ts '{}' for format '{}'", raw, fmt))?;
            return Ok(DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc));
        }
        let dt = DateTime::parse_from_rfc3339(raw)
            .with_context(|| format!("invalid ts '{}': expected RFC3339 or set --ts-format", raw))?;
        Ok(dt.with_timezone(&Utc))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn parse_regex_line() {
        let parser = EventParser::new(
            LogFormat::Regex,
            Some(r"^\[(?P<ts>[^\]]+)\] (?P<kind>\w+) (?P<msg>.+)$".to_string()),
            Some("%Y-%m-%d %H:%M:%S".to_string()),
            "log".to_string(),
        )
        .expect("parser");
        let event = parser
            .parse_line("[2024-01-01 00:00:01] job_start started")
            .expect("parse");
        assert_eq!(event.kind, "job_start");
        assert_eq!(event.msg.as_deref(), Some("started"));
        assert_eq!(event.ts.to_rfc3339(), "2024-01-01T00:00:01+00:00");
    }
}
