use crate::cli::Tz;
use crate::highlight::{Highlight, HighlightConfig, HighlightDetector, HighlightReason};
use crate::latency::{LatencyStats, LatencyWindow};
use crate::metrics::SlidingWindow;
use crate::model::{format_extra, Event};
use crate::util::format_time;
use chrono::{DateTime, Duration, Utc};
use std::collections::VecDeque;
use std::time::{Duration as StdDuration, Instant};

#[derive(Debug)]
pub struct App {
    pub file_name: String,
    pub sim_time: DateTime<Utc>,
    pub start_time: DateTime<Utc>,
    pub speed: f64,
    pub speed_override: Option<f64>,
    pub paused: bool,
    pub parse_errors: usize,
    pub processed: usize,
    pub metrics: SlidingWindow,
    pub latency_window: LatencyWindow,
    pub recent: VecDeque<String>,
    pub throughput_samples: VecDeque<u64>,
    pub throughput_max: u64,
    pub tz: Tz,
    pub show_help: bool,
    pub highlights: Vec<Highlight>,
    pub highlight_index: Option<usize>,
    pub bookmarks: Vec<Bookmark>,
    pub bookmark_overlay: bool,
    pub bookmark_selected: usize,
    pub recent_scroll_from_end: usize,
    max_recent: usize,
    max_samples: usize,
    window: Duration,
    last_sample: Instant,
    status_message: Option<String>,
    status_message_until: Option<Instant>,
    highlight_detector: HighlightDetector,
    highlight_config: HighlightConfig,
    awaiting_highlight: bool,
}

#[derive(Debug, Clone)]
pub struct Bookmark {
    pub ts: DateTime<Utc>,
    pub label: String,
}

impl App {
    pub fn new(
        file_name: String,
        start_time: DateTime<Utc>,
        window: Duration,
        tz: Tz,
        speed: f64,
        highlight_config: HighlightConfig,
    ) -> Self {
        let max_samples = window_sample_capacity(window);
        Self {
            file_name,
            sim_time: start_time,
            start_time,
            speed,
            speed_override: None,
            paused: false,
            parse_errors: 0,
            processed: 0,
            metrics: SlidingWindow::new(window),
            latency_window: LatencyWindow::new(window),
            recent: VecDeque::new(),
            throughput_samples: VecDeque::new(),
            throughput_max: 0,
            tz,
            show_help: false,
            highlights: Vec::new(),
            highlight_index: None,
            bookmarks: Vec::new(),
            bookmark_overlay: false,
            bookmark_selected: 0,
            recent_scroll_from_end: 0,
            max_recent: 500,
            max_samples,
            window,
            last_sample: Instant::now(),
            status_message: None,
            status_message_until: None,
            highlight_detector: HighlightDetector::new(highlight_config.clone()),
            highlight_config,
            awaiting_highlight: false,
        }
    }

    pub fn set_parse_errors(&mut self, count: usize) {
        self.parse_errors = count;
    }

    pub fn toggle_pause(&mut self) {
        self.paused = !self.paused;
    }

    pub fn toggle_help(&mut self) {
        self.show_help = !self.show_help;
    }

    pub fn adjust_speed(&mut self, factor: f64) {
        let next = (self.speed * factor).clamp(0.1, 1_000_000.0);
        self.speed = next;
    }

    pub fn effective_speed(&self) -> f64 {
        self.speed_override.unwrap_or(self.speed)
    }

    pub fn set_speed_override(&mut self, speed: Option<f64>) {
        self.speed_override = speed;
    }

    pub fn advance_sim_time(&mut self, delta: Duration) {
        self.sim_time = self.sim_time + delta;
    }

    pub fn on_event(&mut self, event: &Event) {
        self.processed += 1;
        self.metrics.observe(event);
        if let Some(ms) = event.ms {
            self.latency_window.observe(event.ts, ms);
        }
        let line = self.format_recent_event(event);
        self.recent.push_back(line);
        if self.recent_scroll_from_end > 0 {
            self.recent_scroll_from_end += 1;
        }
        while self.recent.len() > self.max_recent {
            self.recent.pop_front();
        }
    }

