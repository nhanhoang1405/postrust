//! Creating requests from curl commands, and copying requests as curl.
use super::*;

impl App {
    pub(super) fn import_curl(&mut self, command: &str) {
        let imported = match curl::import(command) {
            Ok(imported) => imported,
            Err(error) => {
                self.status = format!("Cannot import the curl command: {error:#}");
                return;
            }
        };
        let collection = self.collection_for_new_request();
        self.add_request(Request {
            collection,
            ..imported.request
        });
        self.reveal_current();
        self.history_mode = false;
        self.focus = Focus::Url;
        self.dirty = true;
        self.status = if imported.skipped.is_empty() {
            "Created a request from the curl command".into()
        } else {
            format!(
                "Created a request, but left out: {}",
                imported.skipped.join(", ")
            )
        };
    }
    pub(super) fn curl_command(&self, reveal: bool) -> Result<String> {
        let lookup = self.workspace.lookup(self.store.private());
        curl::export(&self.draft(), &lookup, reveal)
    }
    /// Copies at once when there is nothing to hide, and asks otherwise.
    pub(super) fn copy_as_curl(&mut self) {
        if !self.has_request() {
            self.status = "Create a request first (Ctrl+N)".into();
            return;
        }
        match self.curl_command(false) {
            Ok(safe) => {
                if self.curl_command(true).is_ok_and(|full| full == safe) {
                    self.copy_command(safe, "it contains no secrets");
                } else {
                    self.open_dialog(DialogKind::CopyCurl(safe));
                }
            }
            Err(error) => self.status = format!("Cannot copy as curl: {error:#}"),
        }
    }
    pub(super) fn copy_command(&mut self, command: String, form: &str) {
        self.status = match self.clipboard.copy(command) {
            Some(note) => format!("{note} as curl, {form}"),
            None => format!("Copied as curl, {form}"),
        };
    }
}
