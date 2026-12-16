use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ratatui::style::Color;

use crate::desktop::{
    DesktopEnv,
    theme::{Rgb, ThemeLoader, ThemeSource},
};
use crate::session::{self, Clock, HistoryFilter};
use crate::tui::runtime::{
    Action, FocusGroup, Palette, Period, Pref, PrefValue, RunState, Runtime, RuntimeResult, Stats,
    Status, TimerView, WorkerView,
};
use crate::{backup, runtime, service, timer::Phase};

pub struct LiveRuntime {
    profile: PathBuf,
    default_profile: bool,
    theme: Option<ThemeLoader>,
    theme_name: String,
    last_theme_check: Option<Instant>,
}

impl LiveRuntime {
    pub fn new(profile: &Path, default_profile: bool) -> Self {
        Self {
            profile: profile.to_owned(),
            default_profile,
            theme: None,
            theme_name: String::new(),
            last_theme_check: None,
        }
    }

    fn start_worker(&self) -> RuntimeResult<()> {
        let started = runtime::is_running(&self.profile).map_err(message)?
            || self.default_profile
                && service::start_if_installed(&self.profile).map_err(message)?;
        if !started {
            runtime::start(&self.profile).map_err(message)?;
        }
        Ok(())
    }
}

fn message(error: impl std::fmt::Display) -> String {
    error.to_string()
}

impl Runtime for LiveRuntime {
    fn status(&mut self) -> RuntimeResult<Status> {
        let now = Clock::system().map_err(message)?;
        let value = session::status(&self.profile, &now).map_err(message)?;
        let state = match value["status"].as_str() {
            Some("running") => RunState::Running,
            Some("paused") => RunState::Paused,
            Some("waiting") => RunState::Waiting,
            _ => RunState::Idle,
        };
        let phase = match value["phase"].as_str() {
            Some("focus") => Some(Phase::Focus),
            Some("short_break") => Some(Phase::ShortBreak),
            Some("long_break") => Some(Phase::LongBreak),
            _ => None,
        };
        let running = runtime::is_running(&self.profile).map_err(message)?;
        Ok(Status {
            timer: TimerView {
                state,
                phase,
                remaining: Duration::from_secs(value["remaining_seconds"].as_u64().unwrap_or(0)),
                duration: Duration::from_secs(value["duration_seconds"].as_u64().unwrap_or(0)),
                task_id: value["task_id"].as_i64(),
                task_name: value["task_name"].as_str().map(str::to_owned),
                task_estimate: value["task_estimate"]
                    .as_u64()
                    .and_then(|n| n.try_into().ok()),
                task_completed_focus: value["task_completed_focus"]
                    .as_u64()
                    .and_then(|n| n.try_into().ok()),
            },
            worker: WorkerView {
                running,
                detail: if running {
                    "Worker running"
                } else {
                    "Worker stopped"
                }
                .into(),
            },
        })
    }

    fn act(&mut self, action: Action) -> RuntimeResult<()> {
        let now = Clock::system().map_err(message)?;
        let (command, task, start_worker) = match action {
            Action::Start { task_id } => ("start", Some(task_id), true),
            Action::Next => ("start", None, true),
            Action::Pause => ("pause", None, false),
            Action::Resume => ("resume", None, true),
            Action::Cancel => ("cancel", None, false),
            Action::Skip => ("skip", None, false),
            Action::Finish => ("finish", None, false),
            Action::Assign { task_id } => {
                session::assign_task(&self.profile, task_id, &now).map_err(message)?;
                return Ok(());
            }
            Action::Switch { task_id } => {
                session::switch(&self.profile, task_id, &now).map_err(message)?;
                return Ok(());
            }
        };
        session::command(&self.profile, command, task, &now).map_err(message)?;
        if start_worker {
            self.start_worker()
                .map_err(|error| format!("Timer state was saved. {error}"))?;
        }
        Ok(())
    }

    fn stats(&mut self, period: Period) -> RuntimeResult<Stats> {
        let date = chrono::Local::now().date_naive();
        let data = session::metrics(
            &self.profile,
            period.label(),
            date,
            &HistoryFilter::default(),
        )
        .map_err(message)?;
        let count =
            |value: &serde_json::Value| value.as_u64().unwrap_or(0).min(u32::MAX.into()) as u32;
        let groups = |value: &serde_json::Value| {
            value
                .as_array()
                .into_iter()
                .flatten()
                .map(|row| FocusGroup {
                    name: row["name"].as_str().map(str::to_owned),
                    completed_focus: count(&row["completed_focus"]),
                    focus_time: Duration::from_secs(row["focus_seconds"].as_u64().unwrap_or(0)),
                })
                .collect()
        };
        Ok(Stats {
            completed_focus: count(&data["completed_focus"]),
            completed_breaks: count(&data["completed_breaks"]),
            canceled: count(&data["outcomes"]["canceled"]),
            skipped: count(&data["outcomes"]["skipped"]),
            finished_early: count(&data["outcomes"]["finished_early"]),
            focus_time: Duration::from_secs(data["focus_seconds"].as_u64().unwrap_or(0)),
            by_project: groups(&data["by_project"]),
            by_tag: groups(&data["by_tag"]),
            estimates: session::estimate_metrics(&self.profile, period.label(), date, None, None)
                .map_err(message)?,
        })
    }

