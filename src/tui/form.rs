//! Modal record forms and single-line editing.
use crate::catalog::{self, Kind, Named, Task};
use chrono::NaiveDate;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Positions of the task form fields. `STATUS` exists only when editing.
pub mod task_field {
    pub const TITLE: usize = 0;
    pub const DESCRIPTION: usize = 1;
    pub const PROJECT: usize = 2;
    pub const TAGS: usize = 3;
    pub const DUE: usize = 4;
    pub const ESTIMATE: usize = 5;
    pub const PRIORITY: usize = 6;
    pub const STATUS: usize = 7;
}
use task_field as tf;

/// Due date presets as (label, `catalog::resolve_due` spec), then "Custom".
const DUE_PRESETS: [(&str, &str); 5] = [
    ("Today", "today"),
    ("Tomorrow", "tomorrow"),
    ("+1 week", "+1w"),
    ("+1 month", "+1m"),
    ("No date", "none"),
];
const DUE_CUSTOM: usize = DUE_PRESETS.len();
const DUE_CUSTOM_MAX: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Field {
    Text {
        label: &'static str,
        value: String,
        /// Cursor position in characters.
        cursor: usize,
    },
    Choice {
        label: &'static str,
        options: Vec<String>,
        selected: usize,
    },
    Multi {
        label: &'static str,
        options: Vec<String>,
        checked: Vec<bool>,
        cursor: usize,
    },
    /// A due date chooser. `today` is captured once when the form opens so
    /// every preset resolves against the same local date.
    Due {
        label: &'static str,
        today: NaiveDate,
        selected: usize,
        custom: String,
    },
}

fn byte_index(value: &str, cursor: usize) -> usize {
    value
        .char_indices()
        .nth(cursor)
        .map_or(value.len(), |(index, _)| index)
}

impl Field {
    pub fn text(label: &'static str, value: &str) -> Self {
        Self::Text {
            label,
            value: value.into(),
            cursor: value.chars().count(),
        }
    }

    pub fn choice(label: &'static str, options: Vec<String>, selected: usize) -> Self {
        Self::Choice {
            label,
            options,
            selected,
        }
    }

    pub fn multi(label: &'static str, options: Vec<String>, checked: Vec<bool>) -> Self {
        Self::Multi {
            label,
            options,
            checked,
            cursor: 0,
        }
    }

    /// New tasks default to Today; an edited task keeps its current value,
    /// including no date.
    fn due(today: NaiveDate, existing: Option<&Task>) -> Self {
        let (selected, custom) = match existing {
            None => (0, String::new()),
            Some(task) => match &task.due_date {
                None => (DUE_CUSTOM - 1, String::new()),
                Some(date) => (DUE_CUSTOM, date.clone()),
            },
        };
        Self::Due {
            label: "Due date",
            today,
            selected,
            custom,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Text { label, .. }
            | Self::Choice { label, .. }
            | Self::Multi { label, .. }
            | Self::Due { label, .. } => label,
        }
    }

    /// The due chooser's selection name and its exact date (or typed text).
    pub fn due_parts(&self) -> Option<(&'static str, String)> {
        let Self::Due {
            today,
            selected,
            custom,
            ..
        } = self
        else {
            return None;
        };
        Some(match DUE_PRESETS.get(*selected) {
            Some((name, spec)) => (
                *name,
                catalog::resolve_due(spec, *today)
                    .ok()
                    .flatten()
                    .unwrap_or_default(),
            ),
            None => ("Custom", custom.clone()),
        })
    }

    /// Resolve the due chooser to the stored date, `None` meaning no date.
    fn due_value(&self) -> Result<Option<String>, String> {
        let Self::Due {
            today,
            selected,
            custom,
            ..
        } = self
        else {
            return Ok(None);
        };
        let spec = match DUE_PRESETS.get(*selected) {
            Some((_, spec)) => spec,
            None if custom.is_empty() => return Err("enter a due date as YYYY-MM-DD".into()),
            None => custom.as_str(),
        };
        catalog::resolve_due(spec, *today).map_err(|error| error.to_string())
    }

