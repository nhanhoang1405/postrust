//! Finding text in the response panel.
use super::*;

/// The find bar. Matches belong to the response pane being searched.
#[derive(Default)]
pub(super) struct Find {
    pub(super) query: TextArea<'static>,
    pub(super) rect: Rect,
}
impl App {
    pub(super) fn open_find(&mut self) {
        let mut find = self.find.take().unwrap_or_else(|| Find {
            query: text(""),
            ..Find::default()
        });
        find.query.select_all();
        self.find = Some(find);
        self.focus = Focus::Find;
    }
    pub(super) fn close_find(&mut self) {
        self.find = None;
        self.focus = Focus::Response;
    }
    /// Highlights the query in the pane on screen, which can change at any time.
    pub(super) fn refresh_find(&mut self) {
        let query = self.find.as_ref().map(|find| value(&find.query));
        self.view
            .output
            .search(self.response_tab, &query.unwrap_or_default());
    }
    pub(super) fn find_key(&mut self, key: KeyEvent) {
        let back = key.modifiers.contains(M::SHIFT);
        match key.code {
            KeyCode::Enter | KeyCode::Down | KeyCode::Up => {
                let back = key.code == KeyCode::Up || key.code == KeyCode::Enter && back;
                self.refresh_find();
                self.view.output.step(self.response_tab, back);
            }
            _ => {
                if let Some(find) = &mut self.find {
                    let before = value(&find.query);
                    edit(&mut find.query, key);
                    if value(&find.query) != before {
                        self.find_from_cursor();
                    }
                }
            }
        }
    }
    /// Shows the first match at or after the cursor while the query is typed.
    pub(super) fn find_from_cursor(&mut self) {
        self.refresh_find();
        self.view.output.settle(self.response_tab);
    }
    pub(super) fn draw_find(&mut self, frame: &mut Frame, area: Rect) {
        let (position, total) = self.view.output.matches(self.response_tab);
        let Some(find) = &mut self.find else {
            return;
        };
        let active = self.focus == Focus::Find;
        let count = if value(&find.query).is_empty() {
            "Enter next · Esc close".into()
        } else if total == 0 {
            "No matches".into()
        } else {
            format!("{position}/{total} · ↑↓")
        };
        let [label, query, info] = Layout::horizontal([
            Constraint::Length(7),
            Constraint::Fill(1),
            Constraint::Length(Line::from(count.as_str()).width() as u16 + 2),
        ])
        .areas(area);
        frame.render_widget(
            Paragraph::new(" Find: ").style(if active { selected() } else { Style::default() }),
            label,
        );
        find.query.remove_block();
        find.query.set_cursor_style(if active {
            Style::default().reversed()
        } else {
            Style::default()
        });
        frame.render_widget(&find.query, query);
        find.rect = query;
        frame.render_widget(
            Paragraph::new(count)
                .alignment(Alignment::Right)
                .style(Style::default().fg(MUTED)),
            info,
        );
        self.hits.push((Action::Focus(Focus::Find), area));
    }
}
