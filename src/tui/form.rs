//! Modal record forms and single-line editing.
use crate::catalog::{Kind, Named, Task};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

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

    pub fn label(&self) -> &'static str {
        match self {
            Self::Text { label, .. } | Self::Choice { label, .. } | Self::Multi { label, .. } => {
                label
            }
        }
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
        }
    }

    pub fn task(existing: Option<&Task>, projects: &[Named], tags: &[Named]) -> Self {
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
            Field::text(
                "Due (YYYY-MM-DD)",
                existing
                    .and_then(|t| t.due_date.as_deref())
                    .unwrap_or_default(),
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

    pub fn handle_key(&mut self, key: KeyEvent) -> FormEvent {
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
