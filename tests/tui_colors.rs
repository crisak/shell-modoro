//! Colors of the TUI: each one is checked on a test buffer, and each has a
//! word or symbol next to it that carries the same meaning.
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend, buffer::Buffer, style::Color};
use shell_modoro::{
    catalog::{self, Kind, TaskInput, TaskUpdate},
    storage,
    timer::Phase,
    tui::{App, Tab, runtime::*},
};
use std::{cell::RefCell, path::Path, rc::Rc, time::Duration};
use tempfile::tempdir;

const BACKGROUND: Color = Color::Rgb(1, 1, 1);
const ACCENT: Color = Color::Rgb(10, 0, 0);
const TEXT: Color = Color::Rgb(20, 0, 0);
const MUTED: Color = Color::Rgb(30, 0, 0);
const ERROR: Color = Color::Rgb(40, 0, 0);
const WARNING: Color = Color::Rgb(50, 0, 0);
const ALERT: Color = Color::Rgb(60, 0, 0);
const SUCCESS: Color = Color::Rgb(70, 0, 0);
const INFO: Color = Color::Rgb(80, 0, 0);

fn palette() -> Palette {
    Palette {
        background: BACKGROUND,
        accent: ACCENT,
        text: TEXT,
        muted: MUTED,
        error: ERROR,
        warning: WARNING,
        alert: ALERT,
        success: SUCCESS,
        info: INFO,
    }
}

#[derive(Default)]
struct Shared {
    timer: Option<TimerView>,
    prefs: Vec<Pref>,
    today: Option<chrono::NaiveDate>,
    today_calls: usize,
}

struct Mock(Rc<RefCell<Shared>>);

impl Runtime for Mock {
    fn status(&mut self) -> RuntimeResult<Status> {
        Ok(Status {
            timer: self.0.borrow().timer.clone().unwrap_or_default(),
            worker: WorkerView {
                running: true,
                detail: "pid 7".into(),
            },
        })
    }
    fn act(&mut self, _: Action) -> RuntimeResult<()> {
        Ok(())
    }
    fn stats(&mut self, _: Period) -> RuntimeResult<Stats> {
        Ok(Stats {
            completed_focus: 3,
            completed_breaks: 2,
            focus_time: Duration::from_secs(5400),
            by_project: vec![FocusGroup {
                name: Some("Home".into()),
                completed_focus: 2,
                focus_time: Duration::from_secs(600),
            }],
            ..Default::default()
        })
    }
    fn preferences(&mut self) -> RuntimeResult<Vec<Pref>> {
        Ok(self.0.borrow().prefs.clone())
    }
    fn set_preferences(&mut self, _: &[Pref], _: &[Pref]) -> RuntimeResult<()> {
        Ok(())
    }
    fn export(&mut self, _: &Path) -> RuntimeResult<String> {
        Ok(String::new())
    }
    fn import(&mut self, _: &Path) -> RuntimeResult<String> {
        Ok(String::new())
    }
    fn palette(&mut self) -> Option<Palette> {
        Some(palette())
    }
    fn today(&mut self) -> chrono::NaiveDate {
        let mut shared = self.0.borrow_mut();
        shared.today_calls += 1;
        shared.today.unwrap()
    }
}

fn date(text: &str) -> chrono::NaiveDate {
    text.parse().unwrap()
}

struct Fixture {
    _dir: tempfile::TempDir,
    shared: Rc<RefCell<Shared>>,
    app: App,
}

