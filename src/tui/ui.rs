//! Rendering. Drawing performs no I/O; it records click targets in `App::hits`.
use super::app::{App, Confirm, FINISH_KEY, Hits, Modal, StatsView, Tab, worked_text};
use super::form::{Field, Form};
use super::runtime::{Palette, Period, PrefValue, RunState, Stats, TimerView};
use crate::catalog::Task;
use crate::timer::Phase;
use chrono::NaiveDate;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Position, Rect},
    style::{Color, Modifier, Style},
    symbols,
    text::{Line, Span},
    widgets::{Block, Borders, Clear, LineGauge, List, ListItem, Paragraph, Wrap},
};
use std::time::Duration;

pub const MIN_WIDTH: u16 = 40;
pub const MIN_HEIGHT: u16 = 10;
const WIDE_WIDTH: u16 = 96;
/// Narrowest task list that also shows the worked-time marker.
const WORKED_MARKER_WIDTH: u16 = 64;
const SIDEBAR: u16 = 36;
const LABEL: u16 = 21;
const NEW_OFFER: &str = "n: new";

fn mmss(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}", s / 60, s % 60)
}

fn hm(d: Duration) -> String {
    let m = d.as_secs() / 60;
    if m >= 60 {
        format!("{}h {:02}m", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

fn phase_name(p: Phase) -> &'static str {
    match p {
        Phase::Focus => "Focus",
        Phase::ShortBreak => "Short break",
        Phase::LongBreak => "Long break",
    }
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let w = width.min(area.width);
    let h = height.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

pub fn draw(app: &mut App, frame: &mut Frame) {
    let area = frame.area();
    frame.render_widget(
        Block::default().style(Style::new().bg(app.palette.background)),
        area,
    );
    app.hits = Hits::default();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        let text = format!("Terminal too small (need {MIN_WIDTH}x{MIN_HEIGHT}). Press q to quit.");
        frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), area);
        return;
    }
    let [tabs, body, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(2),
    ])
    .areas(area);
    draw_tabs(app, frame, tabs);
    if area.width >= WIDE_WIDTH && area.height >= 16 {
        let [content, side] =
            Layout::horizontal([Constraint::Min(40), Constraint::Length(SIDEBAR)]).areas(body);
        draw_content(app, frame, content);
        draw_sidebar(app, frame, side);
    } else {
        let hint_rows = completed_notice(app).map_or(0, |n| wrapped_rows(&n, body.width));
        let strip_rows = (1 + hint_rows).min(body.height.saturating_sub(3).max(1));
        let [strip, content] =
            Layout::vertical([Constraint::Length(strip_rows), Constraint::Min(1)]).areas(body);
        draw_strip(app, frame, strip);
        draw_content(app, frame, content);
    }
    draw_footer(app, frame, footer);
    if let Some(Modal::Form(form)) = &app.modal {
        let (form, accent, error) = (form.clone(), app.palette.accent, app.palette.error);
        let mut hits = Hits::default();
        draw_form(&form, frame, area, accent, error, &mut hits);
        app.hits.fields = hits.fields;
    } else if let Some(Modal::Help { scroll }) = &mut app.modal {
        draw_help(app.tab, &app.palette, scroll, frame, area);
    } else if let Some(Modal::PreferenceHelp { label, description }) = &app.modal {
        let popup = centered(area, 68, 8);
        frame.render_widget(Clear, popup);
        frame.render_widget(
            Paragraph::new(description.as_str())
                .style(Style::new().fg(app.palette.text))
                .wrap(Wrap { trim: true })
                .block(
                    Block::bordered()
                        .title(label.as_str())
                        .title_bottom("Any key closes"),
                ),
            popup,
        );
    }
    if let Some(confirm) = &app.confirm {
        app.hits.buttons = draw_confirm(confirm, frame, area, app.palette.accent);
    }
}

fn draw_tabs(app: &mut App, frame: &mut Frame, area: Rect) {
    let mut x = area.x;
    let mut spans = vec![];
    for (i, tab) in Tab::ALL.iter().enumerate() {
        let text = format!(" {} {} ", i + 1, tab.title());
        let width = text.chars().count() as u16;
        let style = if *tab == app.tab {
            Style::new()
                .fg(app.palette.accent)
                .add_modifier(Modifier::BOLD | Modifier::REVERSED)
        } else {
            Style::new().fg(app.palette.text)
        };
        spans.push(Span::styled(text, style));
        app.hits.tabs.push((
            Rect::new(x, area.y, width.min(area.right().saturating_sub(x)), 1),
            *tab,
        ));
        x += width;
    }
    frame.render_widget(Line::from(spans), area);
}

fn task_title(app: &App, t: &TimerView) -> Option<String> {
    let Some(id) = t.task_id else {
        return t.task_name.clone();
    };
    let name = t.task_name.as_deref().or_else(|| {
        app.tasks
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.title.as_str())
    });
    Some(name.map_or_else(|| format!("#{id}"), |title| format!("#{id} {title}")))
}

/// The focus or break interval that is running or paused, if any.
fn active(app: &App) -> Option<&TimerView> {
    let status = app.status.as_ref().ok()?;
    matches!(status.timer.state, RunState::Running | RunState::Paused).then_some(&status.timer)
}

fn lerp(a: u8, b: u8, t: f64) -> u8 {
    (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round() as u8
}

fn mix(from: Color, to: Color, t: f64) -> Color {
    match (from, to) {
        (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) => {
            Color::Rgb(lerp(r1, r2, t), lerp(g1, g2, t), lerp(b1, b2, t))
        }
        // Named colors cannot blend: switch halfway instead.
        _ if t < 0.5 => from,
        _ => to,
    }
}

/// Focus gauge color: accent, then warning from 50%, then alert at the end.
fn gauge_color(p: &Palette, ratio: f64) -> Color {
    if ratio < 0.5 {
        p.accent
    } else if ratio < 0.8 {
        mix(p.accent, p.warning, (ratio - 0.5) / 0.3)
    } else {
        mix(p.warning, p.alert, (ratio - 0.8) / 0.2)
    }
}

fn progress(t: &TimerView) -> f64 {
    if t.duration.is_zero() {
        0.0
    } else {
        (t.duration.saturating_sub(t.remaining).as_secs_f64() / t.duration.as_secs_f64())
            .clamp(0.0, 1.0)
    }
}

fn run_marker(state: RunState) -> &'static str {
    if state == RunState::Paused {
        "‖"
    } else {
        "▶"
    }
}

