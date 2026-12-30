//! Workbench layout and rendering.
use super::*;

pub(super) const TABS: [&str; 5] = ["Params", "Headers", "Body", "Auth", "Capture"];
pub(super) const FIELDS: [&str; 8] = [
    " Request name ",
    " Collection ",
    " URL ",
    " Params · key=value ",
    " Headers · Name: value ",
    " Body · raw text / JSON ",
    " Bearer token ",
    " Capture · variable = field.path or header:Name ",
];
impl App {
    pub(super) fn draw_button(
        &mut self,
        frame: &mut Frame,
        label: &str,
        rect: Rect,
        action: Action,
        active: bool,
    ) {
        button(frame, label, rect, active);
        self.hits.push((action, rect));
    }
    pub(super) fn draw_field(&mut self, frame: &mut Frame, index: usize, rect: Rect, focus: Focus) {
        let title = if index == 5 && multipart::is_form_request(&value(&self.fields[4])) {
            " Body · form: name=value or name=@file "
        } else {
            FIELDS[index]
        };
        field(
            frame,
            &mut self.fields[index],
            title,
            rect,
            self.focus == focus,
            false,
        );
        self.field_rects[index] = rect;
        self.hits.push((Action::Focus(focus), rect));
    }
    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        self.hits.clear();
        self.field_rects.fill(Rect::default());
        self.list_rect = Rect::default();
        self.response_rect = Rect::default();
        self.dialog_buttons.clear();
        self.dialog_list = Rect::default();
        self.dialog_rect = Rect::default();
        if area.width < 72 || area.height < 26 {
            frame.render_widget(
                Paragraph::new("Resize to at least 72 × 26. Ctrl+Q quits."),
                area,
            );
            if self.dialog.is_some() {
                self.draw_dialog(frame, area);
            }
            return;
        }
        let status = if !self.dirty {
            Text::from(self.status.as_str())
        } else if self.status.is_empty() || self.status.starts_with("Saved ") {
            Text::from("Unsaved")
        } else {
            Text::from(format!("Unsaved · {}", self.status))
        };
        let status_rows = if status.width() == 0 {
            0
        } else if status.height() == 1 && status.width() <= usize::from(area.width - 2) {
            1
        } else {
            2
        };
        let regions = Layout::vertical([
            Constraint::Min(18),
            Constraint::Length(status_rows),
            Constraint::Length(3),
        ])
        .split(area);
        if status_rows != 0 {
            frame.render_widget(
                Paragraph::new(status)
                    .wrap(Wrap { trim: false })
                    .style(Style::default().fg(MUTED)),
                regions[1].inner(Margin::new(1, 0)),
            );
        }
        let columns = Layout::horizontal([
            Constraint::Length((area.width / 4).clamp(28, 36)),
            Constraint::Min(44),
        ])
        .split(regions[0]);
        self.draw_tree(frame, columns[0]);
        if self.has_request() {
            self.draw_request(frame, columns[1]);
        } else {
            frame.render_widget(
                Paragraph::new("No request selected").block(panel(" Request ", false)),
                columns[1],
            );
        }
        let (workspaces, environment) = if area.width >= 81 {
            (("F2 Workspaces", 17), ("F3 Environment", 18))
        } else {
            (("F2 Spaces", 13), ("F3 Env.", 11))
        };
        let footer = Layout::horizontal([
            Constraint::Min(24),
            Constraint::Length(workspaces.1),
            Constraint::Length(environment.1),
            Constraint::Length(11),
            Constraint::Length(11),
        ])
        .split(regions[2]);
        let info = footer[0].inner(Margin::new(1, 0));
        let width = usize::from(info.width);
        let fit = |options: &[&'static str]| {
            options
                .iter()
                .copied()
                .map(Line::from)
                .find(|line| line.width() <= width)
                .unwrap_or_default()
        };
        let shortcuts = [
            fit(&[
                "↑↓ select · ←→ expand · Enter open",
                "↑↓ select · ←→ expand",
            ]),
            fit(&[
                "F4 editor tabs · F6 response · ^F find · F8 history",
                "F6 output · F8 history",
            ]),
            fit(&[
                "Tab focus · Alt+1–5 tabs · ^C/^V copy/paste · ^Q quit",
                "Tab · ^C/^V · ^Q quit",
            ]),
        ];
        frame.render_widget(
            Paragraph::new(Vec::from(shortcuts)).style(Style::default().fg(MUTED)),
            info,
        );
        for (i, label, action) in [
            (1, workspaces.0, Action::Workspace),
            (2, environment.0, Action::Environment),
            (3, "^S Save", Action::Save),
            (4, "F1 Help", Action::Help),
        ] {
            self.draw_button(frame, label, footer[i], action, false);
        }
        if self.dialog.is_some() {
            self.draw_dialog(
                frame,
                Rect {
                    height: regions[2].y - area.y,
                    ..area
                },
            );
        }
    }
    pub(super) fn draw_tree_buttons(&mut self, frame: &mut Frame, area: Rect) {
        let [tabs, create, manage] = Layout::vertical([Constraint::Length(3); 3]).areas(area);
        let columns = Layout::horizontal([
            Constraint::Length(area.width.saturating_sub(19).max(16)),
            Constraint::Fill(1),
        ]);
        let [project_button, history] = columns.areas(tabs);
        let [request, collection] = columns.areas(create);
        let [rename, delete] = columns.areas(manage);
        let collection_label = match collection.width {
            19.. => "+ Collection ^G",
            13.. => "+ Coll ^G",
            _ => "+ Col ^G",
        };
        let project = self
            .workspace
            .name
            .trim()
            .lines()
            .next()
            .unwrap_or("Collections");
        let label = fit_label(project, usize::from(project_button.width - 4)).into_owned();
        for (label, rect, action, active) in [
            (
                label.as_ref(),
                project_button,
                Action::Collections,
                !self.history_mode,
            ),
            ("History", history, Action::History, self.history_mode),
            ("+ Request ^N", request, Action::NewRequest, false),
            (collection_label, collection, Action::NewCollection, false),
            ("Rename F7", rename, Action::Rename, false),
            ("Delete", delete, Action::Delete, false),
        ] {
            self.draw_button(frame, label, rect, action, active);
        }
    }
    pub(super) fn draw_tree(&mut self, frame: &mut Frame, area: Rect) {
        let parts = Layout::vertical([Constraint::Length(9), Constraint::Min(6)]).split(area);
        self.draw_tree_buttons(frame, parts[0]);
        self.list_rect = parts[1];
        self.hits
            .push((Action::Focus(Focus::Requests), self.list_rect));
        let items: Vec<_> = if self.history_mode {
            self.store
                .private()
                .history
                .iter()
                .map(|h| ListItem::new(format!("{} {}", h.request.method, h.request.name)))
                .collect()
        } else {
            self.rows()
                .iter()
                .map(|node| match node {
                    Node::Collection(name) => {
                        let count = self
                            .workspace
                            .requests
                            .iter()
                            .filter(|r| r.collection == *name)
                            .count();
                        ListItem::new(format!(
                            "{} {name} ({count})",
                            if self.collapsed.contains(name) {
                                "▸"
                            } else {
                                "▾"
                            }
                        ))
                        .style(Style::default().fg(ACCENT))
                    }
                    Node::Request(index) => {
                        let request = if *index == self.current {
                            self.draft()
                        } else {
                            self.workspace.requests[*index].clone()
                        };
                        let branch = if self
                            .workspace
                            .requests
                            .iter()
                            .skip(index + 1)
                            .any(|r| r.collection == request.collection)
                        {
                            "├"
                        } else {
                            "└"
                        };
                        ListItem::new(format!("  {branch} {} {}", request.method, request.name))
                    }
                })
                .collect()
        };
        self.list_state.select(if items.is_empty() {
            None
        } else {
            Some(if self.history_mode {
                self.history_selected.min(items.len() - 1)
            } else {
                self.tree_selected.min(items.len() - 1)
            })
        });
        let title = if self.history_mode {
            " History · Enter restores "
        } else {
            " Request tree "
        };
        frame.render_stateful_widget(
            List::new(items)
                .block(panel(title, self.focus == Focus::Requests))
                .highlight_style(selected())
                .highlight_symbol("› "),
            self.list_rect,
            &mut self.list_state,
        );
    }
    pub(super) fn draw_request(&mut self, frame: &mut Frame, area: Rect) {
        let remaining = area.height.saturating_sub(8);
        let editor_h = (remaining * 45 / 100).max(4);
        let response_h = remaining.saturating_sub(editor_h);
        let parts = Layout::vertical([
            Constraint::Length(3),
            Constraint::Length(3),
            Constraint::Length(1),
            Constraint::Length(editor_h),
            Constraint::Length(1),
            Constraint::Length(response_h),
        ])
        .split(area);
        let environment_width = if area.width >= 60 { 20 } else { 13 };
        let [metadata, environment] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(environment_width)])
                .areas(parts[0]);
        let metadata = Layout::horizontal([Constraint::Percentage(52), Constraint::Percentage(48)])
            .split(metadata);
        self.draw_field(frame, 0, metadata[0], Focus::Name);
        self.draw_environment(frame, environment);
        frame.render_widget(
            Paragraph::new(format!("{} ▸", value(&self.fields[1]))).block(panel(
                if metadata[1].width >= 21 {
                    " Collection · move "
                } else {
                    " Collection "
                },
                self.focus == Focus::Collection,
            )),
            metadata[1],
        );
        self.hits
            .push((Action::Focus(Focus::Collection), metadata[1]));
        let url = Layout::horizontal([
            Constraint::Length(10),
            Constraint::Fill(1),
            Constraint::Length(13),
        ])
        .split(parts[1]);
        frame.render_widget(
            Paragraph::new(METHODS[self.method])
                .alignment(Alignment::Center)
                .block(panel(" Method ", self.focus == Focus::Method)),
            url[0],
        );
        self.hits.push((Action::Focus(Focus::Method), url[0]));
        self.draw_field(frame, 2, url[1], Focus::Url);
        self.draw_button(
            frame,
            if self.flight.is_some() {
                "Sending"
            } else {
                "Send F5"
            },
            url[2],
            Action::Focus(Focus::Send),
            self.focus == Focus::Send,
        );
        self.draw_tabs(frame, parts[2], true);
        self.draw_field(frame, self.tab + 3, parts[3], Focus::Editor);
        self.draw_tabs(frame, parts[4], false);
        let [response_area, find_area] = Layout::vertical([
            Constraint::Min(3),
            Constraint::Length(u16::from(self.find.is_some())),
        ])
        .areas(parts[5]);
        self.response_rect = response_area;
        self.refresh_find();
        self.hits
            .push((Action::Focus(Focus::Response), response_area));
        if self.find.is_some() {
            self.draw_find(frame, find_area);
        }
        let response = &self.view.response;
        let title = if !response.status.is_empty() {
            format!(
                " {} · {} ms · {}{} ",
                response.status,
                response.elapsed_ms,
                size_label(response.raw.size()),
                if response.raw.missing().is_some() {
                    " · INCOMPLETE"
                } else if response.raw.longer_than_preview() {
                    " · LIMITED"
                } else {
                    ""
                }
            )
        } else if let Some(flight) = &self.flight
            && flight.key == self.slots[self.current].key
        {
            format!(" {} · {} ", self.view.label, flight.describe())
        } else {
            format!(" {} ", self.view.label)
        };
        self.view.output.draw(
            frame,
            self.response_tab,
            response_area,
            &title,
            self.focus == Focus::Response,
        );
    }
    /// The environment that requests use, always visible above Send.
    fn draw_environment(&mut self, frame: &mut Frame, rect: Rect) {
        let (name, protected) = self.environment_name();
        let width = usize::from(rect.width.saturating_sub(2));
        let label = if protected { format!("! {name}") } else { name };
        let mut block = panel(" Env F9 ", false);
        let mut style = Style::default();
        if protected {
            style = style.fg(DANGER).bold();
            block = block.border_style(Style::default().fg(DANGER));
        }
        frame.render_widget(
            Paragraph::new(fit_label(&label, width).into_owned())
                .style(style)
                .block(block),
            rect,
        );
        self.hits.push((Action::PickEnvironment, rect));
    }
    /// One row of tabs followed by actions, each as wide as its label needs.
    pub(super) fn draw_tabs(&mut self, frame: &mut Frame, area: Rect, request: bool) {
        let mut cells: Vec<(String, Action, Option<bool>)> = vec![];
        if request {
            let numbered = area.width >= 48;
            for (i, label) in TABS.iter().enumerate() {
                let label = if numbered {
                    format!("{} {label}", i + 1)
                } else {
                    label.to_string()
                };
                cells.push((label, Action::RequestTab(i), Some(i == self.tab)));
            }
            if area.width >= 58 {
                cells.push(("curl ^E".into(), Action::Curl, None));
            }
        } else {
            let labels = if area.width >= 52 {
                ["Response body", "Response headers"]
            } else {
                ["Body", "Headers"]
            };
            for (i, label) in labels.into_iter().enumerate() {
                let active = Some(i == self.response_tab);
                cells.push((label.into(), Action::ResponseTab(i), active));
            }
            cells.push(("Find ^F".into(), Action::Find, None));
            cells.push(("Save ^O".into(), Action::SaveResponse, None));
        }
        let widths = cells
            .iter()
            .map(|(label, ..)| Constraint::Fill(label.len() as u16 + 2));
        let rects = Layout::horizontal(widths).split(area);
        for ((label, action, active), rect) in cells.into_iter().zip(rects.iter()) {
            let style = match active {
                Some(true) => selected(),
                Some(false) => Style::default().fg(MUTED),
                None => Style::default().fg(ACCENT),
            };
            frame.render_widget(
                Paragraph::new(label)
                    .alignment(Alignment::Center)
                    .style(style),
                *rect,
            );
            self.hits.push((action, *rect));
        }
    }
}
