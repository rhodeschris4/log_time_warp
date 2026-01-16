use crate::cli::FilterArgs;
use crate::highlight::{Highlight, HighlightConfig, HighlightReason};
use crate::latency::{compute_quantiles, LatencyStats};
use crate::model::Event;
use crate::util::format_time;
use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};

#[derive(Debug, Serialize, Clone)]
pub struct RouteCount {
    pub route: String,
    pub count: usize,
}

#[derive(Debug, Serialize, Clone)]
pub struct HighlightRecord {
    pub ts: String,
    pub reason: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct HighlightConfigReport {
    pub window: usize,
    pub sigma: f64,
    pub error_min: f64,
    pub cooldown_seconds: i64,
}

#[derive(Debug, Serialize, Clone)]
pub struct HighlightsReport {
    pub count: usize,
    pub throughput_spikes: usize,
    pub error_spikes: usize,
    pub first: Option<String>,
    pub last: Option<String>,
    pub list: Option<Vec<HighlightRecord>>,
    pub config: HighlightConfigReport,
}

#[derive(Debug, Serialize, Clone)]
pub struct LatencyReport {
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub mean: f64,
    pub count: usize,
}

impl From<LatencyStats> for LatencyReport {
    fn from(stats: LatencyStats) -> Self {
        Self {
            p50: stats.p50,
            p95: stats.p95,
            p99: stats.p99,
            mean: stats.mean,
            count: stats.count,
        }
    }
}

#[derive(Debug, Serialize, Clone)]
pub struct SummaryReport {
    pub total_events: usize,
    pub parse_errors: usize,
    pub filtered_events: usize,
    pub duration_seconds: f64,
    pub events_per_second: f64,
    pub peak_events_per_second: f64,
    pub peak_errors_per_second: f64,
    pub start: Option<String>,
    pub end: Option<String>,
    pub top_routes: Vec<RouteCount>,
    pub latency: Option<LatencyReport>,
    pub highlights: HighlightsReport,
}

#[derive(Debug, Serialize, Clone)]
pub struct FilterExport {
    pub kinds: Vec<String>,
    pub status_min: Option<u16>,
    pub route_prefix: Option<String>,
    pub grep: Option<String>,
}

impl From<&FilterArgs> for FilterExport {
    fn from(args: &FilterArgs) -> Self {
        Self {
            kinds: args.kinds.clone(),
            status_min: args.status_min,
            route_prefix: args.route_prefix.clone(),
            grep: args.grep.clone(),
        }
    }
}

#[derive(Debug, Serialize, Clone)]
pub struct BookmarkRecord {
    pub ts: String,
    pub label: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct ExportArtifact {
    pub filters: FilterExport,
    pub parse_errors: usize,
    pub highlights: Vec<HighlightRecord>,
    pub bookmarks: Vec<BookmarkRecord>,
    pub summary: SummaryReport,
}

pub struct SummaryAccumulator {
    window: Duration,
    window_events: VecDeque<DateTime<Utc>>,
    window_errors: VecDeque<DateTime<Utc>>,
    min_ts: Option<DateTime<Utc>>,
    max_ts: Option<DateTime<Utc>>,
    total_events: usize,
    route_counts: HashMap<String, usize>,
    latencies: Vec<f64>,
    peak_events_per_sec: f64,
    peak_errors_per_sec: f64,
}

impl SummaryAccumulator {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            window_events: VecDeque::new(),
            window_errors: VecDeque::new(),
            min_ts: None,
            max_ts: None,
            total_events: 0,
            route_counts: HashMap::new(),
            latencies: Vec::new(),
            peak_events_per_sec: 0.0,
            peak_errors_per_sec: 0.0,
        }
    }

