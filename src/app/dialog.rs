//! Modal dialogs: editing, choosing and confirming.
use super::*;

pub(super) enum DialogKind {
    Environment,
    NewCollection,
    RenameCollection(String),
    Move,
    Delete(Node),
    Leave(bool),
    /// The file changed on disk; holds the pending leave request, if any.
    Conflict(Option<bool>),
    Help,
}
impl DialogKind {
    pub(super) fn edits_text(&self) -> bool {
        matches!(
            self,
            DialogKind::Environment | DialogKind::NewCollection | DialogKind::RenameCollection(_)
        )
    }
    /// Buttons and hotkeys of dialogs that ask for a decision. Cancel follows them.
    pub(super) fn choices(&self) -> Option<&'static [(&'static str, char)]> {
        match self {
            DialogKind::Leave(_) => Some(&[("Save", 's'), ("Discard", 'd')]),
            DialogKind::Conflict(_) => Some(&[("Reload", 'r'), ("Overwrite", 'o')]),
            _ => None,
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
}
impl App {
    pub(super) fn open_dialog(&mut self, kind: DialogKind) {
        let content = match &kind {
            DialogKind::Environment => {
                serde_json::to_string_pretty(&self.workspace.environment).unwrap()
            }
            DialogKind::RenameCollection(name) => name.clone(),
            _ => String::new(),
        };
        self.dialog = Some(Dialog::new(kind, &content));
        if let Some(dialog) = &mut self.dialog {
            if matches!(dialog.kind, DialogKind::Conflict(_)) {
                // Both choices lose somebody's work, so neither is the default.
                dialog.focus = 3;
            }
            if matches!(dialog.kind, DialogKind::RenameCollection(_)) {
                dialog.editor.select_all();
            }
            if matches!(dialog.kind, DialogKind::Move) {
                dialog.selected = self
                    .workspace
                    .collections
                    .iter()
                    .position(|c| *c == value(&self.fields[1]))
                    .unwrap_or(0);
            }
        }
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
    pub(super) fn apply_dialog(&mut self, dialog: &Dialog) -> bool {
        self.apply(dialog, false)
    }
    /// With `leaving`, only updates the workspace in memory; the caller saves it.
    pub(super) fn apply(&mut self, dialog: &Dialog, leaving: bool) -> bool {
        let result = (|| -> Result<()> {
            match &dialog.kind {
                DialogKind::Environment => {
                    self.workspace.environment =
                        serde_json::from_str::<Environment>(&value(&dialog.editor))?;
                    self.dirty = true;
                    if !leaving {
                        self.save(None)
                            .context("Environment applied in memory only")?;
                    }
                }
                DialogKind::NewCollection => {
                    let name = value(&dialog.editor);
                    self.sync();
                    self.workspace.add_collection(&name)?;
                    self.tree_selected = self
                        .rows()
                        .iter()
                        .position(|n| *n == Node::Collection(name.trim().into()))
                        .unwrap_or(0);
                    self.history_mode = false;
                    self.dirty = true;
                }
                DialogKind::RenameCollection(old) => {
                    self.sync();
                    let name = value(&dialog.editor);
                    self.workspace.rename_collection(old, &name)?;
                    self.collapsed.remove(old);
                    if let Some(request) = self.workspace.requests.get(self.current) {
                        self.fields[1] = text(&request.collection);
                    }
                    self.tree_selected = self
                        .rows()
                        .iter()
                        .position(|n| *n == Node::Collection(name.trim().into()))
                        .unwrap_or(0);
                    self.dirty = true;
                }
                DialogKind::Move => {
                    if let Some(name) = self.workspace.collections.get(dialog.selected).cloned() {
                        self.fields[1] = text(&name);
                        self.sync();
                        self.reveal_current();
                        self.dirty = true;
                    }
                }
                DialogKind::Delete(node) => {
                    match node {
                        Node::Collection(name) => {
                            self.workspace.collections.retain(|n| n != name);
                            self.remove_requests(|_, request| request.collection == *name);
                        }
                        Node::Request(index) => self.remove_requests(|i, _| i == *index),
                    }
                    self.dirty = true;
                }
                DialogKind::Leave(picker) => {
                    if let Some(draft) = self.suspended.take()
                        && draft.kind.edits_text()
                        && !self.apply(&draft, true)
                    {
                        self.suspended = Some(draft);
                        anyhow::bail!("Resolve the dialog error before saving");
                    }
                    self.save(Some(*picker))?;
                }
                DialogKind::Conflict(leaving) => self.write(*leaving, true)?,
                DialogKind::Help => {}
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                if dialog.kind.choices().is_none()
                    && !matches!(dialog.kind, DialogKind::Environment)
                {
                    self.status = "Updated · Ctrl+S to save workspace".into();
                }
                true
            }
            Err(error) => {
                self.status = format!("Cannot apply: {error:#}");
                false
            }
        }
    }
    pub(super) fn dialog_key(&mut self, key: KeyEvent) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let ctrl = key.modifiers.contains(M::CONTROL);
        if key.code == KeyCode::Esc
            || key.code == KeyCode::F(1) && matches!(dialog.kind, DialogKind::Help)
        {
            if matches!(dialog.kind, DialogKind::Leave(_)) {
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
                _ => {}
            }
            dialog.scroll = dialog
                .scroll
                .min(HELP.lines().count().saturating_sub(4) as u16);
            self.dialog = Some(dialog);
            return;
        }
        if let Some(choices) = dialog.kind.choices() {
            let buttons = choices.len() + 1;
            let choice = match key.code {
                KeyCode::Tab | KeyCode::BackTab => {
                    let back = key.code == KeyCode::BackTab || key.modifiers.contains(M::SHIFT);
                    dialog.focus = (dialog.focus + if back { buttons } else { 1 }) % (buttons + 1);
                    None
                }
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
        let is_move = matches!(dialog.kind, DialogKind::Move);
        match key.code {
            KeyCode::Tab | KeyCode::BackTab => {
                let back = key.code == KeyCode::BackTab || key.modifiers.contains(M::SHIFT);
                dialog.focus = (dialog.focus + if back { 2 } else { 1 }) % 3;
            }
            KeyCode::Char('c') if ctrl && is_editor => {
                if let Some(status) = self.clipboard.copy(copied(&dialog.editor)) {
                    self.status = status.into();
                }
            }
            KeyCode::Char('v') if ctrl && is_editor => {
                if let Ok(content) = self.clipboard.paste() {
                    let content = if matches!(dialog.kind, DialogKind::Environment) {
                        content
                    } else {
                        content.replace(['\n', '\r'], "")
                    };
                    dialog.editor.insert_str(content);
                }
            }
            KeyCode::Up if is_move => dialog.selected = dialog.selected.saturating_sub(1),
            KeyCode::Down if is_move => {
                dialog.selected =
                    (dialog.selected + 1).min(self.workspace.collections.len().saturating_sub(1))
            }
            KeyCode::Enter if dialog.focus == 2 => return,
            KeyCode::Enter
                if dialog.focus == 1 || !matches!(dialog.kind, DialogKind::Environment) =>
            {
                if !self.apply_dialog(&dialog) {
                    dialog.error = self.status.clone();
                    self.dialog = Some(dialog);
                }
                return;
            }
            KeyCode::Char('s') if ctrl => {
                if !self.apply_dialog(&dialog) {
                    dialog.error = self.status.clone();
                    self.dialog = Some(dialog);
                }
                return;
            }
            _ if is_editor && dialog.focus == 0 => {
                edit(&mut dialog.editor, key);
            }
            _ => {}
        }
        self.dialog = Some(dialog);
    }
    /// Runs button `index` of a decision dialog; the index after the last one cancels.
    pub(super) fn choose(&mut self, dialog: Dialog, index: usize) {
        let applied = match (&dialog.kind, index) {
            (DialogKind::Leave(picker), 1) => {
                self.finish_leave(*picker);
                self.suspended = None;
                true
            }
            (DialogKind::Conflict(_), 0) => match self.reload() {
                Ok(()) => true,
                Err(error) => {
                    self.status = format!("Cannot reload: {error:#}");
                    false
                }
            },
            (DialogKind::Leave(_), 0) | (DialogKind::Conflict(_), 1) => self.apply_dialog(&dialog),
            _ => {
                self.dialog = self.suspended.take();
                true
            }
        };
        if !applied {
            // A draft that could not be applied comes back with the reason.
            let mut restored = self.suspended.take().unwrap_or(dialog);
            restored.error = self.status.clone();
            self.dialog = Some(restored);
        }
    }
    pub(super) fn dialog_mouse(
        &mut self,
        event: MouseEvent,
        point: Position,
        down: bool,
        wheel: Option<(i32, i32)>,
    ) {
        if down && let Some(index) = self.dialog_buttons.iter().position(|r| r.contains(point)) {
            let kind = &self.dialog.as_ref().unwrap().kind;
            if kind.choices().is_some() {
                if let Some(dialog) = self.dialog.take() {
                    self.choose(dialog, index);
                }
                return;
            }
            let key = match kind {
                DialogKind::Help => KeyCode::Esc,
                _ => {
                    if index == 0 {
                        KeyCode::Char('s')
                    } else {
                        KeyCode::Esc
                    }
                }
            };
            self.dialog_key(KeyEvent::new(
                key,
                if key == KeyCode::Char('s') {
                    M::CONTROL
                } else {
                    M::NONE
                },
            ));
            return;
        }
        if let Some(dialog) = &mut self.dialog {
            if matches!(dialog.kind, DialogKind::Move) {
                if down && self.dialog_list.inner(Margin::new(1, 1)).contains(point) {
                    let index = dialog.state.offset() + (point.y - self.dialog_list.y - 1) as usize;
                    if index < self.workspace.collections.len() {
                        dialog.selected = index;
                    }
                }
                if let Some((rows, _)) = wheel {
                    dialog.selected = (dialog.selected as i32 + rows)
                        .clamp(0, self.workspace.collections.len().saturating_sub(1) as i32)
                        as usize;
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
        }
    }
    pub(super) fn draw_dialog(&mut self, frame: &mut Frame, area: Rect) {
        let dialog = self.dialog.as_mut().unwrap();
        let height = match dialog.kind {
            DialogKind::Environment | DialogKind::Help => area.height.saturating_sub(4),
            DialogKind::Move => 18,
            DialogKind::Leave(_) | DialogKind::Conflict(_) | DialogKind::Delete(_) => 11,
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
        match &dialog.kind {
            DialogKind::Environment => field(
                frame,
                &mut dialog.editor,
                " Workspace environment · JSON object ",
                parts[0],
                dialog.focus == 0,
            ),
            DialogKind::NewCollection => field(
                frame,
                &mut dialog.editor,
                " New collection name ",
                parts[0],
                dialog.focus == 0,
            ),
            DialogKind::RenameCollection(_) => field(
                frame,
                &mut dialog.editor,
                " Rename collection ",
                parts[0],
                dialog.focus == 0,
            ),
            DialogKind::Move => {
                self.dialog_list = parts[0];
                dialog.state.select(Some(dialog.selected));
                let items: Vec<_> = self
                    .workspace
                    .collections
                    .iter()
                    .map(|n| ListItem::new(n.clone()))
                    .collect();
                frame.render_stateful_widget(
                    List::new(items)
                        .block(panel(" Move request to collection ", dialog.focus == 0))
                        .highlight_style(selected())
                        .highlight_symbol("› "),
                    parts[0],
                    &mut dialog.state,
                );
            }
            DialogKind::Delete(node) => {
                let message = match node {
                    Node::Collection(name) => format!(
                        "Delete collection {name}?\nAll {} requests in it will be removed.\nEnter deletes; Esc cancels.",
                        self.workspace
                            .requests
                            .iter()
                            .filter(|r| r.collection == *name)
                            .count()
                    ),
                    Node::Request(index) => format!(
                        "Delete request {}?\nEnter deletes; Esc cancels.",
                        self.workspace.requests[*index].name
                    ),
                };
                frame.render_widget(
                    Paragraph::new(message)
                        .wrap(Wrap { trim: false })
                        .block(panel(" Confirm deletion ", true)),
                    parts[0],
                );
            }
            DialogKind::Leave(picker) => {
                let message = if *picker {
                    "Unsaved changes\nSave before choosing another workspace?\ns: Save · d: Discard · Esc: Cancel"
                } else {
                    "Unsaved changes\nSave before quitting?\ns: Save · d: Discard · Esc: Cancel"
                };
                frame.render_widget(
                    Paragraph::new(message)
                        .wrap(Wrap { trim: false })
                        .block(panel(" Unsaved changes ", true)),
                    parts[0],
                );
            }
            DialogKind::Conflict(_) => {
                frame.render_widget(
                    Paragraph::new(
                        "Another program changed this workspace file.\nReload discards your unsaved changes and shows the file.\nOverwrite replaces the file with your version.\nr: Reload · o: Overwrite · Esc: Cancel",
                    )
                    .wrap(Wrap { trim: false })
                    .block(panel(" File changed on disk ", true)),
                    parts[0],
                );
            }
            DialogKind::Help => {
                frame.render_widget(
                    Paragraph::new(HELP)
                        .wrap(Wrap { trim: false })
                        .scroll((dialog.scroll, 0))
                        .block(panel(" Help · ↑↓ / wheel scroll ", true)),
                    parts[0],
                );
            }
        }
        frame.render_widget(
            Paragraph::new(if dialog.error.is_empty() {
                " Tab focus · Enter apply · Esc cancel"
            } else {
                &dialog.error
            })
            .wrap(Wrap { trim: false })
            .style(Style::default().fg(if dialog.error.is_empty() {
                MUTED
            } else {
                Color::LightRed
            })),
            parts[1],
        );
        let labels: &[&str] = match dialog.kind {
            DialogKind::Leave(_) => &["Save", "Discard", "Cancel"],
            DialogKind::Conflict(_) => &["Reload", "Overwrite", "Cancel"],
            DialogKind::Delete(_) => &["Delete", "Cancel"],
            DialogKind::Help => &["Close"],
            DialogKind::Environment => &["Apply & save", "Cancel"],
            _ => &["Apply", "Cancel"],
        };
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