/// Today is 2026-06-15. Task #1 has no due date so that it takes the selection;
/// the others are overdue, due today, due later and completed with a past date.
fn fixture() -> Fixture {
    let dir = tempdir().unwrap();
    let path = dir.path().to_path_buf();
    let home = catalog::add_named(&path, Kind::Project, "Home").unwrap().id;
    let tag = catalog::add_named(&path, Kind::Tag, "deep").unwrap().id;
    let task = |title: &str, due: Option<&str>, estimate: Option<u32>| TaskInput {
        title: title.into(),
        project_id: Some(home),
        tag_ids: vec![tag],
        due_date: due.map(str::to_owned),
        estimate,
        ..Default::default()
    };
    catalog::add_task(&path, task("Alpha", None, None)).unwrap();
    catalog::add_task(&path, task("Behind", Some("2026-06-14"), None)).unwrap();
    catalog::add_task(&path, task("Current", Some("2026-06-15"), None)).unwrap();
    catalog::add_task(&path, task("Later", Some("2026-06-20"), None)).unwrap();
    catalog::add_task(&path, task("Closed", Some("2026-06-01"), None)).unwrap();
    catalog::add_task(&path, task("Busy", None, Some(2))).unwrap();
    catalog::add_task(&path, task("Fine", None, Some(2))).unwrap();
    catalog::update_task(
        &path,
        5,
        TaskUpdate {
            status: Some("completed".into()),
            ..Default::default()
        },
    )
    .unwrap();
    for _ in 0..3 {
        log_focus(&path, 6);
    }
    for _ in 0..2 {
        log_focus(&path, 7);
    }
    let shared = Rc::new(RefCell::new(Shared {
        today: Some(date("2026-06-15")),
        prefs: vec![
            Pref {
                key: "sound".into(),
                label: "Sound".into(),
                value: PrefValue::Bool(true),
                help: String::new(),
            },
            Pref {
                key: "autostart".into(),
                label: "Autostart".into(),
                value: PrefValue::Bool(false),
                help: String::new(),
            },
            Pref {
                key: "auto_advance".into(),
                label: "Automatic".into(),
                value: PrefValue::Bool(false),
                help: String::new(),
            },
        ],
        ..Default::default()
    }));
    let app = App::new(&path, Box::new(Mock(shared.clone())));
    Fixture {
        _dir: dir,
        shared,
        app,
    }
}

fn log_focus(path: &Path, task: i64) {
    let db = storage::open_writable(path).unwrap();
    db.execute(
        "INSERT INTO sessions(task_id,snapshot_task_id,phase,outcome,duration_ms,elapsed_ms,started_at_ms,ended_at_ms) VALUES (?1,?1,'focus','completed',1500000,1500000,0,0)",
        rusqlite::params![task],
    )
    .unwrap();
}

fn render(app: &mut App, w: u16, h: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    terminal.backend().buffer().clone()
}

fn row(buffer: &Buffer, y: u16) -> String {
    (0..buffer.area.width)
        .map(|x| buffer[(x, y)].symbol())
        .collect()
}