    fn preferences(&mut self) -> RuntimeResult<Vec<Pref>> {
        let data = session::preferences(&self.profile).map_err(message)?;
        let mut values = Vec::new();
        for (key, label, limit) in [
            ("focus_minutes", "Focus minutes", 1440),
            ("short_break_minutes", "Short break minutes", 1440),
            ("long_break_minutes", "Long break minutes", 1440),
            ("long_break_every", "Long break cadence", 1000),
        ] {
            let value = data
                .get(key)
                .and_then(|value| value.parse().ok())
                .unwrap_or(1);
            values.push(pref(
                key,
                label,
                PrefValue::Number {
                    value,
                    min: 1,
                    max: limit,
                },
            ));
        }
        for (key, label) in [
            ("auto_advance", "Start next interval automatically"),
            ("notification", "Desktop notifications"),
            ("sound", "Play completion sound"),
            ("bar", "Show desktop timer"),
            ("autostart", "Start on login"),
        ] {
            if key != "autostart" || self.default_profile {
                values.push(pref(
                    key,
                    label,
                    PrefValue::Bool(data.get(key).is_some_and(|value| value == "true")),
                ));
            }
        }
        for (key, label, choices) in [
            (
                "interruption",
                "Interruption policy",
                &["continue", "pause"][..],
            ),
            ("theme", "Theme", &["auto", "builtin", "light", "dark"][..]),
        ] {
            let mut options: Vec<String> = choices.iter().map(|item| (*item).to_owned()).collect();
            let mut selected = 0;
            if let Some(current) = data.get(key) {
                selected = options
                    .iter()
                    .position(|choice| choice == current)
                    .unwrap_or_else(|| {
                        options.push(current.clone());
                        options.len() - 1
                    });
            }
            values.push(pref(key, label, PrefValue::Choice { options, selected }));
        }
        Ok(values)
    }

    fn set_preferences(&mut self, original: &[Pref], edited: &[Pref]) -> RuntimeResult<()> {
        let original = preference_strings(original)?;
        let mut changes = preference_strings(edited)?;
        changes.retain(|key, value| original.get(key) != Some(value));
        if changes.is_empty() {
            return Ok(());
        }
        for (key, value) in &changes {
            session::validate_preference(key, value).map_err(message)?;
        }
        if let Some(autostart) = changes.remove("autostart") {
            let previous = session::preferences(&self.profile).map_err(message)?;
            if previous.get("autostart") != original.get("autostart") {
                return Err(
                    "Start-on-login preference changed elsewhere. Reload preferences.".into(),
                );
            }
            service::configure_autostart(&self.profile, autostart == "true").map_err(message)?;
            if let Err(error) = session::update_preferences(&self.profile, &original, &changes) {
                service::configure_autostart(&self.profile, original["autostart"] == "true")
                    .map_err(|rollback| {
                        format!("{error}. Start-on-login could not be restored: {rollback}")
                    })?;
                return Err(error.to_string());
            }
            return Ok(());
        }
        session::update_preferences(&self.profile, &original, &changes).map_err(message)
    }

    fn export(&mut self, destination: &Path) -> RuntimeResult<String> {
        backup::export(&self.profile, destination, false).map_err(message)?;
        Ok(format!("Exported {}", destination.display()))
    }

    fn import(&mut self, source: &Path) -> RuntimeResult<String> {
        let recovery = backup::import(&self.profile, source).map_err(message)?;
        Ok(format!(
            "Imported profile. Recovery backup at {}",
            recovery.display()
        ))
    }

    fn palette(&mut self) -> Option<Palette> {
        let now = Instant::now();
        if self
            .last_theme_check
            .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(1))
        {
            self.last_theme_check = Some(now);
            if let Ok(prefs) = session::preferences(&self.profile)
                && let Some(name) = prefs.get("theme")
                && self.theme_name != *name
            {
                let source = match name.as_str() {
                    "auto" => ThemeSource::Auto,
                    "builtin" | "dark" => ThemeSource::Builtin,
                    "light" => ThemeSource::Palette(light_theme()),
                    file => ThemeSource::File(PathBuf::from(file)),
                };
                if let Some(env) = DesktopEnv::from_process() {
                    self.theme = Some(ThemeLoader::new(source, env));
                    self.theme_name.clone_from(name);
                }
            }
        }
        let loader = self.theme.as_mut()?;
        loader.refresh(now);
        let theme = loader.theme();
        let color = |Rgb(r, g, b)| Color::Rgb(r, g, b);
        Some(Palette {
            background: color(theme.background),
            accent: color(theme.accent),
            text: color(theme.foreground),
            muted: color(theme.muted),
            error: color(theme.red),
            warning: color(theme.yellow),
            alert: color(theme.red),
            success: color(theme.green),
            info: color(theme.blue),
        })
    }
}

