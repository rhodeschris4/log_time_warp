use crate::ui::app::App;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Sparkline};
use ratatui::Frame;

pub fn render(frame: &mut Frame, app: &mut App) {
    let size = frame.size();
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(4), Constraint::Length(7), Constraint::Min(8)])
        .split(size);

    render_header(frame, app, vertical[0]);
    render_metrics(frame, app, vertical[1]);
    render_recent(frame, app, vertical[2]);

    if app.show_help {
        render_help(frame, size);
    }
    if app.bookmark_overlay {
        render_bookmarks(frame, app, size);
    }
}

fn render_header(frame: &mut Frame, app: &App, area: Rect) {
    let status = if app.paused { "paused" } else { "running" };
    let speed_label = if app.speed_override.is_some() {
        format!("{:.1}x (ff)", app.effective_speed())
    } else {
        format!("{:.1}x", app.speed)
    };
    let text = Line::from(vec![
        Span::raw(format!("Sim: {}  ", crate::util::format_time(app.sim_time, app.tz))),
        Span::raw(format!("Speed: {}  ", speed_label)),
        Span::raw(format!("File: {}  ", app.file_name)),
        Span::raw(format!("Processed: {}  ", app.processed)),
        Span::raw(format!("Parse errors: {}  ", app.parse_errors)),
        Span::raw(format!("Status: {}", status)),
    ]);
    let mut lines = vec![text];
    if let Some(message) = app.status_message() {
        lines.push(Line::from(vec![Span::raw(message)]));
    }
    let block = Block::default().borders(Borders::ALL).title("Logwarp");
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn render_metrics(frame: &mut Frame, app: &App, area: Rect) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(28),
            Constraint::Percentage(14),
            Constraint::Percentage(20),
            Constraint::Percentage(23),
            Constraint::Percentage(15),
        ])
        .split(area);

    let raw: Vec<u64> = if app.throughput_samples.is_empty() {
        vec![0]
    } else {
        app.throughput_samples.iter().copied().collect()
    };
    let view_width = cols[0].width.saturating_sub(2) as usize;
    let data = resample_to_width(&raw, view_width);
    let current = app.metrics.throughput();
    let peak = data.iter().copied().max().unwrap_or(0);
    let scale_max = app.throughput_max.max(1);
    let sparkline = Sparkline::default()
        .block(
            Block::default()
                .title(format!(
                    "Throughput (now {:.1} ev/s | peak {} ev/s | scale {} ev/s)",
                    current, peak, scale_max
                ))
                .borders(Borders::ALL),
        )
        .style(Style::default().fg(Color::Cyan))
        .max(scale_max)
        .data(&data);
    frame.render_widget(sparkline, cols[0]);

    let errors = Paragraph::new(Line::from(format!(
        "{} errors in window",
        app.metrics.error_count()
    )))
    .block(Block::default().title("Errors >= 400").borders(Borders::ALL))
    .alignment(Alignment::Center);
    frame.render_widget(errors, cols[1]);

    let latency_text = if let Some(stats) = app.latency_stats() {
        format!(
            "p50 {:.1}  p95 {:.1}\np99 {:.1}  n={}",
            stats.p50, stats.p95, stats.p99, stats.count
        )
    } else {
        "n/a".to_string()
    };
    let latency_widget = Paragraph::new(latency_text)
        .block(Block::default().title("Latency (ms)").borders(Borders::ALL));
    frame.render_widget(latency_widget, cols[2]);

    let routes = app
        .metrics
        .top_routes(5)
        .into_iter()
        .map(|(route, count)| Line::from(format!("{route} ({count})")))
        .collect::<Vec<_>>();
    let routes = if routes.is_empty() {
        vec![Line::from("no routes")]
    } else {
        routes
    };
    let routes_widget = Paragraph::new(routes)
        .block(Block::default().title("Top routes").borders(Borders::ALL));
    frame.render_widget(routes_widget, cols[3]);

    let (label, detail) = app.highlight_summary();
    let highlight_lines = vec![Line::from(format!("{} (n/p)", label)), Line::from(detail)];
    let highlight_widget = Paragraph::new(highlight_lines)
        .block(Block::default().title("Highlights").borders(Borders::ALL));
    frame.render_widget(highlight_widget, cols[4]);
}

