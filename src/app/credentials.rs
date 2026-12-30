//! Keeps credentials that were typed into requests out of the workspace file.
use super::*;

impl App {
    /// Literal credentials in any request that the user has not decided about yet.
    pub(super) fn literal_credentials(&self) -> Vec<(usize, Literal)> {
        self.workspace
            .requests
            .iter()
            .enumerate()
            .flat_map(|(index, request)| {
                secrets::find(request)
                    .into_iter()
                    .map(move |literal| (index, literal))
            })
            .filter(|(_, literal)| !self.accepted.contains(&literal.value))
            .collect()
    }
    /// Stores each credential as a private variable of the environment in use and
    /// refers to it from the request. Equal values share one variable.
    pub(super) fn move_to_private(&mut self, found: &[(usize, Literal)]) -> Result<()> {
        let environment = self
            .workspace
            .active(self.store.private())
            .map(|e| e.name.clone());
        let lookup = self.workspace.lookup(self.store.private());
        let mut names: Vec<(String, String)> = vec![];
        for (_, literal) in found {
            if names.iter().any(|(value, _)| *value == literal.value) {
                continue;
            }
            // Never reuse a name that already means something else.
            let usable = |name: &str| {
                !names.iter().any(|(_, used)| used == name)
                    && match lookup.get(name) {
                        Some(found) => found.private && found.value == literal.value,
                        None => {
                            !lookup.unset.iter().any(|n| n == name)
                                && !lookup.elsewhere.contains_key(name)
                        }
                    }
            };
            let base = &literal.variable;
            let name = std::iter::once(base.clone())
                .chain((2..).map(|n| format!("{base}_{n}")))
                .find(|name| usable(name))
                .unwrap_or_else(|| base.clone());
            names.push((literal.value.clone(), name));
        }
        self.store.update_private(|private| {
            private.values_mut(environment.as_deref()).extend(
                names
                    .iter()
                    .map(|(value, name)| (name.clone(), value.clone())),
            );
        })?;
        let name_of = |literal: &Literal| {
            names
                .iter()
                .find(|(value, _)| *value == literal.value)
                .map(|(_, name)| name.clone())
                .unwrap_or_default()
        };
        self.park();
        for index in 0..self.workspace.requests.len() {
            let literals: Vec<_> = found
                .iter()
                .filter(|(i, _)| *i == index)
                .map(|(_, literal)| literal.clone())
                .collect();
            if literals.is_empty() {
                continue;
            }
            let request = &mut self.workspace.requests[index];
            secrets::replace(request, &literals, name_of);
            if let Some(session) = &mut self.slots[index].session {
                session.refresh(request);
            }
        }
        self.open_request(self.current);
        self.dirty = true;
        Ok(())
    }
}
