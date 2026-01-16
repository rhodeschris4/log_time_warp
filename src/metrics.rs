use crate::model::Event;
use chrono::{DateTime, Duration, Utc};
use std::collections::{HashMap, VecDeque};

#[derive(Debug, Clone)]
pub struct SlidingWindow {
    window: Duration,
    events: VecDeque<DateTime<Utc>>,
    error_events: VecDeque<DateTime<Utc>>,
    route_events: VecDeque<(DateTime<Utc>, Option<String>)>,
    route_counts: HashMap<String, usize>,
}

impl SlidingWindow {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            events: VecDeque::new(),
            error_events: VecDeque::new(),
            route_events: VecDeque::new(),
            route_counts: HashMap::new(),
        }
    }

    pub fn observe(&mut self, event: &Event) {
        self.events.push_back(event.ts);
        self.route_events
            .push_back((event.ts, event.route.clone()));
        if let Some(status) = event.status {
            if status >= 400 {
                self.error_events.push_back(event.ts);
            }
        }
        if let Some(route) = &event.route {
            *self.route_counts.entry(route.clone()).or_insert(0) += 1;
        }
    }

    pub fn evict_old(&mut self, now: DateTime<Utc>) {
        let cutoff = now - self.window;
        while self.events.front().is_some_and(|ts| *ts < cutoff) {
            self.events.pop_front();
        }
        while self.error_events.front().is_some_and(|ts| *ts < cutoff) {
            self.error_events.pop_front();
        }
        while self
            .route_events
            .front()
            .is_some_and(|(ts, _)| *ts < cutoff)
        {
            if let Some((_, route)) = self.route_events.pop_front() {
                if let Some(route) = route {
                    if let Some(count) = self.route_counts.get_mut(&route) {
                        *count = count.saturating_sub(1);
                        if *count == 0 {
                            self.route_counts.remove(&route);
                        }
                    }
                }
            }
        }
    }

    pub fn throughput(&self) -> f64 {
        if self.window.num_milliseconds() <= 0 {
            return 0.0;
        }
        let secs = self.window.num_milliseconds() as f64 / 1000.0;
        self.events.len() as f64 / secs
    }

    pub fn error_rate(&self) -> f64 {
        if self.window.num_milliseconds() <= 0 {
            return 0.0;
        }
        let secs = self.window.num_milliseconds() as f64 / 1000.0;
        self.error_events.len() as f64 / secs
    }

    pub fn window_seconds(&self) -> f64 {
        if self.window.num_milliseconds() <= 0 {
            return 0.0;
        }
        self.window.num_milliseconds() as f64 / 1000.0
    }

    pub fn error_count(&self) -> usize {
        self.error_events.len()
    }

    pub fn top_routes(&self, n: usize) -> Vec<(String, usize)> {
        let mut items: Vec<(String, usize)> = self
            .route_counts
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        items.truncate(n);
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};
    use pretty_assertions::assert_eq;

    fn event_at(ts: DateTime<Utc>, route: Option<&str>, status: Option<u16>) -> Event {
        Event {
            ts,
            kind: "request".to_string(),
            route: route.map(|s| s.to_string()),
            status,
            ms: None,
            msg: None,
            extra: serde_json::json!({}),
        }
    }

    #[test]
    fn evicts_old_events() {
        let window = Duration::seconds(10);
        let mut metrics = SlidingWindow::new(window);
        let t0 = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();

        metrics.observe(&event_at(t0, Some("/"), Some(200)));
        metrics.observe(&event_at(t0 + Duration::seconds(5), Some("/"), Some(500)));
        metrics.observe(&event_at(t0 + Duration::seconds(11), Some("/health"), Some(200)));

        metrics.evict_old(t0 + Duration::seconds(11));
        assert_eq!(metrics.error_count(), 1);
        assert_eq!(
            metrics.top_routes(5),
            vec![("/".to_string(), 1), ("/health".to_string(), 1)]
        );

        metrics.evict_old(t0 + Duration::seconds(21));
        assert_eq!(metrics.error_count(), 0);
        assert_eq!(
            metrics.top_routes(5),
            vec![("/health".to_string(), 1)]
        );
    }
}
