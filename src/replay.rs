use crate::cli::ReplayArgs;
use crate::filter::FilterSet;
use crate::highlight::HighlightConfig;
use crate::parser::EventParser;
use crate::report::{
    highlight_reason_label, summarize_highlights, ExportArtifact, FilterExport, BookmarkRecord,
    HighlightRecord, SummaryAccumulator,
};
use crate::source::{EventSource, SortedInMemorySource, StreamingSource};
use crate::ui::app::App;
use crate::ui::render::render;
use crate::util::{is_stdin_path, parse_duration};
use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, Duration, Utc};
use crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event as CEvent, KeyCode};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::ExecutableCommand;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Stdout, IsTerminal};
use std::path::PathBuf;
use std::time::{Duration as StdDuration, Instant};

pub fn run(args: ReplayArgs) -> Result<()> {
    if args.speed <= 0.0 {
        return Err(anyhow!("speed must be > 0"));
    }

    let window_std = parse_duration(&args.window)?;
    let window = Duration::from_std(window_std).context("window duration out of range")?;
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

    let file_path = args.file.clone();
    if is_stdin_path(&args.file) && args.follow {
        return Err(anyhow!("--follow is not supported when reading from stdin"));
    }
    let parser = EventParser::for_replay(&args)?;
    let input_kind = input_kind(&args.file);
    let mut mode = if args.sort {
        let source = match &input_kind {
            InputKind::File(path) => {
                SortedInMemorySource::from_file(path, &filters, &parser, args.max_events)?
            }
            InputKind::Stdin => {
                let stdin = io::stdin();
                let reader = stdin.lock();
                SortedInMemorySource::from_reader(reader, &filters, &parser, args.max_events)?
            }
        };
        ReplayMode::InMemory {
            source,
            next_event: None,
        }
    } else {
        let source: StreamingSource<Box<dyn BufRead>> = match &input_kind {
            InputKind::File(path) => StreamingSource::new(
                Box::new(BufReader::new(File::open(path)?)),
                filters.clone(),
                parser.clone(),
                lateness,
                args.reorder_buffer,
                args.follow,
            ),
            InputKind::Stdin => {
                let stdin = io::stdin();
                let reader = stdin.lock();
                StreamingSource::new(
                    Box::new(BufReader::new(reader)),
                    filters.clone(),
                    parser.clone(),
                    lateness,
                    args.reorder_buffer,
                    false,
                )
            }
        };
        ReplayMode::Streaming {
            source,
            next_event: None,
            input: input_kind.clone(),
        }
    };

    let start_time = mode
        .peek_event()?
        .map(|event| event.ts)
        .unwrap_or_else(Utc::now);

    let mut app = App::new(
        args.file.to_string_lossy().to_string(),
        start_time,
        window,
        args.tz,
        args.speed,
        highlight_config.clone(),
    );
    app.set_parse_errors(mode.stats().parse_errors);

    let input_enabled = io::stdin().is_terminal() && !is_stdin_path(&args.file);
    let (mut terminal, raw_enabled) = setup_terminal(input_enabled)?;
    let mut accumulator = SummaryAccumulator::new(window);
    let result = run_loop(
        &mut terminal,
        &mut mode,
        &mut app,
        &mut accumulator,
        &args,
        &file_path,
        &filters,
        &parser,
        lateness,
        input_enabled,
    );
    cleanup_terminal(terminal, raw_enabled)?;
    if result.is_ok() {
        if let Some(path) = &args.export {
            let stats = mode.stats();
            let highlights_report = summarize_highlights(
                &app.highlights,
                args.tz,
                &highlight_config,
                true,
            );
            let summary = accumulator.finalize(
                args.tz,
                stats.parse_errors,
                stats.filtered,
                highlights_report,
            );
            let highlight_records: Vec<HighlightRecord> = app
                .highlights
                .iter()
                .map(|h| HighlightRecord {
                    ts: crate::util::format_time(h.ts, args.tz),
                    reason: highlight_reason_label(&h.reason),
                })
                .collect();
            let bookmark_records: Vec<BookmarkRecord> = app
                .bookmarks
                .iter()
                .map(|b| BookmarkRecord {
                    ts: crate::util::format_time(b.ts, args.tz),
                    label: b.label.clone(),
                })
                .collect();
            let artifact = ExportArtifact {
                filters: FilterExport::from(&args.filters),
                parse_errors: stats.parse_errors,
                highlights: highlight_records,
                bookmarks: bookmark_records,
                summary,
            };
            let json = serde_json::to_string_pretty(&artifact)?;
            std::fs::write(path, json)?;
        }
    }
    result
}

