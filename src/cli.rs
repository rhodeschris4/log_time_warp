use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "logwarp", version, about = "Replay JSONL event logs as a time-warped simulation")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    Replay(ReplayArgs),
    Summary(SummaryArgs),
}

#[derive(Args, Debug, Clone)]
pub struct ReplayArgs {
    /// Path to JSONL input file
    pub file: PathBuf,

    /// Replay speed multiplier
    #[arg(long, default_value = "50.0")]
    pub speed: f64,

    /// Metrics window (e.g. 10s, 2m)
    #[arg(long, default_value = "10s")]
    pub window: String,

    /// Display timezone (UTC or local)
    #[arg(long, value_enum, default_value_t = Tz::Local)]
    pub tz: Tz,

    /// Stop after processing N events
    #[arg(long)]
    pub max_events: Option<usize>,

    /// Continue reading appended lines (best-effort)
    #[arg(long)]
    pub follow: bool,

    /// Sort events by timestamp after loading
    #[arg(long)]
    pub sort: bool,

    /// Allow reordering within this lateness window (streaming only)
    #[arg(long, default_value = "2s")]
    pub lateness: String,

    /// Max buffered events for streaming reordering
    #[arg(long, default_value_t = 2048)]
    pub reorder_buffer: usize,

    /// Highlight detection baseline window (seconds)
    #[arg(long, default_value_t = 60)]
    pub highlight_window: usize,

    /// Highlight spike threshold (mean + sigma*std)
    #[arg(long, default_value_t = 3.0)]
    pub highlight_sigma: f64,

    /// Minimum errors/sec to trigger an error highlight
    #[arg(long, default_value_t = 1.0)]
    pub highlight_error_min: f64,

    /// Highlight cooldown duration
    #[arg(long, default_value = "10s")]
    pub highlight_cooldown: String,

    /// Log format parser
    #[arg(long, value_enum, default_value_t = LogFormat::Jsonl)]
    pub format: LogFormat,

    /// Regex pattern for --format regex (must include named group ts)
    #[arg(long)]
    pub regex: Option<String>,

    /// Timestamp format for --format regex (chrono format syntax)
    #[arg(long)]
    pub ts_format: Option<String>,

    /// Default kind if regex does not include kind
    #[arg(long, default_value = "log")]
    pub kind_default: String,

    /// Export a JSON artifact on exit
    #[arg(long)]
    pub export: Option<PathBuf>,

    #[command(flatten)]
    pub filters: FilterArgs,
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tz {
    Utc,
    Local,
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    Jsonl,
    Regex,
}

#[derive(Args, Debug, Clone, Default)]
pub struct FilterArgs {
    /// Only include events matching any of these kinds
    #[arg(long = "kind")]
    pub kinds: Vec<String>,

    /// Only include events with status >= CODE
    #[arg(long)]
    pub status_min: Option<u16>,

    /// Only include events where route starts with PREFIX
    #[arg(long)]
    pub route_prefix: Option<String>,

    /// Only include events whose msg contains SUBSTRING
    #[arg(long)]
    pub grep: Option<String>,
}

#[derive(Args, Debug, Clone)]
pub struct SummaryArgs {
    /// Path to JSONL input file
    pub file: PathBuf,

    /// Metrics window (e.g. 10s, 2m)
    #[arg(long, default_value = "10s")]
    pub window: String,

    /// Display timezone (UTC or local)
    #[arg(long, value_enum, default_value_t = Tz::Local)]
    pub tz: Tz,

    /// Sort events by timestamp after loading
    #[arg(long)]
    pub sort: bool,

    /// Allow reordering within this lateness window (streaming only)
    #[arg(long, default_value = "2s")]
    pub lateness: String,

    /// Max buffered events for streaming reordering
    #[arg(long, default_value_t = 2048)]
    pub reorder_buffer: usize,

    /// Highlight detection baseline window (seconds)
    #[arg(long, default_value_t = 60)]
    pub highlight_window: usize,

    /// Highlight spike threshold (mean + sigma*std)
    #[arg(long, default_value_t = 3.0)]
    pub highlight_sigma: f64,

    /// Minimum errors/sec to trigger an error highlight
    #[arg(long, default_value_t = 1.0)]
    pub highlight_error_min: f64,

    /// Highlight cooldown duration
    #[arg(long, default_value = "10s")]
    pub highlight_cooldown: String,

    /// Output JSON instead of text
    #[arg(long)]
    pub json: bool,

    /// Include highlight timestamps in the output
    #[arg(long)]
    pub highlight_list: bool,

    /// Write JSON summary to a file
    #[arg(long)]
    pub json_out: Option<PathBuf>,

    /// Log format parser
    #[arg(long, value_enum, default_value_t = LogFormat::Jsonl)]
    pub format: LogFormat,

    /// Regex pattern for --format regex (must include named group ts)
    #[arg(long)]
    pub regex: Option<String>,

    /// Timestamp format for --format regex (chrono format syntax)
    #[arg(long)]
    pub ts_format: Option<String>,

    /// Default kind if regex does not include kind
    #[arg(long, default_value = "log")]
    pub kind_default: String,

    #[command(flatten)]
    pub filters: FilterArgs,
}
