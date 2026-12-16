use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers, MouseButton, MouseEvent,
    MouseEventKind,
};
use ratatui::{Terminal, backend::TestBackend};
use shell_modoro::{
    catalog::{self, Kind, TaskInput, TaskUpdate},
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