fn setup_terminal(input_enabled: bool) -> Result<(Terminal<CrosstermBackend<Stdout>>, bool)> {
    let mut raw_enabled = false;
    if input_enabled {
        enable_raw_mode()?;
        raw_enabled = true;
    }
    let mut stdout = io::stdout();
    stdout.execute(EnterAlternateScreen)?;
    if input_enabled {
        stdout.execute(EnableMouseCapture)?;
    }
    let backend = CrosstermBackend::new(stdout);
    let terminal = Terminal::new(backend).context("create terminal")?;
    Ok((terminal, raw_enabled))
}

fn cleanup_terminal(
    mut terminal: Terminal<CrosstermBackend<Stdout>>,
    raw_enabled: bool,
) -> Result<()> {
    if raw_enabled {
        disable_raw_mode()?;
    }
    terminal.backend_mut().execute(LeaveAlternateScreen)?;
    if raw_enabled {
        terminal.backend_mut().execute(DisableMouseCapture)?;
    }
    terminal.show_cursor()?;
    Ok(())
}

fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    mode: &mut ReplayMode,
    app: &mut App,
    accumulator: &mut SummaryAccumulator,
    args: &ReplayArgs,
    file_path: &PathBuf,
    filters: &FilterSet,
    parser: &EventParser,
    lateness: Duration,
    input_enabled: bool,
) -> Result<()> {
    let tick_rate = StdDuration::from_millis(33);
    let mut last_tick = Instant::now();
    let mut seek_target: Option<DateTime<Utc>> = None;
    let fast_forward_multiplier = 20.0;

    loop {
        let timeout = tick_rate
            .checked_sub(last_tick.elapsed())
            .unwrap_or_else(|| StdDuration::from_millis(0));

        if input_enabled && event::poll(timeout)? {
            if let CEvent::Key(key) = event::read()? {
                if app.bookmark_overlay {
                    match key.code {
                        KeyCode::Char('B') | KeyCode::Esc => app.toggle_bookmark_overlay(),
                        KeyCode::Up => app.bookmark_up(),
                        KeyCode::Down => app.bookmark_down(),
                        KeyCode::Enter => {
                            if let Some(bookmark) = app.selected_bookmark() {
                                handle_bookmark_jump(
                                    mode,
                                    app,
                                    bookmark.ts,
                                    &mut seek_target,
                                    fast_forward_multiplier,
                                );
                                app.toggle_bookmark_overlay();
                            }
                        }
                        KeyCode::Char('d') => {
                            if let Some(bookmark) = app.delete_selected_bookmark() {
                                app.set_message(format!("deleted {}", bookmark.label));
                            }
                        }
                        _ => {}
                    }
                    continue;
                }
                match key.code {
                    KeyCode::Char('q') => break,
                    KeyCode::Char(' ') => app.toggle_pause(),
                    KeyCode::Char('+') | KeyCode::Char('=') => app.adjust_speed(2.0),
                    KeyCode::Char('-') | KeyCode::Char('_') => app.adjust_speed(0.5),
                    KeyCode::Char('r') => {
                        app.reset();
                        app.set_speed_override(None);
                        app.set_awaiting_highlight(false);
                        seek_target = None;
                        match mode {
                            ReplayMode::InMemory { source, next_event } => {
                                source.reset();
                                *next_event = None;
                            }
                            ReplayMode::Streaming { source, next_event, input } => {
                                match input {
                                    InputKind::File(_) => {
                                        *source = StreamingSource::new(
                                            Box::new(BufReader::new(File::open(file_path)?)),
                                            filters.clone(),
                                            parser.clone(),
                                            lateness,
                                            args.reorder_buffer,
                                            args.follow,
                                        );
                                        *next_event = None;
                                    }
                                    InputKind::Stdin => {
                                        app.set_message("cannot reset when reading stdin");
                                    }
                                }
                            }
                        }
                    }
                    KeyCode::Char('h') => app.toggle_help(),
                    KeyCode::Char('n') => {
                        match mode {
                            ReplayMode::Streaming { .. } => {
                                if let Some(highlight) = app.jump_next_highlight() {
                                    if highlight.ts > app.sim_time {
                                        app.set_message("fast-forwarding to highlight");
                                        handle_seek(
                                            mode,
                                            app,
                                            highlight.ts,
                                            &mut seek_target,
                                            fast_forward_multiplier,
                                        );
                                    } else {
                                        app.set_message("waiting for next highlight");
                                        app.set_speed_override(Some(app.speed * fast_forward_multiplier));
                                        app.set_awaiting_highlight(true);
                                        seek_target = None;
                                    }
                                } else {
                                    app.set_message("waiting for next highlight");
                                    app.set_speed_override(Some(app.speed * fast_forward_multiplier));
                                    app.set_awaiting_highlight(true);
                                    seek_target = None;
                                }
                            }
                            ReplayMode::InMemory { .. } => {
                                if let Some(highlight) = app.jump_next_highlight() {
                                    handle_seek(
                                        mode,
                                        app,
                                        highlight.ts,
                                        &mut seek_target,
                                        fast_forward_multiplier,
                                    );
                                } else {
                                    app.set_message("no highlights yet");
                                }
                            }
                        }
                    }
                    KeyCode::Char('p') => {
                        match mode {
                            ReplayMode::InMemory { .. } => {
                                if let Some(highlight) = app.jump_prev_highlight() {
                                    handle_seek(
                                        mode,
                                        app,
                                        highlight.ts,
                                        &mut seek_target,
                                        fast_forward_multiplier,
                                    );
                                } else {
                                    app.set_message("no highlights yet");
                                }
                            }
                            ReplayMode::Streaming { .. } => {
                                app.set_message("not available in streaming mode");
                            }
                        }
                    }
                    KeyCode::Char('b') => {
                        app.add_bookmark();
                        app.set_message("bookmark added");
                    }
                    KeyCode::Char('B') => app.toggle_bookmark_overlay(),
                    KeyCode::Char('j') | KeyCode::Down => app.scroll_recent_up(1),
                    KeyCode::Char('k') | KeyCode::Up => app.scroll_recent_down(1),
                    KeyCode::PageDown => app.scroll_recent_up(5),
                    KeyCode::PageUp => app.scroll_recent_down(5),
                    KeyCode::End => app.scroll_recent_end(),
                    KeyCode::Home => app.scroll_recent_home(),
                    _ => {}
                }
            }
        }

        let now = Instant::now();
        if now.duration_since(last_tick) >= tick_rate {
            app.set_parse_errors(mode.stats().parse_errors);

            if !app.paused {
                let delta = now.duration_since(last_tick);
                let delta_ms =
                    (delta.as_secs_f64() * app.effective_speed() * 1000.0).round() as i64;
                if delta_ms > 0 {
                    app.advance_sim_time(Duration::milliseconds(delta_ms));
                }
            }

            if let Some(target) = seek_target {
                if app.sim_time >= target {
                    app.sim_time = target;
                    app.set_speed_override(None);
                    app.paused = true;
                    app.set_message("paused at highlight");
                    seek_target = None;
                }
            }

            process_due_events(mode, app, accumulator, args.max_events)?;
            app.tick();
            last_tick = now;
        }

        terminal.draw(|frame| render(frame, app))?;

        if args.max_events.is_some_and(|max| app.processed >= max) {
            break;
        }
    }

    Ok(())
}