    fn handle_key(&mut self, key: KeyEvent) {
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match self {
            Self::Text { value, cursor, .. } => match key.code {
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    value.clear();
                    *cursor = 0;
                }
                KeyCode::Char(c) if plain && !c.is_control() => {
                    value.insert(byte_index(value, *cursor), c);
                    *cursor += 1;
                }
                KeyCode::Backspace if *cursor > 0 => {
                    *cursor -= 1;
                    value.remove(byte_index(value, *cursor));
                }
                KeyCode::Delete if *cursor < value.chars().count() => {
                    value.remove(byte_index(value, *cursor));
                }
                KeyCode::Left => *cursor = cursor.saturating_sub(1),
                KeyCode::Right => *cursor = (*cursor + 1).min(value.chars().count()),
                KeyCode::Home => *cursor = 0,
                KeyCode::End => *cursor = value.chars().count(),
                _ => {}
            },
            Self::Choice {
                options, selected, ..
            } => match key.code {
                KeyCode::Left | KeyCode::Char('h') => {
                    *selected = (*selected + options.len() - 1) % options.len();
                }
                KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
                    *selected = (*selected + 1) % options.len();
                }
                _ => {}
            },
            Self::Due {
                selected, custom, ..
            } => {
                let count = DUE_CUSTOM + 1;
                let editing = *selected == DUE_CUSTOM;
                match key.code {
                    KeyCode::Left => *selected = (*selected + count - 1) % count,
                    KeyCode::Right => *selected = (*selected + 1) % count,
                    KeyCode::Char('h') if plain && !editing => {
                        *selected = (*selected + count - 1) % count;
                    }
                    KeyCode::Char('l' | ' ') if plain && !editing => {
                        *selected = (*selected + 1) % count;
                    }
                    KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        custom.clear();
                        *selected = DUE_CUSTOM;
                    }
                    // Typing a date jumps to the custom entry.
                    KeyCode::Char(c) if plain && (c.is_ascii_digit() || c == '-') => {
                        if !editing {
                            *selected = DUE_CUSTOM;
                            custom.clear();
                        }
                        if custom.len() < DUE_CUSTOM_MAX {
                            custom.push(c);
                        }
                    }
                    KeyCode::Backspace if editing => {
                        custom.pop();
                    }
                    _ => {}
                }
            }
            Self::Multi {
                checked, cursor, ..
            } => match key.code {
                KeyCode::Left | KeyCode::Char('h') => *cursor = cursor.saturating_sub(1),
                KeyCode::Right | KeyCode::Char('l') => {
                    *cursor = (*cursor + 1).min(checked.len().saturating_sub(1));
                }
                KeyCode::Char(' ') if !checked.is_empty() => checked[*cursor] = !checked[*cursor],
                _ => {}
            },
        }
    }
}

/// What a form edits and what it needs to compare against on save.
#[derive(Debug, Clone)]
pub enum Purpose {
    AddTask,
    EditTask(Task),
    AddNamed(Kind),
    EditNamed(Kind, Named),
    Filter,
    Export,
    Import,
    ThemeFile,
}

pub enum FormEvent {
    None,
    Submit,
    Close,
}

/// The inline prompt for naming a project or tag that does not exist yet.
#[derive(Debug, Clone)]
pub struct NamePrompt {
    pub kind: Kind,
    pub input: Field,
}

#[derive(Debug, Clone)]
pub struct Form {
    pub purpose: Purpose,
    pub title: String,
    pub fields: Vec<Field>,
    initial: Vec<Field>,
    pub focus: usize,
    pub error: Option<String>,
    /// Project IDs behind the project choice, with `None` first.
    pub project_ids: Vec<Option<i64>>,
    /// Tag IDs behind the tag checklist.
    pub tag_ids: Vec<i64>,
    /// A project to create on save. Its option follows the existing projects.
    new_project: Option<String>,
    /// Tags to create on save. Their options follow the existing tags.
    new_tags: Vec<String>,
    pub name_prompt: Option<NamePrompt>,
}

pub const PRIORITIES: [&str; 3] = ["low", "normal", "high"];
pub const STATUSES: [&str; 2] = ["pending", "completed"];

impl Form {
    fn new(purpose: Purpose, title: impl Into<String>, fields: Vec<Field>) -> Self {
        Self {
            purpose,
            title: title.into(),
            initial: fields.clone(),
            fields,
            focus: 0,
            error: None,
            project_ids: vec![],
            tag_ids: vec![],
            new_project: None,
            new_tags: vec![],
            name_prompt: None,
        }
    }

