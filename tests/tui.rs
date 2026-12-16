use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::{Terminal, backend::TestBackend};
use shell_modoro::{
    catalog::{self, Kind, TaskInput, TaskUpdate},
    storage,
    timer::Phase,
    tui::{App, Tab, run_loop, runtime::*},
};
use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
};
use tempfile::tempdir;

#[derive(Default)]
struct Shared {
    actions: Vec<Action>,
    saved: Vec<Vec<Pref>>,
    timer: Option<TimerView>,
}

struct Mock(Rc<RefCell<Shared>>, Vec<Pref>);

impl Runtime for Mock {
    fn status(&mut self) -> RuntimeResult<Status> {
        let custom = self.0.borrow().timer.clone();
        Ok(Status {
            timer: custom.unwrap_or(TimerView {
                state: RunState::Running,
                phase: Some(Phase::Focus),
                remaining: std::time::Duration::from_secs(754),
                duration: std::time::Duration::from_secs(1500),
                task_id: Some(1),
                task_estimate: None,
                task_completed_focus: None,
                task_name: Some("Write report".into()),
            }),
            worker: WorkerView {
                running: true,
                detail: "pid 7".into(),
            },
        })
    }
    fn act(&mut self, action: Action) -> RuntimeResult<()> {
        self.0.borrow_mut().actions.push(action);
        Ok(())
    }
    fn stats(&mut self, period: Period) -> RuntimeResult<Stats> {
        use std::time::Duration;
        Ok(Stats {
            completed_focus: 3,
            completed_breaks: 2,
            by_project: vec![FocusGroup {
                name: Some(format!("{} project", period.label())),
                completed_focus: 2,
                focus_time: Duration::from_secs(600),
            }],
            by_tag: [Some("QA"), None]
                .into_iter()
                .chain((0..8).map(|_| Some("Operations")))
                .map(|name| FocusGroup {
                    name: name.map(str::to_owned),
                    completed_focus: 1,
                    focus_time: Duration::from_secs(300),
                })
                .chain([FocusGroup {
                    name: Some("Last tag".into()),
                    completed_focus: 1,
                    focus_time: Duration::from_secs(30),
                }])
                .collect(),
            ..Default::default()
        })
    }
    fn preferences(&mut self) -> RuntimeResult<Vec<Pref>> {
        Ok(self.1.clone())
    }
    fn set_preferences(&mut self, _: &[Pref], edited: &[Pref]) -> RuntimeResult<()> {
        self.0.borrow_mut().saved.push(edited.to_vec());
        self.1 = edited.to_vec();
        Ok(())
    }
    fn export(&mut self, _: &Path) -> RuntimeResult<String> {
        Ok("exported".into())
    }
    fn import(&mut self, _: &Path) -> RuntimeResult<String> {
        Ok("imported".into())
    }
    fn palette(&mut self) -> Option<Palette> {
        None
    }
}

fn prefs() -> Vec<Pref> {
    vec![Pref {
        key: "autostart".into(),
        label: "Autostart".into(),
        value: PrefValue::Bool(false),
        help: "Start at login.".into(),
    }]
}

struct Fixture {
    _dir: tempfile::TempDir,
    path: std::path::PathBuf,
    shared: Rc<RefCell<Shared>>,
    app: App,
}

fn fixture() -> Fixture {
    fixture_with(|_| {})
}

/// A fixture whose catalog is adjusted before the app first loads it.
fn fixture_with(setup: impl FnOnce(&Path)) -> Fixture {
    let dir = tempdir().unwrap();
    let path = dir.path().to_path_buf();
    catalog::add_named(&path, Kind::Project, "Home").unwrap();
    for title in ["Write report", "Fix bug"] {
        catalog::add_task(
            &path,
            TaskInput {
                title: title.into(),
                ..Default::default()
            },
        )
        .unwrap();
    }
    setup(&path);
    let shared = Rc::new(RefCell::new(Shared::default()));
    let app = App::new(&path, Box::new(Mock(shared.clone(), prefs())));
    Fixture {
        _dir: dir,
        path,
        shared,
        app,
    }
}

fn key(code: KeyCode) -> Event {
    Event::Key(KeyEvent {
        code,
        modifiers: KeyModifiers::NONE,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    })
}
fn ch(c: char) -> Event {
    key(KeyCode::Char(c))
}
fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle_event(ch(c));
    }
}
fn screen(app: &mut App, w: u16, h: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..h)
        .map(|y| (0..w).map(|x| buffer[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}
fn locate(text: &str, needle: &str) -> (u16, u16) {
    for (y, line) in text.lines().enumerate() {
        if let Some(x) = line.find(needle) {
            return (line[..x].chars().count() as u16, y as u16);
        }
    }
    panic!("{needle:?} not on screen:\n{text}");
}
fn click(app: &mut App, (x, y): (u16, u16)) {
    app.handle_event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    }));
}

#[test]
fn stats_switches_periods_and_scrolls_breakdowns_in_a_small_terminal() {
    let mut f = fixture();
    f.app.handle_event(ch('4'));
    f.app.handle_event(ch('b'));
    let projects = screen(&mut f.app, 46, 14);
    assert!(
        projects.contains("10:00  2 focus  day project"),
        "{projects}"
    );
    f.app.handle_event(ch('w'));
    assert!(screen(&mut f.app, 46, 14).contains("week project"));

    let current = screen(&mut f.app, 46, 14);
    let (x, y) = locate(&current, "Projects   Tags");
    click(&mut f.app, (x + 11, y));
    let tags = screen(&mut f.app, 46, 14);
    assert!(
        tags.contains("Multi-tag focus counts in each tag."),
        "{tags}"
    );
    assert!(tags.contains("05:00  1 focus  No tag"), "{tags}");
    f.app.handle_event(key(KeyCode::End));
    assert!(screen(&mut f.app, 46, 14).contains("Last tag"));
    f.app.handle_event(ch('b'));
    assert!(screen(&mut f.app, 46, 14).contains("Estimates"));
    f.app.handle_event(ch('b'));
    assert!(screen(&mut f.app, 46, 14).contains("Focus completed: 3"));
}

