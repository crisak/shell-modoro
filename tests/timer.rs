use std::num::NonZeroU32;
use std::time::Duration;

use shell_modoro::timer::{
    Finished, Outcome, Phase, Settings, SettingsError, State, Transition, TransitionError,
};

fn minutes(n: u64) -> Duration {
    Duration::from_secs(n * 60)
}

fn cadence(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

fn running(phase: Phase, duration: Duration, remaining: Duration) -> State {
    State::Running {
        phase,
        duration,
        remaining,
        long_break_every: cadence(4),
    }
}

fn focus_running() -> State {
    State::Idle
        .start(Phase::Focus, &Settings::default())
        .unwrap()
        .state
}

fn finished(phase: Phase, outcome: Outcome, duration: Duration) -> Option<Finished> {
    Some(Finished {
        phase,
        outcome,
        duration,
    })
}

#[test]
fn defaults_are_25_5_15_with_a_long_break_every_four() {
    let settings = Settings::default();
    assert_eq!(settings.duration(Phase::Focus), minutes(25));
    assert_eq!(settings.duration(Phase::ShortBreak), minutes(5));
    assert_eq!(settings.duration(Phase::LongBreak), minutes(15));
    assert_eq!(settings.long_break_every(), 4);
    assert_eq!(State::default(), State::Idle);
}

#[test]
fn settings_reject_zero_durations_and_zero_cadence() {
    let m = minutes(1);
    let zero = Duration::ZERO;
    assert_eq!(
        Settings::new(zero, m, m, 4),
        Err(SettingsError::ZeroDuration(Phase::Focus))
    );
    assert_eq!(
        Settings::new(m, zero, m, 4),
        Err(SettingsError::ZeroDuration(Phase::ShortBreak))
    );
    assert_eq!(
        Settings::new(m, m, zero, 4),
        Err(SettingsError::ZeroDuration(Phase::LongBreak))
    );
    assert_eq!(Settings::new(m, m, m, 0), Err(SettingsError::ZeroCadence));

    let settings = Settings::new(minutes(50), minutes(10), minutes(30), 2).unwrap();
    assert_eq!(settings.duration(Phase::Focus), minutes(50));
    assert_eq!(settings.duration(Phase::ShortBreak), minutes(10));
    assert_eq!(settings.duration(Phase::LongBreak), minutes(30));
    assert_eq!(settings.long_break_every(), 2);
}

#[test]
fn start_snapshots_the_duration_from_idle_focus() {
    let transition = State::Idle
        .start(Phase::Focus, &Settings::default())
        .unwrap();
    assert_eq!(
        transition,
        Transition {
            state: running(Phase::Focus, minutes(25), minutes(25)),
            finished: None,
        }
    );
}

#[test]
fn start_from_idle_accepts_only_focus() {
    let settings = Settings::default();
    for phase in [Phase::ShortBreak, Phase::LongBreak] {
        assert_eq!(
            State::Idle.start(phase, &settings),
            Err(TransitionError::UnexpectedPhase {
                expected: Phase::Focus
            })
        );
    }
}

#[test]
fn start_from_waiting_accepts_only_the_pending_phase() {
    let settings = Settings::default();
    let waiting = State::Waiting {
        phase: Phase::LongBreak,
    };
    let started = waiting.start(Phase::LongBreak, &settings).unwrap();
    assert_eq!(
        started.state,
        running(Phase::LongBreak, minutes(15), minutes(15))
    );
    assert_eq!(started.finished, None);
    for phase in [Phase::Focus, Phase::ShortBreak] {
        assert_eq!(
            waiting.start(phase, &settings),
            Err(TransitionError::UnexpectedPhase {
                expected: Phase::LongBreak
            })
        );
    }
}

#[test]
fn running_and_paused_state_block_another_start() {
    let settings = Settings::default();
    let paused = focus_running().pause(minutes(1)).unwrap().state;
    for state in [focus_running(), paused] {
        assert_eq!(
            state.start(Phase::Focus, &settings),
            Err(TransitionError::AlreadyActive)
        );
    }
}

#[test]
fn pause_preserves_and_resume_continues_the_remaining_time() {
    let paused = focus_running().pause(minutes(10)).unwrap();
    assert_eq!(
        paused,
        Transition {
            state: State::Paused {
                phase: Phase::Focus,
                duration: minutes(25),
                remaining: minutes(15),
                long_break_every: cadence(4),
            },
            finished: None,
        }
    );

    let resumed = paused.state.resume().unwrap();
    assert_eq!(
        resumed,
        Transition {
            state: running(Phase::Focus, minutes(25), minutes(15)),
            finished: None,
        }
    );

    // A second pause and resume keeps subtracting from what is left.
    let again = resumed
        .state
        .pause(minutes(5))
        .unwrap()
        .state
        .resume()
        .unwrap();
    assert_eq!(again.state, running(Phase::Focus, minutes(25), minutes(10)));
}

#[test]
fn pause_after_the_interval_elapsed_is_rejected() {
    let state = focus_running();
    assert_eq!(
        state.pause(minutes(25)),
        Err(TransitionError::AlreadyElapsed)
    );
    assert_eq!(
        state.pause(minutes(26)),
        Err(TransitionError::AlreadyElapsed)
    );
}

#[test]
fn complete_before_the_remaining_time_is_too_early() {
    let state = focus_running();
    assert_eq!(
        state.complete(minutes(24), 0),
        Err(TransitionError::TooEarly {
            remaining: minutes(1)
        })
    );

    // The remaining time after a resume is what counts.
    let resumed = state.pause(minutes(20)).unwrap().state.resume().unwrap();
    assert_eq!(
        resumed.state.complete(minutes(4), 0),
        Err(TransitionError::TooEarly {
            remaining: minutes(1)
        })
    );
    assert!(resumed.state.complete(minutes(5), 0).is_ok());
}

#[test]
fn complete_at_or_after_the_remaining_time_finishes_the_interval() {
    for elapsed in [minutes(25), minutes(40)] {
        let transition = focus_running().complete(elapsed, 0).unwrap();
        assert_eq!(
            transition,
            Transition {
                state: State::Waiting {
                    phase: Phase::ShortBreak
                },
                finished: finished(Phase::Focus, Outcome::Completed, minutes(25)),
            }
        );
    }
}

#[test]
fn finished_reports_the_duration_snapshotted_at_start() {
    let long = Settings::new(minutes(50), minutes(10), minutes(30), 4).unwrap();
    let state = State::Idle.start(Phase::Focus, &long).unwrap().state;
    let transition = state.complete(minutes(50), 0).unwrap();
    assert_eq!(
        transition.finished,
        finished(Phase::Focus, Outcome::Completed, minutes(50))
    );
}

#[test]
fn duplicate_completion_is_rejected() {
    let first = focus_running().complete(minutes(25), 0).unwrap();
    assert_eq!(
        first.state.complete(minutes(25), 1),
        Err(TransitionError::NotRunning)
    );
}

#[test]
fn a_paused_interval_cannot_complete() {
    let paused = focus_running().pause(minutes(1)).unwrap().state;
    assert_eq!(
        paused.complete(minutes(60), 0),
        Err(TransitionError::NotRunning)
    );
}

#[test]
fn first_and_fourth_completed_focus_choose_the_break() {
    let next_after = |completed_before: u64| {
        focus_running()
            .complete(minutes(25), completed_before)
            .unwrap()
            .state
    };
    // First completion.
    assert_eq!(
        next_after(0),
        State::Waiting {
            phase: Phase::ShortBreak
        }
    );
    assert_eq!(
        next_after(1),
        State::Waiting {
            phase: Phase::ShortBreak
        }
    );
    assert_eq!(
        next_after(2),
        State::Waiting {
            phase: Phase::ShortBreak
        }
    );
    // Fourth completion.
    assert_eq!(
        next_after(3),
        State::Waiting {
            phase: Phase::LongBreak
        }
    );
    // The cycle repeats from the committed count.
    assert_eq!(
        next_after(4),
        State::Waiting {
            phase: Phase::ShortBreak
        }
    );
    assert_eq!(
        next_after(7),
        State::Waiting {
            phase: Phase::LongBreak
        }
    );
}

#[test]
fn a_settings_edit_during_the_fourth_focus_applies_to_the_next_interval() {
    let before = Settings::default();
    let after = Settings::new(minutes(25), minutes(5), minutes(15), 3).unwrap();

    // The fourth focus starts under a cadence of four and survives a pause.
    let state = State::Idle
        .start(Phase::Focus, &before)
        .unwrap()
        .state
        .pause(minutes(10))
        .unwrap()
        .state
        .resume()
        .unwrap()
        .state;

    // The edit to a cadence of three does not reach the active interval:
    // completed focus number four is still a long break under the snapshot,
    // though the edited cadence would give a short one.
    let done = state.complete(minutes(15), 3).unwrap();
    assert_eq!(
        done.state,
        State::Waiting {
            phase: Phase::LongBreak
        }
    );

    // The next intervals start under the edited cadence.
    let long_break = done.state.start(Phase::LongBreak, &after).unwrap().state;
    let waiting = long_break.complete(minutes(15), 4).unwrap().state;
    let focus = waiting.start(Phase::Focus, &after).unwrap().state;
    // Focus number six is a multiple of three, but not of four.
    assert_eq!(
        focus.complete(minutes(25), 5).unwrap().state,
        State::Waiting {
            phase: Phase::LongBreak
        }
    );
    // Focus number five is neither; it would be a short break either way.
    assert_eq!(
        focus.complete(minutes(25), 4).unwrap().state,
        State::Waiting {
            phase: Phase::ShortBreak
        }
    );
}

#[test]
fn start_snapshots_the_cadence_and_pause_resume_preserve_it() {
    let every_focus = Settings::new(minutes(25), minutes(5), minutes(15), 1).unwrap();
    let started = State::Idle.start(Phase::Focus, &every_focus).unwrap().state;
    let resumed = started
        .pause(minutes(1))
        .unwrap()
        .state
        .resume()
        .unwrap()
        .state;
    assert!(matches!(
        resumed,
        State::Running { long_break_every, .. } if long_break_every == cadence(1)
    ));
    assert_eq!(
        resumed.complete(minutes(24), 0).unwrap().state,
        State::Waiting {
            phase: Phase::LongBreak
        }
    );
}

#[test]
fn a_finished_break_proposes_focus() {
    let settings = Settings::default();
    for (phase, length) in [(Phase::ShortBreak, 5), (Phase::LongBreak, 15)] {
        let state = State::Waiting { phase }
            .start(phase, &settings)
            .unwrap()
            .state;
        // The focus count does not change what follows a break.
        let transition = state.complete(minutes(length), 3).unwrap();
        assert_eq!(
            transition,
            Transition {
                state: State::Waiting {
                    phase: Phase::Focus
                },
                finished: finished(phase, Outcome::Completed, minutes(length)),
            }
        );
    }
}

#[test]
fn a_full_cycle_follows_the_cadence() {
    let settings = Settings::default();
    let mut state = State::Idle;
    let mut completed_foci = 0;
    let mut phases = Vec::new();
    let mut next = Phase::Focus;
    for _ in 0..8 {
        state = state.start(next, &settings).unwrap().state;
        phases.push(next);
        let transition = state
            .complete(settings.duration(next), completed_foci)
            .unwrap();
        if next == Phase::Focus {
            completed_foci += 1;
        }
        state = transition.state;
        let State::Waiting { phase } = state else {
            panic!("expected waiting, got {state:?}");
        };
        next = phase;
    }
    assert_eq!(
        phases,
        [
            Phase::Focus,
            Phase::ShortBreak,
            Phase::Focus,
            Phase::ShortBreak,
            Phase::Focus,
            Phase::ShortBreak,
            Phase::Focus,
            Phase::LongBreak,
        ]
    );
}

#[test]
fn cancel_returns_to_idle_with_a_canceled_result() {
    let running = focus_running();
    let paused = running.pause(minutes(3)).unwrap().state;
    for state in [running, paused] {
        assert_eq!(
            state.cancel().unwrap(),
            Transition {
                state: State::Idle,
                finished: finished(Phase::Focus, Outcome::Canceled, minutes(25)),
            }
        );
    }
}

#[test]
fn skip_from_focus_proposes_a_short_break_even_at_the_cadence() {
    let running = focus_running();
    let paused = running.pause(minutes(3)).unwrap().state;
    for state in [running, paused] {
        assert_eq!(
            state.skip().unwrap(),
            Transition {
                state: State::Waiting {
                    phase: Phase::ShortBreak
                },
                finished: finished(Phase::Focus, Outcome::Skipped, minutes(25)),
            }
        );
    }
}

#[test]
fn skip_from_a_break_proposes_focus() {
    let settings = Settings::default();
    for (phase, length) in [(Phase::ShortBreak, 5), (Phase::LongBreak, 15)] {
        let state = State::Waiting { phase }
            .start(phase, &settings)
            .unwrap()
            .state;
        assert_eq!(
            state.skip().unwrap(),
            Transition {
                state: State::Waiting {
                    phase: Phase::Focus
                },
                finished: finished(phase, Outcome::Skipped, minutes(length)),
            }
        );
    }
}

#[test]
fn only_completion_produces_a_completed_result() {
    let state = focus_running();
    let outcomes = [
        state.cancel().unwrap().finished.unwrap().outcome,
        state.skip().unwrap().finished.unwrap().outcome,
        state
            .complete(minutes(25), 0)
            .unwrap()
            .finished
            .unwrap()
            .outcome,
    ];
    assert_eq!(
        outcomes,
        [Outcome::Canceled, Outcome::Skipped, Outcome::Completed]
    );
}

#[test]
fn rejected_transitions_return_errors_and_leave_the_state_unchanged() {
    use TransitionError::*;

    let settings = Settings::default();
    let running = focus_running();
    let paused = running.pause(minutes(5)).unwrap().state;
    let waiting = State::Waiting {
        phase: Phase::ShortBreak,
    };
    let all = minutes(99);
    let too_early = TooEarly {
        remaining: minutes(24),
    };
    let wrong_phase = UnexpectedPhase {
        expected: Phase::ShortBreak,
    };

    let rejected = [
        (State::Idle, State::Idle.pause(minutes(1)), NotRunning),
        (State::Idle, State::Idle.resume(), NotPaused),
        (State::Idle, State::Idle.cancel(), NotActive),
        (State::Idle, State::Idle.skip(), NotActive),
        (State::Idle, State::Idle.complete(all, 0), NotRunning),
        (
            running,
            running.start(Phase::Focus, &settings),
            AlreadyActive,
        ),
        (running, running.resume(), NotPaused),
        (running, running.pause(minutes(25)), AlreadyElapsed),
        (running, running.complete(minutes(1), 0), too_early),
        (paused, paused.start(Phase::Focus, &settings), AlreadyActive),
        (paused, paused.pause(minutes(1)), NotRunning),
        (paused, paused.complete(all, 0), NotRunning),
        (waiting, waiting.start(Phase::Focus, &settings), wrong_phase),
        (waiting, waiting.pause(minutes(1)), NotRunning),
        (waiting, waiting.resume(), NotPaused),
        (waiting, waiting.cancel(), NotActive),
        (waiting, waiting.skip(), NotActive),
        (waiting, waiting.complete(all, 0), NotRunning),
    ];
    for (state, result, error) in rejected {
        assert_eq!(result, Err(error), "from {state:?}");
    }

    // Transitions borrow the state, so the caller still holds the original
    // and can make its valid moves.
    assert_eq!(running, focus_running());
    assert!(running.complete(minutes(25), 0).is_ok());
    assert!(paused.resume().is_ok());
    assert!(waiting.start(Phase::ShortBreak, &settings).is_ok());
}

#[test]
fn finish_early_ends_a_worked_focus_with_a_short_break() {
    // 15 of 25 minutes worked in the current segment, on a cadence that would
    // otherwise make the next break long.
    let focus = State::Running {
        phase: Phase::Focus,
        duration: minutes(25),
        remaining: minutes(25),
        long_break_every: cadence(1),
    };
    let transition = focus.finish_early(minutes(15)).unwrap();
    assert_eq!(
        transition,
        Transition {
            state: State::Waiting {
                phase: Phase::ShortBreak
            },
            finished: finished(Phase::Focus, Outcome::FinishedEarly, minutes(25)),
        }
    );

    // Time worked before a pause counts as elapsed.
    let paused = focus.pause(minutes(10)).unwrap().state;
    assert!(paused.finish_early(Duration::ZERO).is_ok());
}

#[test]
fn finish_early_rejects_nothing_elapsed_breaks_and_inactive_states() {
    let focus = focus_running();
    let settings = Settings::default();
    let waiting = State::Waiting {
        phase: Phase::Focus,
    };
    let rejected = [
        (
            focus.finish_early(Duration::ZERO),
            TransitionError::NothingElapsed,
        ),
        (
            running(Phase::ShortBreak, minutes(5), minutes(5)).finish_early(minutes(1)),
            TransitionError::NotFocus,
        ),
        (
            State::Idle.finish_early(minutes(1)),
            TransitionError::NotActive,
        ),
        (waiting.finish_early(minutes(1)), TransitionError::NotActive),
    ];
    for (result, error) in rejected {
        assert_eq!(result, Err(error));
    }
    assert!(
        TransitionError::NothingElapsed
            .to_string()
            .contains("timer cancel")
    );
    assert_eq!(
        focus,
        State::Idle.start(Phase::Focus, &settings).unwrap().state
    );
}

#[test]
fn split_focus_continues_the_remaining_time_with_the_same_status() {
    let focus = focus_running();
    let split = focus.split_focus(minutes(8)).unwrap();
    assert_eq!(split.state, running(Phase::Focus, minutes(17), minutes(17)));
    assert_eq!(
        split.finished,
        finished(Phase::Focus, Outcome::FinishedEarly, minutes(25))
    );

    let paused = focus.pause(minutes(8)).unwrap().state;
    let split = paused.split_focus(Duration::ZERO).unwrap();
    assert_eq!(
        split.state,
        State::Paused {
            phase: Phase::Focus,
            duration: minutes(17),
            remaining: minutes(17),
            long_break_every: cadence(4),
        }
    );
    assert_eq!(
        split.finished,
        finished(Phase::Focus, Outcome::FinishedEarly, minutes(25))
    );

    assert_eq!(
        focus.split_focus(Duration::ZERO),
        Err(TransitionError::NothingElapsed)
    );
    assert_eq!(
        focus.split_focus(minutes(25)),
        Err(TransitionError::AlreadyElapsed)
    );
    assert_eq!(
        running(Phase::LongBreak, minutes(15), minutes(15)).split_focus(minutes(1)),
        Err(TransitionError::NotFocus)
    );
}