/// Base color of the timer: muted while paused, calm for a break, accent for
/// focus. The phase name stays in the text, so color is never the only signal.
fn phase_color(p: &Palette, t: &TimerView) -> Color {
    if t.state == RunState::Paused {
        p.muted
    } else if matches!(t.phase, Some(Phase::ShortBreak | Phase::LongBreak)) {
        p.success
    } else {
        p.accent
    }
}

/// How a pending task's due date compares with today.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Due {
    Overdue,
    Today,
}

impl Due {
    fn of(task: &Task, today: NaiveDate) -> Option<Self> {
        if task.status == "completed" {
            return None;
        }
        let due = NaiveDate::parse_from_str(task.due_date.as_deref()?, "%Y-%m-%d").ok()?;
        match due.cmp(&today) {
            std::cmp::Ordering::Less => Some(Self::Overdue),
            std::cmp::Ordering::Equal => Some(Self::Today),
            std::cmp::Ordering::Greater => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Overdue => "overdue",
            Self::Today => "due today",
        }
    }

    fn color(self, p: &Palette) -> Color {
        match self {
            Self::Overdue => p.alert,
            Self::Today => p.warning,
        }
    }
}

/// `1 over` when more pomodoros were completed than estimated.
fn over_estimate(done: i64, estimate: Option<u32>) -> Option<String> {
    let over = done - i64::from(estimate?);
    (over > 0).then(|| format!("{over} over"))
}

fn draw_gauge(app: &App, frame: &mut Frame, area: Rect, t: &TimerView) {
    let ratio = progress(t);
    let color = if t.state != RunState::Paused && t.phase == Some(Phase::Focus) {
        gauge_color(&app.palette, ratio)
    } else {
        phase_color(&app.palette, t)
    };
    let label = format!("{} {}%", mmss(t.remaining), (ratio * 100.0).floor() as u32);
    frame.render_widget(
        LineGauge::default()
            .ratio(ratio)
            .label(label)
            .filled_symbol(symbols::line::THICK_HORIZONTAL)
            .unfilled_symbol(symbols::line::THICK_HORIZONTAL)
            .filled_style(Style::new().fg(color))
            .unfilled_style(Style::new().fg(app.palette.muted)),
        area,
    );
}

/// Persistent hint while the running focus belongs to a completed task.
fn completed_notice(app: &App) -> Option<String> {
    let timer = active(app).filter(|t| t.phase == Some(Phase::Focus))?;
    let id = timer
        .task_id
        .filter(|id| app.active_task_completed == Some(*id))?;
    Some(format!(
        "Task #{id} completed · s: move the rest to another task · {FINISH_KEY}: finish early"
    ))
}

/// Rows `text` takes when word-wrapped to `width` columns.
fn wrapped_rows(text: &str, width: u16) -> u16 {
    let width = usize::from(width.max(1));
    let (mut rows, mut used) = (1, 0);
    for word in text.split_whitespace() {
        let len = word.chars().count();
        if used > 0 && used + 1 + len > width {
            rows += 1;
            used = 0;
        }
        used += if used > 0 { 1 + len } else { len };
        while used > width {
            rows += 1;
            used -= width;
        }
    }
    rows
}

fn timer_lines(app: &App) -> Vec<Line<'static>> {
    let muted = Style::new().fg(app.palette.muted);
    let err = Style::new().fg(app.palette.error);
    let status = match &app.status {
        Ok(status) => status,
        Err(e) => return vec![Line::styled(format!("Unavailable: {e}"), err)],
    };
    let t = &status.timer;
    let phase = t.phase.map_or("", phase_name);
    let head = Style::new()
        .fg(phase_color(&app.palette, t))
        .add_modifier(Modifier::BOLD);
    let mut lines = match t.state {
        RunState::Idle => vec![
            Line::styled("Idle", muted),
            Line::from("Highlight a task, press s"),
        ],
        RunState::Running | RunState::Paused => {
            let label = if t.state == RunState::Running {
                "running"
            } else {
                "paused"
            };
            vec![
                Line::styled(format!("{} {phase} {label}", run_marker(t.state)), head),
                Line::from(format!(
                    "{} left of {}",
                    mmss(t.remaining),
                    mmss(t.duration)
                )),
            ]
        }
        RunState::Waiting => {
            let mut lines = vec![Line::styled(format!("Next: {phase} (waiting)"), head)];
            if t.phase == Some(Phase::Focus) {
                lines.push(Line::from("s: focus on selected task"));
                lines.push(Line::from("n: focus without a task"));
            } else {
                lines.push(Line::from("n: start the break"));
            }
            lines
        }
    };
    if matches!(t.state, RunState::Running | RunState::Paused) && t.phase == Some(Phase::Focus) {
        let title = task_title(app, t).unwrap_or_else(|| "No task · s to assign".into());
        let done = t.task_completed_focus.unwrap_or(0);
        let progress = t.task_estimate.map_or_else(String::new, |estimate| {
            format!(" · {done}/{estimate} focus")
        });
        let mut line = vec![Span::raw(format!("{title}{progress}"))];
        if let Some(over) = over_estimate(i64::from(done), t.task_estimate) {
            line.push(Span::styled(
                format!(" ({over})"),
                Style::new().fg(app.palette.warning),
            ));
        }
        lines.push(Line::from(line));
        if let Some(notice) = completed_notice(app) {
            lines.push(Line::styled(notice, muted));
        }
    }
    lines
}

