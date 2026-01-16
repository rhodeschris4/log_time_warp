use crate::cli::SummaryArgs;
use crate::filter::FilterSet;
use crate::highlight::{Highlight, HighlightConfig, HighlightDetector};
use crate::parser::EventParser;
use crate::report::{summarize_highlights, SummaryAccumulator};
use crate::source::{EventSource, SortedInMemorySource, StreamingSource};
use crate::util::{is_stdin_path, parse_duration};
use anyhow::{anyhow, Context, Result};
use chrono::Duration;
use serde_json::to_string_pretty;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};

pub fn run(args: SummaryArgs) -> Result<()> {
    let window_std = parse_duration(&args.window)?;
    let window = Duration::from_std(window_std).context("window duration out of range")?;
    if window.num_milliseconds() <= 0 {
        return Err(anyhow!("window must be > 0"));
    }

    let filters = FilterSet::from_args(&args.filters);
    let lateness_std = parse_duration(&args.lateness)?;
    let lateness = Duration::from_std(lateness_std).context("lateness duration out of range")?;
    let highlight_cooldown_std = parse_duration(&args.highlight_cooldown)?;
    let highlight_cooldown =
        Duration::from_std(highlight_cooldown_std).context("highlight cooldown out of range")?;
    let highlight_config = HighlightConfig {
        window: args.highlight_window,
        cooldown: highlight_cooldown,
        sigma: args.highlight_sigma,
        error_min: args.highlight_error_min,
    };
    let mut detector = HighlightDetector::new(highlight_config.clone());

    let parser = EventParser::for_summary(&args)?;
    let mut source = if args.sort {
        if is_stdin_path(&args.file) {
            let stdin = io::stdin();
            let reader = stdin.lock();
            SourceWrapper::InMemory(SortedInMemorySource::from_reader(
                reader,
                &filters,
                &parser,
                None,
            )?)
        } else {
            SourceWrapper::InMemory(SortedInMemorySource::from_file(
                &args.file,
                &filters,
                &parser,
                None,
            )?)
        }
    } else {
        let reader: Box<dyn BufRead> = if is_stdin_path(&args.file) {
            Box::new(BufReader::new(io::stdin().lock()))
        } else {
            Box::new(BufReader::new(File::open(&args.file)?))
        };
        SourceWrapper::Streaming(StreamingSource::new(
            reader,
            filters.clone(),
            parser.clone(),
            lateness,
            args.reorder_buffer,
            false,
        ))
    };

    let mut stats = source.stats();
    let mut accumulator = SummaryAccumulator::new(window);
    let mut highlight_events: Vec<Highlight> = Vec::new();

    while let Some(event) = source.next_event()? {
        stats = source.stats();
        accumulator.observe(&event);
        let (events_per_sec, errors_per_sec) = accumulator.current_window_rates();
        if let Some(highlight) = detector.observe(event.ts, events_per_sec, errors_per_sec) {
            highlight_events.push(highlight);
        }
    }

    let highlights_report = summarize_highlights(
        &highlight_events,
        args.tz,
        &highlight_config,
        args.highlight_list,
    );
    let report = accumulator.finalize(args.tz, stats.parse_errors, stats.filtered, highlights_report);

    if args.json {
        let output = to_string_pretty(&report)?;
        println!("{output}");
        if let Some(path) = &args.json_out {
            let mut file = File::create(path)?;
            file.write_all(output.as_bytes())?;
        }
        return Ok(());
    }
    if let Some(path) = &args.json_out {
        let output = to_string_pretty(&report)?;
        let mut file = File::create(path)?;
        file.write_all(output.as_bytes())?;
    }

    println!("Summary for {}", args.file.display());
    println!("Parsed events: {}", stats.parsed);
    println!("Parse errors: {}", report.parse_errors);
    println!("Filtered out: {}", report.filtered_events);
    println!("Included: {}", report.total_events);
    if let (Some(start), Some(end)) = (&report.start, &report.end) {
        println!("Duration: {} -> {}", start, end);
    } else {
        println!("Duration: n/a (no events)");
    }
    println!("Overall events/sec: {:.2}", report.events_per_second);
    println!(
        "Peak events/sec ({}): {:.2}",
        args.window, report.peak_events_per_second
    );
    println!(
        "Peak errors/sec ({}): {:.2}",
        args.window, report.peak_errors_per_second
    );
    println!(
        "Highlights: {} (throughput {}, errors {})",
        report.highlights.count,
        report.highlights.throughput_spikes,
        report.highlights.error_spikes
    );
    if let (Some(first), Some(last)) = (&report.highlights.first, &report.highlights.last) {
        println!("Highlights span: {} -> {}", first, last);
    }
    if let Some(list) = &report.highlights.list {
        println!("Highlights list:");
        for item in list {
            println!("  {}  {}", item.ts, item.reason);
        }
    }
    if report.top_routes.is_empty() {
        println!("Top routes: n/a");
    } else {
        println!("Top routes:");
        for route in &report.top_routes {
            println!("  {} ({})", route.route, route.count);
        }
    }
    if let Some(latency) = &report.latency {
        println!(
            "Latency (ms): p50 {:.1} p95 {:.1} p99 {:.1} mean {:.1} (n={})",
            latency.p50, latency.p95, latency.p99, latency.mean, latency.count
        );
    } else {
        println!("Latency (ms): n/a");
    }

    Ok(())
}

enum SourceWrapper {
    InMemory(SortedInMemorySource),
    Streaming(StreamingSource<Box<dyn BufRead>>),
}

impl SourceWrapper {
    fn next_event(&mut self) -> Result<Option<crate::model::Event>> {
        match self {
            SourceWrapper::InMemory(source) => source.next_event(),
            SourceWrapper::Streaming(source) => source.next_event(),
        }
    }

    fn stats(&self) -> crate::source::SourceStats {
        match self {
            SourceWrapper::InMemory(source) => source.stats(),
            SourceWrapper::Streaming(source) => source.stats(),
        }
    }
}
