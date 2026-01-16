use chrono::{DateTime, Duration, Utc};
use std::collections::VecDeque;

#[derive(Debug, Clone)]
pub enum HighlightReason {
    ThroughputSpike { current: f64, threshold: f64 },
    ErrorSpike { current: f64, threshold: f64 },
}

#[derive(Debug, Clone)]
pub struct Highlight {
    pub ts: DateTime<Utc>,
    pub reason: HighlightReason,
}

#[derive(Debug, Clone)]
pub struct HighlightConfig {
    pub window: usize,
    pub cooldown: Duration,
    pub sigma: f64,
    pub error_min: f64,
}

impl Default for HighlightConfig {
    fn default() -> Self {
        Self {
            window: 60,
            cooldown: Duration::seconds(10),
            sigma: 3.0,
            error_min: 1.0,
        }
    }
}

#[derive(Debug)]
pub struct HighlightDetector {
    throughput_baseline: VecDeque<f64>,
    error_baseline: VecDeque<f64>,
    config: HighlightConfig,
    last_highlight: Option<DateTime<Utc>>,
}

impl HighlightDetector {
    pub fn new(config: HighlightConfig) -> Self {
        Self {
            throughput_baseline: VecDeque::new(),
            error_baseline: VecDeque::new(),
            config,
            last_highlight: None,
        }
    }

    pub fn observe(
        &mut self,
        ts: DateTime<Utc>,
        throughput: f64,
        errors_per_sec: f64,
    ) -> Option<Highlight> {
        let throughput_threshold = dynamic_threshold(&self.throughput_baseline, self.config.sigma);
        let error_threshold =
            dynamic_threshold(&self.error_baseline, self.config.sigma).max(self.config.error_min);

        let mut highlight = None;
        if throughput_threshold > 0.0 && throughput > throughput_threshold {
            highlight = Some(Highlight {
                ts,
                reason: HighlightReason::ThroughputSpike {
                    current: throughput,
                    threshold: throughput_threshold,
                },
            });
        } else if errors_per_sec >= self.config.error_min && errors_per_sec > error_threshold {
            highlight = Some(Highlight {
                ts,
                reason: HighlightReason::ErrorSpike {
                    current: errors_per_sec,
                    threshold: error_threshold,
                },
            });
        }

        if let Some(h) = highlight {
            if self
                .last_highlight
                .is_some_and(|last| ts - last < self.config.cooldown)
            {
                return None;
            }
            self.last_highlight = Some(ts);
            self.push_baseline(throughput, errors_per_sec);
            return Some(h);
        }

        self.push_baseline(throughput, errors_per_sec);
        None
    }

    fn push_baseline(&mut self, throughput: f64, errors: f64) {
        self.throughput_baseline.push_back(throughput);
        self.error_baseline.push_back(errors);
        while self.throughput_baseline.len() > self.config.window {
            self.throughput_baseline.pop_front();
        }
        while self.error_baseline.len() > self.config.window {
            self.error_baseline.pop_front();
        }
    }
}

fn dynamic_threshold(values: &VecDeque<f64>, sigma: f64) -> f64 {
    if values.len() < 5 {
        return 0.0;
    }
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    let var = values
        .iter()
        .map(|v| (v - mean).powi(2))
        .sum::<f64>()
        / values.len() as f64;
    let std = var.sqrt();
    mean + sigma * std
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use pretty_assertions::assert_eq;

    #[test]
    fn detects_throughput_spike() {
        let mut detector = HighlightDetector::new(HighlightConfig {
            window: 10,
            cooldown: Duration::seconds(5),
            sigma: 3.0,
            error_min: 1.0,
        });
        let base = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
        for i in 0..10 {
            detector.observe(base + Duration::seconds(i), 10.0, 0.0);
        }
        let highlight = detector.observe(base + Duration::seconds(11), 100.0, 0.0);
        assert_eq!(highlight.is_some(), true);
    }
}