fn draw_timer(app: &App, frame: &mut Frame, area: Rect) {
    let block = Block::bordered().title("Timer");
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let lines = timer_lines(app);
    match active(app) {
        Some(t) if inner.height >= 4 => {
            let [text, gauge] =
                Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(inner);
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), text);
            draw_gauge(app, frame, gauge, t);
        }
        _ => frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), inner),
    }
}

/// A muted label followed by an emphasized value.
fn metric(p: &Palette, label: &str, value: String, tail: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label}: "), Style::new().fg(p.muted)),
        Span::styled(value, Style::new().fg(p.info).add_modifier(Modifier::BOLD)),
        Span::styled(tail.to_string(), Style::new().fg(p.muted)),
    ])
}

fn stats_lines(stats: &Result<Stats, String>, p: &Palette) -> Vec<Line<'static>> {
    match stats {
        Ok(s) => vec![
            metric(p, "Focus completed", s.completed_focus.to_string(), ""),
            metric(p, "Breaks completed", s.completed_breaks.to_string(), ""),
            metric(p, "Focus time", hm(s.focus_time), ""),
            metric(
                p,
                "Finished early",
                s.finished_early.to_string(),
                " (worked time, not pomodoros)",
            ),
            Line::from(vec![
                Span::styled("Canceled: ", Style::new().fg(p.muted)),
                Span::styled(s.canceled.to_string(), Style::new().fg(p.info)),
                Span::styled("  Skipped: ", Style::new().fg(p.muted)),
                Span::styled(s.skipped.to_string(), Style::new().fg(p.info)),
            ]),
        ],
        Err(e) => vec![Line::styled(
            format!("Unavailable: {e}"),
            Style::new().fg(p.error),
        )],
    }
}

fn worker_line(app: &App) -> Line<'static> {
    match &app.status {
        Ok(s) => {
            let state = if s.worker.running {
                "running"
            } else {
                "stopped"
            };
            let style = if s.worker.running {
                Style::new().fg(app.palette.success)
            } else {
                Style::new().fg(app.palette.error)
            };
            Line::from(vec![
                Span::styled(format!("Worker {state}"), style),
                Span::raw(if s.worker.detail.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", s.worker.detail)
                }),
            ])
        }
        Err(e) => Line::styled(
            format!("Worker unknown: {e}"),
            Style::new().fg(app.palette.error),
        ),
    }
}

fn draw_sidebar(app: &mut App, frame: &mut Frame, area: Rect) {
    let show_stats = area.height >= 17;
    // The completed-task hint wraps in the narrow sidebar; give it its rows.
    let timer_height = completed_notice(app).map_or(8, |notice| {
        (6 + wrapped_rows(&notice, area.width.saturating_sub(2)))
            .clamp(8, area.height.saturating_sub(3).max(8))
    });
    let rows = if show_stats {
        vec![
            Constraint::Length(timer_height),
            Constraint::Length(6),
            Constraint::Min(3),
        ]
    } else {
        vec![Constraint::Length(timer_height), Constraint::Min(3)]
    };
    let areas = Layout::vertical(rows).split(area);
    draw_timer(app, frame, areas[0]);
    if show_stats {
        frame.render_widget(
            Paragraph::new(stats_lines(&app.stats[0], &app.palette))
                .wrap(Wrap { trim: true })
                .block(Block::bordered().title("Today")),
            areas[1],
        );
    }
    frame.render_widget(
        Paragraph::new(worker_line(app))
            .wrap(Wrap { trim: true })
            .block(Block::bordered().title("Worker")),
        areas[areas.len() - 1],
    );
}

fn draw_strip(app: &App, frame: &mut Frame, area: Rect) {
    let timer = match &app.status {
        Ok(s) => match (s.timer.state, s.timer.phase) {
            (RunState::Running | RunState::Paused, Some(p)) => format!(
                "{} {} {} {}{}",
                run_marker(s.timer.state),
                phase_name(p),
                mmss(s.timer.remaining),
                if s.timer.state == RunState::Paused {
                    "paused "
                } else {
                    ""
                },
                task_title(app, &s.timer).unwrap_or_else(|| {
                    if p == Phase::Focus {
                        "No task (s assigns)".into()
                    } else {
                        String::new()
                    }
                }),
            ),
            (RunState::Waiting, Some(Phase::Focus)) => "Next: Focus (s task, n none)".into(),
            (RunState::Waiting, Some(p)) => format!("Next: {} (n)", phase_name(p)),
            _ => "Idle".into(),
        },
        Err(_) => "Timer unavailable".into(),
    };
    let worker = match &app.status {
        Ok(s) if s.worker.running => "worker on",
        Ok(_) => "worker off",
        Err(_) => "worker ?",
    };
    let today = app.stats[0]
        .as_ref()
        .map_or(String::new(), |s| format!(" | today {}", s.completed_focus));
    let style = Style::new().fg(match &app.status {
        Ok(s) => phase_color(&app.palette, &s.timer),
        Err(_) => app.palette.accent,
    });
    let text = format!("{timer} | {worker}{today}");
    let [area, hint] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    if let Some(notice) = completed_notice(app) {
        frame.render_widget(
            Paragraph::new(notice)
                .style(Style::new().fg(app.palette.muted))
                .wrap(Wrap { trim: true }),
            hint,
        );
    }
    match active(app) {
        Some(t) if area.width >= 64 => {
            let [text_area, gauge] =
                Layout::horizontal([Constraint::Min(30), Constraint::Length(18)]).areas(area);
            frame.render_widget(Paragraph::new(text).style(style), text_area);
            draw_gauge(app, frame, gauge, t);
        }
        _ => frame.render_widget(Paragraph::new(text).style(style), area),
    }
}

fn filter_summary(app: &App) -> String {
    let mut parts = vec![];
    if let Some(s) = &app.filter.status {
        parts.push(s.clone());
    }
    if let Some(t) = &app.filter.text {
        parts.push(format!("\"{t}\""));
    }
    if let Some(id) = app.filter.project_id {
        let name = app
            .projects
            .iter()
            .find(|p| p.id == id)
            .map_or("?", |p| &p.name);
        parts.push(format!("project:{name}"));
    }
    if let Some(id) = app.filter.tag_id {
        let name = app
            .tags
            .iter()
            .find(|p| p.id == id)
            .map_or("?", |p| &p.name);
        parts.push(format!("tag:{name}"));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" [{}]", parts.join(" "))
    }
}