    pub fn tick(&mut self) {
        self.metrics.evict_old(self.sim_time);
        self.latency_window.evict_old(self.sim_time);
        if self.paused {
            return;
        }
        if self.last_sample.elapsed() >= StdDuration::from_secs(1) {
            let throughput = self.metrics.throughput().round().max(0.0) as u64;
            self.throughput_samples.push_back(throughput);
            while self.throughput_samples.len() > self.max_samples {
                self.throughput_samples.pop_front();
            }
            self.update_throughput_max(throughput);
            if let Some(highlight) = self.highlight_detector.observe(
                self.sim_time,
                self.metrics.throughput(),
                self.metrics.error_rate(),
            ) {
                self.highlights.push(highlight);
                let idx = self.highlights.len() - 1;
                self.highlight_index.get_or_insert(idx);
                if self.awaiting_highlight {
                    self.highlight_index = Some(idx);
                    self.awaiting_highlight = false;
                    self.set_speed_override(None);
                    self.paused = true;
                    self.set_message("paused at highlight");
                }
            }
            self.last_sample = Instant::now();
        }
        if let Some(until) = self.status_message_until {
            if Instant::now() >= until {
                self.status_message = None;
                self.status_message_until = None;
            }
        }
    }

    pub fn reset(&mut self) {
        self.sim_time = self.start_time;
        self.paused = false;
        self.processed = 0;
        self.metrics = SlidingWindow::new(self.window);
        self.latency_window = LatencyWindow::new(self.window);
        self.recent.clear();
        self.throughput_samples.clear();
        self.throughput_max = 0;
        self.recent_scroll_from_end = 0;
        self.last_sample = Instant::now();
        self.highlights.clear();
        self.highlight_index = None;
        self.bookmarks.clear();
        self.bookmark_overlay = false;
        self.bookmark_selected = 0;
        self.status_message = None;
        self.status_message_until = None;
        self.highlight_detector = HighlightDetector::new(self.highlight_config.clone());
        self.awaiting_highlight = false;
    }

    pub fn reset_for_seek(&mut self, sim_time: DateTime<Utc>, processed: usize) {
        self.sim_time = sim_time;
        self.paused = false;
        self.processed = processed;
        self.metrics = SlidingWindow::new(self.window);
        self.latency_window = LatencyWindow::new(self.window);
        self.recent.clear();
        self.throughput_samples.clear();
        self.throughput_max = 0;
        self.recent_scroll_from_end = 0;
        self.last_sample = Instant::now();
    }

    pub fn scroll_recent_up(&mut self, lines: usize) {
        self.recent_scroll_from_end = self.recent_scroll_from_end.saturating_add(lines);
    }

    pub fn scroll_recent_down(&mut self, lines: usize) {
        self.recent_scroll_from_end = self.recent_scroll_from_end.saturating_sub(lines);
    }

    pub fn scroll_recent_end(&mut self) {
        self.recent_scroll_from_end = 0;
    }

    pub fn scroll_recent_home(&mut self) {
        self.recent_scroll_from_end = self.recent.len();
    }

    fn update_throughput_max(&mut self, current: u64) {
        if current > self.throughput_max {
            self.throughput_max = current;
            return;
        }
        if self.throughput_max == 0 {
            return;
        }
        let decayed = (self.throughput_max as f64 * 0.98).ceil() as u64;
        self.throughput_max = decayed.max(1);
    }

    pub fn set_message(&mut self, message: impl Into<String>) {
        self.status_message = Some(message.into());
        self.status_message_until = Some(Instant::now() + StdDuration::from_secs(3));
    }

    pub fn highlight_summary(&self) -> (String, String) {
        let total = self.highlights.len();
        if total == 0 {
            return ("none".to_string(), "no highlights".to_string());
        }
        let idx = self.highlight_index.unwrap_or(total - 1).min(total - 1);
        let highlight = &self.highlights[idx];
        let reason = match &highlight.reason {
            HighlightReason::ThroughputSpike { current, threshold } => {
                format!("throughput {:.1} > {:.1}", current, threshold)
            }
            HighlightReason::ErrorSpike { current, threshold } => {
                format!("errors {:.1} > {:.1}", current, threshold)
            }
        };
        let label = format!("{}/{}", idx + 1, total);
        let ts = format_time(highlight.ts, self.tz);
        (label, format!("{ts} ({reason})"))
    }

