use chrono::{DateTime, Duration, Utc};
use std::collections::VecDeque;

#[derive(Debug, Clone)]
pub struct LatencyStats {
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub mean: f64,
    pub count: usize,
}

#[derive(Debug, Clone)]
pub struct LatencyWindow {
    window: Duration,
    samples: VecDeque<(DateTime<Utc>, f64)>,
}

impl LatencyWindow {
    pub fn new(window: Duration) -> Self {
        Self {
            window,
            samples: VecDeque::new(),
        }
    }

    pub fn observe(&mut self, ts: DateTime<Utc>, ms: f64) {
        self.samples.push_back((ts, ms));
    }

    pub fn evict_old(&mut self, now: DateTime<Utc>) {
        let cutoff = now - self.window;
        while self.samples.front().is_some_and(|(ts, _)| *ts < cutoff) {
            self.samples.pop_front();
        }
    }

    pub fn stats(&self) -> Option<LatencyStats> {
        let mut values: Vec<f64> = self.samples.iter().map(|(_, ms)| *ms).collect();
        compute_quantiles(&mut values)
    }
}

pub fn compute_quantiles(values: &mut [f64]) -> Option<LatencyStats> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let count = values.len();
    let mean = values.iter().sum::<f64>() / count as f64;
    let p50 = percentile(values, 0.50);
    let p95 = percentile(values, 0.95);
    let p99 = percentile(values, 0.99);
    Some(LatencyStats {
        p50,
        p95,
        p99,
        mean,
        count,
    })
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    let n = sorted.len();
    if n == 1 {
        return sorted[0];
    }
    let rank = (p * n as f64).ceil().max(1.0) as usize;
    let idx = rank.saturating_sub(1).min(n - 1);
    sorted[idx]
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn quantiles_on_known_data() {
        let mut values = vec![10.0, 20.0, 30.0, 40.0, 50.0];
        let stats = compute_quantiles(&mut values).expect("stats");
        assert_eq!(stats.p50, 30.0);
        assert_eq!(stats.p95, 50.0);
        assert_eq!(stats.p99, 50.0);
        assert_eq!(stats.count, 5);
    }
}