    /// `today` is the local date, read once by the caller when the form opens.
    pub fn task(
        existing: Option<&Task>,
        projects: &[Named],
        tags: &[Named],
        today: NaiveDate,
    ) -> Self {
        let project_ids: Vec<Option<i64>> = std::iter::once(None)
            .chain(projects.iter().map(|p| Some(p.id)))
            .collect();
        let project_labels = std::iter::once("(none)".to_string())
            .chain(projects.iter().map(|p| p.name.clone()))
            .collect();
        let project = existing
            .and_then(|t| project_ids.iter().position(|id| *id == t.project_id))
            .unwrap_or(0);
        let checked = tags
            .iter()
            .map(|tag| existing.is_some_and(|t| t.tags.iter().any(|x| x.id == tag.id)))
            .collect();
        let priority = existing
            .and_then(|t| PRIORITIES.iter().position(|p| *p == t.priority))
            .unwrap_or(1);
        let mut fields = vec![
            Field::text("Title", existing.map_or("", |t| &t.title)),
            Field::text("Description", existing.map_or("", |t| &t.description)),
            Field::choice("Project", project_labels, project),
            Field::multi(
                "Tags",
                tags.iter().map(|t| t.name.clone()).collect(),
                checked,
            ),
            Field::due(today, existing),
            Field::text(
                "Estimated pomodoros",
                &existing
                    .and_then(|t| t.estimate)
                    .map_or(String::new(), |n| n.to_string()),
            ),
            Field::choice(
                "Priority",
                PRIORITIES.iter().map(|s| s.to_string()).collect(),
                priority,
            ),
        ];
        let (purpose, title) = match existing {
            Some(task) => {
                let status = STATUSES.iter().position(|s| *s == task.status).unwrap_or(0);
                fields.push(Field::choice(
                    "Status",
                    STATUSES.iter().map(|s| s.to_string()).collect(),
                    status,
                ));
                (
                    Purpose::EditTask(task.clone()),
                    format!("Edit task #{}", task.id),
                )
            }
            None => (Purpose::AddTask, "Add task".to_string()),
        };
        let mut form = Self::new(purpose, title, fields);
        form.project_ids = project_ids;
        form.tag_ids = tags.iter().map(|t| t.id).collect();
        form
    }

    pub fn named(kind: Kind, existing: Option<&Named>) -> Self {
        let label = match kind {
            Kind::Project => "project",
            Kind::Tag => "tag",
        };
        match existing {
            Some(named) => Self::new(
                Purpose::EditNamed(kind, named.clone()),
                format!("Rename {label} #{}", named.id),
                vec![Field::text("Name", &named.name)],
            ),
            None => Self::new(
                Purpose::AddNamed(kind),
                format!("Add {label}"),
                vec![Field::text("Name", "")],
            ),
        }
    }

    /// A one-field prompt for the filter text or a file path.
    pub fn prompt(purpose: Purpose, title: &str, label: &'static str, value: &str) -> Self {
        Self::new(purpose, title, vec![Field::text(label, value)])
    }

    pub fn dirty(&self) -> bool {
        self.fields != self.initial
    }

    pub fn text_value(&self, index: usize) -> &str {
        match &self.fields[index] {
            Field::Text { value, .. } => value,
            _ => "",
        }
    }

    pub fn selected(&self, index: usize) -> usize {
        match &self.fields[index] {
            Field::Choice { selected, .. } => *selected,
            _ => 0,
        }
    }

    pub fn checked_indices(&self, index: usize) -> Vec<usize> {
        match &self.fields[index] {
            Field::Multi { checked, .. } => checked
                .iter()
                .enumerate()
                .filter_map(|(i, on)| on.then_some(i))
                .collect(),
            _ => vec![],
        }
    }

    /// The project or tag kind that `n` adds at this row, for task forms.
    pub fn name_kind_at(&self, index: usize) -> Option<Kind> {
        if !matches!(self.purpose, Purpose::AddTask | Purpose::EditTask(_)) {
            return None;
        }
        match index {
            tf::PROJECT => Some(Kind::Project),
            tf::TAGS => Some(Kind::Tag),
            _ => None,
        }
    }

    /// The chosen project: an existing ID, or the name to create on save.
    pub fn project(&self) -> (Option<i64>, Option<String>) {
        let selected = self.selected(tf::PROJECT);
        match self.project_ids.get(selected) {
            Some(id) => (*id, None),
            None => (None, self.new_project.clone()),
        }
    }