fn text(buffer: &Buffer) -> String {
    (0..buffer.area.height)
        .map(|y| row(buffer, y))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The foreground of the first cell of `needle` in the first row that has it.
fn fg(buffer: &Buffer, needle: &str) -> Color {
    fg_in(buffer, "", needle)
}

/// Like `fg`, but only in rows that also contain `marker`; the selected row is
/// drawn as a highlight, so a check on a row's own colors names another row.
fn fg_in(buffer: &Buffer, marker: &str, needle: &str) -> Color {
    for y in 0..buffer.area.height {
        let line = row(buffer, y);
        if !line.contains(marker) {
            continue;
        }
        if let Some(byte) = line.find(needle) {
            let x = line[..byte].chars().count() as u16;
            return buffer[(x, y)].fg;
        }
    }
    panic!("`{needle}` is not on screen:\n{}", text(buffer));
}

fn press(app: &mut App, code: KeyCode) {
    app.handle_event(Event::Key(KeyEvent {
        code,
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }));
}

fn select(app: &mut App, tab: Tab, title: &str) {
    while app.tab() != tab {
        press(app, KeyCode::Tab);
    }
    for _ in 0..12 {
        if selected_row(app).contains(title) {
            return;
        }
        press(app, KeyCode::Down);
    }
    panic!("`{title}` was not selectable");
}

fn selected_row(app: &mut App) -> String {
    let buffer = render(app, 100, 30);
    text(&buffer)
        .lines()
        .find(|line| line.contains("│> "))
        .unwrap_or_default()
        .to_string()
}

fn timer(state: RunState, phase: Phase) -> TimerView {
    TimerView {
        state,
        phase: Some(phase),
        remaining: Duration::from_secs(600),
        duration: Duration::from_secs(1500),
        task_id: Some(6),
        task_name: Some("Busy".into()),
        task_estimate: Some(2),
        task_completed_focus: Some(3),
    }
}

#[test]
fn overdue_is_alert_and_due_today_is_warning_with_the_date_kept() {
    let mut f = fixture();
    let b = render(&mut f.app, 120, 30);
    let screen = text(&b);
    assert!(screen.contains("due 2026-06-14"), "{screen}");
    assert_eq!(fg(&b, "due 2026-06-14"), ALERT);
    assert_eq!(fg(&b, "due 2026-06-15"), WARNING);
    let later = fg(&b, "due 2026-06-20");
    assert!(![ALERT, WARNING].contains(&later));
}

#[test]
fn completed_tasks_are_never_overdue_and_stay_dimmed() {
    let mut f = fixture();
    let b = render(&mut f.app, 120, 30);
    assert_eq!(fg(&b, "due 2026-06-01"), MUTED);
    assert_eq!(fg(&b, "Closed"), MUTED);
    let pending = fg(&b, "Behind");
    assert!(![ALERT, WARNING, INFO, SUCCESS, MUTED].contains(&pending));
}

#[test]
fn the_detail_panel_says_overdue_and_due_today_in_words() {
    let mut f = fixture();
    select(&mut f.app, Tab::Tasks, "Behind");
    let b = render(&mut f.app, 100, 30);
    assert!(text(&b).contains("overdue"), "{}", text(&b));
    assert_eq!(fg(&b, "overdue"), ALERT);
    select(&mut f.app, Tab::Tasks, "Current");
    let b = render(&mut f.app, 100, 30);
    assert!(text(&b).contains("due today"), "{}", text(&b));
    assert_eq!(fg(&b, "due today"), WARNING);
    select(&mut f.app, Tab::Tasks, "Closed");
    let b = render(&mut f.app, 100, 30);
    assert!(!text(&b).contains("overdue"), "{}", text(&b));
}

#[test]
fn today_comes_from_the_refresh_and_drawing_does_not_ask_for_it() {
    let mut f = fixture();
    let calls = f.shared.borrow().today_calls;
    render(&mut f.app, 100, 30);
    render(&mut f.app, 40, 20);
    assert_eq!(f.shared.borrow().today_calls, calls);

    f.shared.borrow_mut().today = Some(date("2026-06-16"));
    let b = render(&mut f.app, 120, 30);
    assert_eq!(fg(&b, "due 2026-06-15"), WARNING, "no refresh yet");
    f.app.refresh();
    let b = render(&mut f.app, 120, 30);
    assert_eq!(fg(&b, "due 2026-06-15"), ALERT);
}

#[test]
fn project_and_tags_have_their_own_colors_apart_from_the_title() {
    let mut f = fixture();
    let b = render(&mut f.app, 120, 30);
    assert_eq!(fg_in(&b, "Behind", "@Home"), INFO);
    assert_eq!(fg_in(&b, "Behind", "#deep"), SUCCESS);
    assert_ne!(fg_in(&b, "Behind", "Behind"), INFO);
    assert_ne!(fg_in(&b, "Behind", "Behind"), SUCCESS);
}

#[test]
fn a_task_over_its_estimate_is_warned_in_the_list_and_in_words_in_the_detail() {
    let mut f = fixture();
    let b = render(&mut f.app, 120, 30);
    assert!(text(&b).contains("[3/2"), "{}", text(&b));
    assert_eq!(fg(&b, "[3/2"), WARNING);
    assert_ne!(fg(&b, "[2/2"), WARNING);
    select(&mut f.app, Tab::Tasks, "Busy");
    let b = render(&mut f.app, 100, 30);
    assert!(text(&b).contains("1 over"), "{}", text(&b));
    assert_eq!(fg(&b, "(1 over)"), WARNING);
    select(&mut f.app, Tab::Tasks, "Fine");
    assert!(!text(&render(&mut f.app, 100, 30)).contains(" over"));
}

#[test]
fn the_timer_panel_warns_about_the_estimate_with_a_hint() {
    let mut f = fixture();
    f.shared.borrow_mut().timer = Some(timer(RunState::Running, Phase::Focus));
    f.app.refresh();
    let b = render(&mut f.app, 120, 30);
    assert!(text(&b).contains("3/2 focus (1 over)"), "{}", text(&b));
    assert_eq!(fg(&b, "(1 over)"), WARNING);
}

#[test]
fn break_focus_and_pause_differ_by_color_and_keep_the_phase_word() {
    let mut f = fixture();
    let mut head = |state, phase, word: &str| {
        f.shared.borrow_mut().timer = Some(timer(state, phase));
        f.app.refresh();
        let b = render(&mut f.app, 120, 30);
        assert!(text(&b).contains(word), "{}", text(&b));
        fg(&b, word)
    };
    let focus = head(RunState::Running, Phase::Focus, "Focus running");
    let short = head(RunState::Running, Phase::ShortBreak, "Short break running");
    let long = head(RunState::Running, Phase::LongBreak, "Long break running");
    let paused = head(RunState::Paused, Phase::ShortBreak, "Short break");
    assert_eq!(focus, ACCENT);
    assert_eq!((short, long), (SUCCESS, SUCCESS));
    assert_eq!(paused, MUTED);
}

#[test]
fn the_break_gauge_is_calm_and_the_paused_gauge_is_muted() {
    let mut f = fixture();
    let gauge = |f: &mut Fixture, state, phase| {
        f.shared.borrow_mut().timer = Some(timer(state, phase));
        f.app.refresh();
        let b = render(&mut f.app, 120, 30);
        (0..b.area.height)
            .flat_map(|y| (0..b.area.width).map(move |x| (x, y)))
            .filter(|&(x, y)| b[(x, y)].symbol() == "━")
            .map(|(x, y)| b[(x, y)].fg)
            .map(|c| format!("{c:?}"))
            .collect::<std::collections::BTreeSet<_>>()
    };
    let in_break = gauge(&mut f, RunState::Running, Phase::ShortBreak);
    assert!(in_break.contains(&format!("{SUCCESS:?}")), "{in_break:?}");
    assert!(!in_break.contains(&format!("{ACCENT:?}")), "{in_break:?}");
    let paused = gauge(&mut f, RunState::Paused, Phase::Focus);
    assert!(!paused.contains(&format!("{SUCCESS:?}")), "{paused:?}");
    assert!(!paused.contains(&format!("{ACCENT:?}")), "{paused:?}");
}

#[test]
fn settings_on_and_off_differ_by_color_and_by_symbol() {
    let mut f = fixture();
    while f.app.tab() != Tab::Settings {
        press(&mut f.app, KeyCode::Tab);
    }
    let b = render(&mut f.app, 100, 30);
    assert!(text(&b).contains("[x] on") && text(&b).contains("[ ] off"));
    assert_eq!(fg_in(&b, "Autostart", "[ ] off"), MUTED);
    press(&mut f.app, KeyCode::Down);
    let b = render(&mut f.app, 100, 30);
    assert_eq!(fg_in(&b, "Sound", "[x] on"), SUCCESS);
}

#[test]
fn secondary_tabs_use_more_than_the_accent_text_and_muted_colors() {
    let mut f = fixture();
    let used = |app: &mut App, tab: Tab| {
        while app.tab() != tab {
            press(app, KeyCode::Tab);
        }
        let b = render(app, 100, 30);
        (0..b.area.height)
            .flat_map(|y| (0..b.area.width).map(move |x| (x, y)))
            .filter(|&(x, y)| b[(x, y)].symbol() != " ")
            .map(|(x, y)| format!("{:?}", b[(x, y)].fg))
            .collect::<std::collections::BTreeSet<_>>()
    };
    let extra = [format!("{INFO:?}"), format!("{SUCCESS:?}")];
    for tab in [Tab::Projects, Tab::Tags, Tab::Stats, Tab::Settings] {
        let colors = used(&mut f.app, tab);
        assert!(
            extra.iter().any(|c| colors.contains(c)),
            "{tab:?} has {colors:?}"
        );
    }
}

#[test]
fn the_layout_keeps_its_text_at_40_and_100_columns() {
    let mut f = fixture();
    for width in [40, 100] {
        let screen = text(&render(&mut f.app, width, 24));
        assert!(screen.contains("Behind"), "{width}: {screen}");
        assert!(screen.contains("Tasks"), "{width}: {screen}");
    }
}

#[test]
fn a_long_settings_notice_keeps_its_start_and_points_to_details_when_narrow() {
    let mut f = fixture();
    while f.app.tab() != Tab::Settings {
        press(&mut f.app, KeyCode::Tab);
    }
    press(&mut f.app, KeyCode::Down);
    press(&mut f.app, KeyCode::Down);
    press(&mut f.app, KeyCode::Right);
    let full = "On: each finished focus or break starts the next one by itself";

    let narrow = text(&render(&mut f.app, 40, 24));
    let line = narrow
        .lines()
        .find(|line| line.starts_with("On: each"))
        .unwrap_or_else(|| panic!("{narrow}"));
    assert_eq!(line.chars().count(), 40, "{line}");
    assert!(line.ends_with("… (i)"), "{line}");

    let wide = text(&render(&mut f.app, 100, 24));
    assert!(wide.contains(full), "{wide}");
    assert!(!wide.contains("(i)"), "{wide}");
}