fn draw_list(
    app: &mut App,
    frame: &mut Frame,
    area: Rect,
    tab: Tab,
    title: String,
    items: Vec<ListItem<'static>>,
    empty: &str,
) {
    let block = Block::bordered().title(title);
    let inner = block.inner(area);
    if items.is_empty() {
        frame.render_widget(Paragraph::new(empty.to_string()).block(block), area);
        return;
    }
    let list = List::new(items)
        .block(block)
        .highlight_symbol("> ")
        .highlight_style(
            Style::new()
                .fg(app.palette.accent)
                .add_modifier(Modifier::BOLD | Modifier::REVERSED),
        );
    let index = Tab::ALL.iter().position(|t| *t == tab).unwrap_or(0);
    let mut state = std::mem::take(&mut app.lists[index]);
    if tab == Tab::Tasks {
        *state.selected_mut() = state.selected().and_then(|index| {
            app.hits
                .task_rows
                .iter()
                .position(|row| *row == Some(index))
        });
    }
    frame.render_stateful_widget(list, area, &mut state);
    app.hits.list = Some((inner, state.offset()));
    if tab == Tab::Tasks {
        *state.selected_mut() = state.selected().and_then(|row| app.hits.task_rows[row]);
    }
    app.lists[index] = state;
}

/// `Worked: 1h 25m · 3/4`, `Worked: 1h 25m · 3 pomodoros` or `Worked: 0m`.
fn worked_line(t: &crate::catalog::Task) -> String {
    let worked = worked_text(t.focus_seconds);
    let done = t.completed_focus_count;
    match t.estimate {
        Some(estimate) => format!("Worked: {worked} · {done}/{estimate}"),
        None if done == 0 => format!("Worked: {worked}"),
        None => format!(
            "Worked: {worked} · {done} pomodoro{}",
            if done == 1 { "" } else { "s" }
        ),
    }
}

/// The detail panel: status, worked time, markers with project and tags, then
/// the description. Words back every color.
fn task_details(app: &App, t: &Task) -> Vec<Line<'static>> {
    let p = &app.palette;
    let due = Due::of(t, app.today);
    let mut status = vec![Span::raw(format!("{} | {} | ", t.status, t.priority))];
    status.push(match (&t.due_date, due) {
        (Some(date), Some(due)) => Span::styled(date.clone(), Style::new().fg(due.color(p))),
        (Some(date), None) => Span::raw(date.clone()),
        (None, _) => Span::raw("no due date"),
    });
    let mut worked = vec![Span::raw(worked_line(t))];
    if let Some(over) = over_estimate(t.completed_focus_count, t.estimate) {
        worked.push(Span::styled(
            format!(" ({over})"),
            Style::new().fg(p.warning),
        ));
    }
    let mut marks = Vec::new();
    let mut mark = |span: Span<'static>| {
        if !marks.is_empty() {
            marks.push(Span::raw("  "));
        }
        marks.push(span);
    };
    if let Some(due) = due {
        mark(Span::styled(
            due.word(),
            Style::new().fg(due.color(p)).add_modifier(Modifier::BOLD),
        ));
    }
    if let Some(project) = t
        .project_id
        .and_then(|id| app.projects.iter().find(|project| project.id == id))
    {
        mark(Span::styled(
            format!("@{}", project.name),
            Style::new().fg(p.info),
        ));
    }
    for tag in &t.tags {
        mark(Span::styled(
            format!("#{}", tag.name),
            Style::new().fg(p.success),
        ));
    }
    vec![
        Line::from(status),
        Line::from(worked),
        Line::from(marks),
        Line::from(if t.description.is_empty() {
            "(no description)".to_string()
        } else {
            t.description.clone()
        }),
    ]
}

