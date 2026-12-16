//! The TUI explains an interval that started by itself and the setting behind it.
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};
use shell_modoro::{
    catalog::{self, TaskInput},
    timer::Phase,
    tui::{App, runtime::*},
};
use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};
use tempfile::tempdir;

#[derive(Default)]
struct Shared {
    timer: TimerView,
    /// The timer a successful action leaves behind.
    after_act: Option<TimerView>,
    actions: Vec<Action>,
}

struct Mock(Rc<RefCell<Shared>>, Vec<Pref>);

impl Runtime for Mock {
    fn status(&mut self) -> RuntimeResult<Status> {
        Ok(Status {
            timer: self.0.borrow().timer.clone(),
            worker: WorkerView {
                running: true,
                detail: "pid 7".into(),
            },
        })
    }
    fn act(&mut self, action: Action) -> RuntimeResult<()> {
        let mut shared = self.0.borrow_mut();
        shared.actions.push(action);
        if let Some(timer) = shared.after_act.take() {
            shared.timer = timer;
        }
        Ok(())
    }
    fn stats(&mut self, _: Period) -> RuntimeResult<Stats> {
        Ok(Stats::default())
    }
    fn preferences(&mut self) -> RuntimeResult<Vec<Pref>> {
        Ok(self.1.clone())
    }
    fn set_preferences(&mut self, _: &[Pref], edited: &[Pref]) -> RuntimeResult<()> {
        self.1 = edited.to_vec();
        Ok(())
    }
    fn export(&mut self, _: &Path) -> RuntimeResult<String> {
        Ok(String::new())
    }
    fn import(&mut self, _: &Path) -> RuntimeResult<String> {
        Ok(String::new())
    }
    fn palette(&mut self) -> Option<Palette> {
        None
    }
}

fn timer(state: RunState, phase: Phase, task_id: Option<i64>) -> TimerView {
    TimerView {
        state,
        phase: Some(phase),
        remaining: Duration::from_secs(120),
        duration: Duration::from_secs(300),
        task_id,
        task_name: task_id.map(|_| "Write report".into()),
        task_estimate: None,
        task_completed_focus: None,
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    shared: Rc<RefCell<Shared>>,
    app: App,
}

fn fixture(initial: TimerView) -> Fixture {
    let dir = tempdir().unwrap();
    catalog::add_task(
        dir.path(),
        TaskInput {
            title: "Write report".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let shared = Rc::new(RefCell::new(Shared {
        timer: initial,
        ..Default::default()
    }));
    let prefs = vec![Pref {
        key: "auto_advance".into(),
        label: "Start next interval automatically".into(),
        value: PrefValue::Bool(false),
        help: "Help.".into(),
    }];
    let app = App::new(dir.path(), Box::new(Mock(shared.clone(), prefs)));
    Fixture {
        _dir: dir,
        shared,
        app,
    }
}

impl Fixture {
    /// The timer changes behind the TUI's back, then the TUI refreshes.
    fn advance_in_background(&mut self, next: TimerView) {
        self.shared.borrow_mut().timer = next;
        self.app.tick(Instant::now() + Duration::from_secs(60));
    }

    fn press(&mut self, code: KeyCode) {
        self.app.handle_event(Event::Key(KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }));
    }

    fn screen(&mut self, width: u16) -> String {
        let height = 20;
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| self.app.draw(f)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[test]
fn a_finished_focus_that_became_a_break_is_announced() {
    let mut f = fixture(timer(RunState::Running, Phase::Focus, Some(1)));
    assert!(!f.screen(100).contains("Auto-started"));
    f.advance_in_background(timer(RunState::Running, Phase::ShortBreak, None));
    let screen = f.screen(100);
    assert!(
        screen.contains("Auto-started break (auto-advance is on)"),
        "{screen}"
    );
}

#[test]
fn a_finished_break_that_became_a_focus_without_a_task_is_announced() {
    let mut f = fixture(timer(RunState::Running, Phase::LongBreak, None));
    f.advance_in_background(timer(RunState::Running, Phase::Focus, None));
    let screen = f.screen(100);
    assert!(
        screen.contains("Auto-started focus: no task, s to assign"),
        "{screen}"
    );
}

#[test]
fn the_notice_stays_until_a_key_is_pressed() {
    let mut f = fixture(timer(RunState::Running, Phase::Focus, Some(1)));
    f.advance_in_background(timer(RunState::Running, Phase::ShortBreak, None));
    f.app.tick(Instant::now() + Duration::from_secs(120));
    assert!(f.screen(100).contains("Auto-started break"));
    f.press(KeyCode::Down);
    assert!(!f.screen(100).contains("Auto-started"));
}

#[test]
fn a_running_timer_at_startup_has_no_notice() {
    let mut f = fixture(timer(RunState::Running, Phase::ShortBreak, None));
    assert!(!f.screen(100).contains("Auto-started"));
    f.app.tick(Instant::now() + Duration::from_secs(60));
    assert!(!f.screen(100).contains("Auto-started"));
}

#[test]
fn an_interval_waiting_for_a_manual_start_has_no_notice() {
    let mut f = fixture(timer(RunState::Running, Phase::Focus, Some(1)));
    f.advance_in_background(timer(RunState::Waiting, Phase::ShortBreak, None));
    assert!(!f.screen(100).contains("Auto-started"));
}

#[test]
fn starting_the_next_interval_yourself_says_so_instead() {
    let mut f = fixture(timer(RunState::Waiting, Phase::ShortBreak, None));
    f.shared.borrow_mut().after_act = Some(timer(RunState::Running, Phase::ShortBreak, None));
    f.press(KeyCode::Char('n'));
    let screen = f.screen(100);
    assert!(screen.contains("Started the next interval"), "{screen}");
    assert!(!screen.contains("Auto-started"), "{screen}");
}

#[test]
fn starting_a_task_yourself_says_so_instead() {
    let mut f = fixture(TimerView::default());
    f.shared.borrow_mut().after_act = Some(timer(RunState::Running, Phase::Focus, Some(1)));
    f.press(KeyCode::Char('s'));
    let screen = f.screen(100);
    assert!(screen.contains("Started task #1"), "{screen}");
    assert!(!screen.contains("Auto-started"), "{screen}");
}

#[test]
fn skipping_a_focus_yourself_has_no_automatic_notice() {
    let mut f = fixture(timer(RunState::Running, Phase::Focus, Some(1)));
    f.shared.borrow_mut().after_act = Some(timer(RunState::Waiting, Phase::ShortBreak, None));
    f.press(KeyCode::Char('S'));
    f.press(KeyCode::Char('y'));
    assert!(matches!(
        f.shared.borrow().actions.as_slice(),
        [Action::Skip]
    ));
    let screen = f.screen(100);
    assert!(screen.contains("Skipped"), "{screen}");
    assert!(!screen.contains("Auto-started"), "{screen}");
}

#[test]
fn turning_auto_advance_on_or_off_in_settings_explains_it_before_saving() {
    let mut f = fixture(TimerView::default());
    f.press(KeyCode::Char('5'));
    f.press(KeyCode::Char(' '));
    let on = f.screen(130);
    assert!(
        on.contains(
            "On: each finished focus or break starts the next one by itself, and an automatic \
             focus has no task."
        ),
        "{on}"
    );
    f.press(KeyCode::Char(' '));
    let off = f.screen(130);
    assert!(
        off.contains("Off: each finished focus or break waits for n to start the next one."),
        "{off}"
    );
    f.press(KeyCode::Char(' '));
    f.press(KeyCode::Char('w'));
    assert!(f.screen(130).contains("Preferences saved"));
}