#[test]
fn smoke_wide_layout_shows_all_panels() {
    let mut f = fixture();
    let s = screen(&mut f.app, 120, 30);
    for want in [
        "Tasks (2)",
        "Write report",
        "Timer",
        "Focus running",
        "12:34",
        "Today",
        "Worker running",
        "Focus completed: 3",
    ] {
        assert!(s.contains(want), "missing {want:?}:\n{s}");
    }
}

#[test]
fn small_and_tiny_terminals_do_not_panic() {
    let mut f = fixture();
    let s = screen(&mut f.app, 50, 12);
    assert!(
        s.contains("Focus 12:34") && s.contains("Write report"),
        "{s}"
    );
    assert!(screen(&mut f.app, 20, 5).contains("too small"));
    for (w, h) in [(1, 1), (40, 10), (200, 3)] {
        screen(&mut f.app, w, h);
    }
}

#[test]
fn navigation_with_arrows_vim_and_tabs() {
    let mut f = fixture();
    f.shared.borrow_mut().timer = Some(TimerView::default());
    f.app.refresh();
    f.app.handle_event(ch('j'));
    f.app.handle_event(ch('s'));
    f.app.handle_event(key(KeyCode::Up));
    f.app.handle_event(ch('s'));
    assert_eq!(
        f.shared.borrow().actions,
        [Action::Start { task_id: 2 }, Action::Start { task_id: 1 }]
    );
    f.app.handle_event(key(KeyCode::Tab));
    let s = screen(&mut f.app, 100, 24);
    assert!(s.contains("Projects (1)") && s.contains("Home"), "{s}");
    f.app.handle_event(ch('5'));
    assert!(screen(&mut f.app, 100, 24).contains("Autostart"));
    f.app.handle_event(key(KeyCode::Esc));
    assert!(screen(&mut f.app, 100, 24).contains("Tasks (2)"));
}

#[test]
fn add_edit_form_validates_and_shows_errors() {
    let mut f = fixture();
    f.app.handle_event(ch('a'));
    f.app.handle_event(Event::Key(KeyEvent::new(
        KeyCode::Char('s'),
        KeyModifiers::CONTROL,
    )));
    assert!(screen(&mut f.app, 100, 24).contains("name must be nonempty"));
    type_text(&mut f.app, "New thing");
    f.app.handle_event(Event::Key(KeyEvent::new(
        KeyCode::Char('s'),
        KeyModifiers::CONTROL,
    )));
    let tasks = catalog::list_tasks(&f.path, &Default::default()).unwrap();
    assert_eq!(tasks.len(), 3);
    assert_eq!(tasks[2].title, "New thing");
    assert!(screen(&mut f.app, 100, 24).contains("Added task #3"));
}

