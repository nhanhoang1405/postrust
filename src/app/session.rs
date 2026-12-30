//! Per-request editors, undo history and responses, kept while other requests are on screen.
use super::*;

/// The response panel of one request.
pub(super) struct View {
    pub(super) response: Response,
    pub(super) label: String,
    pub(super) output: Output,
}
impl Default for View {
    fn default() -> Self {
        Self {
            response: Response::default(),
            label: "No request sent".into(),
            output: Output::default(),
        }
    }
}
/// Editors (with their undo history) and response of a request that is not on screen.
pub(super) struct Session {
    pub(super) fields: Vec<TextArea<'static>>,
    pub(super) view: View,
    pub(super) parked: u64,
}
/// Runtime identity of a request. Slots stay parallel to `workspace.requests`.
pub(super) struct Slot {
    pub(super) key: u64,
    pub(super) session: Option<Session>,
}
/// Responses can hold megabytes each, so only the most recent ones are kept.
pub(super) const KEPT_RESPONSES: usize = 20;
/// Long ones also use up to 100 MiB of disk space each.
pub(super) const KEPT_FILES: usize = 3;
impl Session {
    /// Shows text that was changed outside the editors. Unchanged fields keep their undo history.
    pub(super) fn refresh(&mut self, request: &Request) {
        for (field, new) in self.fields.iter_mut().zip(editors(request)) {
            if value(field) != value(&new) {
                *field = new;
            }
        }
    }
}
impl App {
    pub(super) fn tick(&mut self) -> u64 {
        self.ticks += 1;
        self.ticks
    }
    pub(super) fn add_slot(&mut self) {
        let key = self.tick();
        self.slots.push(Slot { key, session: None });
    }
    /// Shows a request, bringing back its editors and response if it was open before.
    pub(super) fn open_request(&mut self, index: usize) {
        self.current = index;
        let request = self
            .workspace
            .requests
            .get(index)
            .cloned()
            .unwrap_or_default();
        let session = self.slots.get_mut(index).and_then(|s| s.session.take());
        (self.fields, self.view) = match session {
            Some(session) => (session.fields, session.view),
            None => (editors(&request), View::default()),
        };
        // A collection can be renamed while its requests are not on screen.
        self.fields[1] = text(&request.collection);
        self.method = METHODS
            .iter()
            .position(|m| *m == request.method)
            .unwrap_or(0);
    }
    /// Stores the request on screen. `open_request` must follow.
    pub(super) fn park(&mut self) {
        self.sync();
        let session = Session {
            fields: std::mem::take(&mut self.fields),
            view: std::mem::take(&mut self.view),
            parked: self.tick(),
        };
        if let Some(slot) = self.slots.get_mut(self.current) {
            slot.session = Some(session);
        }
        let mut holding: Vec<_> = self
            .slots
            .iter_mut()
            .filter_map(|slot| slot.session.as_mut())
            .filter(|session| !session.view.response.body.is_empty())
            .collect();
        if holding.len() > KEPT_RESPONSES
            && let Some(oldest) = holding.iter_mut().min_by_key(|session| session.parked)
        {
            oldest.view = View::default();
        }
        let mut on_disk: Vec<_> = self
            .slots
            .iter_mut()
            .filter_map(|slot| slot.session.as_mut())
            .filter(|session| session.view.response.raw.uses_disk())
            .collect();
        if on_disk.len() > KEPT_FILES
            && let Some(oldest) = on_disk.iter_mut().min_by_key(|session| session.parked)
        {
            oldest
                .view
                .response
                .raw
                .drop_file("other large responses replaced it; send it again to save it");
        }
    }
    pub(super) fn switch_to(&mut self, index: usize) {
        self.park();
        self.open_request(index);
    }
    pub(super) fn select_request(&mut self, index: usize) {
        if index == self.current {
            self.sync();
        } else {
            self.switch_to(index);
        }
    }
    pub(super) fn add_request(&mut self, request: Request) {
        self.workspace.requests.push(request);
        self.add_slot();
        self.switch_to(self.workspace.requests.len() - 1);
    }
    /// Removes requests while keeping the one being edited on screen if it survives.
    pub(super) fn remove_requests(&mut self, removed: impl Fn(usize, &Request) -> bool) {
        self.park();
        let doomed: Vec<_> = self
            .workspace
            .requests
            .iter()
            .enumerate()
            .map(|(index, request)| removed(index, request))
            .collect();
        let before = doomed.iter().take(self.current).filter(|d| !**d).count();
        let mut keep = doomed.iter().map(|d| !d);
        self.workspace
            .requests
            .retain(|_| keep.next().unwrap_or(true));
        let mut keep = doomed.iter().map(|d| !d);
        self.slots.retain(|_| keep.next().unwrap_or(true));
        self.open_request(before.min(self.workspace.requests.len().saturating_sub(1)));
        let rows = self.rows();
        self.tree_selected = rows
            .iter()
            .position(|n| *n == Node::Request(self.current))
            .unwrap_or(self.tree_selected)
            .min(rows.len().saturating_sub(1));
    }
}
/// Editors in the order of `FIELDS`.
pub(super) fn editors(request: &Request) -> Vec<TextArea<'static>> {
    let mut fields: Vec<_> = [
        &request.name,
        &request.collection,
        &request.url,
        &request.params,
        &request.headers,
        &request.body,
        &request.bearer,
        &request.captures,
    ]
    .iter()
    .map(|s| text(s))
    .collect();
    fields[6].set_mask_char('•');
    fields
}