fn resample_to_width(data: &[u64], width: usize) -> Vec<u64> {
    if width == 0 {
        return Vec::new();
    }
    if data.is_empty() {
        return vec![0; width];
    }
    if data.len() == 1 {
        return vec![data[0]; width];
    }
    let last_idx = data.len() - 1;
    (0..width)
        .map(|i| {
            let pos = i as f64 * last_idx as f64 / (width - 1).max(1) as f64;
            let idx = pos.round() as usize;
            data[idx.min(last_idx)]
        })
        .collect()
}

fn render_recent(frame: &mut Frame, app: &mut App, area: Rect) {
    let total = app.recent.len();
    let view_height = area.height.saturating_sub(2) as usize;
    let max_scroll_from_end = total.saturating_sub(view_height);
    app.recent_scroll_from_end = app.recent_scroll_from_end.min(max_scroll_from_end);
    let scroll_from_end = app.recent_scroll_from_end;
    let start = total.saturating_sub(view_height + scroll_from_end);
    let end = (start + view_height).min(total);
    let lines: Vec<Line> = if total == 0 {
        vec![Line::from("no events yet")]
    } else {
        app.recent
            .iter()
            .skip(start)
            .take(end.saturating_sub(start))
            .cloned()
            .map(Line::from)
            .collect()
    };
    let widget = Paragraph::new(lines)
        .block(Block::default().title("Recent events").borders(Borders::ALL));
    frame.render_widget(widget, area);
}

fn render_help(frame: &mut Frame, area: Rect) {
    let overlay = Rect {
        x: area.width / 6,
        y: area.height / 6,
        width: area.width * 2 / 3,
        height: area.height * 2 / 3,
    };
    frame.render_widget(Clear, overlay);
    let text = vec![
        Line::from("Controls"),
        Line::from(""),
        Line::from("q  quit"),
        Line::from("space  pause/resume"),
        Line::from("+  speed up (x2)"),
        Line::from("-  slow down (/2)"),
        Line::from("r  reset to start"),
        Line::from("n/p  next/prev highlight"),
        Line::from("b  add bookmark"),
        Line::from("B  toggle bookmarks"),
        Line::from("  bookmarks: ↑/↓ select, enter jump, d delete"),
        Line::from("j/k or ↑/↓  scroll recent"),
        Line::from("PgUp/PgDn  scroll faster"),
        Line::from("End  jump to latest"),
        Line::from("h  toggle help"),
    ];
    let block = Block::default().borders(Borders::ALL).title("Help");
    frame.render_widget(Paragraph::new(text).block(block).alignment(Alignment::Left), overlay);
}

fn render_bookmarks(frame: &mut Frame, app: &App, area: Rect) {
    let overlay = Rect {
        x: area.width / 6,
        y: area.height / 6,
        width: area.width * 2 / 3,
        height: area.height * 2 / 3,
    };
    frame.render_widget(Clear, overlay);
    let mut lines = Vec::new();
    if app.bookmarks.is_empty() {
        lines.push(Line::from("no bookmarks"));
    } else {
        for (idx, bookmark) in app.bookmarks.iter().enumerate() {
            let prefix = if idx == app.bookmark_selected { ">" } else { " " };
            lines.push(Line::from(format!(
                "{} {}  {}",
                prefix,
                bookmark.label,
                crate::util::format_time(bookmark.ts, app.tz)
            )));
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::from("enter: jump  d: delete  B: close"));
    let block = Block::default().borders(Borders::ALL).title("Bookmarks");
    frame.render_widget(Paragraph::new(lines).block(block), overlay);
}
