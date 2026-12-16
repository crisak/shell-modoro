//! Application state and event handling. Reads never write; every mutation
//! goes through the shared catalog or the [`Runtime`] adapter.
use super::form::{Form, FormEvent, PRIORITIES, Purpose, STATUSES, task_field as tf};
use super::runtime::{
    Action, FocusGroup, Palette, Period, Pref, PrefValue, RunState, Runtime, Stats, Status,
    TimerView,
};
use crate::catalog::{self, Kind, Named, Task, TaskFilter, TaskInput, TaskUpdate};
use crate::timer::Phase;
use chrono::Local;
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::{layout::Position, layout::Rect, widgets::ListState};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// Finishes the running or paused focus early in the Tasks tab. Unused in every
/// tab, and not the other case of a used letter.
pub(super) const FINISH_KEY: char = 'v';

/// Worked time for messages and panels: `45s`, `12m`, `1h 05m`.
pub(super) fn worked_text(seconds: i64) -> String {
    if (1..60).contains(&seconds) {
        format!("{seconds}s")
    } else {
        catalog::compact_duration(seconds)
    }
}

const FAST: Duration = Duration::from_secs(1);
const SLOW: Duration = Duration::from_secs(3);
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Tasks,
    Projects,
    Tags,
    Stats,
    Settings,
}

impl Tab {
    pub const ALL: [Self; 5] = [
        Self::Tasks,
        Self::Projects,
        Self::Tags,
        Self::Stats,
        Self::Settings,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Tasks => "Tasks",
            Self::Projects => "Projects",
            Self::Tags => "Tags",
            Self::Stats => "Stats",
            Self::Settings => "Settings",
        }
    }

    pub(super) fn index(self) -> usize {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }
}

pub enum Modal {
    Form(Box<Form>),
    Help { scroll: u16 },
    PreferenceHelp { label: String, description: String },
}

pub enum ConfirmAction {
    DeleteTask(Task),
    DeleteNamed(Kind, Named),
    CancelTimer,
    SkipTimer,
    FinishEarly,
    CompleteActiveTask(Task),
    ChangeTimerTask(Option<i64>),
    SwitchTimerTask(i64),
    DiscardForm,
    Quit,
}

pub struct Confirm {
    pub text: String,
    pub action: ConfirmAction,
    /// The focused button; destructive prompts start on "No".
    pub yes: bool,
}

pub struct Notice {
    pub text: String,
    pub error: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StatsView {
    #[default]
    Overview,
    Projects,
    Tags,
    Estimates,
}

impl StatsView {
    pub const ALL: [Self; 4] = [Self::Overview, Self::Projects, Self::Tags, Self::Estimates];

    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Projects => "Projects",
            Self::Tags => "Tags",
            Self::Estimates => "Estimates",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Overview => Self::Projects,
            Self::Projects => Self::Tags,
            Self::Tags => Self::Estimates,
            Self::Estimates => Self::Overview,
        }
    }

    pub fn groups(self, stats: &Stats) -> &[FocusGroup] {
        match self {
            Self::Overview | Self::Estimates => &[],
            Self::Projects => &stats.by_project,
            Self::Tags => &stats.by_tag,
        }
    }

    fn rows(self, stats: &Stats) -> usize {
        if self == Self::Estimates && stats.estimates.total.tasks > 0 {
            1 + stats.estimates.by_project.len()
                + stats.estimates.by_tag.len()
                + stats.estimates.by_task.len()
        } else {
            self.groups(stats).len()
        }
    }
}

/// Screen regions from the last draw, used to map mouse clicks.
#[derive(Default)]
pub struct Hits {
    pub tabs: Vec<(Rect, Tab)>,
    /// Inner list area and the first visible row.
    pub list: Option<(Rect, usize)>,
    pub task_rows: Vec<Option<usize>>,
    pub periods: Vec<(Rect, Period)>,
    pub stats_views: Vec<(Rect, StatsView)>,
    pub fields: Vec<(Rect, usize)>,
    pub buttons: Vec<(Rect, bool)>,
}

pub struct App {
    pub(super) profile: PathBuf,
    runtime: Box<dyn Runtime>,
    pub(super) palette: Palette,
    pub(super) tab: Tab,
    pub(super) tasks: Vec<Task>,
    pub(super) projects: Vec<Named>,
    pub(super) tags: Vec<Named>,
    pub(super) filter: TaskFilter,
    pub(super) status: Result<Status, String>,
    pub(super) stats: [Result<Stats, String>; 3],
    pub(super) period: Period,
    pub(super) stats_view: StatsView,
    pub(super) prefs: Result<Vec<Pref>, String>,
    pub(super) edited: Vec<Pref>,
    pub(super) lists: [ListState; 5],
    pub(super) modal: Option<Modal>,
    pub(super) confirm: Option<Confirm>,
    pub(super) notice: Option<Notice>,
    pub(super) refresh_error: Option<String>,
    /// The local date as of the last refresh; due dates are compared with it.
    pub(super) today: chrono::NaiveDate,
    /// The task of the running focus when it is already completed.
    pub(super) active_task_completed: Option<i64>,
    pub(super) hits: Hits,
    quit: bool,
    next_fast: Instant,
    next_slow: Instant,
    last_click: Option<(Instant, u16, u16)>,
}