fn process_due_events(
    mode: &mut ReplayMode,
    app: &mut App,
    accumulator: &mut SummaryAccumulator,
    max_events: Option<usize>,
) -> Result<()> {
    loop {
        if max_events.is_some_and(|max| app.processed >= max) {
            break;
        }
        let next = mode.peek_event()?;
        let Some(event) = next else { break };
        if event.ts <= app.sim_time {
            let event = mode.take_event().expect("peeked event exists");
            app.on_event(&event);
            accumulator.observe(&event);
        } else {
            break;
        }
    }
    Ok(())
}

fn handle_seek(
    mode: &mut ReplayMode,
    app: &mut App,
    ts: DateTime<Utc>,
    seek_target: &mut Option<DateTime<Utc>>,
    fast_forward_multiplier: f64,
) {
    match mode {
        ReplayMode::InMemory { source, next_event } => {
            source.seek_to(ts);
            *next_event = None;
            app.reset_for_seek(ts, source.position());
            app.set_speed_override(None);
            *seek_target = None;
        }
        ReplayMode::Streaming { .. } => {
            app.set_speed_override(Some(app.speed * fast_forward_multiplier));
            *seek_target = Some(ts);
        }
    }
}

fn handle_bookmark_jump(
    mode: &mut ReplayMode,
    app: &mut App,
    ts: DateTime<Utc>,
    seek_target: &mut Option<DateTime<Utc>>,
    fast_forward_multiplier: f64,
) {
    match bookmark_jump_action(mode, ts, app.sim_time) {
        BookmarkJump::Seek(target) => {
            handle_seek(mode, app, target, seek_target, fast_forward_multiplier);
        }
        BookmarkJump::FastForward(target) => {
            app.set_message("fast-forwarding to bookmark");
            app.set_speed_override(Some(app.speed * fast_forward_multiplier));
            *seek_target = Some(target);
        }
        BookmarkJump::NotAllowed => {
            app.set_message("cannot seek backward in streaming mode");
        }
    }
}