fn draw_content(app: &mut App, frame: &mut Frame, area: Rect) {
    match app.tab {
        Tab::Tasks => {
            let (list_area, detail) = if area.height >= 14 {
                let [a, b] =
                    Layout::vertical([Constraint::Min(5), Constraint::Length(6)]).areas(area);
                (a, Some(b))
            } else {
                (area, None)
            };
            let running = active(app).and_then(|t| t.task_id.map(|id| (id, t.state)));
            let today = app.today;
            let p = &app.palette;
            let mut items = Vec::new();
            let mut last_status = None;
            for (index, t) in app.tasks.iter().enumerate() {
                let completed = t.status == "completed";
                if last_status != Some(completed) {
                    items.push(
                        ListItem::new(if completed { "Completed" } else { "Pending" })
                            .style(Style::new().fg(p.muted).add_modifier(Modifier::BOLD)),
                    );
                    app.hits.task_rows.push(None);
                    last_status = Some(completed);
                }
                app.hits.task_rows.push(Some(index));
                let project = t
                    .project_id
                    .and_then(|id| app.projects.iter().find(|p| p.id == id))
                    .map_or(String::new(), |p| format!(" @{}", p.name));
                let tags: String = t.tags.iter().map(|g| format!(" #{}", g.name)).collect();
                let due = t
                    .due_date
                    .as_deref()
                    .map_or(String::new(), |d| format!(" due {d}"));
                let is_running = running.is_some_and(|(id, _)| id == t.id);
                // Completed rows stay dimmed and the running row stays one
                // highlight, so only the alerts keep their own color there.
                let quiet = completed || is_running;
                let tinted = |color: Color| {
                    if quiet {
                        Style::new()
                    } else {
                        Style::new().fg(color)
                    }
                };
                let alert = |color: Option<Color>| {
                    if completed {
                        Style::new()
                    } else {
                        color.map_or_else(Style::new, |color| Style::new().fg(color))
                    }
                };
                let mark = if t.status == "completed" {
                    "[x]"
                } else {
                    "[ ]"
                };
                let (icon, word, color) = match t.priority.as_str() {
                    "high" => ("▲", "high", p.alert),
                    "low" => ("▽", "low ", p.muted),
                    _ => ("●", "norm", p.text),
                };
                let run = match running {
                    Some((id, state)) if id == t.id => run_marker(state),
                    _ => " ",
                };
                let estimate = t.estimate.map_or_else(String::new, |estimate| {
                    let actual = t.completed_focus_count;
                    if completed {
                        format!("[{actual}/{estimate}, {:+}] ", actual - i64::from(estimate))
                    } else {
                        format!("[{actual}/{estimate}] ")
                    }
                });
                let estimate_style =
                    alert(over_estimate(t.completed_focus_count, t.estimate).map(|_| p.warning));
                let due_style = alert(Due::of(t, today).map(|due| due.color(p)));
                let worked = if t.focus_seconds > 0 && list_area.width >= WORKED_MARKER_WIDTH {
                    format!(" · {}", worked_text(t.focus_seconds))
                } else {
                    String::new()
                };
                let line = Line::from(vec![
                    Span::raw(format!("{run} {mark} ")),
                    Span::styled(
                        format!("{icon}{word}"),
                        Style::new().fg(if completed { p.muted } else { color }),
                    ),
                    Span::raw(format!(" #{} ", t.id)),
                    Span::styled(estimate, estimate_style),
                    Span::raw(format!("{}{worked}", t.title)),
                    Span::styled(project, tinted(p.info)),
                    Span::styled(tags, tinted(p.success)),
                    Span::styled(due, due_style),
                ]);
                items.push(if is_running {
                    ListItem::new(line).style(
                        Style::new()
                            .fg(p.accent)
                            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                    )
                } else if completed {
                    ListItem::new(line).style(Style::new().fg(p.muted))
                } else {
                    ListItem::new(line)
                });
            }
            let title = format!("Tasks ({}){}", app.tasks.len(), filter_summary(app));
            draw_list(
                app,
                frame,
                list_area,
                Tab::Tasks,
                title,
                items,
                "No tasks. Press a to add one.",
            );
            if let Some(detail) = detail {
                let lines = match app.selected_task() {
                    Some(t) => task_details(app, t),
                    None => vec![],
                };
                frame.render_widget(
                    Paragraph::new(lines)
                        .wrap(Wrap { trim: true })
                        .block(Block::bordered().title("Details")),
                    detail,
                );
            }
        }
        Tab::Projects | Tab::Tags => {
            let (list, name) = if app.tab == Tab::Projects {
                (&app.projects, "Projects")
            } else {
                (&app.tags, "Tags")
            };
            let color = if app.tab == Tab::Projects {
                app.palette.info
            } else {
                app.palette.success
            };
            let items = list
                .iter()
                .map(|n| {
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("#{} ", n.id), Style::new().fg(app.palette.muted)),
                        Span::styled(n.name.clone(), Style::new().fg(color)),
                    ]))
                })
                .collect();
            let title = format!("{name} ({})", list.len());
            let empty = format!("No {}. Press a to add one.", name.to_lowercase());
            draw_list(app, frame, area, app.tab, title, items, &empty);
        }
        Tab::Stats => draw_stats(app, frame, area),
        Tab::Settings => draw_settings(app, frame, area),
    }
}

fn draw_stats(app: &mut App, frame: &mut Frame, area: Rect) {
    let [periods, views, content] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(area);
    let selected = Style::new()
        .fg(app.palette.accent)
        .add_modifier(Modifier::REVERSED);
    app.hits.periods = draw_stats_options(
        frame,
        periods,
        Period::ALL,
        app.period,
        Period::label,
        selected,
    );
    app.hits.stats_views = draw_stats_options(
        frame,
        views,
        StatsView::ALL,
        app.stats_view,
        StatsView::label,
        selected,
    );
    let stats = app.current_stats();
    if app.stats_view == StatsView::Overview || stats.is_err() {
        let lines = stats_lines(stats, &app.palette);
        frame.render_widget(
            Paragraph::new(lines).block(Block::bordered().title("Stats")),
            content,
        );
        return;
    }
    if app.stats_view == StatsView::Estimates {
        let Ok(stats) = stats else { return };
        let report = &stats.estimates;
        let mut items = Vec::new();
        if report.total.tasks > 0 {
            let label = |total: crate::session::EstimateTotals| {
                format!(
                    "{}/{}  {:+} ({:+.1}%)",
                    total.actual,
                    total.estimated,
                    total.delta(),
                    total.percent()
                )
            };
            items.push(ListItem::new(format!("Overall  {}", label(report.total))));
            for (kind, groups) in [("Project", &report.by_project), ("Tag", &report.by_tag)] {
                items.extend(groups.iter().map(|group| {
                    let name = group.name.as_deref().unwrap_or("Unassigned").escape_debug();
                    ListItem::new(format!("{kind}: {name}  {}", label(group.totals)))
                }));
            }
            items.extend(report.by_task.iter().map(|task| {
                ListItem::new(format!(
                    "Task #{}: {}  {}/{}  {:+}",
                    task.id,
                    task.title.escape_debug(),
                    task.actual,
                    task.estimated,
                    task.delta()
                ))
            }));
        }
        draw_list(
            app,
            frame,
            content,
            Tab::Stats,
            "Estimates · actual / planned".into(),
            items,
            "No completed tasks with estimates.",
        );
        return;
    }
    let (area, title, unassigned) = if app.stats_view == StatsView::Tags {
        let [hint, list] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(content);
        frame.render_widget(
            Line::styled(
                "Multi-tag focus counts in each tag.",
                Style::new().fg(app.palette.muted),
            ),
            hint,
        );
        (
            list,
            "Focus by tag · time includes finished early",
            "No tag",
        )
    } else {
        (
            content,
            "Focus by project · time includes finished early",
            "No project",
        )
    };
    let (info, muted) = (app.palette.info, app.palette.muted);
    let items = stats
        .as_ref()
        .into_iter()
        .flat_map(|stats| app.stats_view.groups(stats))
        .map(|group| {
            let name: String = group
                .name
                .as_deref()
                .unwrap_or(unassigned)
                .chars()
                .map(|ch| if ch.is_control() { ' ' } else { ch })
                .collect();
            let time = if group.focus_time.as_secs() < 3600 {
                mmss(group.focus_time)
            } else {
                hm(group.focus_time)
            };
            ListItem::new(Line::from(vec![
                Span::styled(time, Style::new().fg(info)),
                Span::styled(
                    format!("  {} focus  ", group.completed_focus),
                    Style::new().fg(muted),
                ),
                Span::raw(name),
            ]))
        })
        .collect();
    draw_list(
        app,
        frame,
        area,
        Tab::Stats,
        title.into(),
        items,
        "No focus recorded for this period.",
    );
}