fn nav_target(key: KeyEvent, cur: usize, len: usize) -> Option<usize> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let last = len.saturating_sub(1);
    Some(match key.code {
        KeyCode::Up | KeyCode::Char('k') if !ctrl => cur.saturating_sub(1),
        KeyCode::Down | KeyCode::Char('j') if !ctrl => (cur + 1).min(last),
        KeyCode::Home | KeyCode::Char('g') => 0,
        KeyCode::End | KeyCode::Char('G') => last,
        KeyCode::PageUp => cur.saturating_sub(10),
        KeyCode::PageDown => (cur + 10).min(last),
        KeyCode::Char('u') if ctrl => cur.saturating_sub(5),
        KeyCode::Char('d') if ctrl => (cur + 5).min(last),
        _ => return None,
    })
}

/// Message for an interval that started by itself between two reads: one
/// running interval became a running interval of another phase. A user action
/// in this TUI reads the status right after it succeeds and then sets its own
/// message, and starting from `Waiting` or `Idle` never matches.
fn auto_advance_notice(before: &TimerView, now: &TimerView) -> Option<&'static str> {
    if before.state != RunState::Running || now.state != RunState::Running {
        return None;
    }
    match (before.phase, now.phase?) {
        (Some(previous), phase) if previous == phase => None,
        (_, Phase::Focus) if now.task_id.is_none() => {
            Some("Auto-started focus: no task, s to assign")
        }
        (_, Phase::Focus) => Some("Auto-started focus"),
        (_, Phase::ShortBreak | Phase::LongBreak) => {
            Some("Auto-started break (auto-advance is on)")
        }
    }
}

fn changed_fields(a: &Task, b: &Task) -> String {
    let mut names = vec![];
    for (name, differs) in [
        ("title", a.title != b.title),
        ("description", a.description != b.description),
        ("project", a.project_id != b.project_id),
        ("tags", a.tags != b.tags),
        ("due date", a.due_date != b.due_date),
        ("priority", a.priority != b.priority),
        ("status", a.status != b.status),
    ] {
        if differs {
            names.push(name);
        }
    }
    names.join(", ")
}

impl App {
    pub fn new(profile: &Path, runtime: Box<dyn Runtime>) -> Self {
        let now = Instant::now();
        let mut app = Self {
            profile: profile.to_path_buf(),
            runtime,
            palette: Palette::default(),
            tab: Tab::Tasks,
            tasks: vec![],
            projects: vec![],
            tags: vec![],
            filter: TaskFilter::default(),
            status: Err("loading".into()),
            stats: [
                Err("loading".into()),
                Err("loading".into()),
                Err("loading".into()),
            ],
            period: Period::Day,
            stats_view: StatsView::default(),
            prefs: Err("loading".into()),
            edited: vec![],
            lists: Default::default(),
            modal: None,
            confirm: None,
            notice: None,
            refresh_error: None,
            today: chrono::Local::now().date_naive(),
            active_task_completed: None,
            hits: Hits::default(),
            quit: false,
            next_fast: now + FAST,
            next_slow: now + SLOW,
            last_click: None,
        };
        app.refresh();
        app
    }

