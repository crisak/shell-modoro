//! Pure timer state machine.
//!
//! Every transition takes `&self` and returns the next [`State`] together with
//! the interval it finished, if any. A rejected transition returns an error and
//! the caller keeps its current state. The domain has no clock, storage or
//! side effects: the transaction owner supplies elapsed time and the committed
//! focus count, then stores the returned state and [`Finished`] result
//! together.

use std::fmt;
use std::num::NonZeroU32;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Focus,
    ShortBreak,
    LongBreak,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    Canceled,
    Skipped,
    /// A focus ended before its time ran out. Its elapsed time counts as work
    /// but it is not a completed pomodoro.
    FinishedEarly,
}

/// Validated interval lengths and long-break cadence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    focus: Duration,
    short_break: Duration,
    long_break: Duration,
    long_break_every: NonZeroU32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            focus: Duration::from_secs(25 * 60),
            short_break: Duration::from_secs(5 * 60),
            long_break: Duration::from_secs(15 * 60),
            long_break_every: NonZeroU32::new(4).expect("4 is nonzero"),
        }
    }
}

impl Settings {
    /// Rejects zero durations and a zero cadence.
    pub fn new(
        focus: Duration,
        short_break: Duration,
        long_break: Duration,
        long_break_every: u32,
    ) -> Result<Self, SettingsError> {
        for (phase, duration) in [
            (Phase::Focus, focus),
            (Phase::ShortBreak, short_break),
            (Phase::LongBreak, long_break),
        ] {
            if duration.is_zero() {
                return Err(SettingsError::ZeroDuration(phase));
            }
        }
        let long_break_every =
            NonZeroU32::new(long_break_every).ok_or(SettingsError::ZeroCadence)?;
        Ok(Self {
            focus,
            short_break,
            long_break,
            long_break_every,
        })
    }

    pub fn duration(&self, phase: Phase) -> Duration {
        match phase {
            Phase::Focus => self.focus,
            Phase::ShortBreak => self.short_break,
            Phase::LongBreak => self.long_break,
        }
    }

    /// Number of completed foci between long breaks.
    pub fn long_break_every(&self) -> u32 {
        self.long_break_every.get()
    }
}

/// Timer state. `Idle` is the initial state.
///
/// `remaining` is the time left when the current running segment began, at
/// start or resume. The elapsed time passed to a transition is measured from
/// that same moment. `duration` and `long_break_every` are snapshotted at
/// start and kept through pause and resume, so settings edits take effect for
/// the next interval, not the active one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Idle,
    Running {
        phase: Phase,
        duration: Duration,
        remaining: Duration,
        long_break_every: NonZeroU32,
    },
    Paused {
        phase: Phase,
        duration: Duration,
        remaining: Duration,
        long_break_every: NonZeroU32,
    },
    /// An interval ended and the next phase waits for an explicit start.
    Waiting { phase: Phase },
}

/// The result of an interval, for the transaction owner to record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finished {
    pub phase: Phase,
    pub outcome: Outcome,
    /// Length snapshotted when the interval started.
    pub duration: Duration,
}

/// A successful transition. `finished` is `Some` for complete, cancel, skip,
/// finish and a non-trivial switch, which end an interval. Commit it together with `state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transition {
    pub state: State,
    pub finished: Option<Finished>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsError {
    ZeroDuration(Phase),
    ZeroCadence,
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroDuration(phase) => write!(f, "{phase:?} duration must not be zero"),
            Self::ZeroCadence => f.write_str("long break cadence must not be zero"),
        }
    }
}

impl std::error::Error for SettingsError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionError {
    /// Start while an interval is running or paused.
    AlreadyActive,
    /// Start with a phase other than the one the state allows: focus from
    /// idle, or the pending phase from waiting.
    UnexpectedPhase { expected: Phase },
    /// Pause or complete while not running.
    NotRunning,
    /// Resume while not paused.
    NotPaused,
    /// Cancel or skip without a running or paused interval.
    NotActive,
    /// Complete before the remaining time has elapsed.
    TooEarly { remaining: Duration },
    /// Pause after the remaining time has elapsed; complete instead.
    AlreadyElapsed,
    /// Finish early or switch a break.
    NotFocus,
    /// Finish early before any time has elapsed; cancel instead.
    NothingElapsed,
}