    /// The checked tags: existing IDs, and names to create on save.
    pub fn tags(&self) -> (Vec<i64>, Vec<String>) {
        let known = self.tag_ids.len();
        let checked = self.checked_indices(tf::TAGS);
        let ids = checked
            .iter()
            .filter(|i| **i < known)
            .map(|i| self.tag_ids[*i])
            .collect();
        let names = checked
            .iter()
            .filter(|i| **i >= known)
            .map(|i| self.new_tags[*i - known].clone())
            .collect();
        (ids, names)
    }

    /// The due date to save, resolved against the date captured on open.
    pub fn due(&self) -> Result<Option<String>, String> {
        self.fields[tf::DUE].due_value()
    }

    /// The estimated pomodoros to save; blank clears it.
    pub fn estimate(&self) -> Result<Option<u32>, String> {
        let text = self.text_value(tf::ESTIMATE).trim();
        if text.is_empty() {
            return Ok(None);
        }
        match text.parse::<u32>() {
            Ok(n) if (1..=9999).contains(&n) => Ok(Some(n)),
            _ => Err("estimated pomodoros must be a whole number from 1 to 9999".into()),
        }
    }

    /// Select or check `name`, reusing an identical existing name
    /// (case-sensitive) or a pending new one before adding another.
    fn add_name(&mut self, kind: Kind, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("enter a name".into());
        }
        match kind {
            Kind::Project => {
                let known = self.project_ids.len();
                let Field::Choice {
                    options, selected, ..
                } = &mut self.fields[tf::PROJECT]
                else {
                    return Ok(());
                };
                let existing = options[1..known].iter().position(|o| o == name);
                if let Some(index) = existing {
                    *selected = index + 1;
                } else {
                    // Only one project can be created per task; a second name
                    // replaces the pending one.
                    options.truncate(known);
                    options.push(format!("{name} (new)"));
                    *selected = known;
                    self.new_project = Some(name.into());
                }
            }
            Kind::Tag => {
                let known = self.tag_ids.len();
                let Field::Multi {
                    options,
                    checked,
                    cursor,
                    ..
                } = &mut self.fields[tf::TAGS]
                else {
                    return Ok(());
                };
                let index = match options.iter().enumerate().position(|(i, o)| {
                    if i < known {
                        o == name
                    } else {
                        self.new_tags[i - known] == name
                    }
                }) {
                    Some(index) => index,
                    None => {
                        options.push(format!("{name} (new)"));
                        checked.push(false);
                        self.new_tags.push(name.into());
                        options.len() - 1
                    }
                };
                checked[index] = true;
                *cursor = index;
            }
        }
        Ok(())
    }

    fn name_prompt_key(&mut self, key: KeyEvent) {
        let Some(mut prompt) = self.name_prompt.take() else {
            return;
        };
        self.error = None;
        match key.code {
            KeyCode::Esc => return,
            KeyCode::Enter => {
                let Field::Text { value, .. } = &prompt.input else {
                    return;
                };
                match self.add_name(prompt.kind, &value.clone()) {
                    Ok(()) => return,
                    Err(message) => self.error = Some(message),
                }
            }
            _ => prompt.input.handle_key(key),
        }
        self.name_prompt = Some(prompt);
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> FormEvent {
        if self.name_prompt.is_some() {
            self.name_prompt_key(key);
            return FormEvent::None;
        }
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if let (KeyCode::Char('n'), true, Some(kind)) =
            (key.code, plain, self.name_kind_at(self.focus))
        {
            let label = match kind {
                Kind::Project => "New project",
                Kind::Tag => "New tag",
            };
            self.error = None;
            self.name_prompt = Some(NamePrompt {
                kind,
                input: Field::text(label, ""),
            });
            return FormEvent::None;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let last = self.fields.len() - 1;
        match key.code {
            KeyCode::Esc => return FormEvent::Close,
            KeyCode::Char('s') if ctrl => return FormEvent::Submit,
            KeyCode::Enter if self.focus == last => return FormEvent::Submit,
            KeyCode::Enter | KeyCode::Tab | KeyCode::Down => {
                self.focus = (self.focus + 1) % self.fields.len();
            }
            KeyCode::BackTab | KeyCode::Up => {
                self.focus = (self.focus + last) % self.fields.len();
            }
            _ => self.fields[self.focus].handle_key(key),
        }
        FormEvent::None
    }
}