fn draw_stats_options<T: Copy + PartialEq, const N: usize>(
    frame: &mut Frame,
    area: Rect,
    options: [T; N],
    current: T,
    label: impl Fn(T) -> &'static str,
    selected: Style,
) -> Vec<(Rect, T)> {
    let mut x = area.x;
    let mut spans = Vec::new();
    let mut hits = Vec::new();
    for option in options {
        let text = format!(" {} ", label(option));
        let width = text.len() as u16;
        let style = if option == current {
            selected
        } else {
            Style::default()
        };
        spans.push(Span::styled(text, style));
        hits.push((
            Rect::new(x, area.y, width.min(area.right().saturating_sub(x)), 1),
            option,
        ));
        x += width + 1;
        spans.push(Span::raw(" "));
    }
    frame.render_widget(Line::from(spans), area);
    hits
}

fn draw_settings(app: &mut App, frame: &mut Frame, area: Rect) {
    let changes = match &app.prefs {
        Ok(saved) => app
            .edited
            .iter()
            .zip(saved)
            .filter(|(edited, saved)| edited != saved)
            .count(),
        Err(_) => 0,
    };
    let title: Line = if changes > 0 {
        Line::from(vec![
            Span::raw("Settings "),
            Span::styled(
                format!("- {changes} unsaved: w saves, Esc discards"),
                Style::new()
                    .fg(app.palette.warning)
                    .add_modifier(Modifier::BOLD),
            ),
        ])
    } else {
        Line::from("Settings")
    };
    if let Err(e) = &app.prefs {
        frame.render_widget(
            Paragraph::new(format!("Preferences unavailable: {e}"))
                .style(Style::new().fg(app.palette.error))
                .wrap(Wrap { trim: true })
                .block(Block::bordered().title(title)),
            area,
        );
        return;
    }
    let help_height = match area.height {
        0..=6 => 0,
        7..=10 => 3,
        _ => 4,
    };
    let [list_area, help_area] =
        Layout::vertical([Constraint::Min(3), Constraint::Length(help_height)]).areas(area);
    let label_width = (area.width as usize).saturating_sub(20).clamp(8, 35);
    let saved = app.prefs.clone().unwrap_or_default();
    let items = app
        .edited
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let (value, color) = match &p.value {
                PrefValue::Bool(true) => ("[x] on".to_string(), app.palette.success),
                PrefValue::Bool(false) => ("[ ] off".to_string(), app.palette.muted),
                PrefValue::Number { value, .. } => (format!("< {value} >"), app.palette.info),
                PrefValue::Choice { options, selected } => (
                    format!("< {} >", options.get(*selected).map_or("?", |s| s)),
                    app.palette.info,
                ),
            };
            let changed = if saved.get(i) == Some(p) { "" } else { " *" };
            let label: String = p.label.chars().take(label_width).collect();
            ListItem::new(Line::from(vec![
                Span::raw(format!("{label:<label_width$} ")),
                Span::styled(value, Style::new().fg(color)),
                Span::styled(changed, Style::new().fg(app.palette.warning)),
            ]))
        })
        .collect();
    draw_list(
        app,
        frame,
        list_area,
        Tab::Settings,
        title.into(),
        items,
        "No preferences.",
    );
    if help_height > 0
        && let Some(pref) = app.lists[Tab::Settings.index()]
            .selected()
            .and_then(|i| app.edited.get(i))
    {
        frame.render_widget(
            Paragraph::new(pref.help.clone())
                .style(Style::new().fg(app.palette.text))
                .wrap(Wrap { trim: true })
                .block(Block::new().borders(Borders::TOP).title(pref.label.clone())),
            help_area,
        );
    }
}

/// Appended to a Settings notice that does not fit the footer.
const DETAILS_HINT: &str = " (i)";

fn draw_footer(app: &App, frame: &mut Frame, area: Rect) {
    let (text, style) = if let Some(n) = &app.notice {
        (
            n.text.clone(),
            Style::new().fg(if n.error {
                app.palette.error
            } else {
                app.palette.accent
            }),
        )
    } else if let Some(e) = &app.refresh_error {
        (e.clone(), Style::new().fg(app.palette.error))
    } else {
        (String::new(), Style::new())
    };
    // A long Settings notice keeps its start and points to the details key.
    let text = if app.tab == Tab::Settings && text.chars().count() > usize::from(area.width) {
        let start = clip(
            text,
            usize::from(area.width).saturating_sub(DETAILS_HINT.len()),
        );
        format!("{start}{DETAILS_HINT}")
    } else {
        text
    };
    let wide = area.width >= 90;
    let hints = match (app.tab, wide) {
        (Tab::Tasks, true) => {
            "? help  a add  e edit  Space done  / find  f status  P proj  T tag  s start  v finish early"
        }
        (Tab::Tasks, false) => "? help  a add  e edit  s start/assign",
        (Tab::Projects | Tab::Tags, _) => "a add  e rename  d delete  Esc back  ? help  q quit",
        (Tab::Stats, true) => "? help  d day  w week  m month  b view  ↑/↓ scroll  Esc back",
        (Tab::Stats, false) => "? help  d/w/m period  b view  ↑/↓ scroll",
        (Tab::Settings, _) if app.prefs_dirty() => "? help  i details  w save  Esc discard",
        (Tab::Settings, _) => "? help  i details  ←/→ change  w save",
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::styled(text, style),
            Line::styled(hints, Style::new().fg(app.palette.muted)),
        ]),
        area,
    );
}