#[test]
fn edit_detects_concurrent_change_and_requires_second_save() {
    let mut f = fixture();
    f.app.handle_event(ch('e'));
    type_text(&mut f.app, "!");
    catalog::update_task(
        &f.path,
        1,
        TaskUpdate {
            priority: Some("high".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let save = Event::Key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
    f.app.handle_event(save.clone());
    assert_eq!(
        catalog::show_task(&f.path, 1).unwrap().title,
        "Write report"
    );
    assert!(screen(&mut f.app, 100, 24).contains("changed elsewhere (priority)"));
    f.app.handle_event(save);
    assert_eq!(
        catalog::show_task(&f.path, 1).unwrap().title,
        "Write report!"
    );
}

#[test]
fn delete_requires_confirmation_and_escape_cancels() {
    let mut f = fixture();
    f.app.handle_event(ch('d'));
    assert!(screen(&mut f.app, 100, 24).contains("Delete task #1"));
    f.app.handle_event(key(KeyCode::Esc));
    assert_eq!(
        catalog::list_tasks(&f.path, &Default::default())
            .unwrap()
            .len(),
        2
    );
    f.app.handle_event(ch('d'));
    f.app.handle_event(key(KeyCode::Enter)); // focus starts on No
    assert_eq!(
        catalog::list_tasks(&f.path, &Default::default())
            .unwrap()
            .len(),
        2
    );
    f.app.handle_event(ch('d'));
    f.app.handle_event(ch('y'));
    assert_eq!(
        catalog::list_tasks(&f.path, &Default::default())
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn mouse_selects_tabs_rows_and_double_click_edits() {
    let mut f = fixture();
    f.shared.borrow_mut().timer = Some(TimerView::default());
    f.app.refresh();
    let s = screen(&mut f.app, 100, 24);
    click(&mut f.app, locate(&s, "Fix bug"));
    f.app.handle_event(ch('s'));
    assert_eq!(f.shared.borrow().actions, [Action::Start { task_id: 2 }]);
    let at = locate(&s, "Fix bug");
    click(&mut f.app, at);
    click(&mut f.app, at);
    assert!(screen(&mut f.app, 100, 24).contains("Edit task #2"));
    f.app.handle_event(key(KeyCode::Esc));
    click(&mut f.app, locate(&s, "Projects"));
    assert!(screen(&mut f.app, 100, 24).contains("Projects (1)"));
    assert_eq!(f.app.tab(), Tab::Projects);
}

#[test]
fn active_focus_can_be_attached_and_completed_rows_can_be_reopened() {
    let mut f = fixture();
    f.shared.borrow_mut().timer = Some(timer(RunState::Running, Phase::Focus, 500, None));
    f.app.refresh();
    f.app.handle_event(ch('s'));
    assert_eq!(
        f.shared.borrow().actions,
        [Action::Assign { task_id: Some(1) }]
    );

    f.shared.borrow_mut().timer = Some(timer(RunState::Running, Phase::Focus, 490, Some(1)));
    f.app.refresh();
    f.app.handle_event(ch(' '));
    assert!(screen(&mut f.app, 100, 24).contains("timer will keep running"));
    f.app.handle_event(ch('y'));
    let screen_text = screen(&mut f.app, 100, 24);
    assert!(screen_text.find("Fix bug").unwrap() < screen_text.find("Completed").unwrap());
    assert!(screen_text.contains("Space reopens it"));
    click(&mut f.app, locate(&screen_text, "Completed"));
    f.app.handle_event(ch(' '));
    assert_eq!(catalog::show_task(&f.path, 1).unwrap().status, "pending");

    // Nothing worked yet: choosing another task replaces the whole interval.
    f.shared.borrow_mut().timer = Some(timer(RunState::Running, Phase::Focus, 1500, Some(1)));
    f.app.refresh();
    f.app.handle_event(key(KeyCode::Down));
    f.app.handle_event(ch('s'));
    assert!(screen(&mut f.app, 100, 24).contains("Reassign this focus"));
    f.app.handle_event(ch('y'));
    f.app.handle_event(ch('A'));
    f.app.handle_event(ch('y'));
    assert_eq!(
        f.shared.borrow().actions,
        [
            Action::Assign { task_id: Some(1) },
            Action::Assign { task_id: Some(2) },
            Action::Assign { task_id: None },
        ]
    );
}

#[test]
fn settings_save_and_quit_confirmation() {
    let mut f = fixture();
    f.app.handle_event(ch('5'));
    f.app.handle_event(key(KeyCode::Right));
    f.app.handle_event(ch('q'));
    assert!(!f.app.should_quit());
    f.app.handle_event(ch('n'));
    f.app.handle_event(ch('w'));
    assert_eq!(f.shared.borrow().saved[0][0].value, PrefValue::Bool(true));
    f.app.handle_event(ch('q'));
    assert!(f.app.should_quit());
}

#[test]
fn detached_runtime_reports_errors_and_reads_do_not_create_profile() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("fresh");
    let mut app = App::new(&path, Box::new(Detached));
    let s = screen(&mut app, 120, 30);
    assert!(
        s.contains("Unavailable: timer runtime is not") && s.contains("No tasks"),
        "{s}"
    );
    app.handle_event(ch('p'));
    assert!(screen(&mut app, 200, 30).contains("timer runtime is not connected"));
    assert!(!path.exists());
}

#[test]
fn loop_stops_on_ctrl_c_and_on_stop_flag() {
    let mut f = fixture();
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    let stop = AtomicBool::new(false);
    let mut events = vec![Event::Key(KeyEvent::new(
        KeyCode::Char('c'),
        KeyModifiers::CONTROL,
    ))];
    run_loop(&mut terminal, &mut f.app, |_| Ok(events.pop()), &stop).unwrap();
    assert!(f.app.should_quit());
    let mut f = fixture();
    stop.store(true, Ordering::SeqCst);
    run_loop(&mut terminal, &mut f.app, |_| Ok(None), &stop).unwrap();
    assert!(!f.app.should_quit());
}

fn timer(state: RunState, phase: Phase, remaining: u64, task: Option<i64>) -> TimerView {
    TimerView {
        state,
        phase: Some(phase),
        remaining: std::time::Duration::from_secs(remaining),
        duration: std::time::Duration::from_secs(1500),
        task_id: task,
        task_name: task.map(|_| "Hidden task".into()),
        task_estimate: None,
        task_completed_focus: None,
    }
}

fn gauge_colors(app: &mut App, w: u16, h: u16) -> Vec<ratatui::style::Color> {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    let buffer = terminal.backend().buffer();
    let mut colors = vec![];
    for y in 0..h {
        for x in 0..w {
            let cell = &buffer[(x, y)];
            if cell.symbol() == "━" && !colors.contains(&cell.fg) {
                colors.push(cell.fg);
            }
        }
    }
    colors
}

#[test]
fn gauge_shifts_from_accent_to_alert_and_text_stays_readable() {
    let mut f = fixture();
    let early = timer(RunState::Running, Phase::Focus, 1400, Some(1));
    let late = timer(RunState::Running, Phase::Focus, 30, Some(1));
    f.shared.borrow_mut().timer = Some(early);
    f.app.refresh();
    let s = screen(&mut f.app, 100, 24);
    assert!(
        s.contains("Focus running") && s.contains("23:20 left of 25:00"),
        "{s}"
    );
    let cyan = gauge_colors(&mut f.app, 100, 24);
    assert!(cyan.contains(&ratatui::style::Color::Cyan), "{cyan:?}");
    f.shared.borrow_mut().timer = Some(late);
    f.app.refresh();
    let colors = gauge_colors(&mut f.app, 100, 24);
    assert!(colors.contains(&ratatui::style::Color::Red), "{colors:?}");
    assert!(screen(&mut f.app, 100, 24).contains("00:30"));
}

#[test]
fn paused_gauge_is_muted_and_marked_without_color() {
    let mut f = fixture();
    f.shared.borrow_mut().timer = Some(timer(RunState::Paused, Phase::Focus, 30, Some(1)));
    f.app.refresh();
    let s = screen(&mut f.app, 100, 24);
    assert!(s.contains("‖ Focus paused"), "{s}");
    let colors = gauge_colors(&mut f.app, 100, 24);
    assert!(!colors.contains(&ratatui::style::Color::Red), "{colors:?}");
}

#[test]
fn active_task_is_marked_and_named_when_filter_hides_it() {
    let mut f = fixture();
    f.shared.borrow_mut().timer = Some(timer(RunState::Running, Phase::Focus, 700, Some(2)));
    f.app.refresh();
    let s = screen(&mut f.app, 100, 24);
    let row = s.lines().find(|l| l.contains("Fix bug")).unwrap();
    assert!(row.contains('▶'), "{row}");
    assert!(
        s.lines().any(|l| l.contains("▲") || l.contains("●norm")),
        "{s}"
    );
    // Hide every task with a filter; the timer still names the task.
    f.app.handle_event(ch('/'));
    type_text(&mut f.app, "zzz");
    f.app.handle_event(key(KeyCode::Enter));
    f.app.refresh();
    let s = screen(&mut f.app, 100, 24);
    assert!(!s.contains("Fix bug"), "{s}");
    assert!(s.contains("#2 Hidden task"), "{s}");
    // Compact layout keeps the name in the strip.
    assert!(screen(&mut f.app, 70, 14).contains("Hidden task"));
    f.shared.borrow_mut().timer.as_mut().unwrap().task_id = None;
    f.app.refresh();
    assert!(screen(&mut f.app, 70, 14).contains("Hidden task"));
}

#[test]
fn waiting_prompt_distinguishes_s_and_n() {
    let mut f = fixture();
    f.shared.borrow_mut().timer = Some(timer(RunState::Waiting, Phase::Focus, 0, None));
    f.app.refresh();
    let s = screen(&mut f.app, 100, 24);
    assert!(
        s.contains("s: focus on selected task") && s.contains("n: focus without a task"),
        "{s}"
    );
    f.shared.borrow_mut().timer = Some(timer(RunState::Waiting, Phase::ShortBreak, 0, None));
    f.app.refresh();
    assert!(screen(&mut f.app, 100, 24).contains("n: start the break"));
    assert!(screen(&mut f.app, 60, 12).contains("Next: Short break"));
}

#[test]
fn settings_show_help_and_dirty_feedback() {
    let mut f = fixture();
    f.app.handle_event(ch('5'));
    let s = screen(&mut f.app, 100, 24);
    assert!(s.contains("Start at login."), "{s}");
    assert!(!s.contains("unsaved"), "{s}");
    f.app.handle_event(ch(' '));
    let s = screen(&mut f.app, 100, 24);
    assert!(s.contains("1 unsaved: w saves, Esc discards"), "{s}");
    f.app.handle_event(key(KeyCode::Esc));
    let s = screen(&mut f.app, 100, 24);
    assert!(s.contains("discarded") && !s.contains("1 unsaved"), "{s}");
    f.app.handle_event(ch('i'));
    assert!(screen(&mut f.app, 40, 10).contains("Start at login."));
    f.app.handle_event(key(KeyCode::Esc));
    // The global help shortcut still works from Settings.
    f.app.handle_event(ch('?'));
    assert!(screen(&mut f.app, 100, 24).contains("Settings help"));
    // Compact terminal does not panic.
    let _ = screen(&mut f.app, 40, 10);
}

fn ctrl_s(app: &mut App) {
    app.handle_event(Event::Key(KeyEvent::new(
        KeyCode::Char('s'),
        KeyModifiers::CONTROL,
    )));
}
fn press(app: &mut App, code: KeyCode, times: usize) {
    for _ in 0..times {
        app.handle_event(key(code));
    }
}
fn names(path: &Path, kind: Kind) -> Vec<String> {
    let mut names: Vec<String> = catalog::list_named(path, kind)
        .unwrap()
        .into_iter()
        .map(|n| n.name)
        .collect();
    names.sort();
    names
}
fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}
// Task form focus order: Title, Description, Project, Tags, Due, Estimate,
// Priority, Status.
const PROJECT: usize = 2;
const TAGS: usize = 3;
const DUE: usize = 4;
const ESTIMATE: usize = 5;

#[test]
fn task_form_creates_new_project_and_tags_only_when_the_task_saves() {
    let mut f = fixture_with(|path| {
        catalog::add_named(path, Kind::Tag, "bug").unwrap();
    });
    f.app.handle_event(ch('a'));
    type_text(&mut f.app, "Ship it");
    press(&mut f.app, KeyCode::Tab, PROJECT);
    let offered = screen(&mut f.app, 100, 24);
    assert!(offered.contains("n: new"), "{offered}");
    f.app.handle_event(ch('n'));
    type_text(&mut f.app, "Fresh");
    let prompt = screen(&mut f.app, 100, 24);
    assert!(prompt.contains("New project: Fresh"), "{prompt}");
    f.app.handle_event(key(KeyCode::Enter));
    let selected = screen(&mut f.app, 100, 24);
    assert!(selected.contains("< Fresh (new) >"), "{selected}");
    assert!(!selected.contains("New project:"), "{selected}");

    // Tags: check an existing one, add two new ones, and repeat a name.
    f.app.handle_event(key(KeyCode::Tab));
    f.app.handle_event(ch(' '));
    for name in ["urgent", "later", "urgent"] {
        f.app.handle_event(ch('n'));
        type_text(&mut f.app, name);
        f.app.handle_event(key(KeyCode::Enter));
    }
    let tags = screen(&mut f.app, 100, 24);
    assert!(tags.contains("[x]bug"), "{tags}");
    assert_eq!(tags.matches("urgent (new)").count(), 1, "{tags}");
    // Nothing is written before the task is saved.
    assert_eq!(names(&f.path, Kind::Project), ["Home"]);
    assert_eq!(names(&f.path, Kind::Tag), ["bug"]);

    ctrl_s(&mut f.app);
    let task = catalog::show_task(&f.path, 3).unwrap();
    assert_eq!(task.title, "Ship it");
    assert_eq!(names(&f.path, Kind::Project), ["Fresh", "Home"]);
    assert_eq!(names(&f.path, Kind::Tag), ["bug", "later", "urgent"]);
    let mut tag_names: Vec<_> = task.tags.iter().map(|t| t.name.as_str()).collect();
    tag_names.sort_unstable();
    assert_eq!(tag_names, ["bug", "later", "urgent"]);
    assert!(task.project_id.is_some());
}

#[test]
fn identical_names_reuse_existing_entries_and_differing_case_is_new() {
    let mut f = fixture();
    f.app.handle_event(ch('a'));
    type_text(&mut f.app, "Case");
    press(&mut f.app, KeyCode::Tab, PROJECT);
    f.app.handle_event(ch('n'));
    type_text(&mut f.app, "Home");
    f.app.handle_event(key(KeyCode::Enter));
    let reused = screen(&mut f.app, 100, 24);
    assert!(
        reused.contains("< Home >") && !reused.contains("Home (new)"),
        "{reused}"
    );
    f.app.handle_event(ch('n'));
    type_text(&mut f.app, "home");
    f.app.handle_event(key(KeyCode::Enter));
    assert!(screen(&mut f.app, 100, 24).contains("< home (new) >"));
    // An empty name is refused inside the prompt.
    f.app.handle_event(ch('n'));
    f.app.handle_event(key(KeyCode::Enter));
    let empty = screen(&mut f.app, 100, 24);
    assert!(
        empty.contains("enter a name") && empty.contains("New project:"),
        "{empty}"
    );
    f.app.handle_event(key(KeyCode::Esc));
    ctrl_s(&mut f.app);
    assert_eq!(names(&f.path, Kind::Project), ["Home", "home"]);
}

#[test]
fn cancelling_the_prompt_or_form_keeps_values_and_writes_nothing() {
    let mut f = fixture();
    f.app.handle_event(ch('a'));
    type_text(&mut f.app, "Keep me");
    press(&mut f.app, KeyCode::Tab, PROJECT);
    f.app.handle_event(ch('n'));
    type_text(&mut f.app, "Temp");
    f.app.handle_event(key(KeyCode::Esc));
    let after = screen(&mut f.app, 100, 24);
    assert!(
        after.contains("Add task") && after.contains("Keep me"),
        "{after}"
    );
    assert!(
        !after.contains("Temp") && !after.contains("New project:"),
        "{after}"
    );
    // A second Escape asks about the form, and discarding saves nothing.
    f.app.handle_event(ch('n'));
    type_text(&mut f.app, "Temp");
    f.app.handle_event(key(KeyCode::Enter));
    f.app.handle_event(key(KeyCode::Esc));
    assert!(screen(&mut f.app, 100, 24).contains("Discard your changes?"));
    f.app.handle_event(ch('y'));
    assert!(!screen(&mut f.app, 100, 24).contains("Add task"));
    assert_eq!(names(&f.path, Kind::Project), ["Home"]);
    assert_eq!(
        catalog::list_tasks(&f.path, &Default::default())
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn edit_form_preserves_values_and_saves_only_what_changed() {
    let mut f = fixture_with(|path| {
        let tag = catalog::add_named(path, Kind::Tag, "bug").unwrap();
        catalog::update_task(
            path,
            1,
            TaskUpdate {
                project_id: Some(Some(1)),
                tag_ids: Some(vec![tag.id]),
                due_date: Some(Some("2030-01-02".into())),
                estimate: Some(Some(3)),
                ..Default::default()
            },
        )
        .unwrap();
    });
    f.app.handle_event(ch('e'));
    let form = screen(&mut f.app, 100, 24);
    assert!(form.contains("Custom: 2030-01-02"), "{form}");
    assert!(
        form.contains("Estimated pomodoros") && form.contains("3"),
        "{form}"
    );
    // Saving untouched changes nothing.
    ctrl_s(&mut f.app);
    assert!(screen(&mut f.app, 100, 24).contains("No changes"));

    f.app.handle_event(ch('e'));
    press(&mut f.app, KeyCode::Tab, TAGS);
    f.app.handle_event(ch('n'));
    type_text(&mut f.app, "fresh");
    f.app.handle_event(key(KeyCode::Enter));
    ctrl_s(&mut f.app);
    let task = catalog::show_task(&f.path, 1).unwrap();
    assert_eq!(task.title, "Write report");
    assert_eq!(task.project_id, Some(1));
    assert_eq!(task.due_date.as_deref(), Some("2030-01-02"));
    assert_eq!(task.estimate, Some(3));
    let mut tag_names: Vec<_> = task.tags.iter().map(|t| t.name.as_str()).collect();
    tag_names.sort_unstable();
    assert_eq!(tag_names, ["bug", "fresh"]);

    // A task without a due date keeps none, and a new project replaces the old.
    f.app.handle_event(ch('j'));
    f.app.handle_event(ch('e'));
    assert!(screen(&mut f.app, 100, 24).contains("< No date >"));
    press(&mut f.app, KeyCode::Tab, PROJECT);
    f.app.handle_event(ch('n'));
    type_text(&mut f.app, "Work");
    f.app.handle_event(key(KeyCode::Enter));
    ctrl_s(&mut f.app);
    let second = catalog::show_task(&f.path, 2).unwrap();
    assert_eq!(second.due_date, None);
    assert_eq!(names(&f.path, Kind::Project), ["Home", "Work"]);
    assert!(second.project_id.is_some());
}

#[test]
fn estimate_accepts_one_to_9999_and_blank_clears() {
    let mut f = fixture_with(|path| {
        catalog::update_task(
            path,
            1,
            TaskUpdate {
                estimate: Some(Some(4)),
                ..Default::default()
            },
        )
        .unwrap();
    });
    f.app.handle_event(ch('e'));
    press(&mut f.app, KeyCode::Tab, ESTIMATE);
    for bad in ["0", "10000", "abc"] {
        f.app.handle_event(Event::Key(KeyEvent::new(
            KeyCode::Char('u'),
            KeyModifiers::CONTROL,
        )));
        type_text(&mut f.app, bad);
        ctrl_s(&mut f.app);
        let shown = screen(&mut f.app, 100, 24);
        assert!(shown.contains("from 1 to 9999"), "{bad}: {shown}");
        assert_eq!(catalog::show_task(&f.path, 1).unwrap().estimate, Some(4));
    }
    f.app.handle_event(Event::Key(KeyEvent::new(
        KeyCode::Char('u'),
        KeyModifiers::CONTROL,
    )));
    type_text(&mut f.app, "9999");
    ctrl_s(&mut f.app);
    assert_eq!(catalog::show_task(&f.path, 1).unwrap().estimate, Some(9999));
    f.app.handle_event(ch('e'));
    press(&mut f.app, KeyCode::Tab, ESTIMATE);
    press(&mut f.app, KeyCode::Backspace, 4);
    ctrl_s(&mut f.app);
    assert_eq!(catalog::show_task(&f.path, 1).unwrap().estimate, None);
}

#[test]
fn due_chooser_shows_exact_dates_and_defaults_to_today_for_new_tasks() {
    let mut f = fixture();
    f.app.handle_event(ch('a'));
    let day = today();
    let resolved = |spec: &str| catalog::resolve_due(spec, day).unwrap().unwrap();
    let form = screen(&mut f.app, 100, 24);
    assert!(
        form.contains(&format!("< Today  {} >", resolved("today"))),
        "{form}"
    );
    press(&mut f.app, KeyCode::Tab, DUE);
    for (name, spec) in [
        ("Tomorrow", "tomorrow"),
        ("+1 week", "+1w"),
        ("+1 month", "+1m"),
    ] {
        f.app.handle_event(key(KeyCode::Right));
        let shown = screen(&mut f.app, 100, 24);
        assert!(
            shown.contains(&format!("< {name}  {} >", resolved(spec))),
            "{shown}"
        );
    }
    f.app.handle_event(key(KeyCode::Right));
    assert!(screen(&mut f.app, 100, 24).contains("< No date >"));
    f.app.handle_event(key(KeyCode::Right));
    type_text(&mut f.app, "2031-02-30");
    assert!(screen(&mut f.app, 100, 24).contains("Custom: 2031-02-30"));
    // Letters are not date characters.
    type_text(&mut f.app, "x");
    assert!(screen(&mut f.app, 100, 24).contains("Custom: 2031-02-30 "));
    press(&mut f.app, KeyCode::BackTab, DUE);
    type_text(&mut f.app, "Dated");
    ctrl_s(&mut f.app);
    assert!(screen(&mut f.app, 100, 24).contains("invalid calendar date"));
}

#[test]
fn due_chooser_saves_presets_none_and_custom_dates() {
    let mut f = fixture();
    let day = today();
    // Default for a new task is today.
    f.app.handle_event(ch('a'));
    type_text(&mut f.app, "Default");
    ctrl_s(&mut f.app);
    let due = catalog::show_task(&f.path, 3).unwrap().due_date;
    assert!(
        due == catalog::resolve_due("today", day).unwrap()
            || due == catalog::resolve_due("today", today()).unwrap()
    );
    // No date, then a custom date.
    f.app.handle_event(ch('a'));
    type_text(&mut f.app, "Nodate");
    press(&mut f.app, KeyCode::Tab, DUE);
    // Left from Today wraps to Custom, then No date.
    press(&mut f.app, KeyCode::Left, 2);
    assert!(screen(&mut f.app, 100, 24).contains("< No date >"));
    ctrl_s(&mut f.app);
    assert_eq!(catalog::show_task(&f.path, 4).unwrap().due_date, None);
    f.app.handle_event(ch('a'));
    type_text(&mut f.app, "Custom");
    press(&mut f.app, KeyCode::Tab, DUE);
    type_text(&mut f.app, "2031-02-03");
    ctrl_s(&mut f.app);
    assert_eq!(
        catalog::show_task(&f.path, 5).unwrap().due_date.as_deref(),
        Some("2031-02-03")
    );
}

#[test]
fn form_fits_small_terminals_and_keeps_the_focused_row_visible() {
    let mut f = fixture();
    f.app.handle_event(ch('e'));
    for (w, h) in [(40, 10), (46, 14), (60, 16), (100, 24)] {
        let top = screen(&mut f.app, w, h);
        assert!(
            top.contains("Title") && top.contains("Esc cancel"),
            "{w}x{h}\n{top}"
        );
        assert!(
            top.contains("Due date") && top.contains("< No date >"),
            "{w}x{h}\n{top}"
        );
    }
    // At the smallest size the last field scrolls into view.
    press(&mut f.app, KeyCode::BackTab, 1);
    let last = screen(&mut f.app, 40, 10);
    assert!(last.contains("Status"), "{last}");
    // The new-name offer shows on a focused row, and the prompt fits.
    f.app.handle_event(key(KeyCode::Tab));
    press(&mut f.app, KeyCode::Tab, PROJECT);
    let project = screen(&mut f.app, 40, 10);
    assert!(
        project.contains("n: new") && project.contains("Project"),
        "{project}"
    );
    f.app.handle_event(ch('n'));
    type_text(&mut f.app, "Tiny");
    let prompt = screen(&mut f.app, 40, 10);
    assert!(
        prompt.contains("New project: Tiny") && prompt.contains("Enter add"),
        "{prompt}"
    );
}

#[test]
fn clicking_form_rows_still_moves_focus_but_not_under_the_prompt() {
    let mut f = fixture();
    f.app.handle_event(ch('a'));
    type_text(&mut f.app, "Clicky");
    let form = screen(&mut f.app, 100, 24);
    let (x, y) = locate(&form, "Estimated pomodoros");
    click(&mut f.app, (x + 2, y));
    type_text(&mut f.app, "5");
    press(&mut f.app, KeyCode::BackTab, ESTIMATE - PROJECT);
    f.app.handle_event(ch('n'));
    click(&mut f.app, (x + 2, y));
    type_text(&mut f.app, "Via prompt");
    assert!(screen(&mut f.app, 100, 24).contains("New project: Via prompt"));
    f.app.handle_event(key(KeyCode::Enter));
    ctrl_s(&mut f.app);
    let task = catalog::show_task(&f.path, 3).unwrap();
    assert_eq!(task.estimate, Some(5));
    assert_eq!(names(&f.path, Kind::Project), ["Home", "Via prompt"]);
}

/// Logs `minutes` of focus for `task` in the isolated profile.
fn log_focus(path: &Path, task: i64, outcome: &str, minutes: i64) {
    let db = storage::open_writable(path).unwrap();
    db.execute(
        "INSERT INTO sessions(task_id,snapshot_task_id,phase,outcome,duration_ms,elapsed_ms,started_at_ms,ended_at_ms) VALUES (?1,?1,'focus',?2,1500000,?3,0,0)",
        rusqlite::params![task, outcome, minutes * 60_000],
    )
    .unwrap();
}

/// Task #1 has 3 pomodoros and 10 early minutes (1h 25m); task #3 has the same
/// work and an estimate of 4.
fn worked_fixture() -> Fixture {
    fixture_with(|path| {
        catalog::add_task(
            path,
            TaskInput {
                title: "Estimated".into(),
                estimate: Some(4),
                ..Default::default()
            },
        )
        .unwrap();
        for task in [1, 3] {
            for _ in 0..3 {
                log_focus(path, task, "completed", 25);
            }
            log_focus(path, task, "finished_early", 10);
        }
    })
}

fn running(f: &mut Fixture, remaining: u64, task: Option<i64>) {
    f.shared.borrow_mut().timer = Some(timer(RunState::Running, Phase::Focus, remaining, task));
    f.app.refresh();
}

#[test]
fn finish_early_confirms_with_the_time_kept_and_runs_the_use_case() {
    let mut f = fixture();
    running(&mut f, 500, Some(1));
    f.app.handle_event(ch('v'));
    let s = screen(&mut f.app, 300, 24);
    assert!(
        s.contains("Finish this focus early? The 16m worked so far is kept for task #1"),
        "{s}"
    );
    assert!(
        s.contains("counts as worked time, but not as a pomodoro"),
        "{s}"
    );
    assert!(f.shared.borrow().actions.is_empty());
    f.app.handle_event(ch('n'));
    assert!(f.shared.borrow().actions.is_empty());

    f.app.handle_event(ch('v'));
    f.app.handle_event(ch('y'));
    assert_eq!(f.shared.borrow().actions, [Action::Finish]);
    assert!(screen(&mut f.app, 300, 24).contains("Finished early. The time worked is kept"));
}

#[test]
fn finish_early_is_rejected_without_elapsed_time_or_a_focus() {
    let mut f = fixture();
    running(&mut f, 1500, Some(1));
    f.app.handle_event(ch('v'));
    let s = screen(&mut f.app, 300, 24);
    assert!(
        s.contains("Nothing worked yet. Press c to cancel this focus instead."),
        "{s}"
    );
    assert!(!s.contains("Confirm"));

    f.shared.borrow_mut().timer = Some(timer(RunState::Running, Phase::ShortBreak, 100, None));
    f.app.refresh();
    f.app.handle_event(ch('v'));
    assert!(screen(&mut f.app, 300, 24).contains("No running or paused focus to finish early."));

    f.shared.borrow_mut().timer = Some(timer(RunState::Waiting, Phase::Focus, 0, None));
    f.app.refresh();
    f.app.handle_event(ch('v'));
    assert!(screen(&mut f.app, 300, 24).contains("No running or paused focus to finish early."));
    assert!(f.shared.borrow().actions.is_empty());
}

#[test]
fn finish_early_works_for_a_paused_focus_without_a_task() {
    let mut f = fixture();
    f.shared.borrow_mut().timer = Some(timer(RunState::Paused, Phase::Focus, 1200, None));
    f.app.refresh();
    f.app.handle_event(ch('v'));
    assert!(
        screen(&mut f.app, 300, 24).contains("5m worked so far is kept as focus time with no task")
    );
    f.app.handle_event(ch('y'));
    assert_eq!(f.shared.borrow().actions, [Action::Finish]);
}

#[test]
fn cancel_and_skip_warn_that_worked_time_is_not_counted() {
    let mut f = fixture();
    running(&mut f, 500, Some(1));
    f.app.handle_event(ch('c'));
    let s = screen(&mut f.app, 300, 24);
    assert!(
        s.contains("Cancel the current interval? The 16m worked so far will not count in stats"),
        "{s}"
    );
    assert!(s.contains("press v to finish early"), "{s}");
    f.app.handle_event(ch('y'));
    f.app.handle_event(ch('S'));
    let s = screen(&mut f.app, 300, 24);
    assert!(
        s.contains("Skip this focus? The 16m worked so far will not count in stats"),
        "{s}"
    );
    assert!(s.contains("press v to finish early"), "{s}");
    assert!(f.shared.borrow().actions == [Action::Cancel]);
    f.app.handle_event(ch('y'));
    assert_eq!(f.shared.borrow().actions, [Action::Cancel, Action::Skip]);

    // Nothing worked: no misleading time, and no finish suggestion.
    running(&mut f, 1500, Some(1));
    f.app.handle_event(ch('c'));
    let s = screen(&mut f.app, 300, 24);
    assert!(s.contains("Nothing has been worked yet."), "{s}");
    assert!(!s.contains("press v to finish early"), "{s}");
}

#[test]
fn skip_during_a_break_still_runs_without_confirmation() {
    let mut f = fixture();
    f.shared.borrow_mut().timer = Some(timer(RunState::Running, Phase::ShortBreak, 100, None));
    f.app.refresh();
    f.app.handle_event(ch('S'));
    assert_eq!(f.shared.borrow().actions, [Action::Skip]);
}

#[test]
fn s_switches_the_rest_of_a_worked_focus_and_assigns_an_unworked_one() {
    let mut f = fixture();
    running(&mut f, 500, Some(1));
    f.app.handle_event(key(KeyCode::Down));
    f.app.handle_event(ch('s'));
    let s = screen(&mut f.app, 300, 24);
    assert!(
        s.contains(
            "Move the rest of this focus to task #2? The 16m worked so far stays with task #1"
        ),
        "{s}"
    );
    f.app.handle_event(ch('y'));
    assert_eq!(f.shared.borrow().actions, [Action::Switch { task_id: 2 }]);
    assert!(screen(&mut f.app, 300, 24).contains("The rest of the focus moved to task #2"));

    let mut f = fixture();
    running(&mut f, 1500, Some(1));
    f.app.handle_event(key(KeyCode::Down));
    f.app.handle_event(ch('s'));
    assert!(screen(&mut f.app, 300, 24).contains("Reassign this focus to task #2?"));
    f.app.handle_event(ch('y'));
    assert_eq!(
        f.shared.borrow().actions,
        [Action::Assign { task_id: Some(2) }]
    );
}

#[test]
fn a_still_reattributes_the_whole_interval_and_says_so() {
    let mut f = fixture();
    running(&mut f, 500, Some(1));
    f.app.handle_event(ch('A'));
    let s = screen(&mut f.app, 300, 24);
    assert!(
        s.contains("re-attributes the whole interval (16m worked so far), not just the rest"),
        "{s}"
    );
    f.app.handle_event(ch('y'));
    assert_eq!(
        f.shared.borrow().actions,
        [Action::Assign { task_id: None }]
    );
}

#[test]
fn completing_the_active_task_keeps_the_timer_and_shows_the_next_steps() {
    let mut f = fixture();
    running(&mut f, 500, Some(1));
    f.app.handle_event(ch(' '));
    let s = screen(&mut f.app, 300, 24);
    assert!(
        s.contains(
            "press s on another task to move the rest of the focus there, or v to finish early"
        ),
        "{s}"
    );
    assert!(!s.contains("Task #1 completed ·"), "{s}");
    f.app.handle_event(ch('y'));
    assert!(f.shared.borrow().actions.is_empty());
    // The strip layout shows the whole sentence on one line.
    let s = screen(&mut f.app, 90, 24);
    assert!(
        s.contains("Task #1 completed · s: move the rest to another task · v: finish early"),
        "{s}"
    );
    // The sidebar wraps it but keeps every part.
    let s = screen(&mut f.app, 100, 24);
    for part in [
        "Task #1 completed",
        "s: move the",
        "another task",
        "v: finish",
        "early",
    ] {
        assert!(s.contains(part), "{part}\n{s}");
    }
    // The line also fits the smallest terminal.
    let s = screen(&mut f.app, 40, 12);
    assert!(s.contains("Task #1 completed"), "{s}");

    // Reopening the task removes the line.
    f.app.handle_event(ch('1'));
    let s = screen(&mut f.app, 100, 24);
    f.app.handle_event(key(KeyCode::Down));
    f.app.handle_event(key(KeyCode::Down));
    f.app.handle_event(ch(' '));
    let s2 = screen(&mut f.app, 100, 24);
    assert!(!s2.contains("Task #1 completed ·"), "{s}\n{s2}");
}

#[test]
fn worked_time_shows_in_the_detail_panel_and_the_wide_list_only() {
    let mut f = worked_fixture();
    let s = screen(&mut f.app, 120, 30);
    assert!(s.contains("Worked: 1h 25m · 3 pomodoros"), "{s}");
    let row = s.lines().find(|l| l.contains("Write report")).unwrap();
    assert!(row.contains("Write report · 1h 25m"), "{row}");
    let none = s.lines().find(|l| l.contains("Fix bug")).unwrap();
    assert!(!none.contains(" · "), "{none}");

    // The estimate shows as done/planned; a task without work says 0m.
    f.app.handle_event(ch('j'));
    assert!(screen(&mut f.app, 120, 30).contains("Worked: 0m"));
    assert!(!screen(&mut f.app, 120, 30).contains("0 pomodoros"));
    f.app.handle_event(ch('j'));
    assert!(screen(&mut f.app, 120, 30).contains("Worked: 1h 25m · 3/4"));

    // Narrow terminals keep the whole title and drop the list marker.
    let narrow = screen(&mut f.app, 44, 24);
    let row = narrow.lines().find(|l| l.contains("Write report")).unwrap();
    assert!(!row.contains("1h 25m"), "{row}");
    assert!(narrow.contains("Worked: 1h 25m"), "{narrow}");
}

#[test]
fn worked_time_marker_never_hides_the_title_at_the_minimum_width() {
    let mut f = worked_fixture();
    for (w, h) in [(40, 10), (40, 14), (50, 20)] {
        let s = screen(&mut f.app, w, h);
        let row = s.lines().find(|l| l.contains("Write report")).unwrap();
        assert!(!row.contains("1h 25m"), "{w}x{h}: {row}");
    }
}

#[test]
fn reopening_a_task_reports_its_logged_time() {
    let mut f = worked_fixture();
    f.shared.borrow_mut().timer = Some(timer(RunState::Waiting, Phase::Focus, 0, None));
    f.app.refresh();
    f.app.handle_event(ch(' '));
    // Completing moves #1 below the Completed header; click it to reopen.
    let s = screen(&mut f.app, 120, 30);
    click(&mut f.app, locate(&s, "Write report"));
    f.app.handle_event(ch(' '));
    let s = screen(&mut f.app, 140, 30);
    assert!(
        s.contains("Task #1 reopened — 1h 25m already logged"),
        "{s}"
    );
}

#[test]
fn reopening_a_task_without_logged_time_keeps_the_short_message() {
    let mut f = fixture();
    f.shared.borrow_mut().timer = Some(timer(RunState::Waiting, Phase::Focus, 0, None));
    f.app.refresh();
    f.app.handle_event(ch(' '));
    let s = screen(&mut f.app, 120, 30);
    click(&mut f.app, locate(&s, "Write report"));
    f.app.handle_event(ch(' '));
    let s = screen(&mut f.app, 140, 30);
    assert!(s.contains("Task #1 reopened."), "{s}");
}

#[test]
fn stats_show_finished_early_apart_from_completed_focus() {
    let mut f = fixture();
    f.app.handle_event(ch('4'));
    let s = screen(&mut f.app, 100, 24);
    assert!(
        s.contains("Finished early: 0 (worked time, not pomodoros)"),
        "{s}"
    );
    assert!(s.contains("Focus completed: 3"), "{s}");
    f.app.handle_event(ch('b'));
    let s = screen(&mut f.app, 100, 24);
    assert!(s.contains("time includes finished early"), "{s}");
}

#[test]
fn tasks_help_has_three_common_flows() {
    let mut f = fixture();
    f.app.handle_event(ch('?'));
    let s = screen(&mut f.app, 100, 60);
    for needle in [
        "Common flows",
        "Finished early",
        "v, then Yes. The time stays as",
        "Continue on another task",
        "Select it, press s, then Yes.",
        "Marked done by mistake",
        "press Space or x to reopen it.",
        "Finish the focus early and keep its time",
    ] {
        assert!(s.contains(needle), "{needle}\n{s}");
    }
    f.app.handle_event(key(KeyCode::Esc));
    f.app.handle_event(ch('2'));
    f.app.handle_event(ch('?'));
    assert!(!screen(&mut f.app, 100, 60).contains("Common flows"));
}
