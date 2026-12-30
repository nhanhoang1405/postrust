//! Keyboard, mouse and paste routing for the workbench.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Action {
    Workspace,
    Environment,
    PickEnvironment,
    Save,
    Help,
    NewRequest,
    NewCollection,
    Rename,
    Delete,
    Collections,
    History,
    Focus(Focus),
    RequestTab(usize),
    ResponseTab(usize),
    Find,
    SaveResponse,
    Curl,
}
impl App {
    /// Selects a history entry and says how it went.
    pub(super) fn select_history(&mut self, index: usize) {
        let history = &self.store.private().history;
        self.history_selected = index.min(history.len().saturating_sub(1));
        if let Some(entry) = history.get(self.history_selected) {
            self.status = format!("{} · Enter restores", entry.outcome);
        }
    }
    pub fn key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(M::CONTROL);
        if ctrl && matches!(key.code, KeyCode::Char('q' | 'w')) {
            self.request_leave(key.code == KeyCode::Char('w'));
            return;
        }
        if self.dialog.is_some() {
            self.dialog_key(key);
            return;
        }
        if key.modifiers.contains(M::ALT)
            && let KeyCode::Char(digit @ '1'..='5') = key.code
        {
            self.tab = (digit as u8 - b'1') as usize;
            self.focus = Focus::Editor;
            return;
        }
        match key.code {
            KeyCode::F(1) => self.open_dialog(DialogKind::Help),
            KeyCode::F(2) => self.request_leave(true),
            KeyCode::F(3) => self.open_environments(),
            KeyCode::F(4) => {
                let back = key.modifiers.contains(M::SHIFT);
                self.tab = (self.tab + if back { TABS.len() - 1 } else { 1 }) % TABS.len();
                self.focus = Focus::Editor;
            }
            KeyCode::F(5) => self.send(),
            KeyCode::Enter if ctrl => self.send(),
            KeyCode::F(6) => {
                self.response_tab = 1 - self.response_tab;
                self.focus = Focus::Response;
            }
            KeyCode::F(7) => self.rename(),
            KeyCode::F(8) => {
                self.history_mode = !self.history_mode;
                self.focus = Focus::Requests;
                *self.list_state.offset_mut() = 0;
            }
            KeyCode::F(9) => self.open_dialog(DialogKind::PickEnvironment),
            KeyCode::Char('f') if ctrl => self.open_find(),
            KeyCode::Char('e') if ctrl => self.copy_as_curl(),
            KeyCode::Char('o') if ctrl => self.open_save_response(),
            KeyCode::Char('s') if ctrl => {
                let _ = self.save(None);
            }
            KeyCode::Char('n') if ctrl => self.new_request(false),
            KeyCode::Char('d') if ctrl => self.new_request(true),
            KeyCode::Char('g') if ctrl => self.open_dialog(DialogKind::NewCollection),
            KeyCode::Char('c') if ctrl => self.copy(),
            KeyCode::Char('v') if ctrl => match self.clipboard.paste() {
                Ok(content) => self.paste(&content),
                Err(error) => self.status = error.to_string(),
            },
            KeyCode::Delete if self.focus == Focus::Requests => self.delete(),
            KeyCode::Tab | KeyCode::BackTab => {
                let back = key.code == KeyCode::BackTab || key.modifiers.contains(M::SHIFT);
                self.focus = if let Some(i) = FOCUS.iter().position(|f| *f == self.focus) {
                    FOCUS[(i + if back { FOCUS.len() - 1 } else { 1 }) % FOCUS.len()]
                } else {
                    match self.focus {
                        Focus::Name | Focus::Collection => {
                            if back {
                                Focus::Requests
                            } else {
                                Focus::Method
                            }
                        }
                        Focus::Find => {
                            if back {
                                Focus::Response
                            } else {
                                Focus::Requests
                            }
                        }
                        _ => {
                            if back {
                                Focus::Url
                            } else {
                                Focus::Editor
                            }
                        }
                    }
                };
            }
            KeyCode::Esc => {
                if let Some(flight) = self
                    .flight
                    .take_if(|flight| flight.progress.past_preview().is_none())
                {
                    flight.task.abort();
                    self.status = "Request cancelled".into();
                } else if let Some(flight) = &self.flight {
                    flight.progress.stop();
                } else if self.focus == Focus::Find {
                    self.close_find();
                } else {
                    self.focus = Focus::Requests;
                }
            }
            _ => self.focus_key(key),
        }
    }
    pub(super) fn focus_key(&mut self, key: KeyEvent) {
        if let Some(index) = self.field_index() {
            if (index <= 2 || index == 6) && key.code == KeyCode::Enter {
                self.focus = if index == 0 {
                    Focus::Collection
                } else {
                    Focus::Send
                };
                return;
            }
            if edit(&mut self.fields[index], key) {
                self.dirty = true;
            }
            return;
        }
        let previous = matches!(key.code, KeyCode::Left | KeyCode::Up);
        let next = matches!(key.code, KeyCode::Right | KeyCode::Down);
        let activate = matches!(key.code, KeyCode::Enter | KeyCode::Char(' '));
        match self.focus {
            Focus::Requests => {
                if self.history_mode {
                    if previous {
                        self.select_history(self.history_selected.saturating_sub(1));
                    }
                    if next {
                        self.select_history(self.history_selected + 1);
                    }
                    if activate {
                        self.restore_history();
                    }
                } else {
                    match key.code {
                        KeyCode::Up => {
                            self.choose_tree(self.tree_selected.saturating_sub(1), false)
                        }
                        KeyCode::Down => self.choose_tree(
                            (self.tree_selected + 1).min(self.rows().len().saturating_sub(1)),
                            false,
                        ),
                        KeyCode::Left => match self.selected_node() {
                            Some(Node::Collection(name)) => {
                                self.collapsed.insert(name);
                            }
                            Some(Node::Request(index)) => {
                                let name = &self.workspace.requests[index].collection;
                                self.tree_selected = self
                                    .rows()
                                    .iter()
                                    .position(|n| *n == Node::Collection(name.clone()))
                                    .unwrap_or(0);
                            }
                            None => {}
                        },
                        KeyCode::Right => {
                            if let Some(Node::Collection(name)) = self.selected_node() {
                                self.collapsed.remove(&name);
                            }
                        }
                        _ if activate => {
                            if matches!(self.selected_node(), Some(Node::Request(_))) {
                                self.focus = Focus::Url;
                            } else {
                                self.choose_tree(self.tree_selected, true);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Focus::Collection if activate => self.move_request(),
            Focus::Method if previous || next || activate => {
                self.method =
                    (self.method + if previous { METHODS.len() - 1 } else { 1 }) % METHODS.len();
                self.dirty = true;
            }
            Focus::Send if activate => self.send(),
            Focus::Response => self.view.output.key(self.response_tab, key),
            Focus::Find => self.find_key(key),
            _ => {}
        }
    }
    pub(super) fn scroll_response(&mut self, rows: i32, cols: i32) {
        self.view.output.scroll(self.response_tab, rows, cols);
    }
    pub(super) fn action(&mut self, action: Action) {
        match action {
            Action::Workspace => self.request_leave(true),
            Action::Environment => self.open_environments(),
            Action::PickEnvironment => self.open_dialog(DialogKind::PickEnvironment),
            Action::Save => {
                let _ = self.save(None);
            }
            Action::Help => self.open_dialog(DialogKind::Help),
            Action::NewRequest => self.new_request(false),
            Action::NewCollection => self.open_dialog(DialogKind::NewCollection),
            Action::Rename => self.rename(),
            Action::Delete => self.delete(),
            Action::Collections | Action::History => {
                self.history_mode = matches!(action, Action::History);
                self.focus = Focus::Requests;
                *self.list_state.offset_mut() = 0;
            }
            Action::Focus(focus) => {
                self.focus = focus;
                match focus {
                    Focus::Send => self.send(),
                    Focus::Method => {
                        self.method = (self.method + 1) % METHODS.len();
                        self.dirty = true;
                    }
                    Focus::Collection => self.move_request(),
                    _ => {}
                }
            }
            Action::RequestTab(index) => {
                self.tab = index;
                self.focus = Focus::Editor;
            }
            Action::Find => self.open_find(),
            Action::SaveResponse => self.open_save_response(),
            Action::Curl => self.copy_as_curl(),
            Action::ResponseTab(index) => {
                self.response_tab = index;
                self.focus = Focus::Response;
            }
        }
    }
    pub fn mouse(&mut self, event: MouseEvent) {
        let point = Position::new(event.column, event.row);
        let down = event.kind == MouseEventKind::Down(MouseButton::Left);
        let wheel = match event.kind {
            MouseEventKind::ScrollDown => Some((3, 0)),
            MouseEventKind::ScrollUp => Some((-3, 0)),
            MouseEventKind::ScrollRight => Some((0, 3)),
            MouseEventKind::ScrollLeft => Some((0, -3)),
            _ => None,
        };
        if self.dialog.is_some() {
            self.dialog_mouse(event, point, down, wheel);
            return;
        }
        if down {
            self.dragging = false;
            if self.list_rect.inner(Margin::new(1, 1)).contains(point) {
                self.focus = Focus::Requests;
                let index = self.list_state.offset() + (point.y - self.list_rect.y - 1) as usize;
                if self.history_mode {
                    if index < self.store.private().history.len() {
                        self.select_history(index);
                    }
                } else {
                    self.choose_tree(index, true);
                }
                return;
            }
            let action = self
                .hits
                .iter()
                .find(|(_, r)| r.contains(point))
                .map(|(a, _)| *a);
            let Some(action) = action else {
                return;
            };
            self.action(action);
            if let Some(index) = self.field_index()
                && self.field_rects[index].contains(point)
            {
                self.fields[index].cancel_selection();
                click(&mut self.fields[index], self.field_rects[index], point);
                self.fields[index].start_selection();
                self.dragging = true;
            } else if let (Focus::Find, Some(find)) = (self.focus, &mut self.find) {
                let column = usize::from(point.x.saturating_sub(find.rect.x));
                let cursor = find.query.screen_to_data(0, column);
                find.query.cancel_selection();
                find.query
                    .move_cursor(ratatui_textarea::CursorMove::Jump(0, cursor.1 as u16));
            } else if self.focus == Focus::Response {
                self.dragging =
                    self.view
                        .output
                        .click(self.response_tab, self.response_rect, point, true);
            }
        }
        if event.kind == MouseEventKind::Drag(MouseButton::Left) && self.dragging {
            if let Some(index) = self.field_index() {
                click(&mut self.fields[index], self.field_rects[index], point);
            } else if self.focus == Focus::Response {
                self.view
                    .output
                    .click(self.response_tab, self.response_rect, point, false);
            }
        }
        if event.kind == MouseEventKind::Up(MouseButton::Left) {
            self.dragging = false;
        }
        if let Some((mut rows, mut cols)) = wheel {
            if event.modifiers.contains(M::SHIFT) {
                cols = rows;
                rows = 0;
            }
            if event.modifiers.intersects(M::CONTROL | M::ALT) {
                rows *= 3;
                cols *= 3;
            }
            if self.response_rect.contains(point) {
                self.scroll_response(rows, cols);
            } else if self.list_rect.contains(point) {
                if self.history_mode {
                    let index = (self.history_selected as i32 + rows).max(0) as usize;
                    self.select_history(index);
                } else {
                    let index = (self.tree_selected as i32 + rows)
                        .clamp(0, self.rows().len().saturating_sub(1) as i32)
                        as usize;
                    self.choose_tree(index, false);
                }
            } else {
                for (index, rect) in self.field_rects.iter().enumerate() {
                    if rect.contains(point) {
                        self.fields[index].scroll((rows as i16, cols as i16));
                        break;
                    }
                }
            }
        }
    }
    pub fn paste(&mut self, content: &str) {
        if let Some(dialog) = &mut self.dialog {
            dialog.paste(content);
            return;
        }
        if self.focus == Focus::Find
            && let Some(find) = &mut self.find
        {
            find.query.insert_str(content.replace(['\r', '\n'], ""));
            self.find_from_cursor();
            return;
        }
        if curl::is_command(content)
            && (matches!(self.focus, Focus::Url | Focus::Requests) || !self.has_request())
        {
            self.import_curl(content);
            return;
        }
        if let Some(index) = self.field_index() {
            let content = if index <= 2 || index == 6 {
                content.replace(['\r', '\n'], "")
            } else {
                content.replace("\r\n", "\n")
            };
            self.fields[index].insert_str(content);
            self.dirty = true;
        }
    }
    pub(super) fn copy(&mut self) {
        let content = if let Some(index) = self.field_index() {
            copied(&self.fields[index])
        } else if self.focus == Focus::Requests {
            if self.history_mode {
                self.store
                    .private()
                    .history
                    .get(self.history_selected)
                    .map(|h| h.request.url.clone())
                    .unwrap_or_default()
            } else {
                match self.selected_node() {
                    Some(Node::Collection(name)) => name,
                    Some(Node::Request(index)) => self.workspace.requests[index].url.clone(),
                    None => String::new(),
                }
            }
        } else if let (Focus::Find, Some(find)) = (self.focus, &self.find) {
            copied(&find.query)
        } else {
            self.view.output.copy(self.response_tab)
        };
        if let Some(status) = self.clipboard.copy(content) {
            self.status = status.into();
        }
    }
}