    pub fn tab(&self) -> Tab {
        self.tab
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    // ----- refresh (read-only) -----

    pub fn refresh(&mut self) {
        self.refresh_fast();
        self.refresh_slow();
    }

    fn refresh_fast(&mut self) {
        let before = self.status.as_ref().ok().map(|status| status.timer.clone());
        self.today = self.runtime.today();
        self.status = self.runtime.status();
        let advanced = match (&before, &self.status) {
            (Some(before), Ok(status)) => auto_advance_notice(before, &status.timer),
            _ => None,
        };
        if let Some(text) = advanced {
            self.info(text);
        }
        if let Some(palette) = self.runtime.palette() {
            self.palette = palette;
        }
    }

    fn refresh_slow(&mut self) {
        self.refresh_catalog();
        self.refresh_stats();
        if !self.prefs_dirty() {
            self.prefs = self.runtime.preferences();
            self.edited = self.prefs.clone().unwrap_or_default();
        }
        let state = &mut self.lists[Tab::Settings.index()];
        if state.selected().is_none() && !self.edited.is_empty() {
            state.select(Some(0));
        }
    }

    fn refresh_stats(&mut self) {
        for (slot, period) in self.stats.iter_mut().zip(Period::ALL) {
            *slot = self.runtime.stats(period);
        }
        if let Some(row) = self.lists[Tab::Stats.index()].selected() {
            let last = self.len(Tab::Stats).checked_sub(1);
            self.lists[Tab::Stats.index()].select(last.map(|last| row.min(last)));
        }
    }

    fn refresh_catalog(&mut self) {
        let loaded = (|| -> catalog::Result<_> {
            Ok((
                catalog::list_tasks(&self.profile, &self.filter)?,
                catalog::list_named(&self.profile, Kind::Project)?,
                catalog::list_named(&self.profile, Kind::Tag)?,
            ))
        })();
        match loaded {
            Ok((mut tasks, projects, tags)) => {
                self.refresh_error = None;
                let keep = [
                    self.selected_task().map(|t| t.id),
                    self.selected_named(Tab::Projects).map(|n| n.id),
                    self.selected_named(Tab::Tags).map(|n| n.id),
                ];
                tasks.sort_by_key(|t| (t.status == "completed", t.id));
                self.tasks = tasks;
                self.projects = projects;
                self.tags = tags;
                self.reselect(Tab::Tasks, keep[0]);
                self.reselect(Tab::Projects, keep[1]);
                self.reselect(Tab::Tags, keep[2]);
            }
            Err(error) => self.refresh_error = Some(format!("refresh failed: {error}")),
        }
        self.active_task_completed = self
            .active_focus()
            .and_then(|timer| timer.task_id)
            .and_then(|id| catalog::show_task(&self.profile, id).ok())
            .filter(|task| task.status == "completed")
            .map(|task| task.id);
    }

    /// Keep the same row selected by ID, or clamp the old position.
    fn reselect(&mut self, tab: Tab, id: Option<i64>) {
        let ids: Vec<i64> = match tab {
            Tab::Tasks => self.tasks.iter().map(|t| t.id).collect(),
            Tab::Projects => self.projects.iter().map(|n| n.id).collect(),
            _ => self.tags.iter().map(|n| n.id).collect(),
        };
        let state = &mut self.lists[tab.index()];
        let index = id
            .and_then(|id| ids.iter().position(|x| *x == id))
            .or(state.selected())
            .map(|i| i.min(ids.len().saturating_sub(1)));
        state.select(if ids.is_empty() {
            None
        } else {
            index.or(Some(0))
        });
    }

    /// Call from the event loop; refreshes on a bounded cadence.
    pub fn tick(&mut self, now: Instant) {
        if now >= self.next_fast {
            self.refresh_fast();
            self.next_fast = now + FAST;
        }
        if now >= self.next_slow {
            self.refresh_slow();
            self.next_slow = now + SLOW;
        }
    }

    // ----- selection helpers -----

    pub(super) fn selected_task(&self) -> Option<&Task> {
        self.lists[Tab::Tasks.index()]
            .selected()
            .and_then(|i| self.tasks.get(i))
    }

    fn selected_named(&self, tab: Tab) -> Option<&Named> {
        let list = if tab == Tab::Projects {
            &self.projects
        } else {
            &self.tags
        };
        self.lists[tab.index()].selected().and_then(|i| list.get(i))
    }

    fn len(&self, tab: Tab) -> usize {
        match tab {
            Tab::Tasks => self.tasks.len(),
            Tab::Projects => self.projects.len(),
            Tab::Tags => self.tags.len(),
            Tab::Settings => self.edited.len(),
            Tab::Stats => self
                .current_stats()
                .as_ref()
                .map_or(0, |stats| self.stats_view.rows(stats)),
        }
    }

    pub(super) fn current_stats(&self) -> &Result<Stats, String> {
        &self.stats[self.period_index()]
    }

    fn period_index(&self) -> usize {
        match self.period {
            Period::Day => 0,
            Period::Week => 1,
            Period::Month => 2,
        }
    }

    fn select_stats(&mut self, period: Period, view: StatsView) {
        if self.period != period || self.stats_view != view {
            self.period = period;
            self.stats_view = view;
            self.lists[Tab::Stats.index()] =
                ListState::default().with_selected((self.len(Tab::Stats) > 0).then_some(0));
        }
    }

    pub(super) fn prefs_dirty(&self) -> bool {
        self.prefs.as_ref().is_ok_and(|p| *p != self.edited)
    }

    fn info(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice {
            text: text.into(),
            error: false,
        });
    }

