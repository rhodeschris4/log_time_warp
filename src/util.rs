use anyhow::{anyhow, Result};
use chrono::{DateTime, Local, Utc};
use std::time::Duration;
use std::path::Path;

use crate::cli::Tz;

pub fn parse_duration(input: &str) -> Result<Duration> {
    humantime::parse_duration(input).map_err(|e| anyhow!("invalid duration '{input}': {e}"))
}

pub fn format_time(dt: DateTime<Utc>, tz: Tz) -> String {
    match tz {
        Tz::Utc => dt.to_rfc3339(),
        Tz::Local => dt.with_timezone(&Local).to_rfc3339(),
    }
}

pub fn is_stdin_path(path: &Path) -> bool {
    path.to_string_lossy() == "-"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn detects_stdin_path() {
        assert_eq!(is_stdin_path(&PathBuf::from("-")), true);
        assert_eq!(is_stdin_path(&PathBuf::from("examples/sample.jsonl")), false);
    }
}
