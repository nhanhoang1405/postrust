use super::{
    environments::Part,
    session::{KEPT_FILES, KEPT_RESPONSES},
    *,
};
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
        Store::unsaved("/unused/workspace.json"),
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
            if width >= 81 { "Response body" } else { "Body" },
            if width >= 81 {
                "Response headers"
            } else {
                "Headers"
            },
            if width >= 100 { "curl ^E" } else { "Capture" },
            "Find ^F",
            "Save ^O",
            "Env F9",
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
                Action::RequestTab(_)
                | Action::ResponseTab(_)
                | Action::Find
                | Action::SaveResponse
                | Action::Curl => {
                    assert_centered_label(buffer, *rect);
                }
                Action::PickEnvironment => assert_eq!((rect.y, rect.right()), (0, width)),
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
        app.open_environments();
        terminal.draw(|f| app.draw(f)).unwrap();
        let screen = snapshot(&terminal);
        for label in [
            "All environments",
            "Local",
            "Team · saved in the workspace",
            "Private · only this machine",
            "+ Env ^G",
            "Rename F7",
            "Delete",
            "Protect ^P",
            "Apply & save",
            "Cancel",
        ] {
            assert!(
                screen.contains(label),
                "Missing {label} at {width}x{height}:\n{screen}"
            );
        }
        let rects = environment_editor(&mut app).hitboxes();
        for (i, rect) in rects.iter().enumerate() {
            assert_eq!(rect.height, 3);
            assert!(rect.bottom() <= height - 3 && rect.right() <= width);
            assert_centered_label(terminal.backend().buffer(), rect.inner(Margin::new(1, 1)));
            for other in rects.iter().skip(i + 1) {
                assert_eq!(rect.intersection(*other).area(), 0);
            }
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
/// The open F3 dialog.
fn environment_editor(app: &mut App) -> &mut EnvironmentEditor {
    match &mut app.dialog.as_mut().unwrap().kind {
        DialogKind::Environments(editor) => editor,
        _ => panic!("The environment dialog is not open"),
    }
}
#[test]
fn invalid_variables_are_explained_in_the_dialog_without_changing_anything() {
    let mut app = sample();
    let before = app.workspace.clone();
    for (source, message) in [
        ("invalid", "expected value"),
        ("{\"a\": {}}", "a: use text"),
        ("{\"a\": null}", "null only works in Private"),
        ("{\"{{a}}\": \"x\"}", "Invalid variable name"),
    ] {
        key(&mut app, KeyCode::F(3));
        key(&mut app, KeyCode::Tab);
        ctrl(&mut app, 'a');
        app.paste(source);
        environment_editor(&mut app).focus = Part::Cancel;
        environment_editor(&mut app).selected = 0;
        ctrl(&mut app, 's');
        // The box with the mistake is shown and focused.
        let editor = environment_editor(&mut app);
        assert_eq!((editor.selected, editor.focus), (1, Part::Team));
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        let screen = snapshot(&terminal);
        assert!(screen.contains("Local · Team:"), "{screen}");
        assert!(screen.contains(message), "{screen}");
        assert_eq!(app.workspace, before);
        key(&mut app, KeyCode::Esc);
        assert!(app.dialog.is_none());
    }
    ctrl(&mut app, 'g');
    app.paste("Accounts");
    key(&mut app, KeyCode::Enter);
    let error = &app.dialog.as_ref().unwrap().error;
    assert!(error.contains("already exists"));
}
/// An app whose workspace and private files are in a new directory.
fn stored(name: &str) -> (App, std::path::PathBuf) {
    let dir = temporary(name);
    let mut app = sample();
    app.store = Store::create(&app.workspace, &dir.join("workspace.json"), &dir).unwrap();
    (app, dir)
}
fn on_disk(app: &App) -> String {
    std::fs::read_to_string(app.store.path()).unwrap()
}
#[test]
fn environments_are_added_filled_in_switched_and_kept_out_of_the_workspace_file() {
    let (mut app, dir) = stored("environments");
    key(&mut app, KeyCode::F(3));
    ctrl(&mut app, 'g');
    app.paste("Local");
    key(&mut app, KeyCode::Enter);
    assert!(environment_editor(&mut app).selected == 1, "duplicate name");
    ctrl(&mut app, 'a');
    app.paste("Staging");
    key(&mut app, KeyCode::Enter);
    ctrl(&mut app, 'a');
    app.paste("{\"base_url\": \"https://staging.example\", \"port\": 1.50, \"debug\": true}");
    key(&mut app, KeyCode::Tab);
    ctrl(&mut app, 'a');
    app.paste("{\"token\": \"SECRET\", \"other\": null}");
    ctrl(&mut app, 's');
    assert!(app.dialog.is_none() && !app.dirty, "{}", app.status);
    let committed = on_disk(&app);
    assert!(!committed.contains("SECRET"));
    assert!(committed.contains("\"token\"") && committed.contains("\"other\""));
    assert_eq!(app.environment_name(), ("Local".into(), false));
    // F9 switches at once without making the workspace unsaved.
    key(&mut app, KeyCode::F(9));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.environment_name().0, "Staging");
    assert!(!app.dirty);
    let lookup = app.workspace.lookup(app.store.private());
    assert_eq!(
        lookup
            .resolve("{{base_url}} {{port}} {{debug}} {{token}}")
            .unwrap(),
        "https://staging.example 1.50 true SECRET"
    );
    assert!(lookup.resolve("{{other}}").is_err());
    let (workspace, store) = app.store.reopen().unwrap();
    assert_eq!(workspace.active(store.private()).unwrap().name, "Staging");
    // Renaming keeps the private values and the choice; deleting removes the values.
    key(&mut app, KeyCode::F(3));
    key(&mut app, KeyCode::F(7));
    app.paste("Test");
    key(&mut app, KeyCode::Enter);
    ctrl(&mut app, 's');
    assert_eq!(app.environment_name().0, "Test");
    assert_eq!(app.store.private().environments["Test"]["token"], "SECRET");
    assert!(!app.store.private().environments.contains_key("Staging"));
    key(&mut app, KeyCode::F(3));
    key(&mut app, KeyCode::Delete);
    key(&mut app, KeyCode::Delete);
    assert_eq!(
        app.workspace.environments.len(),
        2,
        "applies only when asked"
    );
    ctrl(&mut app, 's');
    assert_eq!(app.workspace.environments.len(), 1, "the last one stays");
    assert_eq!(app.environment_name().0, "Local");
    let private = std::fs::read_to_string(app.store.private_path()).unwrap();
    assert!(!private.contains("SECRET"));
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn environment_dialog_works_with_the_mouse() {
    let mut app = sample();
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    key(&mut app, KeyCode::F(3));
    terminal.draw(|f| app.draw(f)).unwrap();
    let protect = environment_editor(&mut app).hitboxes()[3];
    click_at(&mut app, protect);
    terminal.draw(|f| app.draw(f)).unwrap();
    assert!(snapshot(&terminal).contains("Unprotect ^P"));
    let apply = environment_editor(&mut app).actions[0].1;
    app.store = Store::unsaved(temporary("mouse").join("workspace.json"));
    click_at(&mut app, apply);
    assert!(app.dialog.is_none(), "{}", app.status);
    assert_eq!(app.environment_name(), ("Local".into(), true));
    terminal.draw(|f| app.draw(f)).unwrap();
    assert!(snapshot(&terminal).contains("! Local"));
}
#[tokio::test]
async fn protected_environments_ask_before_requests_that_change_data() {
    let mut app = sample();
    app.workspace.environments[0].protected = true;
    app.workspace.shared.variables.clear();
    app.fields[2] = text("http://127.0.0.1:1/{{token}}");
    app.store
        .update_private(|p| {
            p.shared.insert("token".into(), "SECRET".into());
        })
        .unwrap();
    app.send();
    assert!(app.flight.is_some(), "GET does not ask");
    key(&mut app, KeyCode::Esc);
    for method in ["POST", "PUT", "PATCH", "DELETE"] {
        app.method = METHODS.iter().position(|m| *m == method).unwrap();
        key(&mut app, KeyCode::F(5));
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(72, 26)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        let screen = snapshot(&terminal);
        assert!(screen.contains("Send this to Local?"), "{screen}");
        assert!(screen.contains(&format!("{method} http://127.0.0.1:1/{{{{token}}}}")));
        assert!(!screen.contains("SECRET"));
        // Pressing the send key again, or Enter, must not confirm.
        key(&mut app, KeyCode::F(5));
        key(&mut app, KeyCode::Enter);
        assert!(app.dialog.is_none() && app.flight.is_none());
    }
    key(&mut app, KeyCode::F(5));
    key(&mut app, KeyCode::Char('s'));
    assert!(app.flight.is_some());
}
#[test]
fn credentials_in_requests_move_to_private_variables_before_saving() {
    let (mut app, dir) = stored("credentials");
    app.fields[6] = text("SECRET-1");
    app.select_request(1);
    app.fields[4] = text("Authorization: Bearer SECRET-1\nX-Api-Key: SECRET-2");
    app.fields[5] = text("body");
    app.focus = Focus::Editor;
    app.tab = 2;
    app.paste("edited ");
    app.dirty = true;
    ctrl(&mut app, 's');
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(72, 26)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    let screen = snapshot(&terminal);
    for text in [
        "List accounts: Auth token",
        "Header X-Api-Key",
        "Save anyway",
    ] {
        assert!(screen.contains(text), "Missing {text}:\n{screen}");
    }
    assert!(!screen.contains("SECRET"));
    assert!(!on_disk(&app).contains("SECRET"));
    key(&mut app, KeyCode::Char('m'));
    assert!(app.dialog.is_none() && !app.dirty, "{}", app.status);
    assert!(!on_disk(&app).contains("SECRET"));
    assert_eq!(
        value(&app.fields[4]),
        "Authorization: Bearer {{token}}\nX-Api-Key: {{x_api_key}}"
    );
    let values = &app.store.private().environments["Local"];
    assert_eq!(values["token"], "SECRET-1");
    assert_eq!(values["x_api_key"], "SECRET-2");
    // Fields without credentials keep their undo history.
    ctrl(&mut app, 'z');
    assert_eq!(value(&app.fields[5]), "body");
    app.select_request(0);
    assert_eq!(value(&app.fields[6]), "{{token}}");
    // A different value never takes over an existing name.
    app.fields[6] = text("SECRET-3");
    ctrl(&mut app, 's');
    key(&mut app, KeyCode::Enter);
    assert_eq!(value(&app.fields[6]), "{{token_2}}");
    // The user can decide to keep one, and is not asked about it again.
    app.fields[6] = text("harmless");
    for _ in 0..2 {
        ctrl(&mut app, 's');
        if app.dialog.is_some() {
            key(&mut app, KeyCode::Char('a'));
        }
        assert!(!app.dirty);
    }
    assert!(on_disk(&app).contains("harmless"));
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn workspace_switch_guard_preserves_dialog_drafts_when_cancelled() {
    let mut app = sample();
    key(&mut app, KeyCode::F(3));
    key(&mut app, KeyCode::Tab);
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
        value(environment_editor(&mut app).editor().unwrap()),
        "{\"token\":\"draft\"}"
    );
    assert!(!app.should_leave());
    ctrl(&mut app, 'w');
    // Save, Discard, Cancel, and around again in both directions.
    let focus = |app: &App| app.dialog.as_ref().unwrap().focus;
    for expected in [2, 3, 1] {
        key(&mut app, KeyCode::Tab);
        assert_eq!(focus(&app), expected);
    }
    for expected in [3, 2] {
        app.key(KeyEvent::new(KeyCode::BackTab, M::SHIFT));
        assert_eq!(focus(&app), expected);
    }
    key(&mut app, KeyCode::Enter);
    assert!(app.should_leave());
    assert!(!app.should_quit());
}
#[test]
fn saving_while_leaving_applies_an_open_environment_draft_or_explains_why_not() {
    let (mut app, dir) = stored("leaving");
    key(&mut app, KeyCode::F(3));
    key(&mut app, KeyCode::Tab);
    ctrl(&mut app, 'a');
    app.paste("broken");
    ctrl(&mut app, 'w');
    key(&mut app, KeyCode::Char('s'));
    assert!(!app.should_leave());
    ctrl(&mut app, 'a');
    environment_editor(&mut app).paste("{\"a\":\"1\"}");
    ctrl(&mut app, 'w');
    key(&mut app, KeyCode::Char('s'));
    assert!(app.should_leave(), "{}", app.status);
    assert!(on_disk(&app).contains("\"a\": \"1\""));
    std::fs::remove_dir_all(dir).unwrap();
}
#[tokio::test]
async fn history_saves_itself_and_clicking_it_only_selects() {
    let (mut app, dir) = stored("history");
    let url = serve(&["one", "two"]).await;
    for path in ["/first", "/second"] {
        app.fields[2] = text(&format!("{url}{path}"));
        app.dirty = false;
        app.send();
        finish(&mut app).await;
        assert!(!app.dirty, "sending is not an edit");
    }
    let (_, store) = app.store.reopen().unwrap();
    assert_eq!(store.private().history.len(), 2);
    assert!(!on_disk(&app).contains("/second"));
    key(&mut app, KeyCode::F(8));
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    let list = app.list_rect;
    click_at(&mut app, Rect::new(list.x, list.y + 2, list.width, 1));
    assert_eq!(app.history_selected, 1);
    assert_eq!(app.workspace.requests.len(), 3);
    assert!(app.status.starts_with("200 OK"));
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.workspace.requests.len(), 4);
    assert!(value(&app.fields[2]).ends_with("/first"));
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn find_counts_steps_through_and_follows_the_pane_on_screen() {
    let mut app = sample();
    app.view.response.body = "alpha\nbeta Alpha\nend".into();
    app.view.output.set(&app.view.response.body, "alpha: 1");
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(72, 26)).unwrap();
    ctrl(&mut app, 'f');
    assert_eq!(app.focus, Focus::Find);
    for ch in "alpha".chars() {
        key(&mut app, KeyCode::Char(ch));
    }
    let mut screen = |app: &mut App| {
        terminal.draw(|f| app.draw(f)).unwrap();
        snapshot(&terminal)
    };
    assert!(screen(&mut app).contains("Find: alpha"));
    assert!(screen(&mut app).contains("1/2"));
    key(&mut app, KeyCode::Enter);
    assert!(screen(&mut app).contains("2/2"));
    key(&mut app, KeyCode::Up);
    assert!(screen(&mut app).contains("1/2"));
    key(&mut app, KeyCode::F(6));
    assert!(screen(&mut app).contains("1/1"));
    ctrl(&mut app, 'f');
    app.paste("zzz");
    assert!(screen(&mut app).contains("No matches"));
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.focus, Focus::Response);
    assert!(!screen(&mut app).contains("Find:"));
    assert!(!app.dirty);
}
#[test]
fn saving_when_leaving_does_not_confirm_pending_deletion() {
    let mut app = sample();
    let dir = std::env::temp_dir().join(format!("postrust-leave-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    app.store = Store::unsaved(dir.join("workspace.json"));
    app.tree_selected = 0;
    app.delete();
    ctrl(&mut app, 'w');
    key(&mut app, KeyCode::Char('s'));
    assert!(app.should_leave());
    let saved = app.store.reopen().unwrap().0;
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
        for (tab, digit) in ['1', '2', '3', '4', '5'].iter().enumerate() {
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
    assert_eq!(app.tab, 4);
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
    let (mut app, dir) = stored("conflict");
    let path = app.store.path().to_path_buf();
    app.select_request(2);
    let change = |name: &str| {
        let (mut workspace, mut store) = Store::open(&path, &dir).unwrap();
        workspace.add_collection(name).unwrap();
        store.save(&mut workspace, false).unwrap();
    };
    let on_disk = |name: &str| {
        let (workspace, _) = Store::open(&path, &dir).unwrap();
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
#[tokio::test]
async fn captured_values_are_private_and_reach_the_next_request() {
    let (mut app, dir) = stored("capture");
    let url = serve(&[
        r#"{"access_token":"SECRET","user":{"id":7}}"#,
        "{}",
        r#"{"access_token":null}"#,
    ])
    .await;
    app.fields[2] = text(&url);
    app.fields[7] = text("token = access_token\nuser_id = user.id\nnone = missing");
    app.select_request(2);
    app.fields[2] = text(&format!("{url}/{{{{user_id}}}}"));
    app.fields[6] = text("{{token}}");
    app.send();
    assert!(app.flight.is_none());
    assert!(
        app.status.contains("Undefined variable")
            && app.status.contains("Send “List accounts” to capture it"),
        "{}",
        app.status
    );
    app.select_request(0);
    app.dirty = false;
    app.send();
    finish(&mut app).await;
    assert!(
        app.status.contains("Captured token, user_id"),
        "{}",
        app.status
    );
    assert!(app.status.contains("NOT CAPTURED: none (no field missing)"));
    assert!(!app.status.contains("SECRET") && !app.dirty);
    assert_eq!(app.store.private().environments["Local"]["token"], "SECRET");
    app.select_request(2);
    app.send();
    finish(&mut app).await;
    assert!(app.status.starts_with("200 OK"), "{}", app.status);
    // A value that is missing keeps the old one.
    app.select_request(0);
    app.fields[7] = text("token = access_token");
    app.send();
    finish(&mut app).await;
    assert!(app.status.contains("token (the value is null)"));
    assert_eq!(app.store.private().environments["Local"]["token"], "SECRET");
    ctrl(&mut app, 's');
    let committed = on_disk(&app);
    assert!(!committed.contains("SECRET"));
    assert!(committed.contains("token = access_token"));
    app.fields[7] = text("broken");
    app.send();
    assert!(app.status.contains("Capture line 1"), "{}", app.status);
    std::fs::remove_dir_all(dir).unwrap();
}
#[tokio::test]
async fn failed_requests_capture_nothing() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let _ = socket.read(&mut [0; 4096]).await;
        let _ = socket
            .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 13\r\n\r\n{\"token\":\"x\"}")
            .await;
    });
    let mut app = sample();
    app.fields[2] = text(&format!("http://{address}"));
    app.fields[7] = text("token = token");
    app.send();
    finish(&mut app).await;
    assert!(app.status.starts_with("401") && app.status.contains("Nothing captured"));
    assert!(app.store.private().environments.is_empty());
}
#[test]
fn pasting_curl_creates_a_request_and_never_overwrites_one() {
    let mut app = sample();
    app.focus = Focus::Url;
    let before = app.draft();
    app.paste("curl 'https://api.example/users' -k \\\n  -H 'X-Test: 1'");
    assert_eq!(app.workspace.requests.len(), 4);
    assert_eq!(app.workspace.requests[0], before);
    assert_eq!(value(&app.fields[2]), "https://api.example/users");
    assert_eq!(value(&app.fields[1]), "Accounts");
    assert!(app.status.contains("left out: -k"), "{}", app.status);
    app.paste("curl 'unclosed");
    assert!(app.status.contains("Cannot import"));
    assert_eq!(app.workspace.requests.len(), 4);
    // Elsewhere it is ordinary text.
    app.focus = Focus::Editor;
    app.tab = 2;
    app.paste("curl x");
    assert_eq!(value(&app.fields[5]), "curl x");
    app.workspace.requests.clear();
    app.slots.clear();
    app.open_request(0);
    app.paste("curl https://api.example");
    assert_eq!(app.workspace.requests.len(), 1);
}
#[test]
fn copying_as_curl_hides_secrets_unless_asked() {
    let mut app = sample();
    ctrl(&mut app, 'e');
    assert!(app.dialog.is_none(), "nothing to hide");
    assert!(
        app.clipboard
            .paste()
            .unwrap()
            .starts_with("curl 'http://localhost:8000/get'")
    );
    app.fields[6] = text("{{token}}");
    app.store
        .update_private(|p| {
            p.shared.insert("token".into(), "SECRET".into());
        })
        .unwrap();
    ctrl(&mut app, 'e');
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(72, 26)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    let screen = snapshot(&terminal);
    for label in ["Without secrets", "With secrets", "Cancel", "$token"] {
        assert!(screen.contains(label), "Missing {label}:\n{screen}");
    }
    assert!(!screen.contains("SECRET"));
    key(&mut app, KeyCode::Enter);
    let copied = app.clipboard.paste().unwrap();
    assert!(copied.contains("\"$token\"") && !copied.contains("SECRET"));
    ctrl(&mut app, 'e');
    key(&mut app, KeyCode::Char('w'));
    assert!(app.clipboard.paste().unwrap().contains("Bearer SECRET"));
    assert!(app.status.contains("with secrets"));
}
/// Gives the request on screen a response with this body.
fn respond(app: &mut App, bytes: &[u8]) {
    let response = &mut app.view.response;
    *response = Response {
        status: "200 OK".into(),
        file_name: "data.bin".into(),
        body: "shown".into(),
        ..Response::default()
    };
    response.raw.push(bytes, u64::MAX);
}
#[test]
fn responses_are_saved_exactly_and_replacing_asks_first() {
    let folder = tempfile::tempdir().unwrap();
    let (mut app, dir) = stored("save-response");
    app.save_folder = folder.path().into();
    ctrl(&mut app, 'o');
    assert!(app.dialog.is_none() && app.status.contains("No response"));
    respond(&mut app, &[]);
    ctrl(&mut app, 'o');
    assert!(app.dialog.is_none() && app.status.contains("no body"));
    respond(&mut app, &[0, 255, 13, 10]);
    ctrl(&mut app, 'o');
    let path = folder.path().join("data.bin");
    let suggested = value(&app.dialog.as_ref().unwrap().editor);
    assert_eq!(files::expand(&suggested, folder.path()).unwrap(), path);
    key(&mut app, KeyCode::Enter);
    assert_eq!(std::fs::read(&path).unwrap(), [0, 255, 13, 10]);
    assert!(
        app.status.starts_with("Saved 4 bytes to "),
        "{}",
        app.status
    );
    assert!(!app.dirty);
    respond(&mut app, b"new");
    ctrl(&mut app, 'o');
    key(&mut app, KeyCode::Enter);
    let kind = |app: &App| match app.dialog.as_ref().map(|d| &d.kind) {
        Some(DialogKind::SaveResponse) => "save",
        Some(DialogKind::ReplaceFile(_)) => "replace",
        _ => "none",
    };
    // Cancel is the default and goes back to the name.
    for back in [KeyCode::Enter, KeyCode::Esc] {
        assert_eq!(kind(&app), "replace");
        key(&mut app, back);
        assert_eq!(kind(&app), "save");
        key(&mut app, KeyCode::Enter);
    }
    assert_eq!(std::fs::read(&path).unwrap().len(), 4);
    key(&mut app, KeyCode::Char('r'));
    assert_eq!(kind(&app), "none");
    assert!(app.suspended.is_none());
    assert_eq!(std::fs::read(&path).unwrap(), b"new");
    ctrl(&mut app, 'o');
    app.dialog.as_mut().unwrap().editor = text("missing/x");
    key(&mut app, KeyCode::Enter);
    assert_eq!(kind(&app), "save");
    assert!(
        app.dialog
            .as_ref()
            .unwrap()
            .error
            .contains("does not exist")
    );
    // Leaving does not save files.
    app.dirty = true;
    app.dialog.as_mut().unwrap().editor = text("other");
    app.request_leave(true);
    key(&mut app, KeyCode::Char('s'));
    assert!(app.should_leave());
    assert!(!folder.path().join("other").exists());
    std::fs::remove_dir_all(dir).unwrap();
}
#[test]
fn incomplete_responses_say_so_before_and_after_saving() {
    let folder = tempfile::tempdir().unwrap();
    let mut app = sample();
    app.save_folder = folder.path().into();
    respond(&mut app, b"part");
    app.view.response.raw.mark_missing("stopped");
    ctrl(&mut app, 'o');
    for (width, height) in [(72, 26), (120, 40)] {
        let mut terminal =
            Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| app.draw(f)).unwrap();
        let screen = snapshot(&terminal);
        std::fs::create_dir_all("target/ui-review").unwrap();
        std::fs::write(
            format!("target/ui-review/save-{width}x{height}.txt"),
            &screen,
        )
        .unwrap();
        for label in ["Save response as", "INCOMPLETE: only 4 bytes", "stopped"] {
            assert!(screen.contains(label), "Missing {label}:\n{screen}");
        }
    }
    key(&mut app, KeyCode::Enter);
    assert!(
        app.status.ends_with("INCOMPLETE: stopped"),
        "{}",
        app.status
    );
}
#[test]
fn only_the_latest_large_responses_stay_on_disk() {
    let mut app = sample();
    let large = vec![b'x'; crate::body::PREVIEW + 1];
    for index in 0..KEPT_FILES + 2 {
        app.add_request(Request {
            name: format!("Large {index}"),
            collection: "Accounts".into(),
            ..Request::default()
        });
        respond(&mut app, &large);
    }
    app.add_request(Request::default());
    let on_disk: Vec<_> = app
        .slots
        .iter()
        .filter_map(|slot| slot.session.as_ref())
        .filter(|session| session.view.response.raw.size() > 0)
        .map(|session| session.view.response.raw.uses_disk())
        .collect();
    assert_eq!(on_disk, [false, false, true, true, true]);
    let first = app.slots.len() - KEPT_FILES - 3;
    app.select_request(first);
    assert!(
        app.view
            .response
            .raw
            .missing()
            .unwrap()
            .contains("send it again")
    );
}
#[test]
fn form_requests_explain_the_body_and_use_the_workspace_folder() {
    let (mut app, dir) = stored("form");
    app.tab = 2;
    app.fields[4] = text("Content-Type: multipart/form-data");
    app.fields[5] = text("file=@notes.txt");
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(72, 26)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    assert!(snapshot(&terminal).contains("Body · form: name=value or name=@file"));
    app.send();
    assert!(app.flight.is_none());
    assert!(app.status.contains("notes.txt"), "{}", app.status);
    std::fs::write(app.folder().join("notes.txt"), "x").unwrap();
    let request = app.draft();
    let lookup = app.workspace.lookup(app.store.private());
    assert!(http::build(&app.client, &request, &lookup, app.folder()).is_ok());
    std::fs::remove_dir_all(dir).unwrap();
}
