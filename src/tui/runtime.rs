//! Owned adapter between the TUI and the timer runtime.
//!
//! The runtime, session and theme layers are owned elsewhere. The TUI only
//! needs the values below, so the call sites that will wire the real
//! `session::status`, session actions, metrics, preferences and theme polling
//! implement [`Runtime`] and pass it to [`super::run_with`]. Every method that
//! reads state must be free of writes and timer transitions: the TUI calls
//! them on a timer. Errors are user-facing messages.

use crate::timer::Phase;
use ratatui::style::Color;
use std::time::Duration;

pub type RuntimeResult<T> = Result<T, String>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RunState {
    #[default]
    Idle,
    Running,
    Paused,
    /// An interval ended and the proposed phase waits for `Action::Next`.
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TimerView {
    pub state: RunState,
    /// Current phase, or the proposed phase while waiting.
    pub phase: Option<Phase>,
    /// Time left at the moment of the read.
    pub remaining: Duration,
    /// Length of the active interval.
    pub duration: Duration,
    pub task_id: Option<i64>,
    /// Title of the task saved with the interval; shown even when a list
    /// filter hides the task.
    pub task_name: Option<String>,
    pub task_estimate: Option<u32>,
    pub task_completed_focus: Option<u32>,
}

impl TimerView {
    /// Time worked in the active interval, as far as the last read shows.
    pub fn elapsed(&self) -> Duration {
        self.duration.saturating_sub(self.remaining)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkerView {
    pub running: bool,
    /// Short human-readable detail, such as a process ID or the last error.
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    pub timer: TimerView,
    pub worker: WorkerView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Start a focus interval for this pending task.
    Start {
        task_id: i64,
    },
    /// Replace the task of the whole running or paused focus.
    Assign {
        task_id: Option<i64>,
    },
    /// Close the running or paused focus early, keeping the time worked.
    Finish,
    /// Move the rest of the running or paused focus to another task; the time
    /// already worked stays with the previous task.
    Switch {
        task_id: i64,
    },
    /// Start the proposed phase after an interval ended.
    Next,
    Pause,
    Resume,
    Skip,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Day,
    Week,
    Month,
}

impl Period {
    pub const ALL: [Self; 3] = [Self::Day, Self::Week, Self::Month];

    pub fn label(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }
}

/// Counts derived from history for one period.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stats {
    pub completed_focus: u32,
    pub completed_breaks: u32,
    pub canceled: u32,
    pub skipped: u32,
    /// Focus intervals closed early. Their time is part of `focus_time`, but
    /// they are not completed focus.
    pub finished_early: u32,
    pub focus_time: Duration,
    pub by_project: Vec<FocusGroup>,
    pub by_tag: Vec<FocusGroup>,
    pub estimates: crate::session::EstimateReport,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusGroup {
    pub name: Option<String>,
    pub completed_focus: u32,
    pub focus_time: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrefValue {
    Bool(bool),
    Number {
        value: u32,
        min: u32,
        max: u32,
    },
    Choice {
        options: Vec<String>,
        selected: usize,
    },
}

/// One editable preference. The runtime owns the keys and their meaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pref {
    pub key: String,
    pub label: String,
    pub value: PrefValue,
    /// One or two short sentences explaining the setting.
    pub help: String,
}

/// Colors that the desktop theme source supplies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub background: Color,
    pub accent: Color,
    pub text: Color,
    pub muted: Color,
    pub error: Color,
    /// Midpoint of the focus gauge, between `accent` and `alert`.
    pub warning: Color,
    /// End of the focus gauge and high priority.
    pub alert: Color,
    /// Calm and positive states: breaks, tags, switches that are on.
    pub success: Color,
    /// Neutral emphasis: project names and totals.
    pub info: Color,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            background: Color::Reset,
            accent: Color::Cyan,
            text: Color::Reset,
            muted: Color::DarkGray,
            error: Color::Red,
            warning: Color::Yellow,
            alert: Color::Red,
            success: Color::Green,
            info: Color::Blue,
        }
    }
}

pub trait Runtime {
    fn status(&mut self) -> RuntimeResult<Status>;
    fn act(&mut self, action: Action) -> RuntimeResult<()>;
    fn stats(&mut self, period: Period) -> RuntimeResult<Stats>;
    fn preferences(&mut self) -> RuntimeResult<Vec<Pref>>;
    /// Persist the edited values. `original` is the list the user started from,
    /// so the runtime can reject a write over newer data.
    fn set_preferences(&mut self, original: &[Pref], edited: &[Pref]) -> RuntimeResult<()>;
    /// Save a backup of the profile to `destination`. Must not overwrite.
    fn export(&mut self, destination: &std::path::Path) -> RuntimeResult<String>;
    /// Import a backup from `source`; the message describes the result.
    fn import(&mut self, source: &std::path::Path) -> RuntimeResult<String>;
    /// Latest desktop palette, or `None` to keep the terminal defaults.
    fn palette(&mut self) -> Option<Palette>;
    /// The local date that due dates are compared with.
    fn today(&mut self) -> chrono::NaiveDate {
        chrono::Local::now().date_naive()
    }
}

/// Runtime used until a worker is connected: reads fail with a clear message.
pub struct Detached;

const DETACHED: &str = "timer runtime is not connected";

impl Runtime for Detached {
    fn status(&mut self) -> RuntimeResult<Status> {
        Err(DETACHED.into())
    }
    fn act(&mut self, _: Action) -> RuntimeResult<()> {
        Err(DETACHED.into())
    }
    fn stats(&mut self, _: Period) -> RuntimeResult<Stats> {
        Err(DETACHED.into())
    }
    fn preferences(&mut self) -> RuntimeResult<Vec<Pref>> {
        Err(DETACHED.into())
    }
    fn set_preferences(&mut self, _: &[Pref], _: &[Pref]) -> RuntimeResult<()> {
        Err(DETACHED.into())
    }
    fn export(&mut self, _: &std::path::Path) -> RuntimeResult<String> {
        Err(DETACHED.into())
    }
    fn import(&mut self, _: &std::path::Path) -> RuntimeResult<String> {
        Err(DETACHED.into())
    }
    fn palette(&mut self) -> Option<Palette> {
        None
    }
}