/// The visible slice of `value` that keeps `cursor` in view, and the
/// cursor's column within it.
fn text_window(value: &str, cursor: usize, avail: usize) -> (String, usize) {
    let start = (cursor + 1).saturating_sub(avail.max(1));
    (
        value.chars().skip(start).take(avail).collect(),
        cursor - start,
    )
}

fn clip(text: String, width: usize) -> String {
    if text.chars().count() <= width {
        return text;
    }
    let mut clipped: String = text.chars().take(width.saturating_sub(1)).collect();
    clipped.push('…');
    clipped
}

fn draw_form(
    form: &Form,
    frame: &mut Frame,
    area: Rect,
    accent: ratatui::style::Color,
    error: ratatui::style::Color,
    hits: &mut Hits,
) {
    let footer = 1 + u16::from(form.error.is_some()) + u16::from(form.name_prompt.is_some());
    let height = form.fields.len() as u16 + footer + 3;
    let popup = centered(area, 66, height);
    frame.render_widget(Clear, popup);
    let block = Block::bordered().title(form.title.clone());
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let avail = inner.width.saturating_sub(LABEL + 1) as usize;
    // On short terminals the rows scroll to keep the focused field visible.
    let visible = (inner.height.saturating_sub(footer) as usize).clamp(1, form.fields.len());
    let first = form.focus.saturating_sub(visible - 1);
    for (i, field) in form.fields.iter().enumerate().skip(first).take(visible) {
        let row = Rect::new(inner.x, inner.y + (i - first) as u16, inner.width, 1);
        if row.bottom() > inner.bottom() {
            break;
        }
        hits.fields.push((row, i));
        let focused = i == form.focus;
        let label_style = if focused {
            Style::new().fg(accent).add_modifier(Modifier::BOLD)
        } else {
            Style::new()
        };
        let mut spans = vec![Span::styled(
            format!("{:<width$}", field.label(), width = LABEL as usize),
            label_style,
        )];
        // Rows that can add a project or tag offer it, if there is room.
        let offer = form.name_kind_at(i).is_some() && (inner.width >= 56 || focused);
        let avail = if offer {
            avail.saturating_sub(NEW_OFFER.len() + 1)
        } else {
            avail
        };
        match field {
            Field::Text { value, cursor, .. } => {
                let (shown, column) = text_window(value, *cursor, avail);
                spans.push(Span::raw(shown));
                if focused {
                    let x = inner.x + LABEL + column as u16;
                    frame.set_cursor_position(Position::new(x.min(inner.right() - 1), row.y));
                }
            }
            Field::Choice {
                options, selected, ..
            } => {
                spans.push(Span::raw(clip(
                    format!("< {} >", options[*selected]),
                    avail,
                )));
            }
            Field::Due { .. } => {
                if let Some((name, detail)) = field.due_parts() {
                    if name == "Custom" {
                        // Drop the "Custom: " prefix when the row is too narrow
                        // to show a whole date after it.
                        let prefix = if avail >= 18 { "Custom: " } else { "" };
                        let (shown, column) =
                            text_window(&detail, detail.chars().count(), avail - prefix.len());
                        spans.push(Span::raw(format!("{prefix}{shown}")));
                        if focused {
                            let x = inner.x + LABEL + (prefix.len() + column) as u16;
                            frame.set_cursor_position(Position::new(
                                x.min(inner.right() - 1),
                                row.y,
                            ));
                        }
                    } else {
                        let full = if detail.is_empty() {
                            format!("< {name} >")
                        } else {
                            format!("< {name}  {detail} >")
                        };
                        // Narrow rows keep the exact date over the preset name.
                        let text = if full.chars().count() > avail && !detail.is_empty() {
                            format!("< {detail} >")
                        } else {
                            full
                        };
                        spans.push(Span::raw(clip(text, avail)));
                    }
                }
            }
            Field::Multi {
                options,
                checked,
                cursor,
                ..
            } => {
                if options.is_empty() {
                    spans.push(Span::raw("(no tags)"));
                }
                // Scroll so the cursor item stays visible.
                let widths: Vec<usize> = options.iter().map(|o| o.chars().count() + 5).collect();
                let mut first = *cursor;
                let mut used = widths.get(*cursor).copied().unwrap_or(0);
                while first > 0 && used + widths[first - 1] <= avail {
                    first -= 1;
                    used += widths[first];
                }
                for (j, option) in options.iter().enumerate().skip(first) {
                    let style = if focused && j == *cursor {
                        Style::new().add_modifier(Modifier::REVERSED)
                    } else {
                        Style::new()
                    };
                    spans.push(Span::styled(
                        format!("[{}]{} ", if checked[j] { 'x' } else { ' ' }, option),
                        style,
                    ));
                }
            }
        }
        // The content line may run long; the offer is drawn over its tail.
        let content = Rect::new(
            row.x,
            row.y,
            row.width.saturating_sub(NEW_OFFER.len() as u16 + 1),
            1,
        );
        if offer {
            frame.render_widget(Line::from(spans), content);
            frame.render_widget(
                Line::styled(NEW_OFFER, Style::new().add_modifier(Modifier::DIM)),
                Rect::new(
                    row.right() - NEW_OFFER.len() as u16,
                    row.y,
                    NEW_OFFER.len() as u16,
                    1,
                ),
            );
        } else {
            frame.render_widget(Line::from(spans), row);
        }
    }
    let mut y = inner.y + visible as u16;
    if let Some(message) = &form.error {
        let r = Rect::new(inner.x, y, inner.width, 1);
        frame.render_widget(
            Paragraph::new(message.clone()).style(Style::new().fg(error)),
            r,
        );
        y += 1;
    }
    if let Some(prompt) = &form.name_prompt {
        let Field::Text {
            label,
            value,
            cursor,
        } = &prompt.input
        else {
            return;
        };
        let row = Rect::new(inner.x, y, inner.width, 1);
        let label = format!("{label}: ");
        let room = (inner.width as usize).saturating_sub(label.chars().count());
        let (shown, column) = text_window(value, *cursor, room);
        frame.render_widget(
            Line::from(vec![
                Span::styled(
                    label.clone(),
                    Style::new().fg(accent).add_modifier(Modifier::BOLD),
                ),
                Span::raw(shown),
            ]),
            row,
        );
        let x = inner.x + label.chars().count() as u16 + column as u16;
        frame.set_cursor_position(Position::new(x.min(inner.right() - 1), row.y));
        y += 1;
    }
    if y < inner.bottom() {
        let hint = if form.name_prompt.is_some() {
            "Enter add  Esc cancel"
        } else {
            "Tab next  Ctrl+S save  Esc cancel"
        };
        frame.render_widget(
            Line::styled(hint, Style::new().add_modifier(Modifier::DIM)),
            Rect::new(inner.x, inner.bottom() - 1, inner.width, 1),
        );
    }
}

