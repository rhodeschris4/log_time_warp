use crate::filter::FilterSet;
use crate::model::Event;
use crate::parser::EventParser;
use anyhow::{Context, Result};
use chrono::{DateTime, Duration, Utc};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct SourceStats {
    pub parsed: usize,
    pub parse_errors: usize,
    pub filtered: usize,
    pub out_of_order: usize,
}

pub trait EventSource {
    fn next_event(&mut self) -> Result<Option<Event>>;
    fn stats(&self) -> SourceStats;
}

#[derive(Debug)]
pub struct SortedInMemorySource {
    events: Vec<Event>,
    index: usize,
    stats: SourceStats,
}

impl SortedInMemorySource {
    pub fn from_file(
        path: &Path,
        filters: &FilterSet,
        parser: &EventParser,
        max_events: Option<usize>,
    ) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
        let reader = BufReader::new(file);
        Self::from_reader(reader, filters, parser, max_events)
    }

    pub fn from_reader<R: BufRead>(
        mut reader: R,
        filters: &FilterSet,
        parser: &EventParser,
        max_events: Option<usize>,
    ) -> Result<Self> {
        let mut buf = String::new();
        let mut events = Vec::new();
        let mut stats = SourceStats::default();
        loop {
            buf.clear();
            let read = reader.read_line(&mut buf)?;
            if read == 0 {
                break;
            }
            if max_events.is_some_and(|max| events.len() >= max) {
                break;
            }
            match parser.parse_line(&buf) {
                Ok(event) => {
                    stats.parsed += 1;
                    if !filters.matches(&event) {
                        stats.filtered += 1;
                        continue;
                    }
                    events.push(event);
                }
                Err(_) => stats.parse_errors += 1,
            }
        }
        events.sort_by_key(|e| e.ts);
        Ok(Self {
            events,
            index: 0,
            stats,
        })
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }

    pub fn seek_to(&mut self, ts: DateTime<Utc>) {
        self.index = match self.events.binary_search_by_key(&ts, |e| e.ts) {
            Ok(idx) | Err(idx) => idx,
        };
    }

    pub fn position(&self) -> usize {
        self.index
    }

    pub fn reset(&mut self) {
        self.index = 0;
    }
}

impl EventSource for SortedInMemorySource {
    fn next_event(&mut self) -> Result<Option<Event>> {
        if self.index >= self.events.len() {
            return Ok(None);
        }
        let event = self.events[self.index].clone();
        self.index += 1;
        Ok(Some(event))
    }

    fn stats(&self) -> SourceStats {
        self.stats.clone()
    }
}

#[derive(Debug)]
pub struct StreamingSource<R: BufRead> {
    reader: R,
    buf: String,
    buffer: Vec<Event>,
    max_ts_seen: Option<DateTime<Utc>>,
    lateness: Duration,
    stats: SourceStats,
    eof: bool,
    max_buffer: usize,
    filters: FilterSet,
    follow: bool,
    parser: EventParser,
}

impl StreamingSource<BufReader<File>> {
    pub fn from_file(
        path: &Path,
        filters: &FilterSet,
        parser: &EventParser,
        follow: bool,
        lateness: Duration,
        max_buffer: usize,
    ) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
        let reader = BufReader::new(file);
        Ok(Self::new(
            reader,
            filters.clone(),
            parser.clone(),
            lateness,
            max_buffer,
            follow,
        ))
    }
}

impl<R: BufRead> StreamingSource<R> {
    pub fn new(
        reader: R,
        filters: FilterSet,
        parser: EventParser,
        lateness: Duration,
        max_buffer: usize,
        follow: bool,
    ) -> Self {
        Self {
            reader,
            buf: String::new(),
            buffer: Vec::new(),
            max_ts_seen: None,
            lateness,
            stats: SourceStats::default(),
            eof: false,
            max_buffer,
            filters,
            follow,
            parser,
        }
    }

    fn insert_sorted(&mut self, event: Event) {
        let idx = self
            .buffer
            .binary_search_by_key(&event.ts, |e| e.ts)
            .unwrap_or_else(|i| i);
        self.buffer.insert(idx, event);
    }

    fn pop_ready(&mut self) -> Option<Event> {
        if self.buffer.is_empty() {
            return None;
        }
        if let Some(max_ts) = self.max_ts_seen {
            let cutoff = max_ts - self.lateness;
            if self.buffer.first().is_some_and(|e| e.ts <= cutoff) {
                return Some(self.buffer.remove(0));
            }
        }
        None
    }

    fn pop_any(&mut self) -> Option<Event> {
        if self.buffer.is_empty() {
            None
        } else {
            Some(self.buffer.remove(0))
        }
    }
}

impl<R: BufRead> EventSource for StreamingSource<R> {
    fn next_event(&mut self) -> Result<Option<Event>> {
        loop {
            if let Some(event) = self.pop_ready() {
                return Ok(Some(event));
            }
            if self.eof {
                return Ok(self.pop_any());
            }
            self.buf.clear();
            let read = self.reader.read_line(&mut self.buf)?;
            if read == 0 {
                if self.follow {
                    return Ok(self.pop_ready().or_else(|| self.pop_any()));
                }
                self.eof = true;
                continue;
            }
            match self.parser.parse_line(&self.buf) {
                Ok(event) => {
                    self.stats.parsed += 1;
                    if !self.filters.matches(&event) {
                        self.stats.filtered += 1;
                        continue;
                    }
                    if let Some(max_ts) = self.max_ts_seen {
                        if event.ts < max_ts - self.lateness {
                            self.stats.out_of_order += 1;
                        }
                    }
                    if self
                        .max_ts_seen
                        .is_none_or(|max_ts| event.ts > max_ts)
                    {
                        self.max_ts_seen = Some(event.ts);
                    }
                    self.insert_sorted(event);
                    if self.buffer.len() > self.max_buffer {
                        return Ok(self.pop_any());
                    }
                }
                Err(_) => self.stats.parse_errors += 1,
            }
        }
    }

    fn stats(&self) -> SourceStats {
        self.stats.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use pretty_assertions::assert_eq;
    use std::io::Cursor;

    #[test]
    fn streaming_reorders_within_lateness_window() {
        let data = r#"
{"ts":"2024-01-01T00:00:02Z","kind":"request"}
{"ts":"2024-01-01T00:00:01Z","kind":"request"}
{"ts":"2024-01-01T00:00:03Z","kind":"request"}
"#;
        let reader = Cursor::new(data.trim().as_bytes());
        let filters = FilterSet::default();
        let parser = EventParser::jsonl_default();
        let mut source =
            StreamingSource::new(reader, filters, parser, Duration::seconds(2), 128, false);

        let e1 = source.next_event().unwrap().unwrap();
        let e2 = source.next_event().unwrap().unwrap();
        let e3 = source.next_event().unwrap().unwrap();

        assert_eq!(e1.ts, Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 1).unwrap());
        assert_eq!(e2.ts, Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 2).unwrap());
        assert_eq!(e3.ts, Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 3).unwrap());
    }
}
