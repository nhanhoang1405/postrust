//! The collection tree and its selection.
use super::*;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Node {
    Collection(String),
    Request(usize),
}
impl App {
    pub(super) fn rows(&self) -> Vec<Node> {
        let mut rows = vec![];
        for name in &self.workspace.collections {
            rows.push(Node::Collection(name.clone()));
            if !self.collapsed.contains(name) {
                for (i, request) in self.workspace.requests.iter().enumerate() {
                    if request.collection == *name {
                        rows.push(Node::Request(i));
                    }
                }
            }
        }
        rows
    }
    pub(super) fn selected_node(&self) -> Option<Node> {
        self.rows().get(self.tree_selected).cloned()
    }
    pub(super) fn selected_collection(&self) -> Option<String> {
        match self.selected_node() {
            Some(Node::Collection(name)) => Some(name),
            Some(Node::Request(i)) => Some(self.workspace.requests[i].collection.clone()),
            None => self.workspace.collections.first().cloned(),
        }
    }
    pub(super) fn reveal_current(&mut self) {
        if let Some(request) = self.workspace.requests.get(self.current) {
            self.collapsed.remove(&request.collection);
            self.tree_selected = self
                .rows()
                .iter()
                .position(|n| *n == Node::Request(self.current))
                .unwrap_or(0);
        } else {
            self.tree_selected = self.tree_selected.min(self.rows().len().saturating_sub(1));
        }
    }
    pub(super) fn choose_tree(&mut self, index: usize, activate: bool) {
        let rows = self.rows();
        if let Some(node) = rows.get(index) {
            self.tree_selected = index;
            match node {
                Node::Request(i) => {
                    self.select_request(*i);
                }
                Node::Collection(name) if activate && !self.collapsed.remove(name) => {
                    self.collapsed.insert(name.clone());
                }
                _ => {}
            }
        }
    }
    pub(super) fn rename(&mut self) {
        if let Some(name) = self.selected_collection() {
            self.open_dialog(DialogKind::RenameCollection(name));
        } else {
            self.status = "Create a collection first (Ctrl+G)".into();
        }
    }
    pub(super) fn delete(&mut self) {
        if !self.history_mode
            && let Some(node) = self.selected_node()
        {
            self.open_dialog(DialogKind::Delete(node));
        }
    }
    pub(super) fn move_request(&mut self) {
        if self.has_request() {
            self.open_dialog(DialogKind::Move);
        }
    }
}