    pub fn jump_next_highlight(&mut self) -> Option<Highlight> {
        let total = self.highlights.len();
        if total == 0 {
            return None;
        }
        let next = match self.highlight_index {
            Some(idx) if idx + 1 < total => idx + 1,
            Some(idx) => idx,
            None => 0,
        };
        self.highlight_index = Some(next);
        self.highlights.get(next).cloned()
    }

    pub fn jump_prev_highlight(&mut self) -> Option<Highlight> {
        let total = self.highlights.len();
        if total == 0 {
            return None;
        }
        let prev = match self.highlight_index {
            Some(idx) if idx > 0 => idx - 1,
            Some(idx) => idx,
            None => 0,
        };
        self.highlight_index = Some(prev);
        self.highlights.get(prev).cloned()
    }

    pub fn current_highlight(&self) -> Option<Highlight> {
        let idx = self.highlight_index?;
        self.highlights.get(idx).cloned()
    }

    pub fn status_message(&self) -> Option<&str> {
        self.status_message.as_deref()
    }

    pub fn latency_stats(&self) -> Option<LatencyStats> {
        self.latency_window.stats()
    }

    pub fn add_bookmark(&mut self) {
        let next = self.bookmarks.len() + 1;
        let label = format!("bookmark-{next}");
        self.bookmarks.push(Bookmark {
            ts: self.sim_time,
            label,
        });
        self.bookmark_selected = self.bookmark_selected.min(self.bookmarks.len().saturating_sub(1));
    }

    pub fn toggle_bookmark_overlay(&mut self) {
        self.bookmark_overlay = !self.bookmark_overlay;
    }

    pub fn bookmark_up(&mut self) {
        if self.bookmarks.is_empty() {
            return;
        }
        self.bookmark_selected = self.bookmark_selected.saturating_sub(1);
    }

    pub fn bookmark_down(&mut self) {
        if self.bookmarks.is_empty() {
            return;
        }
        self.bookmark_selected =
            (self.bookmark_selected + 1).min(self.bookmarks.len().saturating_sub(1));
    }

    pub fn selected_bookmark(&self) -> Option<Bookmark> {
        self.bookmarks.get(self.bookmark_selected).cloned()
    }

    pub fn delete_selected_bookmark(&mut self) -> Option<Bookmark> {
        if self.bookmarks.is_empty() {
            return None;
        }
        let removed = self.bookmarks.remove(self.bookmark_selected);
        if self.bookmark_selected >= self.bookmarks.len() && !self.bookmarks.is_empty() {
            self.bookmark_selected = self.bookmarks.len() - 1;
        }
        Some(removed)
    }

    pub fn set_awaiting_highlight(&mut self, waiting: bool) {
        self.awaiting_highlight = waiting;
    }

    pub fn awaiting_highlight(&self) -> bool {
        self.awaiting_highlight
    }

    fn format_recent_event(&self, event: &Event) -> String {
        let mut parts = Vec::new();
        parts.push(format_time(event.ts, self.tz));
        parts.push(event.kind.clone());
        if let Some(route) = &event.route {
            parts.push(format!("route={route}"));
        }
        if let Some(status) = event.status {
            parts.push(format!("status={status}"));
        }
        if let Some(ms) = event.ms {
            parts.push(format!("ms={ms:.1}"));
        }
        if let Some(msg) = &event.msg {
            parts.push(format!("msg={msg}"));
        } else {
            let extra = format_extra(&event.extra);
            if !extra.is_empty() {
                parts.push(extra);
            }
        }
        parts.join(" ")
    }
}

fn window_sample_capacity(window: Duration) -> usize {
    let ms = window.num_milliseconds().max(1);
    let secs = ((ms + 999) / 1000) as usize;
    secs.clamp(1, 600)
}
