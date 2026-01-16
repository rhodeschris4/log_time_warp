use crate::cli::FilterArgs;
use crate::model::Event;

#[derive(Debug, Clone, Default)]
pub struct FilterSet {
    kinds: Vec<String>,
    status_min: Option<u16>,
    route_prefix: Option<String>,
    grep: Option<String>,
}

impl FilterSet {
    pub fn from_args(args: &FilterArgs) -> Self {
        Self {
            kinds: args.kinds.clone(),
            status_min: args.status_min,
            route_prefix: args.route_prefix.clone(),
            grep: args.grep.clone(),
        }
    }

    pub fn matches(&self, event: &Event) -> bool {
        if !self.kinds.is_empty() && !self.kinds.iter().any(|k| k == &event.kind) {
            return false;
        }
        if let Some(min_status) = self.status_min {
            match event.status {
                Some(status) if status >= min_status => {}
                _ => return false,
            }
        }
        if let Some(prefix) = &self.route_prefix {
            match &event.route {
                Some(route) if route.starts_with(prefix) => {}
                _ => return false,
            }
        }
        if let Some(needle) = &self.grep {
            match &event.msg {
                Some(msg) if msg.contains(needle) => {}
                _ => return false,
            }
        }
        true
    }

    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
            && self.status_min.is_none()
            && self.route_prefix.is_none()
            && self.grep.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use pretty_assertions::assert_eq;

    fn event(kind: &str, status: Option<u16>, route: Option<&str>, msg: Option<&str>) -> Event {
        Event {
            ts: Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap(),
            kind: kind.to_string(),
            route: route.map(|s| s.to_string()),
            status,
            ms: None,
            msg: msg.map(|s| s.to_string()),
            extra: serde_json::json!({}),
        }
    }

    #[test]
    fn filter_by_kind() {
        let args = FilterArgs {
            kinds: vec!["request".to_string()],
            ..Default::default()
        };
        let filter = FilterSet::from_args(&args);
        assert_eq!(filter.matches(&event("request", None, None, None)), true);
        assert_eq!(filter.matches(&event("job", None, None, None)), false);
    }

    #[test]
    fn filter_by_status_min() {
        let args = FilterArgs {
            status_min: Some(400),
            ..Default::default()
        };
        let filter = FilterSet::from_args(&args);
        assert_eq!(filter.matches(&event("request", Some(500), None, None)), true);
        assert_eq!(filter.matches(&event("request", Some(200), None, None)), false);
        assert_eq!(filter.matches(&event("request", None, None, None)), false);
    }

    #[test]
    fn filter_by_route_prefix() {
        let args = FilterArgs {
            route_prefix: Some("/api".to_string()),
            ..Default::default()
        };
        let filter = FilterSet::from_args(&args);
        assert_eq!(filter.matches(&event("request", None, Some("/api/items"), None)), true);
        assert_eq!(filter.matches(&event("request", None, Some("/health"), None)), false);
        assert_eq!(filter.matches(&event("request", None, None, None)), false);
    }

    #[test]
    fn filter_by_grep() {
        let args = FilterArgs {
            grep: Some("timeout".to_string()),
            ..Default::default()
        };
        let filter = FilterSet::from_args(&args);
        assert_eq!(filter.matches(&event("request", None, None, Some("db timeout"))), true);
        assert_eq!(filter.matches(&event("request", None, None, Some("ok"))), false);
        assert_eq!(filter.matches(&event("request", None, None, None)), false);
    }
}