fn bookmark_jump_action(
    mode: &ReplayMode,
    target: DateTime<Utc>,
    current: DateTime<Utc>,
) -> BookmarkJump {
    match mode {
        ReplayMode::InMemory { .. } => BookmarkJump::Seek(target),
        ReplayMode::Streaming { .. } => {
            if target >= current {
                BookmarkJump::FastForward(target)
            } else {
                BookmarkJump::NotAllowed
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum BookmarkJump {
    Seek(DateTime<Utc>),
    FastForward(DateTime<Utc>),
    NotAllowed,
}

enum ReplayMode {
    InMemory {
        source: SortedInMemorySource,
        next_event: Option<crate::model::Event>,
    },
    Streaming {
        source: StreamingSource<Box<dyn BufRead>>,
        next_event: Option<crate::model::Event>,
        input: InputKind,
    },
}

#[derive(Debug, Clone)]
enum InputKind {
    File(PathBuf),
    Stdin,
}

fn input_kind(path: &PathBuf) -> InputKind {
    if is_stdin_path(path) {
        InputKind::Stdin
    } else {
        InputKind::File(path.clone())
    }
}

impl ReplayMode {
    fn peek_event(&mut self) -> Result<Option<&crate::model::Event>> {
        match self {
            ReplayMode::InMemory { source, next_event } => {
                if next_event.is_none() {
                    *next_event = source.next_event()?;
                }
                Ok(next_event.as_ref())
            }
            ReplayMode::Streaming { source, next_event, .. } => {
                if next_event.is_none() {
                    *next_event = source.next_event()?;
                }
                Ok(next_event.as_ref())
            }
        }
    }

    fn take_event(&mut self) -> Option<crate::model::Event> {
        match self {
            ReplayMode::InMemory { next_event, .. } => next_event.take(),
            ReplayMode::Streaming { next_event, .. } => next_event.take(),
        }
    }

    fn stats(&self) -> crate::source::SourceStats {
        match self {
            ReplayMode::InMemory { source, .. } => source.stats(),
            ReplayMode::Streaming { source, .. } => source.stats(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn bookmark_jump_decision() {
        let ts0 = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
        let ts1 = Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 10).unwrap();
        let mode_in_memory = ReplayMode::InMemory {
            source: SortedInMemorySource::from_reader(
                std::io::Cursor::new(""),
                &FilterSet::default(),
                &EventParser::jsonl_default(),
                None,
            )
            .expect("source"),
            next_event: None,
        };
        assert_eq!(bookmark_jump_action(&mode_in_memory, ts1, ts0), BookmarkJump::Seek(ts1));

        let streaming = ReplayMode::Streaming {
            source: StreamingSource::new(
                Box::new(std::io::Cursor::new("")),
                FilterSet::default(),
                EventParser::jsonl_default(),
                Duration::seconds(2),
                10,
                false,
            ),
            next_event: None,
            input: InputKind::Stdin,
        };
        assert_eq!(
            bookmark_jump_action(&streaming, ts1, ts0),
            BookmarkJump::FastForward(ts1)
        );
        assert_eq!(
            bookmark_jump_action(&streaming, ts0, ts1),
            BookmarkJump::NotAllowed
        );
    }

    #[test]
    fn stdin_input_kind() {
        assert!(matches!(input_kind(&PathBuf::from("-")), InputKind::Stdin));
        assert!(matches!(
            input_kind(&PathBuf::from("examples/sample.jsonl")),
            InputKind::File(_)
        ));
    }
}