fn pref(key: &str, label: &str, value: PrefValue) -> Pref {
    Pref {
        key: key.into(),
        label: label.into(),
        value,
        help: help(key).into(),
    }
}

fn help(key: &str) -> &'static str {
    match key {
        "focus_minutes" => "Length of a focus interval.",
        "short_break_minutes" => "Length of a short break.",
        "long_break_minutes" => "Length of a long break.",
        "long_break_every" => "Take a long break after this many focus intervals.",
        "auto_advance" => {
            "Off (default): wait for a manual start after each focus or break. On: the next interval starts by itself; an automatic focus has no task."
        }
        "notification" => "Show a desktop notification when an interval ends.",
        "sound" => "Play a sound when an interval ends.",
        "bar" => "Show the running timer in the desktop bar.",
        "autostart" => "Start the background worker when you log in.",
        "interruption" => "Whether a running interval continues or pauses when interrupted.",
        "theme" => "Colors: auto follows the desktop; p loads a palette file.",
        _ => "",
    }
}

fn preference_strings(values: &[Pref]) -> RuntimeResult<BTreeMap<String, String>> {
    values
        .iter()
        .map(|pref| {
            let value = match &pref.value {
                PrefValue::Bool(value) => value.to_string(),
                PrefValue::Number { value, .. } => value.to_string(),
                PrefValue::Choice { options, selected } => options
                    .get(*selected)
                    .cloned()
                    .ok_or_else(|| format!("Select an available value for {}.", pref.label))?,
            };
            Ok((pref.key.clone(), value))
        })
        .collect()
}

fn light_theme() -> crate::desktop::theme::Theme {
    use crate::desktop::theme::{Mode, Theme};
    Theme {
        mode: Mode::Light,
        background: Rgb(245, 245, 245),
        foreground: Rgb(34, 42, 62),
        accent: Rgb(30, 84, 152),
        muted: Rgb(79, 88, 111),
        red: Rgb(163, 46, 52),
        ..Theme::BUILTIN
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{self, TaskInput};

    fn task(path: &Path, title: &str) -> i64 {
        let input = TaskInput {
            title: title.into(),
            ..Default::default()
        };
        catalog::add_task(path, input).unwrap().id
    }

    /// The system clock moved back, so a focus started then has time elapsed.
    fn minutes_ago(minutes: i64) -> Clock {
        let mut clock = Clock::system().unwrap();
        let back = minutes * 60_000;
        clock.wall_ms -= back;
        clock.boot_ms -= back;
        clock.monotonic_ms -= back;
        clock
    }

    #[test]
    fn switch_moves_the_rest_and_keeps_the_time_so_far_as_finished_early() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (task(dir.path(), "First"), task(dir.path(), "Second"));
        session::command(dir.path(), "start", Some(first), &minutes_ago(10)).unwrap();
        let mut runtime = LiveRuntime::new(dir.path(), false);

        runtime.act(Action::Switch { task_id: second }).unwrap();
        let timer = runtime.status().unwrap().timer;
        assert_eq!(
            (timer.state, timer.task_id),
            (RunState::Running, Some(second))
        );
        assert!(
            timer.elapsed() < Duration::from_secs(60),
            "same clock continues"
        );
        assert_eq!(
            catalog::show_task(dir.path(), first).unwrap().focus_seconds,
            600
        );

        let stats = runtime.stats(Period::Day).unwrap();
        assert_eq!(stats.finished_early, 1);
        assert_eq!(stats.completed_focus, 0);
        assert_eq!(stats.focus_time, Duration::from_secs(600));
    }

    #[test]
    fn finish_keeps_the_elapsed_time_and_proposes_a_break() {
        let dir = tempfile::tempdir().unwrap();
        let id = task(dir.path(), "Only");
        session::command(dir.path(), "start", Some(id), &minutes_ago(7)).unwrap();
        let mut runtime = LiveRuntime::new(dir.path(), false);

        runtime.act(Action::Finish).unwrap();
        let timer = runtime.status().unwrap().timer;
        assert_eq!(
            (timer.state, timer.phase),
            (RunState::Waiting, Some(Phase::ShortBreak))
        );
        assert_eq!(
            catalog::show_task(dir.path(), id).unwrap().focus_seconds,
            420
        );
        let stats = runtime.stats(Period::Day).unwrap();
        assert_eq!((stats.finished_early, stats.completed_focus), (1, 0));
        assert_eq!(stats.focus_time, Duration::from_secs(420));
    }
}