impl fmt::Display for TransitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyActive => f.write_str("an interval is already active"),
            Self::UnexpectedPhase { expected } => write!(f, "expected to start {expected:?}"),
            Self::NotRunning => f.write_str("the timer is not running"),
            Self::NotPaused => f.write_str("the timer is not paused"),
            Self::NotActive => f.write_str("no interval is active"),
            Self::TooEarly { remaining } => {
                write!(f, "the interval has {remaining:?} remaining")
            }
            Self::AlreadyElapsed => f.write_str("the interval has already elapsed"),
            Self::NotFocus => f.write_str("only a focus can be finished early or switched"),
            Self::NothingElapsed => {
                f.write_str("no time has elapsed in this focus; use `timer cancel` to discard it")
            }
        }
    }
}

impl std::error::Error for TransitionError {}

impl State {
    /// Starts `phase` with its length from `settings`. Allowed from idle for
    /// focus, or from waiting for the pending phase.
    pub fn start(&self, phase: Phase, settings: &Settings) -> Result<Transition, TransitionError> {
        let expected = match self {
            Self::Idle => Phase::Focus,
            Self::Waiting { phase } => *phase,
            Self::Running { .. } | Self::Paused { .. } => {
                return Err(TransitionError::AlreadyActive);
            }
        };
        if phase != expected {
            return Err(TransitionError::UnexpectedPhase { expected });
        }
        let duration = settings.duration(phase);
        Ok(Transition {
            state: Self::Running {
                phase,
                duration,
                remaining: duration,
                long_break_every: settings.long_break_every,
            },
            finished: None,
        })
    }

    /// Pauses a running interval after `elapsed` in the current segment.
    pub fn pause(&self, elapsed: Duration) -> Result<Transition, TransitionError> {
        let Self::Running {
            phase,
            duration,
            remaining,
            long_break_every,
        } = *self
        else {
            return Err(TransitionError::NotRunning);
        };
        if elapsed >= remaining {
            return Err(TransitionError::AlreadyElapsed);
        }
        Ok(Transition {
            state: Self::Paused {
                phase,
                duration,
                remaining: remaining - elapsed,
                long_break_every,
            },
            finished: None,
        })
    }

    /// Resumes a paused interval with the time it had left.
    pub fn resume(&self) -> Result<Transition, TransitionError> {
        let Self::Paused {
            phase,
            duration,
            remaining,
            long_break_every,
        } = *self
        else {
            return Err(TransitionError::NotPaused);
        };
        Ok(Transition {
            state: Self::Running {
                phase,
                duration,
                remaining,
                long_break_every,
            },
            finished: None,
        })
    }

    /// Cancels a running or paused interval and returns to idle.
    pub fn cancel(&self) -> Result<Transition, TransitionError> {
        let (phase, duration) = self.active()?;
        Ok(Transition {
            state: Self::Idle,
            finished: Some(Finished {
                phase,
                outcome: Outcome::Canceled,
                duration,
            }),
        })
    }

    /// Skips a running or paused interval. A focus proposes a short break and a
    /// break proposes focus, whatever the cadence.
    pub fn skip(&self) -> Result<Transition, TransitionError> {
        let (phase, duration) = self.active()?;
        let next = match phase {
            Phase::Focus => Phase::ShortBreak,
            Phase::ShortBreak | Phase::LongBreak => Phase::Focus,
        };
        Ok(Transition {
            state: Self::Waiting { phase: next },
            finished: Some(Finished {
                phase,
                outcome: Outcome::Skipped,
                duration,
            }),
        })
    }

