//! Modal dialogs: editing, choosing and confirming.
use super::*;

pub(super) enum DialogKind {
    Environments(Box<EnvironmentEditor>),
    PickEnvironment,
    NewCollection,
    RenameCollection(String),
    Move,
    Delete(Node),
    Leave(bool),
    /// The file changed on disk; holds the pending leave request, if any.
    Conflict(Option<bool>),
    /// Credentials typed into requests, about to be saved in the workspace file.
    Secrets {
        leaving: Option<bool>,
        found: Vec<(usize, Literal)>,
    },
    /// A request that can change data in a protected environment.
    ConfirmSend(String),
    /// The command without private values, shown before copying either form.
    CopyCurl(String),
    /// Asks where to save the response body.
    SaveResponse,
    /// The path belongs to an existing file; the dialog that asked for it is suspended.
    ReplaceFile(String),
    Help,
}
type Choices = &'static [(&'static str, char)];
impl DialogKind {
    pub(super) fn edits_text(&self) -> bool {
        matches!(
            self,
            DialogKind::NewCollection | DialogKind::RenameCollection(_) | DialogKind::SaveResponse
        )
    }
    fn picks_item(&self) -> bool {
        matches!(self, DialogKind::Move | DialogKind::PickEnvironment)
    }
    /// Buttons and hotkeys of dialogs that ask for a decision. Cancel follows them.
    pub(super) fn choices(&self) -> Option<Choices> {
        match self {
            DialogKind::Leave(_) => Some(&[("Save", 's'), ("Discard", 'd')]),
            DialogKind::Conflict(_) => Some(&[("Reload", 'r'), ("Overwrite", 'o')]),
            DialogKind::Secrets { .. } => Some(&[("Move to Private", 'm'), ("Save anyway", 'a')]),
            DialogKind::ConfirmSend(_) => Some(&[("Send", 's')]),
            DialogKind::ReplaceFile(_) => Some(&[("Replace", 'r')]),
            DialogKind::CopyCurl(_) => Some(&[("Without secrets", 'n'), ("With secrets", 'w')]),
            _ => None,
        }
    }
    fn labels(&self) -> Vec<&'static str> {
        if let Some(choices) = self.choices() {
            return choices
                .iter()
                .map(|(label, _)| *label)
                .chain(["Cancel"])
                .collect();
        }
        match self {
            DialogKind::Delete(_) => vec!["Delete", "Cancel"],
            DialogKind::PickEnvironment => vec!["Use", "Cancel"],
            DialogKind::SaveResponse => vec!["Save", "Cancel"],
            DialogKind::Help => vec!["Close"],
            _ => vec!["Apply", "Cancel"],
        }
    }
}
pub(super) struct Dialog {
    pub(super) kind: DialogKind,
    pub(super) editor: TextArea<'static>,
    pub(super) focus: usize,
    pub(super) selected: usize,
    pub(super) state: ListState,
    pub(super) scroll: u16,
    pub(super) error: String,
}
impl Dialog {
    pub(super) fn new(kind: DialogKind, content: &str) -> Self {
        Self {
            kind,
            editor: text(content),
            focus: 0,
            selected: 0,
            state: ListState::default(),
            scroll: 0,
            error: String::new(),
        }
    }
    fn fail(&mut self, message: String) {
        if let DialogKind::Environments(editor) = &mut self.kind {
            editor.fail(message);
        } else {
            self.error = message;
        }
    }
    pub(super) fn paste(&mut self, content: &str) {
        if let DialogKind::Environments(editor) = &mut self.kind {
            editor.paste(content);
        } else if self.kind.edits_text() {
            self.editor.insert_str(content.replace(['\r', '\n'], ""));
        }
    }
}
impl App {
    pub(super) fn open_dialog(&mut self, kind: DialogKind) {
        let content = match &kind {
            DialogKind::RenameCollection(name) => name.clone(),
            DialogKind::SaveResponse => {
                files::shorten(&self.save_folder.join(&self.view.response.file_name))
            }
            _ => String::new(),
        };
        let mut dialog = Dialog::new(kind, &content);
        match &dialog.kind {
            DialogKind::RenameCollection(_) => dialog.editor.select_all(),
            DialogKind::Move => {
                let current = value(&self.fields[1]);
                dialog.selected = self
                    .workspace
                    .collections
                    .iter()
                    .position(|c| *c == current)
                    .unwrap_or(0);
            }
            DialogKind::PickEnvironment => {
                let (current, _) = self.environment_name();
                dialog.selected = self
                    .workspace
                    .environments
                    .iter()
                    .position(|e| e.name == current)
                    .unwrap_or(0);
            }
            // These choices can lose work or change real data, so Cancel is the default.
            DialogKind::Conflict(_) => dialog.focus = 3,
            DialogKind::ConfirmSend(_) | DialogKind::ReplaceFile(_) => dialog.focus = 2,
            DialogKind::SaveResponse => dialog.editor.move_cursor(CursorMove::End),
            DialogKind::Leave(_) | DialogKind::Secrets { .. } | DialogKind::CopyCurl(_) => {
                dialog.focus = 1;
            }
            _ => {}
        }
        self.dialog = Some(dialog);
    }
    pub(super) fn open_environments(&mut self) {
        let editor = EnvironmentEditor::new(&self.workspace, self.store.private());
        self.open_dialog(DialogKind::Environments(Box::new(editor)));
    }
    pub(super) fn request_leave(&mut self, picker: bool) {
        if self
            .dialog
            .as_ref()
            .is_some_and(|d| d.kind.choices().is_some())
        {
            return;
        }
        if self.dirty || self.dialog.is_some() {
            self.suspended = self.dialog.take();
            self.open_dialog(DialogKind::Leave(picker));
        } else {
            self.finish_leave(picker);
        }
    }
    pub(super) fn finish_leave(&mut self, picker: bool) {
        if let Some(flight) = self.flight.take() {
            flight.task.abort();
        }
        if picker {
            self.leave = true;
        } else {
            self.quit = true;
        }
    }
    /// Applies the dialog, or shows it again with the reason why that failed.
    fn apply_or_reopen(&mut self, mut dialog: Dialog) {
        if matches!(dialog.kind, DialogKind::SaveResponse) {
            let path = value(&dialog.editor);
            match self.save_response(&path, false) {
                Ok(files::Written::Done(_)) => {}
                Ok(files::Written::Exists) => {
                    self.suspended = Some(dialog);
                    self.open_dialog(DialogKind::ReplaceFile(path));
                }
                Err(error) => {
                    dialog.fail(format!("{error:#}"));
                    self.dialog = Some(dialog);
                }
            }
            return;
        }
        if let Err(error) = self.apply(&mut dialog, false) {
            dialog.fail(format!("Cannot apply: {error:#}"));
            self.dialog = Some(dialog);
        }
    }
    /// With `leaving`, only updates the workspace in memory; the caller saves it.
    fn apply(&mut self, dialog: &mut Dialog, leaving: bool) -> Result<()> {
        match &mut dialog.kind {
            DialogKind::Environments(editor) => {
                self.apply_environments(editor)?;
                if !leaving {
                    self.save(None)
                        .context("Environments changed in memory only")?;
                }
                return Ok(());
            }
            DialogKind::PickEnvironment => {
                self.use_environment(dialog.selected);
                return Ok(());
            }
            DialogKind::NewCollection => {
                let name = value(&dialog.editor);
                self.sync();
                self.workspace.add_collection(&name)?;
                self.select_collection(&name);
                self.history_mode = false;
            }
            DialogKind::RenameCollection(old) => {
                self.sync();
                let name = value(&dialog.editor);
                self.workspace.rename_collection(old, &name)?;
                self.collapsed.remove(old);
                if let Some(request) = self.workspace.requests.get(self.current) {
                    self.fields[1] = text(&request.collection);
                }
                self.select_collection(&name);
            }
            DialogKind::Move => {
                if let Some(name) = self.workspace.collections.get(dialog.selected) {
                    self.fields[1] = text(name);
                    self.sync();
                    self.reveal_current();
                }
            }
            DialogKind::Delete(node) => match node {
                Node::Collection(name) => {
                    self.workspace.collections.retain(|n| n != name);
                    self.remove_requests(|_, request| request.collection == *name);
                }
                Node::Request(index) => self.remove_requests(|i, _| i == *index),
            },
            _ => return Ok(()),
        }
        self.dirty = true;
        self.status = "Updated · Ctrl+S to save workspace".into();
        Ok(())
    }
    fn select_collection(&mut self, name: &str) {
        self.tree_selected = self
            .rows()
            .iter()
            .position(|n| *n == Node::Collection(name.trim().into()))
            .unwrap_or(0);
    }
    fn list_len(&self, kind: &DialogKind) -> usize {
        match kind {
            DialogKind::PickEnvironment => self.workspace.environments.len(),
            _ => self.workspace.collections.len(),
        }
    }
    pub(super) fn dialog_key(&mut self, key: KeyEvent) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        if let DialogKind::Environments(editor) = &mut dialog.kind {
            let outcome = editor.key(key, &mut self.clipboard);
            self.environments_outcome(dialog, outcome);
            return;
        }
        let ctrl = key.modifiers.contains(M::CONTROL);
        if key.code == KeyCode::Esc
            || key.code == KeyCode::F(1) && matches!(dialog.kind, DialogKind::Help)
        {
            if matches!(
                dialog.kind,
                DialogKind::Leave(_) | DialogKind::ReplaceFile(_)
            ) {
                self.dialog = self.suspended.take();
            }
            return;
        }
        if matches!(dialog.kind, DialogKind::Help) {
            match key.code {
                KeyCode::Down => dialog.scroll = dialog.scroll.saturating_add(1),
                KeyCode::Up => dialog.scroll = dialog.scroll.saturating_sub(1),
                KeyCode::PageDown => dialog.scroll = dialog.scroll.saturating_add(10),
                KeyCode::PageUp => dialog.scroll = dialog.scroll.saturating_sub(10),
                KeyCode::Enter => return,
                _ => {}
            }
            dialog.scroll = dialog
                .scroll
                .min(HELP.lines().count().saturating_sub(4) as u16);
            self.dialog = Some(dialog);
            return;
        }
        let back = key.code == KeyCode::BackTab || key.modifiers.contains(M::SHIFT);
        if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            let buttons = dialog.kind.labels().len();
            dialog.focus = if dialog.kind.choices().is_some() {
                // Only the buttons can be focused.
                (dialog.focus + if back { buttons - 2 } else { 0 }) % buttons + 1
            } else {
                (dialog.focus + if back { buttons } else { 1 }) % (buttons + 1)
            };
            self.dialog = Some(dialog);
            return;
        }
        if let Some(choices) = dialog.kind.choices() {
            let choice = match key.code {
                KeyCode::Enter => Some(dialog.focus.saturating_sub(1)),
                KeyCode::Char(ch) => choices.iter().position(|(_, hotkey)| *hotkey == ch),
                _ => None,
            };
            match choice {
                Some(index) => self.choose(dialog, index),
                None => self.dialog = Some(dialog),
            }
            return;
        }
        let is_editor = dialog.kind.edits_text();
        let is_list = dialog.kind.picks_item();
        match key.code {
            KeyCode::Char('c') if ctrl && is_editor => {
                if let Some(status) = self.clipboard.copy(copied(&dialog.editor)) {
                    self.status = status.into();
                }
            }
            KeyCode::Char('v') if ctrl && is_editor => {
                if let Ok(content) = self.clipboard.paste() {
                    dialog.paste(&content);
                }
            }
            KeyCode::Up if is_list => dialog.selected = dialog.selected.saturating_sub(1),
            KeyCode::Down if is_list => {
                dialog.selected =
                    (dialog.selected + 1).min(self.list_len(&dialog.kind).saturating_sub(1));
            }
            KeyCode::Enter if dialog.focus == 2 => return,
            KeyCode::Enter => return self.apply_or_reopen(dialog),
            KeyCode::Char('s') if ctrl => return self.apply_or_reopen(dialog),
            _ if is_editor && dialog.focus == 0 => {
                edit(&mut dialog.editor, key);
            }
            _ => {}
        }
        self.dialog = Some(dialog);
    }
    fn environments_outcome(&mut self, dialog: Dialog, outcome: Outcome) {
        match outcome {
            Outcome::Open => self.dialog = Some(dialog),
            Outcome::Apply => self.apply_or_reopen(dialog),
            Outcome::Cancel => {}
        }
    }
    /// Runs button `index` of a decision dialog; the index after the last one cancels.
    pub(super) fn choose(&mut self, mut dialog: Dialog, index: usize) {
        let result = match (&mut dialog.kind, index) {
            (DialogKind::Leave(picker), 0) => {
                let picker = *picker;
                if let Some(mut draft) = self.suspended.take()
                    && matches!(
                        draft.kind,
                        DialogKind::NewCollection
                            | DialogKind::RenameCollection(_)
                            | DialogKind::Environments(_)
                    )
                    && let Err(error) = self.apply(&mut draft, true)
                {
                    draft.fail(format!("Fix this before saving: {error:#}"));
                    self.dialog = Some(draft);
                    return;
                }
                self.save(Some(picker))
            }
            (DialogKind::Leave(picker), 1) => {
                self.finish_leave(*picker);
                self.suspended = None;
                Ok(())
            }
            (DialogKind::Conflict(_), 0) => self.reload().context("Cannot reload"),
            (DialogKind::Conflict(leaving), 1) => self.write(*leaving, true),
            (DialogKind::Secrets { leaving, found }, 0) => {
                let leaving = *leaving;
                self.move_to_private(found)
                    .and_then(|()| self.write(leaving, false))
            }
            (DialogKind::Secrets { leaving, found }, 1) => {
                self.accepted
                    .extend(found.iter().map(|(_, literal)| literal.value.clone()));
                self.write(*leaving, false)
            }
            (DialogKind::CopyCurl(command), 0) => {
                self.copy_command(command.clone(), "without secrets");
                Ok(())
            }
            (DialogKind::CopyCurl(_), 1) => self
                .curl_command(true)
                .map(|command| self.copy_command(command, "with secrets")),
            (DialogKind::ConfirmSend(_), 0) => {
                self.transmit();
                Ok(())
            }
            (DialogKind::ReplaceFile(path), 0) => self
                .save_response(path, true)
                .map(|_| self.suspended = None),
            _ => {
                self.dialog = self.suspended.take();
                Ok(())
            }
        };
        if let Err(error) = result {
            dialog.error = format!("{error:#}");
            self.dialog = Some(dialog);
        }
    }
    pub(super) fn dialog_mouse(
        &mut self,
        event: MouseEvent,
        point: Position,
        down: bool,
        wheel: Option<(i32, i32)>,
    ) {
        let button = self.dialog_buttons.iter().position(|r| r.contains(point));
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        if let DialogKind::Environments(editor) = &mut dialog.kind {
            let outcome = editor.mouse(event, point, wheel);
            self.environments_outcome(dialog, outcome);
            return;
        }
        if down && let Some(index) = button {
            if dialog.kind.choices().is_some() {
                self.choose(dialog, index);
            } else if index == 0 && !matches!(dialog.kind, DialogKind::Help) {
                self.apply_or_reopen(dialog);
            }
            return;
        }
        if dialog.kind.picks_item() {
            let last = self.list_len(&dialog.kind).saturating_sub(1);
            if down && self.dialog_list.inner(Margin::new(1, 1)).contains(point) {
                let index = dialog.state.offset() + usize::from(point.y - self.dialog_list.y - 1);
                if index <= last {
                    dialog.selected = index;
                }
            }
            if let Some((rows, _)) = wheel {
                dialog.selected = (dialog.selected as i32 + rows).clamp(0, last as i32) as usize;
            }
        } else if dialog.kind.edits_text() {
            if down && self.dialog_rect.contains(point) {
                dialog.focus = 0;
                dialog.editor.cancel_selection();
                click(&mut dialog.editor, self.dialog_rect, point);
                dialog.editor.start_selection();
                self.dragging = true;
            }
            if event.kind == MouseEventKind::Drag(MouseButton::Left) && self.dragging {
                click(&mut dialog.editor, self.dialog_rect, point);
            }
            if let Some((rows, cols)) = wheel {
                dialog.editor.scroll((rows as i16, cols as i16));
            }
        } else if matches!(dialog.kind, DialogKind::Help)
            && let Some((rows, _)) = wheel
        {
            dialog.scroll = (i32::from(dialog.scroll) + rows)
                .clamp(0, HELP.lines().count().saturating_sub(4) as i32)
                as u16;
        }
        self.dialog = Some(dialog);
    }
    /// Title and explanation of dialogs that only show a message.
    fn dialog_message(&self, kind: &DialogKind) -> Option<(&'static str, String)> {
        Some(match kind {
            DialogKind::Delete(Node::Collection(name)) => (
                " Confirm deletion ",
                format!(
                    "Delete collection {name}?\nAll {} requests in it will be removed.\nEnter deletes; Esc cancels.",
                    self.workspace
                        .requests
                        .iter()
                        .filter(|r| r.collection == *name)
                        .count()
                ),
            ),
            DialogKind::Delete(Node::Request(index)) => (
                " Confirm deletion ",
                format!(
                    "Delete request {}?\nEnter deletes; Esc cancels.",
                    self.workspace
                        .requests
                        .get(*index)
                        .map_or("", |r| r.name.as_str())
                ),
            ),
            DialogKind::Leave(picker) => (
                " Unsaved changes ",
                format!(
                    "Unsaved changes\nSave before {}?\ns: Save · d: Discard · Esc: Cancel",
                    if *picker {
                        "choosing another workspace"
                    } else {
                        "quitting"
                    }
                ),
            ),
            DialogKind::Conflict(_) => (
                " File changed on disk ",
                "Another program changed this workspace file.\nReload discards your unsaved changes and shows the file.\nOverwrite replaces the file with your version.\nr: Reload · o: Overwrite · Esc: Cancel".into(),
            ),
            DialogKind::Secrets { found, .. } => {
                const SHOWN: usize = 4;
                let (environment, _) = self.environment_name();
                let mut lines = vec![
                    "These look like credentials. Teammates would see them in the workspace file:"
                        .to_string(),
                ];
                lines.extend(found.iter().take(SHOWN).map(|(index, literal)| {
                    let name = self
                        .workspace
                        .requests
                        .get(*index)
                        .map_or("", |r| r.name.as_str());
                    format!("· {name}: {}", literal.place)
                }));
                if found.len() > SHOWN {
                    lines.push(format!("· and {} more", found.len() - SHOWN));
                }
                lines.push(format!(
                    "m: Move to private variables in {environment} · a: Save anyway"
                ));
                (" Credentials in requests ", lines.join("\n"))
            }
            DialogKind::CopyCurl(command) => (
                " Copy as curl ",
                format!(
                    "n: Without secrets · w: With secrets · Esc: Cancel\nWithout secrets, set the $names in your shell first:\n\n{command}"
                ),
            ),
            DialogKind::ReplaceFile(path) => (
                " File exists ",
                format!("Replace this file?\n{path}\nr: Replace · Esc: Choose another name"),
            ),
            DialogKind::ConfirmSend(target) => {
                let (environment, _) = self.environment_name();
                (
                    " Protected environment ",
                    format!("Send this to {environment}?\n{target}\ns: Send · Esc: Cancel"),
                )
            }
            _ => return None,
        })
    }
    pub(super) fn draw_dialog(&mut self, frame: &mut Frame, area: Rect) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        if let DialogKind::Environments(editor) = &mut dialog.kind {
            editor.draw(frame, area);
        } else {
            self.draw_simple_dialog(frame, area, &mut dialog);
        }
        self.dialog = Some(dialog);
    }
    fn draw_simple_dialog(&mut self, frame: &mut Frame, area: Rect, dialog: &mut Dialog) {
        let message = self.dialog_message(&dialog.kind);
        let height = match &dialog.kind {
            DialogKind::Help => area.height.saturating_sub(4),
            DialogKind::Move | DialogKind::PickEnvironment | DialogKind::CopyCurl(_) => 18,
            DialogKind::Secrets { found, .. } => 12 + found.len().min(5) as u16,
            _ if message.is_some() => 11,
            _ => 8,
        };
        let rect = centered(area, area.width.saturating_sub(8).min(86), height);
        frame.render_widget(Clear, rect);
        let parts = Layout::vertical([
            Constraint::Min(3),
            Constraint::Length(2),
            Constraint::Length(3),
        ])
        .split(rect);
        self.dialog_rect = parts[0];
        if let Some((title, message)) = message {
            frame.render_widget(
                Paragraph::new(message)
                    .wrap(Wrap { trim: false })
                    .block(panel(title, true)),
                parts[0],
            );
        } else if dialog.kind.picks_item() {
            self.dialog_list = parts[0];
            dialog.state.select(Some(dialog.selected));
            let (title, items): (_, Vec<ListItem>) = match dialog.kind {
                DialogKind::PickEnvironment => (
                    " Use environment ",
                    self.workspace
                        .environments
                        .iter()
                        .map(|e| {
                            if e.protected {
                                ListItem::new(format!("! {} (protected)", e.name))
                                    .style(Style::default().fg(DANGER))
                            } else {
                                ListItem::new(format!("  {}", e.name))
                            }
                        })
                        .collect(),
                ),
                _ => (
                    " Move request to collection ",
                    self.workspace
                        .collections
                        .iter()
                        .map(|n| ListItem::new(n.clone()))
                        .collect(),
                ),
            };
            frame.render_stateful_widget(
                List::new(items)
                    .block(panel(title, dialog.focus == 0))
                    .highlight_style(selected())
                    .highlight_symbol("› "),
                parts[0],
                &mut dialog.state,
            );
        } else if matches!(dialog.kind, DialogKind::Help) {
            frame.render_widget(
                Paragraph::new(HELP)
                    .wrap(Wrap { trim: false })
                    .scroll((dialog.scroll, 0))
                    .block(panel(" Help · ↑↓ / wheel scroll ", true)),
                parts[0],
            );
        } else {
            let title = match dialog.kind {
                DialogKind::NewCollection => " New collection name ",
                DialogKind::SaveResponse => " Save response as ",
                _ => " Rename collection ",
            };
            field(
                frame,
                &mut dialog.editor,
                title,
                parts[0],
                dialog.focus == 0,
                false,
            );
        }
        let raw = &self.view.response.raw;
        let saving = match raw.missing() {
            Some(reason) => format!(
                " INCOMPLETE: only {} can be saved ({reason}).",
                size_label(raw.kept())
            ),
            None => format!(
                " {}, exactly as received · Enter save · Esc cancel",
                size_label(raw.kept())
            ),
        };
        let (hint, color) = if !dialog.error.is_empty() {
            (dialog.error.as_str(), DANGER)
        } else if matches!(dialog.kind, DialogKind::SaveResponse) {
            let color = if raw.missing().is_some() {
                DANGER
            } else {
                MUTED
            };
            (saving.as_str(), color)
        } else if matches!(dialog.kind, DialogKind::PickEnvironment) {
            (" ↑↓ choose · Enter use · F3 edits environments", MUTED)
        } else if dialog.kind.choices().is_some() {
            (
                " Tab choose · Enter press the marked button · Esc cancel",
                MUTED,
            )
        } else {
            (" Tab focus · Enter apply · Esc cancel", MUTED)
        };
        frame.render_widget(
            Paragraph::new(hint)
                .wrap(Wrap { trim: false })
                .style(Style::default().fg(color)),
            parts[1],
        );
        let labels = dialog.kind.labels();
        let constraints: Vec<_> = labels
            .iter()
            .map(|_| Constraint::Ratio(1, labels.len() as u32))
            .collect();
        self.dialog_buttons = Layout::horizontal(constraints).split(parts[2]).to_vec();
        for (i, label) in labels.iter().enumerate() {
            button(frame, label, self.dialog_buttons[i], dialog.focus == i + 1);
        }
    }
}
