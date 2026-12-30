use crate::ui::{self, CANVAS, HIGHLIGHT, copied, text};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers as M};
use ratatui::prelude::*;
use ratatui_textarea::{CursorMove, TextArea};

/// Text selection and scrolling without exposing editing commands to responses.
pub struct Output {
    panes: [TextArea<'static>; 2],
    searches: [Search; 2],
}
/// Every match in a pane, as line and character positions in reading order.
#[derive(Default)]
struct Search {
    query: String,
    matches: Vec<(usize, usize)>,
}
impl Default for Output {
    fn default() -> Self {
        let mut output = Self {
            panes: [text(""), text("")],
            searches: Default::default(),
        };
        output.set("", "");
        for pane in &mut output.panes {
            pane.set_placeholder_text("Send a request to inspect its response.");
        }
        output
    }
}
impl Output {
    pub fn set(&mut self, body: &str, headers: &str) {
        self.panes = [text(body), text(headers)];
        self.searches = Default::default();
        self.panes[0].set_placeholder_text("The response has no body.");
        self.panes[1].set_placeholder_text("There are no headers to show.");
    }
    pub fn copy(&self, tab: usize) -> String {
        copied(&self.panes[tab])
    }
    pub fn key(&mut self, tab: usize, key: KeyEvent) {
        let pane = &mut self.panes[tab];
        let shift = key.modifiers.contains(M::SHIFT);
        if key.modifiers.contains(M::CONTROL) && key.code == KeyCode::Char('a') {
            pane.select_all();
            return;
        }
        if key.modifiers.intersects(M::CONTROL | M::ALT) && !shift {
            let movement = match key.code {
                KeyCode::Up => Some((-10, 0)),
                KeyCode::Down => Some((10, 0)),
                KeyCode::Left => Some((0, -10)),
                KeyCode::Right => Some((0, 10)),
                _ => None,
            };
            if let Some((rows, cols)) = movement {
                pane.scroll((rows, cols));
                return;
            }
        }
        match key.code {
            KeyCode::Left
            | KeyCode::Right
            | KeyCode::Up
            | KeyCode::Down
            | KeyCode::PageUp
            | KeyCode::PageDown => {
                pane.input(key);
            }
            KeyCode::Home | KeyCode::End => {
                if shift {
                    if !pane.is_selecting() {
                        pane.start_selection();
                    }
                } else {
                    pane.cancel_selection();
                }
                pane.move_cursor(if key.code == KeyCode::Home {
                    CursorMove::Top
                } else {
                    CursorMove::Bottom
                });
                if key.code == KeyCode::End {
                    pane.move_cursor(CursorMove::End);
                }
            }
            _ => {}
        }
    }
    /// Highlights plain text, ignoring case. An empty query clears the highlights.
    pub fn search(&mut self, tab: usize, query: &str) {
        let (pane, search) = (&mut self.panes[tab], &mut self.searches[tab]);
        if search.query == query {
            return;
        }
        search.query = query.into();
        search.matches.clear();
        let pattern = if query.is_empty() {
            String::new()
        } else {
            format!("(?i){}", regex::escape(query))
        };
        pane.set_search_style(Style::default().fg(CANVAS).bg(HIGHLIGHT));
        // An escaped query can still be too large to compile; it then matches nothing.
        if pane.set_search_pattern(&pattern).is_err() {
            let _ = pane.set_search_pattern("");
        }
        if let Some(pattern) = pane.search_pattern() {
            for (row, line) in pane.lines().iter().enumerate() {
                let mut counted = (0, 0);
                for found in pattern.find_iter(line) {
                    let column = counted.1 + line[counted.0..found.start()].chars().count();
                    counted = (found.start(), column);
                    search.matches.push((row, column));
                }
            }
        }
    }
    /// The number of the match at or before the cursor, and how many there are.
    pub fn matches(&self, tab: usize) -> (usize, usize) {
        let cursor = self.panes[tab].cursor();
        let matches = &self.searches[tab].matches;
        let position = matches.partition_point(|m| *m <= (cursor.0, cursor.1));
        (position.max(1).min(matches.len()), matches.len())
    }
    /// Moves to the next or previous match, wrapping around.
    pub fn step(&mut self, tab: usize, back: bool) {
        self.panes[tab].cancel_selection();
        if back {
            self.panes[tab].search_back(false);
        } else {
            self.panes[tab].search_forward(false);
        }
    }
    /// Moves to the match at the cursor, or the next one.
    pub fn settle(&mut self, tab: usize) {
        self.panes[tab].cancel_selection();
        self.panes[tab].search_forward(true);
    }
    pub fn scroll(&mut self, tab: usize, rows: i32, cols: i32) {
        self.panes[tab].scroll((
            rows.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
            cols.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
        ));
    }
    pub fn click(&mut self, tab: usize, rect: Rect, point: Position, start: bool) -> bool {
        if !rect.inner(Margin::new(1, 1)).contains(point) {
            return false;
        }
        let pane = &mut self.panes[tab];
        if start {
            pane.cancel_selection();
        }
        ui::click(pane, rect, point);
        if start {
            pane.start_selection();
        }
        true
    }
    pub fn draw(&mut self, frame: &mut Frame, tab: usize, rect: Rect, title: &str, active: bool) {
        let searching = !self.searches[tab].matches.is_empty();
        ui::field(frame, &mut self.panes[tab], title, rect, active, searching);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;
    use ratatui::backend::TestBackend;
    #[test]
    fn keyboard_selection_copies_unicode_and_output_cannot_be_edited() {
        let mut output = Output::default();
        output.set("Hello 世界\nsecond line", "x-test: value");
        output.key(0, KeyEvent::new(KeyCode::Right, M::SHIFT));
        output.key(0, KeyEvent::new(KeyCode::Right, M::SHIFT));
        assert_eq!(output.copy(0), "He");
        output.key(0, KeyEvent::new(KeyCode::Char('a'), M::CONTROL));
        assert_eq!(output.copy(0), "Hello 世界\nsecond line");
        for code in [
            KeyCode::Backspace,
            KeyCode::Delete,
            KeyCode::Enter,
            KeyCode::Char('x'),
            KeyCode::Char('v'),
            KeyCode::Char('z'),
        ] {
            output.key(0, KeyEvent::new(code, M::CONTROL));
            output.key(0, KeyEvent::new(code, M::NONE));
        }
        assert_eq!(output.copy(0), "Hello 世界\nsecond line");
        assert_eq!(output.copy(1), "x-test: value");
    }
    #[test]
    fn mouse_selection_maps_wide_characters_and_reverse_multiline_drags() {
        let mut output = Output::default();
        output.set("hello 世界\nsecond line", "x-test: value");
        let mut terminal = Terminal::new(TestBackend::new(50, 10)).unwrap();
        let rect = Rect::new(0, 0, 50, 10);
        terminal
            .draw(|frame| output.draw(frame, 0, rect, "Response", true))
            .unwrap();
        output.click(0, rect, Position::new(7, 1), true);
        output.click(0, rect, Position::new(11, 1), false);
        assert_eq!(output.copy(0), "世界");
        output.click(0, rect, Position::new(7, 2), true);
        output.click(0, rect, Position::new(7, 1), false);
        assert_eq!(output.copy(0), "世界\nsecond");
        output.key(1, KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        output.key(1, KeyEvent::new(KeyCode::End, KeyModifiers::SHIFT));
        assert_eq!(output.copy(1), "x-test: value");
    }
    #[test]
    fn search_ignores_case_counts_matches_and_wraps() {
        let mut output = Output::default();
        output.set("Token a.b\n世界 token TOKEN\nend", "x-token: 1");
        output.search(0, "token");
        assert_eq!(output.matches(0), (1, 3));
        output.settle(0);
        let at = |output: &Output| {
            let cursor = output.panes[0].cursor();
            (cursor.0, cursor.1)
        };
        for expected in [((1, 3), 2), ((1, 9), 3), ((0, 0), 1)] {
            output.step(0, false);
            assert_eq!((at(&output), output.matches(0).0), expected);
        }
        output.step(0, true);
        assert_eq!(output.matches(0), (3, 3));
        // Queries are plain text, not patterns.
        output.search(0, "a.b");
        assert_eq!(output.matches(0).1, 1);
        output.search(0, "(");
        assert_eq!(output.matches(0), (0, 0));
        output.search(1, "token");
        assert_eq!(output.matches(1).1, 1);
        output.set("nothing", "");
        assert_eq!(output.matches(0), (0, 0));
    }
    #[test]
    fn selection_tracks_scrolled_viewport_and_new_response_clears_it() {
        let mut output = Output::default();
        output.set(
            &(0..40)
                .map(|i| format!("row {i:02} value"))
                .collect::<Vec<_>>()
                .join("\n"),
            "header: old",
        );
        let mut terminal = Terminal::new(TestBackend::new(30, 8)).unwrap();
        let rect = Rect::new(0, 0, 30, 8);
        terminal
            .draw(|f| output.draw(f, 0, rect, "Response", true))
            .unwrap();
        output.scroll(0, 10, 0);
        terminal
            .draw(|f| output.draw(f, 0, rect, "Response", true))
            .unwrap();
        let offset = output.panes[0].scroll_offset().0;
        assert!(offset > 0);
        output.click(0, rect, Position::new(1, 1), true);
        output.click(0, rect, Position::new(7, 1), false);
        assert_eq!(output.copy(0), format!("row {offset:02}"));
        output.set("fresh response", "header: new");
        assert_eq!(output.copy(0), "fresh response");
        assert_eq!(output.copy(1), "header: new");
    }
}