    pub fn observe(&mut self, event: &Event) {
        self.total_events += 1;
        self.min_ts = Some(self.min_ts.map_or(event.ts, |prev| prev.min(event.ts)));
        self.max_ts = Some(self.max_ts.map_or(event.ts, |prev| prev.max(event.ts)));

        if let Some(route) = &event.route {
            *self.route_counts.entry(route.clone()).or_insert(0) += 1;
        }
        if let Some(ms) = event.ms {
            self.latencies.push(ms);
        }

        self.window_events.push_back(event.ts);
        if let Some(status) = event.status {
            if status >= 400 {
                self.window_errors.push_back(event.ts);
            }
        }

        let cutoff = event.ts - self.window;
        while self.window_events.front().is_some_and(|ts| *ts < cutoff) {
            self.window_events.pop_front();
        }
        while self.window_errors.front().is_some_and(|ts| *ts < cutoff) {
            self.window_errors.pop_front();
        }
        let window_secs = self.window.num_milliseconds().max(1) as f64 / 1000.0;
        let events_per_sec = self.window_events.len() as f64 / window_secs;
        let errors_per_sec = self.window_errors.len() as f64 / window_secs;
        if events_per_sec > self.peak_events_per_sec {
            self.peak_events_per_sec = events_per_sec;
        }
        if errors_per_sec > self.peak_errors_per_sec {
            self.peak_errors_per_sec = errors_per_sec;
        }
    }

    pub fn current_window_rates(&self) -> (f64, f64) {
        let window_secs = self.window.num_milliseconds().max(1) as f64 / 1000.0;
        (
            self.window_events.len() as f64 / window_secs,
            self.window_errors.len() as f64 / window_secs,
        )
    }

    pub fn finalize(
        mut self,
        tz: crate::cli::Tz,
        parse_errors: usize,
        filtered_events: usize,
        highlights: HighlightsReport,
    ) -> SummaryReport {
        let duration_secs = match (self.min_ts, self.max_ts) {
            (Some(start), Some(end)) => {
                let diff = end - start;
                diff.num_milliseconds().max(0) as f64 / 1000.0
            }
            _ => 0.0,
        };
        let events_per_second = if duration_secs > 0.0 {
            self.total_events as f64 / duration_secs
        } else {
            0.0
        };

        let mut top_routes: Vec<RouteCount> = self
            .route_counts
            .into_iter()
            .map(|(route, count)| RouteCount { route, count })
            .collect();
        top_routes.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.route.cmp(&b.route)));
        top_routes.truncate(10);

        let latency = compute_quantiles(&mut self.latencies).map(LatencyReport::from);

        SummaryReport {
            total_events: self.total_events,
            parse_errors,
            filtered_events,
            duration_seconds: duration_secs,
            events_per_second,
            peak_events_per_second: self.peak_events_per_sec,
            peak_errors_per_second: self.peak_errors_per_sec,
            start: self.min_ts.map(|ts| format_time(ts, tz)),
            end: self.max_ts.map(|ts| format_time(ts, tz)),
            top_routes,
            latency,
            highlights,
        }
    }
}

pub fn summarize_highlights(
    highlights: &[Highlight],
    tz: crate::cli::Tz,
    config: &HighlightConfig,
    include_list: bool,
) -> HighlightsReport {
    let mut throughput_spikes = 0usize;
    let mut error_spikes = 0usize;
    let mut first: Option<String> = None;
    let mut last: Option<String> = None;
    let mut list = Vec::new();

    for highlight in highlights {
        let ts = format_time(highlight.ts, tz);
        if first.is_none() {
            first = Some(ts.clone());
        }
        last = Some(ts.clone());
        match highlight.reason {
            HighlightReason::ThroughputSpike { .. } => throughput_spikes += 1,
            HighlightReason::ErrorSpike { .. } => error_spikes += 1,
        }
        if include_list {
            list.push(HighlightRecord {
                ts,
                reason: highlight_reason_label(&highlight.reason),
            });
        }
    }

    HighlightsReport {
        count: highlights.len(),
        throughput_spikes,
        error_spikes,
        first,
        last,
        list: if include_list { Some(list) } else { None },
        config: HighlightConfigReport {
            window: config.window,
            sigma: config.sigma,
            error_min: config.error_min,
            cooldown_seconds: config.cooldown.num_seconds(),
        },
    }
}

pub fn highlight_reason_label(reason: &HighlightReason) -> String {
    match reason {
        HighlightReason::ThroughputSpike { current, threshold } => {
            format!("throughput {:.1} > {:.1}", current, threshold)
        }
        HighlightReason::ErrorSpike { current, threshold } => {
            format!("errors {:.1} > {:.1}", current, threshold)
        }
    }
}