    /// Completes a running interval once `elapsed` in the current segment
    /// covers the remaining time.
    ///
    /// `completed_foci` is the committed count of completed foci before this
    /// completion. A completed focus counts itself and proposes a long break
    /// when the total reaches a multiple of the cadence snapshotted at start.
    pub fn complete(
        &self,
        elapsed: Duration,
        completed_foci: u64,
    ) -> Result<Transition, TransitionError> {
        let Self::Running {
            phase,
            duration,
            remaining,
            long_break_every,
        } = *self
        else {
            return Err(TransitionError::NotRunning);
        };
        if elapsed < remaining {
            return Err(TransitionError::TooEarly {
                remaining: remaining - elapsed,
            });
        }
        let next = match phase {
            Phase::Focus => {
                let total = completed_foci.saturating_add(1);
                if total.is_multiple_of(u64::from(long_break_every.get())) {
                    Phase::LongBreak
                } else {
                    Phase::ShortBreak
                }
            }
            Phase::ShortBreak | Phase::LongBreak => Phase::Focus,
        };
        Ok(Transition {
            state: Self::Waiting { phase: next },
            finished: Some(Finished {
                phase,
                outcome: Outcome::Completed,
                duration,
            }),
        })
    }

    /// Ends a running or paused focus early after `elapsed` in the current
    /// segment. The next phase is always a short break, because the focus does
    /// not count toward the long-break cadence.
    pub fn finish_early(&self, elapsed: Duration) -> Result<Transition, TransitionError> {
        let focus = self.worked_focus(elapsed)?;
        Ok(Transition {
            state: Self::Waiting {
                phase: Phase::ShortBreak,
            },
            finished: Some(focus.finished()),
        })
    }

    /// Splits a running or paused focus after `elapsed` in the current
    /// segment: the worked part finishes early and the remaining time continues
    /// as a new focus with the same status and cadence.
    pub fn split_focus(&self, elapsed: Duration) -> Result<Transition, TransitionError> {
        let focus = self.worked_focus(elapsed)?;
        let remaining = focus
            .remaining
            .checked_sub(elapsed)
            .filter(|left| !left.is_zero())
            .ok_or(TransitionError::AlreadyElapsed)?;
        let (phase, long_break_every) = (Phase::Focus, focus.long_break_every);
        let state = if focus.running {
            Self::Running {
                phase,
                duration: remaining,
                remaining,
                long_break_every,
            }
        } else {
            Self::Paused {
                phase,
                duration: remaining,
                remaining,
                long_break_every,
            }
        };
        Ok(Transition {
            state,
            finished: Some(focus.finished()),
        })
    }

    /// The running or paused focus that has worked more than zero time.
    fn worked_focus(&self, elapsed: Duration) -> Result<Active, TransitionError> {
        let (running, phase, duration, remaining, long_break_every) = match *self {
            Self::Running {
                phase,
                duration,
                remaining,
                long_break_every,
            } => (true, phase, duration, remaining, long_break_every),
            Self::Paused {
                phase,
                duration,
                remaining,
                long_break_every,
            } => (false, phase, duration, remaining, long_break_every),
            Self::Idle | Self::Waiting { .. } => return Err(TransitionError::NotActive),
        };
        if phase != Phase::Focus {
            return Err(TransitionError::NotFocus);
        }
        if duration
            .saturating_sub(remaining)
            .saturating_add(elapsed)
            .is_zero()
        {
            return Err(TransitionError::NothingElapsed);
        }
        Ok(Active {
            running,
            duration,
            remaining,
            long_break_every,
        })
    }

    fn active(&self) -> Result<(Phase, Duration), TransitionError> {
        match *self {
            Self::Running {
                phase, duration, ..
            }
            | Self::Paused {
                phase, duration, ..
            } => Ok((phase, duration)),
            Self::Idle | Self::Waiting { .. } => Err(TransitionError::NotActive),
        }
    }
}

/// A focus interval in progress, used by the early-finish transitions.
#[derive(Clone, Copy)]
struct Active {
    running: bool,
    duration: Duration,
    remaining: Duration,
    long_break_every: NonZeroU32,
}

impl Active {
    fn finished(self) -> Finished {
        Finished {
            phase: Phase::Focus,
            outcome: Outcome::FinishedEarly,
            duration: self.duration,
        }
    }
}