fn draw_confirm(
    confirm: &Confirm,
    frame: &mut Frame,
    area: Rect,
    accent: ratatui::style::Color,
) -> Vec<(Rect, bool)> {
    let width = (confirm.text.chars().count() as u16 + 4).max(30);
    let popup = centered(area, width, 5);
    frame.render_widget(Clear, popup);
    let block = Block::bordered().title("Confirm");
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    frame.render_widget(
        Paragraph::new(confirm.text.clone()).wrap(Wrap { trim: true }),
        Rect::new(
            inner.x,
            inner.y,
            inner.width,
            inner.height.saturating_sub(1),
        ),
    );
    let y = inner.bottom() - 1;
    let yes = Rect::new(inner.x + 1, y, 7, 1);
    let no = Rect::new(inner.x + 10, y, 6, 1);
    let style = |on: bool| {
        if on {
            Style::new()
                .fg(accent)
                .add_modifier(Modifier::REVERSED | Modifier::BOLD)
        } else {
            Style::new()
        }
    };
    frame.render_widget(Line::styled("[ Yes ]", style(confirm.yes)), yes);
    frame.render_widget(Line::styled("[ No ]", style(!confirm.yes)), no);
    vec![(yes, true), (no, false)]
}

fn help_line(key: &'static str, action: &'static str, palette: &Palette) -> Line<'static> {
    if action.is_empty() {
        Line::styled(
            key,
            Style::new().fg(palette.text).add_modifier(Modifier::BOLD),
        )
    } else {
        Line::from(vec![
            Span::styled(format!("{key:<12}"), Style::new().fg(palette.accent)),
            Span::styled(action, Style::new().fg(palette.text)),
        ])
    }
}

fn draw_help(tab: Tab, palette: &Palette, scroll: &mut u16, frame: &mut Frame, area: Rect) {
    let commands: &[(&str, &str)] = match tab {
        Tab::Tasks => &[
            ("Tasks", ""),
            ("a", "Add a task"),
            ("e / Enter", "Edit the selected task"),
            ("Space / x", "Complete or reopen the task"),
            ("d", "Delete the selected task"),
            ("Filters", ""),
            ("/", "Search by title or description"),
            ("f", "Show all, pending or completed"),
            ("P", "Cycle project filters"),
            ("T", "Cycle tag filters"),
            ("Esc", "Clear filters"),
            ("Timer", ""),
            ("s", "Start focus, or move the rest to the task"),
            ("A", "Remove the task from the whole focus"),
            ("n", "Start the next interval"),
            ("p / r", "Pause or resume"),
            ("S / c", "Skip or cancel (neither keeps time)"),
            ("v", "Finish the focus early and keep its time"),
            ("Data", ""),
            ("E / I", "Export or import a backup"),
        ],
        Tab::Projects | Tab::Tags => &[
            ("a", "Add a name"),
            ("e / Enter", "Rename the selected row"),
            ("d", "Delete the selected row"),
        ],
        Tab::Stats => &[
            ("d / w / m", "Show day, week or month"),
            ("b", "Cycle totals, projects, tags and estimates"),
            ("↑ / ↓", "Select and scroll the report"),
        ],
        Tab::Settings => &[
            ("i", "Explain the selected setting"),
            ("← / →", "Change a value"),
            ("+ / -", "Change a number by five"),
            ("p", "Choose a palette file"),
            ("w", "Save preferences"),
            ("Esc", "Discard unsaved changes or return"),
        ],
    };
    let flows: &[&str] = if tab == Tab::Tasks {
        &[
            "Common flows",
            "Finished early",
            "  v, then Yes. The time stays as",
            "  worked time, not a pomodoro.",
            "Continue on another task",
            "  Select it, press s, then Yes.",
            "  Time so far stays with the old",
            "  task; the rest moves.",
            "Marked done by mistake",
            "  Find it under Completed and",
            "  press Space or x to reopen it.",
        ]
    } else {
        &[]
    };
    let common = [
        ("Navigation", ""),
        ("↑ / ↓", "Move between rows"),
        ("Tab / 1–5", "Switch tabs"),
        ("q", "Quit and leave the timer running"),
    ];
    let flows = flows.iter().map(|text| {
        if text.starts_with(' ') {
            Line::styled(*text, Style::new().fg(palette.text))
        } else {
            Line::styled(
                *text,
                Style::new().fg(palette.text).add_modifier(Modifier::BOLD),
            )
        }
    });
    let lines: Vec<_> = commands
        .iter()
        .map(|(key, action)| help_line(key, action, palette))
        .chain(flows)
        .chain(
            common
                .iter()
                .map(|(key, action)| help_line(key, action, palette)),
        )
        .collect();
    let popup = centered(area, 66, lines.len() as u16 + 2);
    *scroll = (*scroll).min((lines.len() as u16).saturating_sub(popup.height.saturating_sub(2)));
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(lines).scroll((*scroll, 0)).block(
            Block::bordered().title(format!("{} help · ↑/↓ scroll · Esc closes", tab.title())),
        ),
        popup,
    );
}
