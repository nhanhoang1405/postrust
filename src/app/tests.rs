use super::{session::KEPT_RESPONSES, *};
fn sample() -> App {
    App::new(
        Workspace {
            name: "School API".into(),
            collections: vec!["Accounts".into(), "Orders".into(), "Empty folder".into()],
            requests: vec![
                Request {
                    name: "List accounts".into(),
                    collection: "Accounts".into(),
                    ..Request::default()
                },
                Request {
                    name: "Create account".into(),
                    collection: "Accounts".into(),
                    method: "POST".into(),
                    ..Request::default()
                },
                Request {
                    name: "List orders".into(),
                    collection: "Orders".into(),
                    ..Request::default()
                },
            ],
            ..Workspace::default()
        },
        WorkspaceFile::unsaved("/unused/workspace.json"),
    )
    .unwrap()
}
fn key(app: &mut App, code: KeyCode) {
    app.key(KeyEvent::new(code, M::NONE));
}
fn ctrl(app: &mut App, ch: char) {
    app.key(KeyEvent::new(KeyCode::Char(ch), M::CONTROL));
}
fn click_at(app: &mut App, rect: Rect) {
    app.mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: rect.x + 1,
        row: rect.y + rect.height / 2,
        modifiers: M::NONE,
    });
}
fn snapshot(terminal: &Terminal<ratatui::backend::TestBackend>) -> String {
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}
#[test]
fn rendered_controls_fit_and_remain_aligned_at_supported_terminal_sizes() {
    let mut app = sample();
    std::fs::create_dir_all("target/ui-review").unwrap();
    for (width, height) in [
        (72, 26),
        (73, 26),
        (80, 26),
        (81, 26),
        (100, 30),
        (120, 40),
        (160, 48),
    ] {
        let mut terminal =
            Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        let screen = snapshot(&terminal);
        let (workspaces_label, environment_label) = if width >= 81 {
            ("F2 Workspaces", "F3 Environment")
        } else {
            ("F2 Spaces", "F3 Env.")
        };
        let collection_label = match width {
            140.. => "+ Collection ^G",
            116.. => "+ Coll ^G",
            _ => "+ Col ^G",
        };
        for label in [
            workspaces_label,
            environment_label,
            "^S Save",
            "F1 Help",
            "History",
            "+ Request ^N",
            collection_label,
            "Rename F7",
            "Delete",
            "Send F5",
            "Response body",
            "Response headers",
        ] {
            assert!(
                screen.contains(label),
                "Missing {label} at {width}x{height}:\n{screen}"
            );
        }
        assert!(!screen.contains("postrust / HTTP"));
        assert!(!screen.contains("Choose a collection"));
        assert!(!screen.contains("Unsaved"));
        assert!(screen.lines().nth(1).unwrap().contains("School API"));
        assert_eq!(app.field_rects[0].y, 0);
        assert_eq!(app.list_rect.bottom(), app.response_rect.bottom());
        assert_eq!(app.list_rect.bottom(), height - 3);
        let mut footer = screen.lines().skip(usize::from(height - 3));
        assert!(footer.next().unwrap().contains("↑↓ select · ←→ expand"));
        let button_row = footer.next().unwrap();
        assert!(button_row.contains("F6") && button_row.contains("F8 history"));
        assert!(button_row.contains(environment_label));
        let last_row = footer.next().unwrap();
        assert!(
            last_row.contains("Tab") && last_row.contains("^C/^V") && last_row.contains("^Q quit")
        );
        let buffer = terminal.backend().buffer();
        for (action, rect) in &app.hits {
            if matches!(
                action,
                Action::Workspace | Action::Environment | Action::Save | Action::Help
            ) {
                assert_eq!((rect.y, rect.height), (height - 3, 3));
                if matches!(action, Action::Help) {
                    assert_eq!(rect.right(), width);
                }
            }
            match action {
                Action::Focus(Focus::Send | Focus::Method)
                | Action::Workspace
                | Action::Environment
                | Action::Save
                | Action::Help
                | Action::Rename
                | Action::Delete
                | Action::Collections
                | Action::History => assert_centered_label(buffer, rect.inner(Margin::new(1, 1))),
                Action::NewRequest | Action::NewCollection => {
                    assert_eq!(rect.height, 3);
                    assert_eq!(rect.y, 3);
                    assert_eq!(buffer[(rect.x, rect.y)].symbol(), "┌");
                    assert_eq!(buffer[(rect.x, rect.bottom() - 1)].symbol(), "└");
                    assert_centered_label(buffer, rect.inner(Margin::new(1, 1)));
                }
                Action::RequestTab(_) | Action::ResponseTab(_) => {
                    assert_centered_label(buffer, *rect);
                }
                Action::Focus(_) => {}
            }
        }
        for row in [3, 6] {
            assert_eq!(buffer[(app.list_rect.x, row - 1)].symbol(), "└");
            assert_eq!(buffer[(app.list_rect.x, row)].symbol(), "┌");
        }
        for (i, (_, rect)) in app.hits.iter().enumerate() {
            assert!(rect.right() <= width && rect.bottom() <= height);
            for (_, other) in app.hits.iter().skip(i + 1) {
                assert_eq!(
                    rect.intersection(*other).area(),
                    0,
                    "Controls overlap at {width}x{height}: {rect:?} / {other:?}"
                );
            }
        }
        let send = app
            .hits
            .iter()
            .find(|(action, _)| matches!(action, Action::Focus(Focus::Send)))
            .unwrap()
            .1;
        assert_eq!(send.height, 3);
        assert_eq!(send.y, app.field_rects[2].y);
        assert_eq!(send.x, app.field_rects[2].right());
        assert_eq!(send.right(), width);
        assert_eq!(app.field_rects[2].height, 3);
        std::fs::write(
            format!("target/ui-review/workbench-{width}x{height}.txt"),
            screen,
        )
        .unwrap();
        app.dirty = true;
        app.status = "Saved workspace.json".into();
        terminal.draw(|f| app.draw(f)).unwrap();
        let screen = snapshot(&terminal);
        assert_eq!(
            screen.lines().nth(usize::from(height - 4)).unwrap().trim(),
            "Unsaved"
        );
        assert!(!screen.contains("Saved workspace.json"));
        assert_eq!(screen.matches("Unsaved").count(), 1);
        app.dirty = false;
        app.status.clear();
        app.open_dialog(DialogKind::Environment);
        terminal.draw(|f| app.draw(f)).unwrap();
        assert!(snapshot(&terminal).contains("Apply & save"));
        assert_eq!(app.dialog_buttons[0].height, 3);
        assert!(app.dialog_buttons[0].y >= app.dialog_rect.bottom());
        assert!(app.dialog_buttons[0].bottom() <= height - 3);
        for rect in &app.dialog_buttons {
            assert_centered_label(terminal.backend().buffer(), rect.inner(Margin::new(1, 1)));
        }
        std::fs::write(
            format!("target/ui-review/environment-{width}x{height}.txt"),
            snapshot(&terminal),
        )
        .unwrap();
        key(&mut app, KeyCode::Esc);
    }
}
#[test]
fn workbench_only_reserves_rows_for_visible_status() {
    let mut app = sample();
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(72, 26)).unwrap();
    for (status, rows) in [
        ("", 0),
        ("Request cancelled", 1),
        ("Save failed\nPermission denied", 2),
        (
            "Save failed: The workspace file could not be written to the selected directory",
            2,
        ),
    ] {
        app.status = status.into();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        assert_eq!(app.list_rect.bottom(), 23 - rows);
        assert_eq!(app.response_rect.bottom(), 23 - rows);
    }
}
#[test]
fn collection_button_shows_project_name_in_tree_and_history() {
    let mut app = sample();
    app.workspace.name = "世界世界世界世界世界世界".into();
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(72, 26)).unwrap();
    key(&mut app, KeyCode::F(8));
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let project_label_is_visible = |terminal: &Terminal<ratatui::backend::TestBackend>| {
        snapshot(terminal)
            .lines()
            .nth(1)
            .unwrap()
            .replace(' ', "")
            .contains("世界世界世…")
    };
    assert!(project_label_is_visible(&terminal));
    let collection_button = app
        .hits
        .iter()
        .find(|(action, _)| matches!(action, Action::Collections))
        .unwrap()
        .1;
    let history_button = app
        .hits
        .iter()
        .find(|(action, _)| matches!(action, Action::History))
        .unwrap()
        .1;
    assert_eq!(history_button.x, collection_button.right());
    let assert_active_border =
        |terminal: &Terminal<ratatui::backend::TestBackend>, active: Rect, inactive: Rect| {
            let buffer = terminal.backend().buffer();
            for (x, y) in [
                (active.x, active.y),
                (active.right() - 1, active.bottom() - 1),
            ] {
                assert_eq!(buffer[(x, y)].fg, ACCENT);
            }
            assert_ne!(buffer[(inactive.x, inactive.y)].fg, ACCENT);
            assert_eq!(
                buffer[(collection_button.right() - 1, collection_button.y)].symbol(),
                "┐"
            );
            assert_eq!(buffer[(history_button.x, history_button.y)].symbol(), "┌");
        };
    assert_active_border(&terminal, history_button, collection_button);
    click_at(&mut app, collection_button);
    assert!(!app.history_mode);
    key(&mut app, KeyCode::Up);
    terminal.draw(|frame| app.draw(frame)).unwrap();
    assert!(project_label_is_visible(&terminal));
    assert_active_border(&terminal, collection_button, history_button);
}
#[test]
fn tree_expands_collapses_and_preserves_drafts_when_navigating() {
    let mut app = sample();
    assert_eq!(app.rows().len(), 6);
    key(&mut app, KeyCode::Up);
    assert_eq!(
        app.selected_node(),
        Some(Node::Collection("Accounts".into()))
    );
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.rows().len(), 4);
    key(&mut app, KeyCode::Right);
    assert_eq!(app.rows().len(), 6);
    key(&mut app, KeyCode::Down);
    assert_eq!(app.current, 0);
    app.focus = Focus::Editor;
    app.tab = 2;
    app.paste("draft body 🌍");
    app.focus = Focus::Requests;
    key(&mut app, KeyCode::Down);
    assert_eq!(app.current, 1);
    key(&mut app, KeyCode::Up);
    assert_eq!(value(&app.fields[5]), "draft body 🌍");
    key(&mut app, KeyCode::Left);
    assert_eq!(
        app.selected_node(),
        Some(Node::Collection("Accounts".into()))
    );
}
#[test]
fn collection_dialogs_create_rename_move_and_confirm_deletion() {
    let mut app = sample();
    ctrl(&mut app, 'g');
    app.paste("Payments");
    key(&mut app, KeyCode::Enter);
    assert!(app.workspace.collections.contains(&"Payments".into()));
    assert_eq!(
        app.selected_node(),
        Some(Node::Collection("Payments".into()))
    );
    ctrl(&mut app, 'n');
    assert_eq!(value(&app.fields[1]), "Payments");
    key(&mut app, KeyCode::F(7));
    app.paste("Billing");
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.workspace.requests[3].collection, "Billing");
    assert_eq!(value(&app.fields[1]), "Billing");
    app.focus = Focus::Collection;
    key(&mut app, KeyCode::Enter);
    app.dialog.as_mut().unwrap().selected = 1;
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.workspace.requests[3].collection, "Orders");
    app.tree_selected = app
        .rows()
        .iter()
        .position(|n| *n == Node::Collection("Orders".into()))
        .unwrap();
    app.focus = Focus::Requests;
    key(&mut app, KeyCode::Delete);
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.workspace.requests.len(), 4);
    key(&mut app, KeyCode::Delete);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.workspace.requests.len(), 2);
    assert!(!app.workspace.collections.contains(&"Orders".into()));
    assert!(app.workspace.collections.contains(&"Billing".into()));
}
#[test]
fn mouse_collection_and_request_controls_match_the_rendered_tree() {
    let mut app = sample();
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    let list = app.list_rect;
    click_at(&mut app, Rect::new(list.x, list.y + 2, list.width, 1));
    assert_eq!(app.current, 0);
    app.mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: list.x + 2,
        row: list.y + 1,
        modifiers: M::NONE,
    });
    assert!(app.collapsed.contains("Accounts"));
    terminal.draw(|f| app.draw(f)).unwrap();
    let new = app
        .hits
        .iter()
        .find(|(a, _)| matches!(a, Action::NewCollection))
        .unwrap()
        .1;
    click_at(&mut app, new);
    assert!(matches!(
        app.dialog.as_ref().unwrap().kind,
        DialogKind::NewCollection
    ));
    app.paste("Mouse folder");
    terminal.draw(|f| app.draw(f)).unwrap();
    let apply = app.dialog_buttons[0];
    click_at(&mut app, apply);
    assert!(app.workspace.collections.contains(&"Mouse folder".into()));
}
#[test]
fn workspace_environment_validates_and_dialog_errors_are_visible() {
    let mut app = sample();
    key(&mut app, KeyCode::F(3));
    ctrl(&mut app, 'a');
    app.paste("invalid");
    ctrl(&mut app, 's');
    assert!(app.dialog.is_some());
    assert!(app.workspace.environment.0.contains_key("base_url"));
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 26)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    assert!(snapshot(&terminal).contains("Cannot apply"));
    key(&mut app, KeyCode::Esc);
    ctrl(&mut app, 'g');
    app.paste("Accounts");
    key(&mut app, KeyCode::Enter);
    assert!(
        app.dialog
            .as_ref()
            .unwrap()
            .error
            .contains("already exists")
    );
}
#[test]
fn workspace_switch_guard_preserves_dialog_drafts_when_cancelled() {
    let mut app = sample();
    key(&mut app, KeyCode::F(3));
    ctrl(&mut app, 'a');
    app.paste("{\"token\":\"draft\"}");
    ctrl(&mut app, 'w');
    assert!(matches!(
        app.dialog.as_ref().unwrap().kind,
        DialogKind::Leave(true)
    ));
    ctrl(&mut app, 'w');
    key(&mut app, KeyCode::Esc);
    assert_eq!(
        value(&app.dialog.as_ref().unwrap().editor),
        "{\"token\":\"draft\"}"
    );
    assert!(!app.should_leave());
    ctrl(&mut app, 'w');
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Enter);
    assert!(app.should_leave());
    assert!(!app.should_quit());
}
#[test]
fn saving_when_leaving_does_not_confirm_pending_deletion() {
    let mut app = sample();
    let dir = std::env::temp_dir().join(format!("postrust-leave-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("workspace.json");
    app.file = WorkspaceFile::unsaved(&path);
    app.tree_selected = 0;
    app.delete();
    ctrl(&mut app, 'w');
    key(&mut app, KeyCode::Char('s'));
    assert!(app.should_leave());
    let saved = WorkspaceFile::open(&path).unwrap().0;
    assert_eq!(saved.requests.len(), 3);
    assert!(saved.collections.contains(&"Accounts".into()));
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn deleting_every_collection_keeps_an_empty_usable_workspace() {
    let mut app = sample();
    while !app.workspace.collections.is_empty() {
        app.tree_selected = 0;
        app.delete();
        key(&mut app, KeyCode::Enter);
    }
    assert!(app.workspace.requests.is_empty());
    assert!(!app.has_request());
    ctrl(&mut app, 'n');
    assert!(app.has_request());
    assert_eq!(app.workspace.collections.len(), 1);
}
#[test]
fn tab_navigation_has_only_five_stops_and_skips_action_buttons() {
    let mut app = sample();
    for expected in [
        Focus::Method,
        Focus::Url,
        Focus::Editor,
        Focus::Response,
        Focus::Requests,
    ] {
        key(&mut app, KeyCode::Tab);
        assert_eq!(app.focus, expected);
    }
    for expected in [
        Focus::Response,
        Focus::Editor,
        Focus::Url,
        Focus::Method,
        Focus::Requests,
    ] {
        app.key(KeyEvent::new(KeyCode::BackTab, M::SHIFT));
        assert_eq!(app.focus, expected);
    }
    app.focus = Focus::Name;
    key(&mut app, KeyCode::Tab);
    assert_eq!(app.focus, Focus::Method);
    app.focus = Focus::Collection;
    app.key(KeyEvent::new(KeyCode::BackTab, M::SHIFT));
    assert_eq!(app.focus, Focus::Requests);
    app.focus = Focus::Send;
    key(&mut app, KeyCode::Tab);
    assert_eq!(app.focus, Focus::Editor);
}
#[test]
fn direct_request_tab_shortcuts_focus_the_editor_without_changing_text() {
    let mut app = sample();
    for origin in FOCUS {
        for (tab, digit) in ['1', '2', '3', '4'].iter().enumerate() {
            app.focus = origin;
            app.key(KeyEvent::new(KeyCode::Char(*digit), M::ALT));
            assert_eq!(app.tab, tab);
            assert_eq!(app.focus, Focus::Editor);
        }
    }
    let before = app.draft();
    key(&mut app, KeyCode::F(4));
    assert_eq!(app.tab, 0);
    app.key(KeyEvent::new(KeyCode::F(4), M::SHIFT));
    assert_eq!(app.tab, 3);
    assert_eq!(app.draft(), before);
}
#[test]
fn output_mouse_selection_copies_only_selected_text_into_the_request() {
    let mut app = sample();
    app.view.response.body = "response 世界\nsecond line".into();
    app.view.response.headers = "x-token: value".into();
    app.view
        .output
        .set(&app.view.response.body, &app.view.response.headers);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    let rect = app.response_rect;
    app.mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: rect.x + 1,
        row: rect.y + 1,
        modifiers: M::NONE,
    });
    app.mouse(MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: rect.x + 9,
        row: rect.y + 1,
        modifiers: M::NONE,
    });
    app.mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: rect.x + 9,
        row: rect.y + 1,
        modifiers: M::NONE,
    });
    assert_eq!(app.focus, Focus::Response);
    ctrl(&mut app, 'c');
    assert_eq!(app.clipboard.paste().unwrap(), "response");
    app.paste("cannot modify output");
    key(&mut app, KeyCode::Delete);
    key(&mut app, KeyCode::Backspace);
    assert!(!app.dirty);
    assert_eq!(app.view.output.copy(0), "response");
    app.key(KeyEvent::new(KeyCode::Char('3'), M::ALT));
    ctrl(&mut app, 'v');
    assert_eq!(value(&app.fields[5]), "response");
    key(&mut app, KeyCode::F(6));
    assert_eq!(app.focus, Focus::Response);
    ctrl(&mut app, 'a');
    ctrl(&mut app, 'c');
    assert_eq!(app.clipboard.paste().unwrap(), "x-token: value");
}
#[test]
fn keyboard_clipboard_select_all_and_undo_keep_unicode() {
    let mut app = sample();
    app.focus = Focus::Url;
    app.fields[2] = text("https://example.com/世界");
    ctrl(&mut app, 'a');
    ctrl(&mut app, 'c');
    app.paste("replacement");
    assert_eq!(value(&app.fields[2]), "replacement");
    ctrl(&mut app, 'a');
    ctrl(&mut app, 'v');
    assert_eq!(value(&app.fields[2]), "https://example.com/世界");
    ctrl(&mut app, 'z');
    ctrl(&mut app, 'z');
    assert_eq!(value(&app.fields[2]), "replacement");
    ctrl(&mut app, 'y');
    ctrl(&mut app, 'y');
    assert_eq!(value(&app.fields[2]), "https://example.com/世界");
}
#[test]
fn clicking_footer_does_not_activate_a_previously_focused_button() {
    let mut app = sample();
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    app.focus = Focus::Send;
    app.mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 5,
        row: 39,
        modifiers: M::NONE,
    });
    assert!(app.flight.is_none());
}
#[tokio::test]
async fn request_cancellation_leaves_ui_responsive() {
    let mut app = sample();
    app.fields[2] = text("http://127.0.0.1:1");
    app.send();
    assert!(app.flight.is_some());
    key(&mut app, KeyCode::Tab);
    key(&mut app, KeyCode::Esc);
    assert!(app.flight.is_none());
    assert_eq!(app.status, "Request cancelled");
}
async fn finish(app: &mut App) {
    for _ in 0..500 {
        app.poll().await;
        if app.flight.is_none() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("The request did not finish");
}
/// Answers one request per body and returns the base URL.
async fn serve(bodies: &'static [&'static str]) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        for body in bodies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 65536];
            let _ = socket.read(&mut request).await.unwrap();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            socket.write_all(head.as_bytes()).await.unwrap();
            socket.write_all(body.as_bytes()).await.unwrap();
        }
    });
    format!("http://{address}")
}
fn temporary(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("postrust-app-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
#[tokio::test]
async fn each_request_keeps_its_own_response_and_undo_history() {
    let mut app = sample();
    let url = serve(&[r#"{"from":"first"}"#, r#"{"from":"second"}"#]).await;
    app.focus = Focus::Url;
    app.fields[2] = text(&url);
    key(&mut app, KeyCode::End);
    app.paste("/edited");
    app.send();
    finish(&mut app).await;
    assert!(app.view.output.copy(0).contains("first"));
    app.select_request(1);
    assert_eq!(app.view.output.copy(0), "");
    assert_eq!(app.view.label, "No request sent");
    app.fields[2] = text(&url);
    app.send();
    // The answer belongs to the request that was sent, not to the one on screen.
    app.select_request(2);
    finish(&mut app).await;
    assert_eq!(app.view.output.copy(0), "");
    assert!(app.status.starts_with("Create account: 200 OK"));
    app.select_request(1);
    assert!(app.view.output.copy(0).contains("second"));
    app.select_request(0);
    assert!(app.view.output.copy(0).contains("first"));
    app.focus = Focus::Url;
    let edited = value(&app.fields[2]);
    ctrl(&mut app, 'z');
    assert_ne!(value(&app.fields[2]), edited);
}
#[test]
fn only_recent_responses_are_kept_in_memory() {
    let mut app = sample();
    for index in 0..KEPT_RESPONSES + 5 {
        app.add_request(Request {
            name: format!("Request {index}"),
            ..Request::default()
        });
        app.view.response.body = "body".into();
    }
    app.park();
    app.open_request(0);
    let kept: Vec<_> = app
        .slots
        .iter()
        .filter_map(|slot| slot.session.as_ref())
        .map(|session| !session.view.response.body.is_empty())
        .collect();
    assert_eq!(kept.iter().filter(|kept| **kept).count(), KEPT_RESPONSES);
    assert!(kept.last().unwrap());
}
#[test]
fn deleting_another_collection_keeps_the_request_being_edited() {
    let mut app = sample();
    app.select_request(2);
    app.focus = Focus::Url;
    app.paste("/draft");
    app.tree_selected = 0;
    app.delete();
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.workspace.requests.len(), 1);
    assert_eq!(value(&app.fields[0]), "List orders");
    assert!(value(&app.fields[2]).contains("/draft"));
    assert_eq!(app.selected_node(), Some(Node::Request(0)));
    ctrl(&mut app, 'z');
    assert!(!value(&app.fields[2]).contains("/draft"));
}
#[test]
fn renaming_a_collection_updates_requests_that_are_not_on_screen() {
    let mut app = sample();
    app.select_request(1);
    app.open_dialog(DialogKind::RenameCollection("Accounts".into()));
    app.dialog.as_mut().unwrap().editor.select_all();
    app.paste("People");
    key(&mut app, KeyCode::Enter);
    app.select_request(0);
    assert_eq!(value(&app.fields[1]), "People");
    app.select_request(2);
    assert_eq!(app.workspace.requests[0].collection, "People");
}
#[test]
fn a_file_changed_on_disk_asks_before_saving() {
    let dir = temporary("conflict");
    let path = dir.join("workspace.json");
    let mut app = sample();
    app.file = WorkspaceFile::create(&app.workspace, &path).unwrap();
    app.select_request(2);
    let change = |name: &str| {
        let (mut workspace, mut file) = WorkspaceFile::open(&path).unwrap();
        workspace.add_collection(name).unwrap();
        file.save(&workspace, false).unwrap();
    };
    let on_disk = |name: &str| {
        let (workspace, _) = WorkspaceFile::open(&path).unwrap();
        workspace.collections.contains(&name.to_string())
    };
    change("Theirs");
    app.new_request(false);
    ctrl(&mut app, 's');
    assert!(matches!(
        app.dialog.as_ref().unwrap().kind,
        DialogKind::Conflict(None)
    ));
    for (width, height) in [(72, 26), (120, 40)] {
        let mut terminal =
            Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        let screen = snapshot(&terminal);
        for label in ["Reload", "Overwrite", "Cancel", "Esc: Cancel"] {
            assert!(screen.contains(label), "Missing {label}:\n{screen}");
        }
    }
    // Enter must not discard anybody's work by default.
    key(&mut app, KeyCode::Enter);
    assert!(app.dialog.is_none() && app.dirty);
    assert!(on_disk("Theirs"));
    ctrl(&mut app, 's');
    key(&mut app, KeyCode::Char('o'));
    assert!(!app.dirty);
    assert!(!on_disk("Theirs"));
    change("Theirs again");
    app.select_request(2);
    app.dirty = true;
    ctrl(&mut app, 's');
    key(&mut app, KeyCode::Char('r'));
    assert!(!app.dirty);
    assert!(app.workspace.collections.contains(&"Theirs again".into()));
    assert_eq!(value(&app.fields[0]), "List orders");
    // Leaving continues after the conflict is resolved.
    change("Theirs once more");
    app.dirty = true;
    ctrl(&mut app, 'w');
    key(&mut app, KeyCode::Char('s'));
    assert!(!app.should_leave());
    key(&mut app, KeyCode::Char('o'));
    assert!(app.should_leave());
    std::fs::remove_dir_all(dir).unwrap();
}
