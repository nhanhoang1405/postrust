use crossterm::event::{KeyCode, KeyEvent, KeyModifiers as M};
use ratatui::{prelude::*, widgets::*};
use ratatui_textarea::{CursorMove, TextArea};
use std::borrow::Cow;
pub const ACCENT: Color = Color::Rgb(96, 215, 174);
pub const MUTED: Color = Color::Rgb(140, 155, 175);
pub const DANGER: Color = Color::LightRed;
pub const CANVAS: Color = Color::Rgb(18, 23, 32);
pub const HIGHLIGHT: Color = Color::Rgb(230, 190, 100);
pub fn panel(title: impl Into<String>, active: bool) -> Block<'static> {
    Block::bordered()
        .title(title.into())
        .border_style(Style::default().fg(if active {
            ACCENT
        } else {
            Color::Rgb(55, 69, 85)
        }))
}
pub fn text(value: &str) -> TextArea<'static> {
    let mut field = TextArea::from(value.split('\n').map(str::to_owned).collect::<Vec<_>>());
    field.set_cursor_line_style(Style::default());
    field.set_selection_style(Style::default().fg(Color::White).bg(Color::Rgb(40, 87, 78)));
    field
}
pub fn value(field: &TextArea<'_>) -> String {
    field.lines().join("\n")
}
pub fn selected() -> Style {
    Style::default().fg(CANVAS).bg(ACCENT).bold()
}
pub fn button(frame: &mut Frame, label: &str, rect: Rect, active: bool) {
    frame.render_widget(
        Paragraph::new(label)
            .alignment(Alignment::Center)
            .block(panel("", active)),
        rect,
    );
}
pub fn fit_label(label: &str, width: usize) -> Cow<'_, str> {
    if width == 0 {
        return Cow::Borrowed("");
    }
    let label_span = Span::raw(label);
    if label_span.width() <= width {
        return Cow::Borrowed(label);
    }
    let mut shortened = String::new();
    let mut remaining = width - 1;
    for grapheme in label_span.styled_graphemes(Style::default()) {
        let width = Span::raw(grapheme.symbol).width();
        if width > remaining {
            break;
        }
        shortened.push_str(grapheme.symbol);
        remaining -= width;
    }
    shortened.push('…');
    Cow::Owned(shortened)
}
/// `show_cursor` keeps the cursor visible while another control has the focus.
pub fn field(
    frame: &mut Frame,
    editor: &mut TextArea<'_>,
    title: &str,
    rect: Rect,
    active: bool,
    show_cursor: bool,
) {
    editor.set_block(panel(title, active));
    editor.set_cursor_style(if active || show_cursor {
        Style::default().reversed()
    } else {
        Style::default()
    });
    frame.render_widget(&*editor, rect);
}
pub fn edit(editor: &mut TextArea<'_>, key: KeyEvent) -> bool {
    if key.modifiers.contains(M::CONTROL) {
        match key.code {
            KeyCode::Char('a') => {
                editor.select_all();
                return false;
            }
            KeyCode::Char('z') => return editor.undo(),
            KeyCode::Char('y') => return editor.redo(),
            _ => {}
        }
    }
    editor.input(key)
}
pub fn copied(editor: &TextArea<'_>) -> String {
    let Some((start, end)) = editor.selection_range().filter(|(s, e)| s != e) else {
        return value(editor);
    };
    (start.0..=end.0)
        .map(|row| {
            let from = if row == start.0 { start.1 } else { 0 };
            let count = if row == end.0 {
                end.1.saturating_sub(from)
            } else {
                usize::MAX
            };
            editor.lines()[row]
                .chars()
                .skip(from)
                .take(count)
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn click(editor: &mut TextArea<'_>, rect: Rect, point: Position) {
    let inner = rect.inner(Margin::new(1, 1));
    if !inner.contains(point) {
        return;
    }
    let (top, left) = editor.scroll_offset();
    let cursor = editor.screen_to_data(
        (top + point.y - inner.y) as usize,
        (left + point.x - inner.x) as usize,
    );
    editor.move_cursor(CursorMove::Jump(
        cursor.0.min(u16::MAX as usize) as u16,
        cursor.1.min(u16::MAX as usize) as u16,
    ));
}
pub fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let w = width.min(area.width);
    let h = height.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

#[cfg(test)]
pub(crate) fn assert_centered_label(buffer: &Buffer, area: Rect) {
    let row = area.y + area.height / 2;
    let label = (area.x..area.right())
        .map(|column| buffer[(column, row)].symbol())
        .collect::<String>();
    let left = label.len() - label.trim_start().len();
    let right = label.len() - label.trim_end().len();
    assert!(!label.trim().is_empty(), "Missing label in {area:?}");
    assert!(left >= 1 && right >= 1, "Label needs padding: {label:?}");
    assert!(left.abs_diff(right) <= 1, "Label is off-center: {label:?}");
}