    fn fail(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice {
            text: text.into(),
            error: true,
        });
    }

    // ----- events -----

    pub fn handle_event(&mut self, event: Event) {
        match event {
            Event::Key(key) if key.kind != KeyEventKind::Release => self.on_key(key),
            Event::Mouse(mouse) => self.on_mouse(mouse),
            _ => {}
        }
    }

    fn on_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.quit = true;
            return;
        }
        self.notice = None;
        if self.confirm.is_some() {
            self.confirm_key(key);
        } else if matches!(self.modal, Some(Modal::Form(_))) {
            self.form_key(key);
        } else if let Some(Modal::Help { scroll }) = &mut self.modal {
            match key.code {
                KeyCode::Down | KeyCode::Char('j') => *scroll = scroll.saturating_add(1),
                KeyCode::Up | KeyCode::Char('k') => *scroll = scroll.saturating_sub(1),
                KeyCode::PageDown => *scroll = scroll.saturating_add(5),
                KeyCode::PageUp => *scroll = scroll.saturating_sub(5),
                _ => self.modal = None,
            }
        } else if self.modal.is_some() {
            self.modal = None;
        } else {
            self.main_key(key);
        }
    }

    fn ask(&mut self, text: impl Into<String>, action: ConfirmAction) {
        self.confirm = Some(Confirm {
            text: text.into(),
            action,
            yes: false,
        });
    }

    fn confirm_key(&mut self, key: KeyEvent) {
        let Some(confirm) = self.confirm.as_mut() else {
            return;
        };
        match key.code {
            KeyCode::Char('y' | 'Y') => self.resolve(true),
            KeyCode::Char('n' | 'N') | KeyCode::Esc => self.resolve(false),
            KeyCode::Left
            | KeyCode::Right
            | KeyCode::Tab
            | KeyCode::BackTab
            | KeyCode::Char('h' | 'l') => confirm.yes = !confirm.yes,
            KeyCode::Enter => {
                let yes = confirm.yes;
                self.resolve(yes);
            }
            _ => {}
        }
    }

    fn resolve(&mut self, yes: bool) {
        let Some(confirm) = self.confirm.take() else {
            return;
        };
        if !yes {
            return;
        }
        match confirm.action {
            ConfirmAction::Quit => self.quit = true,
            ConfirmAction::DiscardForm => self.modal = None,
            ConfirmAction::CancelTimer => self.run_action(Action::Cancel),
            ConfirmAction::SkipTimer => self.run_action(Action::Skip),
            ConfirmAction::FinishEarly => self.run_action(Action::Finish),
            ConfirmAction::SwitchTimerTask(task_id) => {
                self.run_action(Action::Switch { task_id });
            }
            ConfirmAction::CompleteActiveTask(task) => self.set_task_status(task, "completed"),
            ConfirmAction::ChangeTimerTask(task_id) => self.run_action(Action::Assign { task_id }),
            ConfirmAction::DeleteTask(shown) => {
                let result = self.check_task(&shown).and_then(|()| {
                    catalog::delete_task(&self.profile, shown.id, true).map_err(|e| e.to_string())
                });
                self.refresh_catalog();
                match result {
                    Ok(()) => self.info(format!("Deleted task #{}", shown.id)),
                    Err(message) => self.fail(message),
                }
            }
            ConfirmAction::DeleteNamed(kind, shown) => {
                let result = self.check_named(kind, &shown).and_then(|()| {
                    catalog::delete_named(&self.profile, kind, shown.id, true)
                        .map_err(|e| e.to_string())
                });
                self.refresh_catalog();
                match result {
                    Ok(()) => self.info(format!("Deleted \"{}\"", shown.name)),
                    Err(message) => self.fail(message),
                }
            }
        }
    }

    // ----- stale-row checks (compare the row the user saw with fresh data) -----

    fn check_task(&self, shown: &Task) -> Result<(), String> {
        match catalog::show_task(&self.profile, shown.id) {
            Ok(fresh) if fresh == *shown => Ok(()),
            Ok(fresh) => Err(format!(
                "Task #{} changed elsewhere ({}); nothing was written.",
                shown.id,
                changed_fields(shown, &fresh)
            )),
            Err(error) => Err(format!("Task #{}: {error}", shown.id)),
        }
    }

    fn check_named(&self, kind: Kind, shown: &Named) -> Result<(), String> {
        match catalog::show_named(&self.profile, kind, shown.id) {
            Ok(fresh) if fresh == *shown => Ok(()),
            Ok(_) => Err(format!(
                "\"{}\" was renamed elsewhere; nothing was written.",
                shown.name
            )),
            Err(error) => Err(error.to_string()),
        }
    }

    // ----- forms -----

    fn form_key(&mut self, key: KeyEvent) {
        let Some(Modal::Form(form)) = self.modal.take() else {
            return;
        };
        let mut form = *form;
        match form.handle_key(key) {
            FormEvent::None => {}
            FormEvent::Close if form.dirty() => {
                self.ask("Discard your changes?", ConfirmAction::DiscardForm);
            }
            FormEvent::Close => return,
            FormEvent::Submit => match self.submit(&mut form) {
                Ok(()) => return,
                Err(message) => form.error = Some(message),
            },
        }
        self.modal = Some(Modal::Form(Box::new(form)));
    }

    fn submit(&mut self, form: &mut Form) -> Result<(), String> {
        let sql = |e: catalog::Error| e.to_string();
        match form.purpose.clone() {
            Purpose::AddTask => {
                let (project_id, new_project) = form.project();
                let (tag_ids, new_tags) = form.tags();
                let input = TaskInput {
                    title: form.text_value(tf::TITLE).into(),
                    description: form.text_value(tf::DESCRIPTION).into(),
                    project_id,
                    new_project,
                    tag_ids,
                    new_tags,
                    estimate: form.estimate()?,
                    due_date: form.due()?,
                    priority: Some(PRIORITIES[form.selected(tf::PRIORITY)].into()),
                };
                let task = catalog::add_task(&self.profile, input).map_err(sql)?;
                self.refresh_catalog();
                self.select_task(task.id);
                self.info(format!("Added task #{}", task.id));
            }
            Purpose::EditTask(original) => self.save_task(form, original)?,
            Purpose::AddNamed(kind) => {
                let named =
                    catalog::add_named(&self.profile, kind, form.text_value(0)).map_err(sql)?;
                self.refresh_catalog();
                self.info(format!("Added \"{}\"", named.name));
            }
            Purpose::EditNamed(kind, original) => {
                self.check_named(kind, &original)?;
                let named =
                    catalog::update_named(&self.profile, kind, original.id, form.text_value(0))
                        .map_err(sql)?;
                self.refresh_catalog();
                self.info(format!("Renamed to \"{}\"", named.name));
            }
            Purpose::Filter => {
                let text = form.text_value(0).trim();
                self.filter.text = Some(text.to_string()).filter(|t| !t.is_empty());
                self.refresh_catalog();
            }
            Purpose::Export => {
                let path = form.text_value(0).trim();
                if path.is_empty() {
                    return Err("enter a destination path".into());
                }
                let message = self.runtime.export(Path::new(path))?;
                self.info(message);
            }
            Purpose::Import => {
                let path = form.text_value(0).trim();
                if path.is_empty() {
                    return Err("enter a source path".into());
                }
                let message = self.runtime.import(Path::new(path))?;
                self.refresh();
                self.info(message);
            }
            Purpose::ThemeFile => {
                let value = form.text_value(0).trim();
                crate::session::validate_preference("theme", value)
                    .map_err(|error| error.to_string())?;
                let theme = self
                    .edited
                    .iter_mut()
                    .find(|pref| pref.key == "theme")
                    .ok_or("Theme is unavailable.")?;
                if let PrefValue::Choice { options, selected } = &mut theme.value {
                    *selected = options
                        .iter()
                        .position(|option| option == value)
                        .unwrap_or_else(|| {
                            options.push(value.into());
                            options.len() - 1
                        });
                }
                self.info("Theme selected. Press w to save preferences.");
            }
        }
        Ok(())
    }

    /// Save the editable snapshot under the catalog's write transaction.
    fn save_task(&mut self, form: &mut Form, original: Task) -> Result<(), String> {
        let (tag_ids, new_tags) = form.tags();
        let mut old_tags: Vec<i64> = original.tags.iter().map(|t| t.id).collect();
        old_tags.sort_unstable();
        let mut sorted_tags = tag_ids.clone();
        sorted_tags.sort_unstable();
        let (project, new_project) = form.project();
        let due = form.due()?;
        let estimate = form.estimate()?;
        let priority = PRIORITIES[form.selected(tf::PRIORITY)];
        let status = STATUSES[form.selected(tf::STATUS)];
        let (title, description) = (form.text_value(tf::TITLE), form.text_value(tf::DESCRIPTION));
        let update = TaskUpdate {
            title: (title != original.title).then(|| title.into()),
            description: (description != original.description).then(|| description.into()),
            // A new project replaces the ID choice; the catalog rejects both.
            project_id: (new_project.is_none() && project != original.project_id)
                .then_some(project),
            new_project,
            tag_ids: (sorted_tags != old_tags).then_some(tag_ids),
            new_tags,
            estimate: (estimate != original.estimate).then_some(estimate),
            due_date: (due != original.due_date).then_some(due),
            priority: (priority != original.priority).then(|| priority.into()),
            status: (status != original.status).then(|| status.into()),
        };
        let fields_changed = update.title.is_some()
            || update.description.is_some()
            || update.project_id.is_some()
            || update.new_project.is_some()
            || update.tag_ids.is_some()
            || !update.new_tags.is_empty()
            || update.estimate.is_some()
            || update.due_date.is_some()
            || update.priority.is_some()
            || update.status.is_some();
        if fields_changed {
            match catalog::update_task_if_unchanged(&self.profile, &original, update) {
                Ok(saved) => form.purpose = Purpose::EditTask(saved),
                Err(catalog::Error::StaleTask) => {
                    let fresh = catalog::show_task(&self.profile, original.id)
                        .map_err(|error| error.to_string())?;
                    let message = format!(
                        "Task #{} changed elsewhere ({}). Review and save again to overwrite.",
                        original.id,
                        changed_fields(&original, &fresh)
                    );
                    form.purpose = Purpose::EditTask(fresh);
                    self.refresh_catalog();
                    return Err(message);
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        self.refresh_catalog();
        self.info(if fields_changed {
            format!("Saved task #{}", original.id)
        } else {
            "No changes".to_string()
        });
        Ok(())
    }

    fn select_task(&mut self, id: i64) {
        if let Some(index) = self.tasks.iter().position(|t| t.id == id) {
            self.lists[Tab::Tasks.index()].select(Some(index));
        }
    }

    fn open(&mut self, form: Form) {
        self.modal = Some(Modal::Form(Box::new(form)));
    }

    // ----- main screen keys -----

    fn main_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('q') => {
                if self.prefs_dirty() {
                    self.ask("Quit and discard unsaved preferences?", ConfirmAction::Quit);
                } else {
                    self.quit = true;
                }
                return;
            }
            KeyCode::Char('?') => {
                self.modal = Some(Modal::Help { scroll: 0 });
                return;
            }
            KeyCode::Tab => {
                self.tab = Tab::ALL[(self.tab.index() + 1) % Tab::ALL.len()];
                return;
            }
            KeyCode::BackTab => {
                self.tab = Tab::ALL[(self.tab.index() + Tab::ALL.len() - 1) % Tab::ALL.len()];
                return;
            }
            KeyCode::Char(c @ '1'..='5') if !ctrl => {
                self.tab = Tab::ALL[c as usize - '1' as usize];
                return;
            }
            _ => {}
        }
        let len = self.len(self.tab);
        if len > 0 {
            let state = &mut self.lists[self.tab.index()];
            if let Some(target) = nav_target(key, state.selected().unwrap_or(0), len) {
                state.select(Some(target));
                return;
            }
        }
        match self.tab {
            Tab::Tasks => self.tasks_key(key),
            Tab::Projects => self.named_key(Kind::Project, key),
            Tab::Tags => self.named_key(Kind::Tag, key),
            Tab::Stats => self.stats_key(key),
            Tab::Settings => self.settings_key(key),
        }
    }

    fn tasks_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.filter = TaskFilter::default();
                self.refresh_catalog();
            }
            KeyCode::Char('a') => {
                let form = Form::task(None, &self.projects, &self.tags, Local::now().date_naive());
                self.open(form);
            }
            KeyCode::Char('e') | KeyCode::Enter => self.activate(),
            KeyCode::Char(' ' | 'x') => self.toggle_task(),
            KeyCode::Char('d') | KeyCode::Delete => match self.selected_task().cloned() {
                Some(task) => self.ask(
                    format!("Delete task #{} \"{}\"?", task.id, task.title),
                    ConfirmAction::DeleteTask(task),
                ),
                None => self.fail("No task selected"),
            },
            KeyCode::Char('/') => {
                let text = self.filter.text.clone().unwrap_or_default();
                self.open(Form::prompt(Purpose::Filter, "Filter tasks", "Text", &text));
            }
            KeyCode::Char('f') => {
                self.filter.status = match self.filter.status.as_deref() {
                    None => Some("pending".into()),
                    Some("pending") => Some("completed".into()),
                    _ => None,
                };
                self.refresh_catalog();
            }
            KeyCode::Char('P') => {
                self.filter.project_id = cycle(&self.projects, self.filter.project_id);
                self.refresh_catalog();
            }
            KeyCode::Char('T') => {
                self.filter.tag_id = cycle(&self.tags, self.filter.tag_id);
                self.refresh_catalog();
            }
            KeyCode::Char('s') => self.start_selected(),
            KeyCode::Char('A') => self.clear_timer_task(),
            KeyCode::Char('n') => self.run_action(Action::Next),
            KeyCode::Char('p') => self.run_action(Action::Pause),
            KeyCode::Char('r') => self.run_action(Action::Resume),
            KeyCode::Char(FINISH_KEY) => self.finish_early(),
            KeyCode::Char('S') => match self.worked_focus() {
                Some(worked) => self.ask(
                    format!(
                        "Skip this focus? The {worked} worked so far will not count in stats. \
                         To keep it, answer No and press {FINISH_KEY} to finish early."
                    ),
                    ConfirmAction::SkipTimer,
                ),
                None => self.run_action(Action::Skip),
            },
            KeyCode::Char('c') => {
                let active = self
                    .status
                    .as_ref()
                    .is_ok_and(|s| s.timer.state != super::runtime::RunState::Idle);
                if active {
                    let text = match (self.worked_focus(), self.active_focus()) {
                        (Some(worked), _) => format!(
                            "Cancel the current interval? The {worked} worked so far will not \
                             count in stats. To keep it, answer No and press {FINISH_KEY} to \
                             finish early."
                        ),
                        (None, Some(_)) => "Cancel the current interval? Nothing has been \
                                            worked yet."
                            .into(),
                        (None, None) => "Cancel the current interval?".into(),
                    };
                    self.ask(text, ConfirmAction::CancelTimer);
                } else {
                    self.run_action(Action::Cancel);
                }
            }
            KeyCode::Char('E') => {
                let form = Form::prompt(
                    Purpose::Export,
                    "Export backup",
                    "Destination path",
                    "shell-modoro-backup",
                );
                self.open(form);
            }
            KeyCode::Char('I') => {
                self.open(Form::prompt(
                    Purpose::Import,
                    "Import backup",
                    "Source path",
                    "",
                ));
            }
            _ => {}
        }
    }

    fn named_key(&mut self, kind: Kind, key: KeyEvent) {
        let tab = if matches!(kind, Kind::Project) {
            Tab::Projects
        } else {
            Tab::Tags
        };
        match key.code {
            KeyCode::Esc => self.tab = Tab::Tasks,
            KeyCode::Char('a') => self.open(Form::named(kind, None)),
            KeyCode::Char('e') | KeyCode::Enter => self.activate(),
            KeyCode::Char('d') | KeyCode::Delete => match self.selected_named(tab).cloned() {
                Some(named) => self.ask(
                    format!("Delete \"{}\"? Tasks keep working without it.", named.name),
                    ConfirmAction::DeleteNamed(kind, named),
                ),
                None => self.fail("Nothing selected"),
            },
            _ => {}
        }
    }

    fn stats_key(&mut self, key: KeyEvent) {
        let index = self.period_index();
        let period = match key.code {
            KeyCode::Esc => {
                self.tab = Tab::Tasks;
                return;
            }
            KeyCode::Char('b') => {
                self.select_stats(self.period, self.stats_view.next());
                return;
            }
            KeyCode::Char('d') => Period::Day,
            KeyCode::Char('w') => Period::Week,
            KeyCode::Char('m') => Period::Month,
            KeyCode::Left | KeyCode::Char('h') => Period::ALL[index.saturating_sub(1)],
            KeyCode::Right | KeyCode::Char('l') => Period::ALL[(index + 1).min(2)],
            _ => return,
        };
        self.select_stats(period, self.stats_view);
    }

    fn settings_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc if self.prefs_dirty() => {
                self.edited = self.prefs.clone().unwrap_or_default();
                self.info("Unsaved preference changes discarded");
            }
            KeyCode::Esc => self.tab = Tab::Tasks,
            KeyCode::Char('w') => self.save_prefs(),
            KeyCode::Char('i') => {
                if let Some(pref) = self.lists[Tab::Settings.index()]
                    .selected()
                    .and_then(|index| self.edited.get(index))
                {
                    self.modal = Some(Modal::PreferenceHelp {
                        label: pref.label.clone(),
                        description: pref.help.clone(),
                    });
                }
            }
            KeyCode::Char('p') => self.open(Form::prompt(
                Purpose::ThemeFile,
                "Theme palette file",
                "Absolute path",
                "",
            )),
            KeyCode::Char('s') if ctrl => self.save_prefs(),
            KeyCode::Left | KeyCode::Char('h') => self.change_pref(-1),
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') | KeyCode::Enter => {
                self.change_pref(1);
            }
            KeyCode::Char('-') => self.change_pref(-5),
            KeyCode::Char('+' | '=') => self.change_pref(5),
            _ => {}
        }
    }

    fn change_pref(&mut self, delta: i32) {
        let Some(index) = self.lists[Tab::Settings.index()].selected() else {
            return;
        };
        let Some(pref) = self.edited.get_mut(index) else {
            return;
        };
        let mut notice = None;
        match &mut pref.value {
            PrefValue::Bool(on) => {
                *on = !*on;
                if pref.key == "auto_advance" {
                    notice = Some(if *on {
                        "On: each finished focus or break starts the next one by itself, and an \
                         automatic focus has no task."
                    } else {
                        "Off: each finished focus or break waits for n to start the next one."
                    });
                }
            }
            PrefValue::Number { value, min, max } => {
                *value = (*value as i64 + delta as i64).clamp(*min as i64, *max as i64) as u32;
            }
            PrefValue::Choice { options, selected } => {
                let n = options.len().max(1);
                *selected = (*selected + n).wrapping_add_signed(delta.signum() as isize) % n;
            }
        }
        if let Some(text) = notice {
            self.info(text);
        }
    }

    fn save_prefs(&mut self) {
        let Ok(original) = self.prefs.clone() else {
            self.fail("Preferences are unavailable");
            return;
        };
        if original == self.edited {
            self.info("No preference changes");
            return;
        }
        match self.runtime.preferences() {
            Ok(fresh) if fresh != original => {
                self.prefs = Ok(fresh);
                self.fail("Preferences changed elsewhere. Review and save again to overwrite.");
                return;
            }
            Err(error) => {
                self.fail(error);
                return;
            }
            Ok(_) => {}
        }
        match self.runtime.set_preferences(&original, &self.edited) {
            Ok(()) => {
                self.prefs = self.runtime.preferences();
                self.edited = self.prefs.clone().unwrap_or_default();
                self.info("Preferences saved");
            }
            Err(error) => self.fail(error),
        }
    }

    fn toggle_task(&mut self) {
        let Some(shown) = self.selected_task().cloned() else {
            self.fail("No task selected");
            return;
        };
        let next = if shown.status == "pending" {
            "completed"
        } else {
            "pending"
        };
        if next == "completed"
            && self
                .active_focus()
                .is_some_and(|t| t.task_id == Some(shown.id))
        {
            self.ask(
                format!(
                    "Complete the active task? Its focus timer will keep running. Afterwards \
                     press s on another task to move the rest of the focus there, or \
                     {FINISH_KEY} to finish early."
                ),
                ConfirmAction::CompleteActiveTask(shown),
            );
        } else {
            self.set_task_status(shown, next);
        }
    }

    fn set_task_status(&mut self, shown: Task, next: &str) {
        let result = catalog::update_task_if_unchanged(
            &self.profile,
            &shown,
            TaskUpdate {
                status: Some(next.into()),
                ..Default::default()
            },
        );
        self.refresh_catalog();
        match result {
            Ok(task) => {
                self.select_task(task.id);
                self.info(if next == "completed" {
                    let undo = if self.filter.status.as_deref() == Some("pending") {
                        "Change the status filter with f to find it"
                    } else {
                        "Space reopens it"
                    };
                    format!("Task #{} completed. {undo}.", task.id)
                } else {
                    match task.focus_seconds {
                        0 => format!("Task #{} reopened.", task.id),
                        seconds => format!(
                            "Task #{} reopened — {} already logged.",
                            task.id,
                            worked_text(seconds)
                        ),
                    }
                });
            }
            Err(error) => self.fail(error.to_string()),
        }
    }

    fn start_selected(&mut self) {
        let Some(shown) = self.selected_task().cloned() else {
            self.fail("Select a pending task to start");
            return;
        };
        match catalog::show_task(&self.profile, shown.id) {
            Ok(task) if task.status == "pending" => match self.active_focus().map(|t| t.task_id) {
                Some(Some(id)) if id == task.id => self.info("This task is already attached."),
                Some(Some(current)) => match self.worked_focus() {
                    Some(worked) => self.ask(
                        format!(
                            "Move the rest of this focus to task #{new}? The {worked} worked so \
                             far stays with task #{current} as worked time.",
                            new = task.id
                        ),
                        ConfirmAction::SwitchTimerTask(task.id),
                    ),
                    None => self.ask(
                        format!("Reassign this focus to task #{}?", task.id),
                        ConfirmAction::ChangeTimerTask(Some(task.id)),
                    ),
                },
                Some(None) => self.run_action(Action::Assign {
                    task_id: Some(task.id),
                }),
                None => self.run_action(Action::Start { task_id: task.id }),
            },
            Ok(task) => self.fail(format!(
                "Reopen task #{} before starting or assigning focus.",
                task.id
            )),
            Err(error) => self.fail(format!("Task #{}: {error}", shown.id)),
        }
    }

    fn active_focus(&self) -> Option<&super::runtime::TimerView> {
        let timer = &self.status.as_ref().ok()?.timer;
        (timer.phase == Some(Phase::Focus)
            && matches!(
                timer.state,
                super::runtime::RunState::Running | super::runtime::RunState::Paused
            ))
        .then_some(timer)
    }

    /// Time worked in the active focus, or `None` when nothing is worked yet or
    /// no focus runs.
    fn worked_focus(&self) -> Option<String> {
        let elapsed = self.active_focus()?.elapsed();
        (!elapsed.is_zero()).then(|| worked_text(elapsed.as_secs() as i64))
    }

    fn finish_early(&mut self) {
        let Some(timer) = self.active_focus() else {
            self.fail("No running or paused focus to finish early.");
            return;
        };
        let task = timer.task_id;
        let Some(worked) = self.worked_focus() else {
            self.fail("Nothing worked yet. Press c to cancel this focus instead.");
            return;
        };
        let kept = task.map_or("as focus time with no task".into(), |id| {
            format!("for task #{id}")
        });
        self.ask(
            format!(
                "Finish this focus early? The {worked} worked so far is kept {kept} and counts \
                 as worked time, but not as a pomodoro."
            ),
            ConfirmAction::FinishEarly,
        );
    }

    fn clear_timer_task(&mut self) {
        if self.active_focus().is_some_and(|t| t.task_id.is_some()) {
            let worked = self
                .worked_focus()
                .map_or(String::new(), |worked| format!(" ({worked} worked so far)"));
            self.ask(
                format!(
                    "Remove the task from this focus? This re-attributes the whole interval{worked}, \
                     not just the rest. Afterwards s attaches another task to all of it."
                ),
                ConfirmAction::ChangeTimerTask(None),
            );
        } else {
            self.info("No active focus has a task attached.");
        }
    }

    fn run_action(&mut self, action: Action) {
        match self.runtime.act(action) {
            Ok(()) => {
                self.refresh_fast();
                self.refresh_stats();
                if matches!(action, Action::Finish | Action::Switch { .. }) {
                    self.refresh_catalog();
                }
                self.info(match action {
                    Action::Start { task_id } => format!("Started task #{task_id}"),
                    Action::Assign { task_id: Some(id) } => format!("Focus assigned to task #{id}"),
                    Action::Assign { task_id: None } => "Task removed from this focus".into(),
                    Action::Finish => {
                        "Finished early. The time worked is kept; n starts the break.".into()
                    }
                    Action::Switch { task_id } => {
                        format!("The rest of the focus moved to task #{task_id}")
                    }
                    Action::Next => "Started the next interval".into(),
                    Action::Pause => "Paused".into(),
                    Action::Resume => "Resumed".into(),
                    Action::Skip => "Skipped".into(),
                    Action::Cancel => "Canceled".into(),
                });
            }
            Err(error) => self.fail(error),
        }
    }

    /// Enter or double click on the highlighted row.
    fn activate(&mut self) {
        match self.tab {
            Tab::Tasks => match self.selected_task().cloned() {
                Some(task) => {
                    let form = Form::task(
                        Some(&task),
                        &self.projects,
                        &self.tags,
                        Local::now().date_naive(),
                    );
                    self.open(form);
                }
                None => self.fail("No task selected; press a to add one"),
            },
            Tab::Projects | Tab::Tags => {
                let kind = if self.tab == Tab::Projects {
                    Kind::Project
                } else {
                    Kind::Tag
                };
                if let Some(named) = self.selected_named(self.tab).cloned() {
                    self.open(Form::named(kind, Some(&named)));
                }
            }
            Tab::Settings => self.change_pref(1),
            Tab::Stats => {}
        }
    }

    // ----- mouse -----

    fn on_mouse(&mut self, mouse: MouseEvent) {
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => self.click(mouse.column, mouse.row),
            MouseEventKind::ScrollUp => self.scroll(false),
            MouseEventKind::ScrollDown => self.scroll(true),
            _ => {}
        }
    }

    fn scroll(&mut self, down: bool) {
        if self.confirm.is_some() || self.modal.is_some() {
            return;
        }
        let len = self.len(self.tab);
        if len == 0 {
            return;
        }
        let state = &mut self.lists[self.tab.index()];
        let cur = state.selected().unwrap_or(0);
        state.select(Some(if down {
            (cur + 1).min(len - 1)
        } else {
            cur.saturating_sub(1)
        }));
    }

    fn click(&mut self, x: u16, y: u16) {
        let pos = Position::new(x, y);
        if self.confirm.is_some() {
            let hit = self.hits.buttons.iter().find(|(r, _)| r.contains(pos));
            if let Some(&(_, yes)) = hit {
                self.resolve(yes);
            }
            return;
        }
        match &mut self.modal {
            Some(Modal::Help { .. } | Modal::PreferenceHelp { .. }) => self.modal = None,
            // The name prompt owns the form until it is added or cancelled.
            Some(Modal::Form(form)) if form.name_prompt.is_none() => {
                if let Some(&(_, index)) = self.hits.fields.iter().find(|(r, _)| r.contains(pos)) {
                    form.focus = index;
                }
            }
            Some(Modal::Form(_)) => {}
            None => self.click_main(pos),
        }
    }

    fn click_main(&mut self, pos: Position) {
        self.notice = None;
        if let Some(&(_, tab)) = self.hits.tabs.iter().find(|(r, _)| r.contains(pos)) {
            self.tab = tab;
            return;
        }
        if let Some(&(_, period)) = self.hits.periods.iter().find(|(r, _)| r.contains(pos)) {
            self.select_stats(period, self.stats_view);
            return;
        }
        if let Some(&(_, view)) = self.hits.stats_views.iter().find(|(r, _)| r.contains(pos)) {
            self.select_stats(self.period, view);
            return;
        }
        let Some((area, offset)) = self.hits.list else {
            return;
        };
        if !area.contains(pos) {
            return;
        }
        let row = offset + (pos.y - area.y) as usize;
        let index = if self.tab == Tab::Tasks {
            let Some(Some(index)) = self.hits.task_rows.get(row) else {
                return;
            };
            *index
        } else {
            row
        };
        if index >= self.len(self.tab) {
            return;
        }
        self.lists[self.tab.index()].select(Some(index));
        let now = Instant::now();
        let double = self.last_click.is_some_and(|(at, x, y)| {
            now.duration_since(at) < DOUBLE_CLICK && (x, y) == (pos.x, pos.y)
        });
        self.last_click = if double {
            None
        } else {
            Some((now, pos.x, pos.y))
        };
        if double {
            self.activate();
        }
    }
}

/// Next ID in the cycle none → first → … → last → none.
fn cycle(items: &[Named], current: Option<i64>) -> Option<i64> {
    match current.and_then(|id| items.iter().position(|n| n.id == id)) {
        None if current.is_some() => None,
        None => items.first().map(|n| n.id),
        Some(i) => items.get(i + 1).map(|n| n.id),
    }
}
