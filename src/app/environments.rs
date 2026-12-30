//! The F3 dialog: environments, and which of their variables teammates can see.
use super::*;
use crate::{
    store::Private,
    variables::{Environment, Shared, Variables, check_name},
};
use anyhow::bail;
use serde_json::value::RawValue;
use std::collections::BTreeMap;

const EVERY: &str = "All environments";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Part {
    List,
    Team,
    Private,
    Apply,
    Cancel,
}
const PARTS: [Part; 5] = [
    Part::List,
    Part::Team,
    Part::Private,
    Part::Apply,
    Part::Cancel,
];
#[derive(Clone, Copy, Debug, PartialEq)]
enum Button {
    Add,
    Rename,
    Delete,
    Protect,
}
/// What the dialog wants after handling an event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Outcome {
    Open,
    Apply,
    Cancel,
}
/// Variables shared by all environments come first; the rest are environments.
struct Draft {
    original: Option<String>,
    name: String,
    protected: bool,
    team: TextArea<'static>,
    private: TextArea<'static>,
}
struct Naming {
    adding: bool,
    field: TextArea<'static>,
}
pub(super) struct EnvironmentEditor {
    drafts: Vec<Draft>,
    pub(super) selected: usize,
    pub(super) focus: Part,
    naming: Option<Naming>,
    originals: Vec<String>,
    active: Option<String>,
    message: String,
    failed: bool,
    list_state: ListState,
    dragging: bool,
    list_rect: Rect,
    team_rect: Rect,
    private_rect: Rect,
    naming_rect: Rect,
    buttons: Vec<(Button, Rect)>,
    pub(super) actions: Vec<(Part, Rect)>,
}
/// The result of a valid edit, ready to store.
pub(super) struct Edited {
    pub(super) shared: Shared,
    pub(super) environments: Vec<Environment>,
    pub(super) private_shared: Variables,
    pub(super) private: BTreeMap<String, Variables>,
    /// Names these environments had before. Their old private values are dropped.
    pub(super) replaced: Vec<String>,
    pub(super) active: Option<String>,
}
fn team_text(values: &Variables) -> TextArea<'static> {
    text(&serde_json::to_string_pretty(values).unwrap_or_default())
}
/// Names without a value on this machine are shown as `null`.
fn private_text(names: &[String], values: Option<&Variables>) -> TextArea<'static> {
    let mut all: BTreeMap<&str, Option<&str>> = names.iter().map(|n| (n.as_str(), None)).collect();
    for (name, value) in values.into_iter().flatten() {
        all.insert(name, Some(value));
    }
    text(&serde_json::to_string_pretty(&all).unwrap_or_default())
}
/// Reads a JSON object of variables. Numbers and booleans keep their exact text.
fn parse(source: &str) -> Result<BTreeMap<String, Option<String>>> {
    if source.trim().is_empty() {
        return Ok(BTreeMap::new());
    }
    let raw: BTreeMap<String, Box<RawValue>> = serde_json::from_str(source)?;
    raw.into_iter()
        .map(|(name, value)| {
            check_name(&name)?;
            let value = match value.get() {
                "null" => None,
                text if text.starts_with('"') => Some(serde_json::from_str(text)?),
                text if text.starts_with(['{', '[']) => {
                    bail!("{name}: use text, a number, true or false")
                }
                text => Some(text.to_string()),
            };
            Ok((name, value))
        })
        .collect()
}
impl EnvironmentEditor {
    pub(super) fn new(workspace: &Workspace, private: &Private) -> Self {
        let active = workspace.active(private).map(|e| e.name.clone());
        let mut drafts = vec![Draft {
            original: None,
            name: EVERY.into(),
            protected: false,
            team: team_text(&workspace.shared.variables),
            private: private_text(&workspace.shared.private, Some(&private.shared)),
        }];
        drafts.extend(workspace.environments.iter().map(|environment| Draft {
            original: Some(environment.name.clone()),
            name: environment.name.clone(),
            protected: environment.protected,
            team: team_text(&environment.variables),
            private: private_text(
                &environment.private,
                private.environments.get(&environment.name),
            ),
        }));
        Self {
            selected: drafts
                .iter()
                .skip(1)
                .position(|d| active.as_ref() == Some(&d.name))
                .map_or(0, |i| i + 1),
            drafts,
            originals: workspace
                .environments
                .iter()
                .map(|e| e.name.clone())
                .collect(),
            focus: Part::List,
            naming: None,
            active,
            message: String::new(),
            failed: false,
            list_state: ListState::default(),
            dragging: false,
            list_rect: Rect::default(),
            team_rect: Rect::default(),
            private_rect: Rect::default(),
            naming_rect: Rect::default(),
            buttons: vec![],
            actions: vec![],
        }
    }
    pub(super) fn editor(&mut self) -> Option<&mut TextArea<'static>> {
        if let Some(naming) = &mut self.naming {
            return Some(&mut naming.field);
        }
        let draft = &mut self.drafts[self.selected];
        match self.focus {
            Part::Team => Some(&mut draft.team),
            Part::Private => Some(&mut draft.private),
            _ => None,
        }
    }
    pub(super) fn paste(&mut self, content: &str) {
        let single = self.naming.is_some();
        if let Some(editor) = self.editor() {
            editor.insert_str(if single {
                content.replace(['\r', '\n'], "")
            } else {
                content.replace("\r\n", "\n")
            });
        }
    }
    pub(super) fn fail(&mut self, message: String) {
        self.message = message;
        self.failed = true;
    }
    fn say(&mut self, message: impl Into<String>) {
        self.message = message.into();
        self.failed = false;
    }
    /// Validates every box. On a mistake, shows the box that contains it.
    pub(super) fn finish(&mut self) -> Result<Edited> {
        if self.naming.is_some() {
            self.accept_name()?;
        }
        let mut edited = Edited {
            shared: Shared::default(),
            environments: vec![],
            private_shared: Variables::new(),
            private: BTreeMap::new(),
            replaced: self.originals.clone(),
            active: None,
        };
        for index in 0..self.drafts.len() {
            let read = |field: &TextArea<'_>| parse(&value(field));
            let draft = &self.drafts[index];
            let (team, private) = (read(&draft.team), read(&draft.private));
            let (part, label, error) = match (team, private) {
                (Ok(team), Ok(private)) => {
                    if let Some(name) = team.iter().find(|(_, v)| v.is_none()).map(|(n, _)| n) {
                        let error = anyhow::anyhow!("{name}: null only works in Private");
                        (Part::Team, "Team", error)
                    } else {
                        let variables = team
                            .into_iter()
                            .filter_map(|(name, value)| Some((name, value?)))
                            .collect();
                        let names = private.keys().cloned().collect();
                        let values = private
                            .into_iter()
                            .filter_map(|(name, value)| Some((name, value?)))
                            .collect();
                        if index == 0 {
                            edited.shared = Shared {
                                variables,
                                private: names,
                            };
                            edited.private_shared = values;
                        } else {
                            if self.active.is_some() && draft.original == self.active {
                                edited.active = Some(draft.name.clone());
                            }
                            edited.environments.push(Environment {
                                name: draft.name.clone(),
                                protected: draft.protected,
                                variables,
                                private: names,
                            });
                            edited.private.insert(draft.name.clone(), values);
                        }
                        continue;
                    }
                }
                (Err(error), _) => (Part::Team, "Team", error),
                (_, Err(error)) => (Part::Private, "Private", error),
            };
            let name = draft.name.clone();
            self.selected = index;
            self.focus = part;
            bail!("{name} · {label}: {error:#}");
        }
        Ok(edited)
    }
    fn accept_name(&mut self) -> Result<()> {
        let Some(naming) = &self.naming else {
            return Ok(());
        };
        let name = value(&naming.field).trim().to_string();
        let adding = naming.adding;
        if name.is_empty() {
            bail!("Enter an environment name");
        }
        let taken = self
            .drafts
            .iter()
            .enumerate()
            .any(|(i, d)| d.name == name && (adding || i != self.selected));
        if taken {
            bail!("An environment with this name already exists");
        }
        if adding {
            self.drafts.push(Draft {
                original: None,
                name,
                protected: false,
                team: text("{}"),
                private: text("{}"),
            });
            self.selected = self.drafts.len() - 1;
            self.focus = Part::Team;
            self.say("Add only what differs from All environments");
        } else {
            self.drafts[self.selected].name = name;
            self.say("");
        }
        self.naming = None;
        Ok(())
    }
    fn press(&mut self, button: Button) {
        let shared = self.selected == 0;
        match button {
            Button::Add => {
                self.naming = Some(Naming {
                    adding: true,
                    field: text(""),
                });
                self.say("Enter adds the environment · Esc goes back");
            }
            _ if shared => self.say("Choose an environment first; All environments always exists"),
            Button::Rename => {
                let mut field = text(&self.drafts[self.selected].name);
                field.select_all();
                self.naming = Some(Naming {
                    adding: false,
                    field,
                });
                self.say("Enter renames the environment · Esc goes back");
            }
            Button::Delete if self.drafts.len() == 2 => {
                self.say("Keep at least one environment; rename this one instead");
            }
            Button::Delete => {
                let draft = self.drafts.remove(self.selected);
                self.selected = self.selected.min(self.drafts.len() - 1);
                self.focus = Part::List;
                self.say(format!(
                    "{} and its private values are deleted when you apply",
                    draft.name
                ));
            }
            Button::Protect => {
                let draft = &mut self.drafts[self.selected];
                draft.protected = !draft.protected;
                let message = if draft.protected {
                    format!(
                        "{} asks before POST, PUT, PATCH and DELETE requests",
                        draft.name
                    )
                } else {
                    format!("{} sends every request without asking", draft.name)
                };
                self.say(message);
            }
        }
    }
    pub(super) fn key(&mut self, key: KeyEvent, clipboard: &mut TextClipboard) -> Outcome {
        let ctrl = key.modifiers.contains(M::CONTROL);
        match key.code {
            KeyCode::Char('c') if ctrl => {
                if let Some(content) = self.editor().map(|editor| copied(editor))
                    && let Some(status) = clipboard.copy(content)
                {
                    self.say(status);
                }
                return Outcome::Open;
            }
            KeyCode::Char('v') if ctrl => {
                match clipboard.paste() {
                    Ok(content) => self.paste(&content),
                    Err(error) => self.fail(error.to_string()),
                }
                return Outcome::Open;
            }
            _ => {}
        }
        if let Some(naming) = &mut self.naming {
            match key.code {
                KeyCode::Esc => {
                    self.naming = None;
                    self.say("");
                }
                KeyCode::Enter => {
                    if let Err(error) = self.accept_name() {
                        self.fail(error.to_string());
                    }
                }
                KeyCode::Char('s') if ctrl => return Outcome::Apply,
                KeyCode::Tab | KeyCode::BackTab => {}
                _ => {
                    edit(&mut naming.field, key);
                }
            }
            return Outcome::Open;
        }
        match key.code {
            KeyCode::Esc => return Outcome::Cancel,
            KeyCode::Char('s') if ctrl => return Outcome::Apply,
            KeyCode::Char('g') if ctrl => self.press(Button::Add),
            KeyCode::Char('p') if ctrl => self.press(Button::Protect),
            KeyCode::F(7) => self.press(Button::Rename),
            KeyCode::Tab | KeyCode::BackTab => {
                let back = key.code == KeyCode::BackTab || key.modifiers.contains(M::SHIFT);
                let index = PARTS.iter().position(|p| *p == self.focus).unwrap_or(0);
                self.focus = PARTS[(index + if back { PARTS.len() - 1 } else { 1 }) % PARTS.len()];
            }
            _ => match self.focus {
                Part::List => match key.code {
                    KeyCode::Up => self.selected = self.selected.saturating_sub(1),
                    KeyCode::Down => {
                        self.selected = (self.selected + 1).min(self.drafts.len() - 1);
                    }
                    KeyCode::Enter | KeyCode::Right => self.focus = Part::Team,
                    KeyCode::Delete => self.press(Button::Delete),
                    _ => {}
                },
                Part::Apply if key.code == KeyCode::Enter => return Outcome::Apply,
                Part::Cancel if key.code == KeyCode::Enter => return Outcome::Cancel,
                _ => {
                    if let Some(editor) = self.editor() {
                        edit(editor, key);
                    }
                }
            },
        }
        Outcome::Open
    }
    pub(super) fn mouse(
        &mut self,
        event: MouseEvent,
        point: Position,
        wheel: Option<(i32, i32)>,
    ) -> Outcome {
        let hit = |rects: &[(Button, Rect)]| {
            rects
                .iter()
                .find(|(_, rect)| rect.contains(point))
                .map(|(button, _)| *button)
        };
        let boxes = [
            (Part::Team, self.team_rect),
            (Part::Private, self.private_rect),
        ];
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.dragging = false;
                if let Some((part, _)) = self.actions.iter().find(|(_, r)| r.contains(point)) {
                    return if *part == Part::Apply {
                        Outcome::Apply
                    } else {
                        Outcome::Cancel
                    };
                }
                if let Some(button) = hit(&self.buttons) {
                    self.naming = None;
                    self.press(button);
                } else if self.list_rect.inner(Margin::new(1, 1)).contains(point) {
                    let index =
                        self.list_state.offset() + usize::from(point.y - self.list_rect.y - 1);
                    if index < self.drafts.len() {
                        self.naming = None;
                        self.selected = index;
                        self.focus = Part::List;
                    }
                } else if self.naming.is_some() {
                    let rect = self.naming_rect;
                    if rect.contains(point)
                        && let Some(editor) = self.editor()
                    {
                        editor.cancel_selection();
                        click(editor, rect, point);
                    }
                } else if let Some((part, rect)) = boxes.iter().find(|(_, r)| r.contains(point)) {
                    self.focus = *part;
                    if let Some(editor) = self.editor() {
                        editor.cancel_selection();
                        click(editor, *rect, point);
                        editor.start_selection();
                        self.dragging = true;
                    }
                }
            }
            MouseEventKind::Drag(MouseButton::Left) if self.dragging => {
                if let Some((_, rect)) = boxes.iter().find(|(part, _)| *part == self.focus)
                    && let Some(editor) = self.editor()
                {
                    click(editor, *rect, point);
                }
            }
            MouseEventKind::Up(MouseButton::Left) => self.dragging = false,
            _ => {}
        }
        if let Some((rows, cols)) = wheel {
            let draft = &mut self.drafts[self.selected];
            if self.team_rect.contains(point) {
                draft.team.scroll((rows as i16, cols as i16));
            } else if self.private_rect.contains(point) {
                draft.private.scroll((rows as i16, cols as i16));
            } else if self.list_rect.contains(point) {
                self.selected = (self.selected as i32 + rows.signum())
                    .clamp(0, self.drafts.len() as i32 - 1)
                    as usize;
            }
        }
        Outcome::Open
    }
    pub(super) fn draw(&mut self, frame: &mut Frame, area: Rect) {
        let rect = centered(
            area,
            area.width.saturating_sub(4).min(120),
            area.height.saturating_sub(2).min(28),
        );
        frame.render_widget(Clear, rect);
        let [main, message, tools, actions] = Layout::vertical([
            Constraint::Min(6),
            Constraint::Length(2),
            Constraint::Length(3),
            Constraint::Length(3),
        ])
        .areas(rect);
        let [list, right] =
            Layout::horizontal([Constraint::Length(23), Constraint::Min(30)]).areas(main);
        self.list_rect = list;
        let items: Vec<_> = self
            .drafts
            .iter()
            .enumerate()
            .map(|(index, draft)| {
                let mark = match (index, draft.protected) {
                    (0, _) => "",
                    (_, true) => "! ",
                    _ if draft.original.is_some() && draft.original == self.active => "● ",
                    _ => "  ",
                };
                ListItem::new(format!("{mark}{}", draft.name)).style(if draft.protected {
                    Style::default().fg(DANGER)
                } else {
                    Style::default()
                })
            })
            .collect();
        self.list_state.select(Some(self.selected));
        let focused = self.naming.is_none();
        frame.render_stateful_widget(
            List::new(items)
                .block(panel(" Environments ", focused && self.focus == Part::List))
                .highlight_style(selected())
                .highlight_symbol("› "),
            list,
            &mut self.list_state,
        );
        self.naming_rect = Rect::default();
        self.team_rect = Rect::default();
        self.private_rect = Rect::default();
        if let Some(naming) = &mut self.naming {
            let [name, note] =
                Layout::vertical([Constraint::Length(3), Constraint::Min(0)]).areas(right);
            self.naming_rect = name;
            field(
                frame,
                &mut naming.field,
                if naming.adding {
                    " New environment name "
                } else {
                    " Rename environment "
                },
                name,
                true,
                false,
            );
            frame.render_widget(
                Paragraph::new(
                    "An environment only needs the variables that differ from All environments.",
                )
                .wrap(Wrap { trim: false })
                .style(Style::default().fg(MUTED)),
                note.inner(Margin::new(1, 0)),
            );
        } else {
            let halves = [Constraint::Ratio(1, 2); 2];
            let [team, private] = if right.width >= 76 {
                Layout::horizontal(halves).areas(right)
            } else {
                Layout::vertical(halves).areas(right)
            };
            self.team_rect = team;
            self.private_rect = private;
            let draft = &mut self.drafts[self.selected];
            field(
                frame,
                &mut draft.team,
                " Team · saved in the workspace ",
                team,
                self.focus == Part::Team,
                false,
            );
            field(
                frame,
                &mut draft.private,
                " Private · only this machine ",
                private,
                self.focus == Part::Private,
                false,
            );
        }
        let (content, color) = if self.message.is_empty() {
            (
                "JSON objects. Private values win over Team values; null means not set yet.",
                MUTED,
            )
        } else {
            (
                self.message.as_str(),
                if self.failed { DANGER } else { MUTED },
            )
        };
        frame.render_widget(
            Paragraph::new(content)
                .wrap(Wrap { trim: false })
                .style(Style::default().fg(color)),
            message.inner(Margin::new(1, 0)),
        );
        let protected = self.drafts[self.selected].protected;
        let labels = [
            (Button::Add, "+ Env ^G"),
            (Button::Rename, "Rename F7"),
            (Button::Delete, "Delete"),
            (
                Button::Protect,
                if protected {
                    "Unprotect ^P"
                } else {
                    "Protect ^P"
                },
            ),
        ];
        let rects: [Rect; 4] = Layout::horizontal([
            Constraint::Fill(12),
            Constraint::Fill(13),
            Constraint::Fill(12),
            Constraint::Fill(16),
        ])
        .areas(tools);
        self.buttons.clear();
        for ((kind, label), rect) in labels.into_iter().zip(rects) {
            button(frame, label, rect, false);
            self.buttons.push((kind, rect));
        }
        let halves: [Rect; 2] = Layout::horizontal([Constraint::Ratio(1, 2); 2]).areas(actions);
        self.actions.clear();
        for ((part, label), rect) in [(Part::Apply, "Apply & save"), (Part::Cancel, "Cancel")]
            .into_iter()
            .zip(halves)
        {
            button(frame, label, rect, focused && self.focus == part);
            self.actions.push((part, rect));
        }
    }
    #[cfg(test)]
    pub(super) fn hitboxes(&self) -> Vec<Rect> {
        self.buttons
            .iter()
            .map(|(_, rect)| *rect)
            .chain(self.actions.iter().map(|(_, rect)| *rect))
            .collect()
    }
}
impl App {
    pub(super) fn apply_environments(&mut self, editor: &mut EnvironmentEditor) -> Result<()> {
        let edited = editor.finish()?;
        self.workspace.shared = edited.shared;
        self.workspace.environments = edited.environments;
        self.dirty = true;
        self.store.update_private(|private| {
            private.shared = edited.private_shared;
            for name in edited.replaced {
                private.environments.remove(&name);
            }
            private.environments.extend(edited.private);
            private.environments.retain(|_, values| !values.is_empty());
            private.active = edited.active;
        })
    }
    pub(super) fn environment_name(&self) -> (String, bool) {
        self.workspace
            .active(self.store.private())
            .map_or(("none".into(), false), |e| (e.name.clone(), e.protected))
    }
    pub(super) fn use_environment(&mut self, index: usize) {
        let Some(name) = self
            .workspace
            .environments
            .get(index)
            .map(|e| e.name.clone())
        else {
            return;
        };
        self.status = format!("Using {name}");
        if let Err(error) = self
            .store
            .update_private(|private| private.active = Some(name))
        {
            self.status = format!("Environment changed for this session only: {error:#}");
        }
    }
}
