//! The workspace: collections, requests and committed variables.
use crate::{
    store::Private,
    variables::{Environment, Layer, Lookup, Shared, Variables},
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::hash::{BuildHasher, Hasher, RandomState};

pub const METHODS: [&str; 7] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
/// Methods that only read, so protected environments let them through.
pub const SAFE_METHODS: [&str; 3] = ["GET", "HEAD", "OPTIONS"];
pub const VERSION: u32 = 3;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Request {
    pub name: String,
    pub collection: String,
    pub method: String,
    pub url: String,
    pub params: String,
    pub headers: String,
    pub body: String,
    pub bearer: String,
    /// Rules that copy response values into private variables.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub captures: String,
}
impl Default for Request {
    fn default() -> Self {
        Self {
            name: "New request".into(),
            collection: "My collection".into(),
            method: "GET".into(),
            url: "{{base_url}}/get".into(),
            params: String::new(),
            headers: "accept: */*\nContent-Type: application/json".into(),
            body: String::new(),
            bearer: String::new(),
            captures: String::new(),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct HistoryEntry {
    pub request: Request,
    pub outcome: String,
}
/// Everything in the workspace file. It holds no private values, so it can be
/// committed and shared.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Workspace {
    pub version: u32,
    /// Links this workspace to its private file.
    pub id: String,
    pub name: String,
    pub collections: Vec<String>,
    pub shared: Shared,
    pub environments: Vec<Environment>,
    pub requests: Vec<Request>,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            version: VERSION,
            id: new_id(),
            name: "My workspace".into(),
            collections: vec!["My collection".into()],
            shared: Shared {
                variables: Variables::from([("base_url".into(), "http://localhost:8000".into())]),
                private: vec![],
            },
            environments: vec![Environment::named("Local")],
            requests: vec![],
        }
    }
}
/// A unique identifier. It is not a secret.
pub fn new_id() -> String {
    let part = || {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u32(std::process::id());
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
        );
        hasher.finish()
    };
    format!("{:016x}{:016x}", part(), part())
}
impl Workspace {
    pub fn normalize(&mut self) -> Result<()> {
        if self.name.trim().is_empty() {
            bail!("Workspace name cannot be empty");
        }
        // The id becomes a file name and may come from somebody else's file.
        if self.id.is_empty()
            || self.id.len() > 64
            || !self
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            bail!("Workspace id must be 1 to 64 letters, digits or dashes");
        }
        if self
            .requests
            .iter()
            .any(|r| !METHODS.contains(&r.method.as_str()))
        {
            bail!("Workspace contains an unsupported HTTP method");
        }
        for (index, environment) in self.environments.iter().enumerate() {
            if environment.name.trim().is_empty() {
                bail!("Environment name cannot be empty");
            }
            if self.environments[..index]
                .iter()
                .any(|other| other.name == environment.name)
            {
                bail!("Two environments are named {}", environment.name);
            }
        }
        for request in &mut self.requests {
            request.collection = request.collection.trim().to_string();
        }
        let mut collections = Vec::new();
        for name in self
            .collections
            .iter()
            .chain(self.requests.iter().map(|r| &r.collection))
        {
            let name = name.trim();
            if name.is_empty() {
                bail!("Collection name cannot be empty");
            }
            if !collections.iter().any(|n| n == name) {
                collections.push(name.to_string());
            }
        }
        self.collections = collections;
        Ok(())
    }
    pub fn add_collection(&mut self, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            bail!("Enter a collection name");
        }
        if self.collections.iter().any(|n| n == name) {
            bail!("A collection with this name already exists");
        }
        self.collections.push(name.to_string());
        Ok(())
    }
    pub fn rename_collection(&mut self, old: &str, new: &str) -> Result<()> {
        let new = new.trim();
        if new == old {
            return Ok(());
        }
        if new.is_empty() || self.collections.iter().any(|n| n == new) {
            bail!("Choose a nonempty, unique collection name");
        }
        let name = self
            .collections
            .iter_mut()
            .find(|n| n.as_str() == old)
            .context("Collection no longer exists")?;
        *name = new.to_string();
        for request in &mut self.requests {
            if request.collection == old {
                request.collection = new.to_string();
            }
        }
        Ok(())
    }
    /// The environment in use: the one chosen on this machine, or the first.
    pub fn active<'a>(&'a self, private: &Private) -> Option<&'a Environment> {
        self.environments
            .iter()
            .find(|e| private.active.as_ref() == Some(&e.name))
            .or_else(|| self.environments.first())
    }
    /// Lists the names of all private values, so teammates know what to fill in.
    pub fn declare_private_names(&mut self, private: &Private) {
        let declare = |names: &mut Vec<String>, values: Option<&Variables>| {
            names.extend(values.into_iter().flat_map(|v| v.keys().cloned()));
            names.sort();
            names.dedup();
        };
        declare(&mut self.shared.private, Some(&private.shared));
        for environment in &mut self.environments {
            declare(
                &mut environment.private,
                private.environments.get(&environment.name),
            );
        }
    }
    /// Everything visible from the active environment: its private and committed
    /// values, then the private and committed values shared by all environments.
    pub fn lookup(&self, private: &Private) -> Lookup {
        let active = self.active(private);
        let mut layers = vec![];
        let mut unset = vec![];
        if let Some(environment) = active {
            layers.push(Layer {
                values: private
                    .environments
                    .get(&environment.name)
                    .cloned()
                    .unwrap_or_default(),
                private: true,
            });
            layers.push(Layer {
                values: environment.variables.clone(),
                private: false,
            });
            unset.extend(environment.private.iter().cloned());
        }
        layers.push(Layer {
            values: private.shared.clone(),
            private: true,
        });
        layers.push(Layer {
            values: self.shared.variables.clone(),
            private: false,
        });
        unset.extend(self.shared.private.iter().cloned());
        let mut elsewhere = std::collections::BTreeMap::new();
        for environment in &self.environments {
            for name in environment.variables.keys().chain(&environment.private) {
                elsewhere
                    .entry(name.clone())
                    .or_insert_with(|| environment.name.clone());
            }
        }
        Lookup {
            layers,
            unset,
            elsewhere,
            environment: active.map(|e| e.name.clone()).unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collections_rename_with_their_requests_and_reject_duplicates() {
        let mut workspace = Workspace::default();
        workspace.add_collection("Empty").unwrap();
        assert!(workspace.add_collection(" Empty ").is_err());
        workspace.requests.push(Request {
            collection: "Empty".into(),
            ..Request::default()
        });
        workspace.rename_collection("Empty", "Renamed").unwrap();
        assert_eq!(workspace.requests[0].collection, "Renamed");
        assert!(
            workspace
                .rename_collection("Renamed", "My collection")
                .is_err()
        );
    }
    #[test]
    fn ids_are_unique_and_cannot_escape_the_private_folder() {
        assert_ne!(new_id(), new_id());
        for id in ["", "../../etc/passwd", "a/b", "a.b", &"x".repeat(65)] {
            let mut workspace = Workspace {
                id: id.into(),
                ..Workspace::default()
            };
            assert!(workspace.normalize().is_err(), "{id:?} was accepted");
        }
        Workspace::default().normalize().unwrap();
    }
    #[test]
    fn environments_override_shared_values_and_private_overrides_committed() {
        let vars = |pairs: &[(&str, &str)]| -> Variables {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect()
        };
        let mut workspace = Workspace {
            shared: Shared {
                variables: vars(&[("url", "shared"), ("page", "20")]),
                private: vec!["key".into()],
            },
            environments: vec![
                Environment::named("Local"),
                Environment {
                    variables: vars(&[("url", "staging")]),
                    private: vec!["token".into()],
                    ..Environment::named("Staging")
                },
            ],
            ..Workspace::default()
        };
        let mut private = Private::default();
        let get = |workspace: &Workspace, private: &Private, name: &str| {
            workspace.lookup(private).require(name).map(|f| f.value)
        };
        assert_eq!(get(&workspace, &private, "url").unwrap(), "shared");
        let error = get(&workspace, &private, "token").unwrap_err().to_string();
        assert!(error.contains("only Staging defines it"), "{error}");
        private.active = Some("Staging".into());
        assert_eq!(get(&workspace, &private, "url").unwrap(), "staging");
        assert_eq!(get(&workspace, &private, "page").unwrap(), "20");
        for name in ["key", "token"] {
            let error = get(&workspace, &private, name).unwrap_err().to_string();
            assert!(error.contains("no value on this machine"), "{error}");
        }
        private
            .environments
            .insert("Staging".into(), vars(&[("url", "mine"), ("extra", "1")]));
        assert_eq!(get(&workspace, &private, "url").unwrap(), "mine");
        workspace.declare_private_names(&private);
        assert_eq!(workspace.environments[1].private, ["extra", "token", "url"]);
        // An environment that disappeared falls back to the first one.
        private.active = Some("Deleted".into());
        assert_eq!(workspace.active(&private).unwrap().name, "Local");
    }
}
