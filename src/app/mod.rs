//! The request workbench: state and the operations behind its controls.
use crate::variables::{self, Lookup, Part};
use crate::{
    body::size_label,
    capture::{self, Captured, Rule},
    clipboard::TextClipboard,
    curl, files,
    http::{self, Limits, Progress, Response},
    model::{HistoryEntry, METHODS, Request, SAFE_METHODS, Workspace},
    multipart,
    output::Output,
    secrets::{self, Literal},
    store::{Saved, Store},
    ui::*,
};
use anyhow::{Context, Result, bail};
use crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers as M, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::{prelude::*, widgets::*};
use ratatui_textarea::{CursorMove, TextArea};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::task::JoinHandle;

mod commands;
mod credentials;
mod dialog;
mod draw;
mod environments;
mod find;
mod input;
mod session;
#[cfg(test)]
mod tests;
mod tree;
use dialog::{Dialog, DialogKind};
use draw::{FIELDS, TABS};
use environments::{EnvironmentEditor, Outcome};
use find::Find;
use input::Action;
use session::{Slot, View};
use tree::Node;

const HELP: &str = include_str!("help.txt");
#[derive(Clone, Copy, Debug, PartialEq)]
enum Focus {
    Requests,
    Name,
    Collection,
    Method,
    Url,
    Send,
    Editor,
    Response,
    Find,
}
const FOCUS: [Focus; 5] = [
    Focus::Requests,
    Focus::Method,
    Focus::Url,
    Focus::Editor,
    Focus::Response,
];
struct Flight {
    task: JoinHandle<Result<(Response, Captured)>>,
    request: Request,
    key: u64,
    note: Option<&'static str>,
    /// Captured values go to the environment that the request was sent with.
    environment: Option<String>,
    captures: usize,
    progress: Arc<Progress>,
}
impl Flight {
    /// What the response panel says while waiting.
    fn describe(&self) -> String {
        match self.progress.past_preview() {
            Some(received) => format!("Receiving {} · Esc stops", size_label(received)),
            None => "Sending… · Esc cancels".into(),
        }
    }
}
pub struct App {
    workspace: Workspace,
    store: Store,
    fields: Vec<TextArea<'static>>,
    view: View,
    slots: Vec<Slot>,
    ticks: u64,
    current: usize,
    method: usize,
    focus: Focus,
    tab: usize,
    response_tab: usize,
    flight: Option<Flight>,
    client: reqwest::Client,
    clipboard: TextClipboard,
    status: String,
    dirty: bool,
    /// Literal credentials the user chose to keep in the workspace file.
    accepted: BTreeSet<String>,
    find: Option<Find>,
    /// Where the next response is saved.
    save_folder: PathBuf,
    quit: bool,
    leave: bool,
    history_mode: bool,
    history_selected: usize,
    tree_selected: usize,
    collapsed: BTreeSet<String>,
    list_state: ListState,
    dialog: Option<Dialog>,
    suspended: Option<Dialog>,
    dialog_rect: Rect,
    dialog_buttons: Vec<Rect>,
    dialog_list: Rect,
    field_rects: Vec<Rect>,
    hits: Vec<(Action, Rect)>,
    list_rect: Rect,
    response_rect: Rect,
    dragging: bool,
}
impl App {
    pub fn new(workspace: Workspace, store: Store) -> Result<Self> {
        let notice = store.notice();
        let mut app = Self {
            workspace,
            store,
            fields: vec![],
            view: View::default(),
            slots: vec![],
            ticks: 0,
            current: 0,
            method: 0,
            focus: Focus::Requests,
            tab: 1,
            response_tab: 0,
            flight: None,
            client: http::client()?,
            clipboard: TextClipboard::default(),
            status: notice.unwrap_or_default().into(),
            dirty: notice.is_some(),
            accepted: BTreeSet::new(),
            find: None,
            save_folder: std::env::current_dir().unwrap_or_default(),
            quit: false,
            leave: false,
            history_mode: false,
            history_selected: 0,
            tree_selected: 0,
            collapsed: BTreeSet::new(),
            list_state: ListState::default(),
            dialog: None,
            suspended: None,
            dialog_rect: Rect::default(),
            dialog_buttons: vec![],
            dialog_list: Rect::default(),
            field_rects: vec![Rect::default(); FIELDS.len()],
            hits: vec![],
            list_rect: Rect::default(),
            response_rect: Rect::default(),
            dragging: false,
        };
        for _ in 0..app.workspace.requests.len() {
            app.add_slot();
        }
        app.open_request(0);
        app.reveal_current();
        Ok(app)
    }
    pub fn should_quit(&self) -> bool {
        self.quit
    }
    pub fn should_leave(&self) -> bool {
        self.leave
    }
    fn has_request(&self) -> bool {
        self.current < self.workspace.requests.len()
    }
    fn draft(&self) -> Request {
        Request {
            name: value(&self.fields[0]),
            collection: value(&self.fields[1]),
            method: METHODS[self.method].into(),
            url: value(&self.fields[2]),
            params: value(&self.fields[3]),
            headers: value(&self.fields[4]),
            body: value(&self.fields[5]),
            bearer: value(&self.fields[6]),
            captures: value(&self.fields[7]),
        }
    }
    fn sync(&mut self) {
        if self.has_request() {
            self.workspace.requests[self.current] = self.draft();
        }
    }
    fn field_index(&self) -> Option<usize> {
        if !self.has_request() {
            return None;
        }
        match self.focus {
            Focus::Name => Some(0),
            Focus::Url => Some(2),
            Focus::Editor => Some(3 + self.tab),
            _ => None,
        }
    }
    /// Saves, then leaves if `leaving` says so. Credentials in requests or a file
    /// changed by somebody else open a dialog instead, which continues from here.
    fn save(&mut self, leaving: Option<bool>) -> Result<()> {
        self.sync();
        let found = self.literal_credentials();
        if found.is_empty() {
            return self.write(leaving, false);
        }
        self.status = "Not saved: requests contain credentials".into();
        self.open_dialog(DialogKind::Secrets { leaving, found });
        Ok(())
    }
    fn write(&mut self, leaving: Option<bool>, overwrite: bool) -> Result<()> {
        self.sync();
        match self.store.save(&mut self.workspace, overwrite) {
            Ok(Saved::Written) => {
                self.dirty = false;
                self.status = format!("Saved {}", self.store.path().display());
                if let Some(picker) = leaving {
                    self.finish_leave(picker);
                }
                Ok(())
            }
            Ok(Saved::ChangedOnDisk) => {
                self.dirty = true;
                self.status = "Not saved: the workspace file changed on disk".into();
                self.open_dialog(DialogKind::Conflict(leaving));
                Ok(())
            }
            Err(error) => {
                self.status = format!("Save failed: {error:#}");
                Err(error.context("Save failed"))
            }
        }
    }
    /// Drops everything unsaved and shows the file as it is on disk.
    fn reload(&mut self) -> Result<()> {
        let (workspace, store) = self.store.reopen()?;
        let open = self.has_request().then(|| self.draft());
        let clipboard = std::mem::take(&mut self.clipboard);
        let accepted = std::mem::take(&mut self.accepted);
        *self = Self::new(workspace, store)?;
        self.clipboard = clipboard;
        self.accepted = accepted;
        if let Some(open) = open
            && let Some(index) = self
                .workspace
                .requests
                .iter()
                .position(|r| r.name == open.name && r.collection == open.collection)
        {
            self.select_request(index);
            self.reveal_current();
        }
        self.status = "Reloaded from disk; unsaved changes were discarded".into();
        Ok(())
    }
    fn collection_for_new_request(&mut self) -> String {
        let collection = self
            .selected_collection()
            .unwrap_or_else(|| "My collection".into());
        if !self.workspace.collections.contains(&collection) {
            self.workspace.collections.push(collection.clone());
        }
        collection
    }
    fn new_request(&mut self, duplicate: bool) {
        self.sync();
        let collection = self.collection_for_new_request();
        let request = if duplicate && self.has_request() {
            let mut request = self.draft();
            request.name.push_str(" (copy)");
            request.collection = collection;
            request
        } else {
            Request {
                collection,
                ..Request::default()
            }
        };
        self.add_request(request);
        self.reveal_current();
        self.history_mode = false;
        self.focus = Focus::Name;
        self.fields[0].select_all();
        self.dirty = true;
    }
    fn restore_history(&mut self) {
        if let Some(entry) = self.store.private().history.get(self.history_selected) {
            let request = entry.request.clone();
            if !self.workspace.collections.contains(&request.collection) {
                self.workspace.collections.push(request.collection.clone());
            }
            self.add_request(request);
            self.reveal_current();
            self.history_mode = false;
            self.dirty = true;
            self.status = "Restored history as a new request · Ctrl+S to save".into();
        }
    }
    fn send(&mut self) {
        if !self.has_request() {
            self.status = "Create a request first (Ctrl+N)".into();
            return;
        }
        if self.flight.is_some() {
            self.status = "Sending… · Esc cancels".into();
            return;
        }
        let request = self.draft();
        let (_, protected) = self.environment_name();
        if protected && !SAFE_METHODS.contains(&request.method.as_str()) {
            let target = format!("{} {}", request.method, self.visible_url(&request.url));
            self.open_dialog(DialogKind::ConfirmSend(target));
            return;
        }
        self.transmit();
    }
    /// The URL with committed variables filled in and private ones left as names.
    fn visible_url(&self, url: &str) -> String {
        let lookup = self.workspace.lookup(self.store.private());
        let Ok(parts) = variables::parts(url) else {
            return url.into();
        };
        parts
            .iter()
            .map(|part| match part {
                Part::Text(text) => text.to_string(),
                Part::Variable(name) => match lookup.get(name) {
                    Some(found) if !found.private => found.value,
                    _ => format!("{{{{{name}}}}}"),
                },
            })
            .collect()
    }
    fn transmit(&mut self) {
        let request = self.draft();
        let lookup = self.workspace.lookup(self.store.private());
        let prepared = capture::parse(&request.captures).and_then(|rules| {
            Ok((
                rules,
                http::build(&self.client, &request, &lookup, self.folder())?,
            ))
        });
        match prepared {
            Ok((rules, built)) => {
                self.view = View {
                    label: format!("{} {}", request.method, request.name),
                    ..View::default()
                };
                let progress = Arc::new(Progress::default());
                self.flight = Some(Flight {
                    captures: rules.len(),
                    task: tokio::spawn(perform(
                        self.client.clone(),
                        built.request,
                        built.limits,
                        progress.clone(),
                        rules,
                    )),
                    progress,
                    request,
                    key: self.slots[self.current].key,
                    note: built.note,
                    environment: self
                        .workspace
                        .active(self.store.private())
                        .map(|e| e.name.clone()),
                });
                self.status = "Sending… · Esc cancels".into();
            }
            Err(error) => {
                self.status = format!("Cannot send: {error:#}");
                if let Some(source) = self.captured_by(&request, &lookup) {
                    self.status = format!("{} · Send “{source}” to capture it", self.status);
                }
            }
        }
    }
    /// Paths of uploaded files are relative to the workspace file, so they work for everyone.
    fn folder(&self) -> &Path {
        self.store.path().parent().unwrap_or(Path::new("."))
    }
    /// The request that captures the first variable missing from another one.
    fn captured_by(&self, request: &Request, lookup: &Lookup) -> Option<&str> {
        let fields = [
            &request.url,
            &request.params,
            &request.headers,
            &request.body,
            &request.bearer,
        ];
        let missing = fields
            .into_iter()
            .flat_map(|field| variables::parts(field).unwrap_or_default())
            .find_map(|part| match part {
                Part::Variable(name) if lookup.get(name).is_none() => Some(name),
                _ => None,
            })?;
        self.workspace
            .requests
            .iter()
            .find(|r| {
                capture::parse(&r.captures)
                    .is_ok_and(|rules| rules.iter().any(|rule| rule.variable == missing))
            })
            .map(|r| r.name.as_str())
    }
    /// Stores captured values and describes the result for the status line.
    fn keep_captured(&mut self, captured: Captured, environment: Option<String>) -> Option<String> {
        let mut notes = vec![];
        if !captured.values.is_empty() {
            let names: Vec<_> = captured.values.iter().map(|(n, _)| n.as_str()).collect();
            let known = environment
                .as_ref()
                .is_none_or(|name| self.workspace.environments.iter().any(|e| e.name == *name));
            notes.push(if known {
                format!("Captured {}", names.join(", "))
            } else {
                format!(
                    "Not captured: environment {} no longer exists",
                    environment.as_deref().unwrap_or_default()
                )
            });
            if known
                && let Err(error) = self.store.update_private(|private| {
                    private
                        .values_mut(environment.as_deref())
                        .extend(captured.values);
                })
            {
                notes.push(format!("Captured values not saved: {error:#}"));
            }
        }
        if !captured.problems.is_empty() {
            notes.push(format!("NOT CAPTURED: {}", captured.problems.join(", ")));
        }
        (!notes.is_empty()).then(|| notes.join(" · "))
    }
    pub async fn poll(&mut self) {
        let Some(flight) = &self.flight else {
            return;
        };
        if !flight.task.is_finished() {
            // Any other message belongs to something the user did meanwhile.
            if flight.progress.past_preview().is_some() && self.status.starts_with("Sending…") {
                self.status = "Receiving a large response · Esc keeps what has arrived".into();
            }
            return;
        }
        let flight = self.flight.take().unwrap();
        let mut result = Response::default();
        let mut outcome = match flight.task.await {
            Ok(Ok((response, captured))) => {
                let mut summary = format!(
                    "{} · {} ms · {}",
                    response.status,
                    response.elapsed_ms,
                    size_label(response.raw.size())
                );
                if response.raw.longer_than_preview() {
                    summary += " · preview limited to 2 MiB";
                }
                if let Some(reason) = response.raw.missing() {
                    summary += &format!(" · INCOMPLETE: {reason}");
                }
                let kept = if response.success {
                    self.keep_captured(captured, flight.environment)
                } else {
                    (flight.captures > 0)
                        .then(|| "Nothing captured: the status is not 2xx".to_string())
                };
                result = response;
                kept.map_or(summary.clone(), |kept| format!("{summary} · {kept}"))
            }
            Ok(Err(error)) => {
                result.body = format!("Request failed: {error:#}");
                result.body.clone()
            }
            Err(error) => {
                result.body = format!("Request task failed: {error}");
                result.body.clone()
            }
        };
        if let Some(note) = flight.note {
            outcome = format!("{outcome} · {note}");
        }
        // The request may have been closed or deleted while it was running.
        let slot = self.slots.iter().position(|slot| slot.key == flight.key);
        let view = match slot {
            Some(index) if index == self.current => Some(&mut self.view),
            Some(index) => self.slots[index].session.as_mut().map(|s| &mut s.view),
            None => None,
        };
        if let Some(view) = view {
            view.output.set(&result.body, &result.headers);
            view.response = result;
        }
        self.status = if slot == Some(self.current) {
            outcome.clone()
        } else {
            format!("{}: {outcome}", flight.request.name)
        };
        let entry = HistoryEntry {
            request: flight.request,
            outcome,
        };
        if let Err(error) = self.store.update_private(|private| private.remember(entry)) {
            self.status = format!("{} · History not saved: {error:#}", self.status);
        }
    }
}
/// Sends a request and applies its capture rules, away from the interface.
async fn perform(
    client: reqwest::Client,
    request: reqwest::Request,
    limits: Limits,
    progress: Arc<Progress>,
    rules: Vec<Rule>,
) -> Result<(Response, Captured)> {
    let response = http::execute(client, request, limits, &progress).await?;
    let captured = if response.success {
        capture::run(&rules, &response.header_list, response.raw.preview())
    } else {
        Captured::default()
    };
    Ok((response, captured))
}
impl Drop for App {
    fn drop(&mut self) {
        if let Some(flight) = self.flight.take() {
            flight.task.abort();
        }
    }
}
