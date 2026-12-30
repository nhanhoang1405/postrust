//! Reads and writes a workspace: a file that can be committed, and a private
//! file in the config directory holding secrets, history and local choices.
use crate::{
    model::{HistoryEntry, Request, VERSION, Workspace, new_id},
    variables::{Environment, Shared, Variables},
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

pub const HISTORY_LIMIT: usize = 50;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Private {
    /// Only for people looking at the file; the file name is the link.
    pub workspace: String,
    pub active: Option<String>,
    pub shared: Variables,
    pub environments: BTreeMap<String, Variables>,
    pub history: Vec<HistoryEntry>,
}
impl Private {
    pub fn remember(&mut self, entry: HistoryEntry) {
        self.history.insert(0, entry);
        self.history.truncate(HISTORY_LIMIT);
    }
    /// Private values of an environment, or those shared by all environments.
    pub fn values_mut(&mut self, environment: Option<&str>) -> &mut Variables {
        match environment {
            Some(name) => self.environments.entry(name.to_string()).or_default(),
            None => &mut self.shared,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Saved {
    Written,
    ChangedOnDisk,
}
/// Why private data stays in memory for now. Its file is named after the
/// workspace id, so nothing is written until that id is saved.
#[derive(Debug)]
enum Pending {
    /// Somebody removed the id, which gives a copied workspace its own private data.
    NewId,
    /// A file from before private values were kept apart.
    Upgrade { original: Vec<u8>, version: u64 },
    #[cfg(test)]
    NeverSaved,
}
/// Remembers the contents last seen on disk, so that a save never silently
/// replaces somebody else's changes.
#[derive(Debug)]
pub struct Store {
    path: PathBuf,
    folder: PathBuf,
    id: String,
    seen: Option<Vec<u8>>,
    private: Private,
    pending: Option<Pending>,
}
impl Store {
    /// Creates the workspace file. `config` is the folder that private files go under.
    pub fn create(workspace: &Workspace, path: &Path, config: &Path) -> Result<Self> {
        create_parent(path)?;
        let bytes = to_bytes(workspace)?;
        private_write(path, &bytes)?;
        Ok(Self {
            path: fs::canonicalize(path)?,
            folder: config.join("private"),
            id: workspace.id.clone(),
            seen: Some(bytes),
            private: Private::default(),
            pending: None,
        })
    }
    pub fn open(path: &Path, config: &Path) -> Result<(Workspace, Self)> {
        let bytes = fs::read(path).context("Cannot open workspace file")?;
        let data: Value = serde_json::from_slice(&bytes)
            .context("Invalid workspace JSON; original file has not been changed")?;
        let version = data.get("version").and_then(Value::as_u64).unwrap_or(1);
        let mut private = Private::default();
        let has_id = data.get("id").is_some();
        let mut workspace = match version {
            1 | 2 => {
                let (workspace, values) = upgrade(data, version, path)?;
                private = values;
                workspace
            }
            v if v == u64::from(VERSION) => serde_json::from_value::<Workspace>(data).context(
                "Invalid workspace structure, or a file from a newer version of postrust",
            )?,
            version => bail!("Unsupported workspace version {version}; update postrust to open it"),
        };
        workspace.normalize()?;
        let mut store = Self {
            path: fs::canonicalize(path)?,
            folder: config.join("private"),
            id: workspace.id.clone(),
            seen: Some(bytes.clone()),
            private,
            pending: if version < u64::from(VERSION) {
                Some(Pending::Upgrade {
                    original: bytes,
                    version,
                })
            } else {
                (!has_id).then_some(Pending::NewId)
            },
        };
        if store.pending.is_none() {
            store.private = store.read_private()?;
        }
        Ok((workspace, store))
    }
    #[cfg(test)]
    pub fn unsaved(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        Self {
            folder: path.with_file_name("private"),
            path,
            id: "test".into(),
            seen: None,
            private: Private::default(),
            pending: Some(Pending::NeverSaved),
        }
    }
    /// Reads the same workspace again.
    pub fn reopen(&self) -> Result<(Workspace, Self)> {
        Self::open(&self.path, self.folder.parent().unwrap_or(&self.folder))
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn private(&self) -> &Private {
        &self.private
    }
    /// What saving would change even without edits, as a message for the user.
    pub fn notice(&self) -> Option<&'static str> {
        match self.pending {
            Some(Pending::Upgrade { .. }) => Some(
                "Upgraded: all variables are private until you move them to Team in F3. Ctrl+S saves the new format",
            ),
            Some(Pending::NewId) => Some("This workspace has a new id. Ctrl+S saves it"),
            _ => None,
        }
    }
    pub fn private_path(&self) -> PathBuf {
        self.folder.join(format!("{}.json", self.id))
    }
    fn read_private(&self) -> Result<Private> {
        let path = self.private_path();
        match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| {
                format!(
                    "Invalid private file {}; it has not been changed",
                    path.display()
                )
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Private::default()),
            Err(error) => {
                Err(error).with_context(|| format!("Cannot read private file {}", path.display()))
            }
        }
    }
    /// Changes private data and saves it at once. The file is read again first,
    /// because another window may have the same workspace open.
    pub fn update_private(&mut self, change: impl FnOnce(&mut Private)) -> Result<()> {
        if self.pending.is_some() {
            change(&mut self.private);
            return Ok(());
        }
        let mut private = match self.read_private() {
            Ok(private) => private,
            Err(error) => {
                change(&mut self.private);
                return Err(error);
            }
        };
        change(&mut private);
        self.private = private;
        self.write_private()
    }
    fn write_private(&self) -> Result<()> {
        create_private_folder(&self.folder)?;
        atomic_write(&self.private_path(), &to_bytes(&self.private)?)
            .context("Cannot save the private file")
    }
    /// Writes the workspace. Without `overwrite`, a file that differs from the
    /// contents last seen is left alone and reported.
    pub fn save(&mut self, workspace: &mut Workspace, overwrite: bool) -> Result<Saved> {
        create_parent(&self.path)?;
        match fs::read(&self.path) {
            Ok(bytes) => {
                if !overwrite && self.seen.as_ref() != Some(&bytes) {
                    return Ok(Saved::ChangedOnDisk);
                }
                serde_json::from_slice::<serde::de::IgnoredAny>(&bytes)
                    .context("Existing workspace is invalid; refusing to replace it")?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("Cannot check the existing workspace"),
        }
        if let Some(Pending::Upgrade { original, version }) = &self.pending {
            // The original can hold credentials, so its backup is kept private too.
            create_private_folder(&self.folder)?;
            let backup = self
                .folder
                .join(format!("{}.v{version}-backup.json", self.id));
            if !backup.exists() {
                private_write(&backup, original)
                    .context("Cannot back up the original workspace")?;
            }
        }
        if self.pending.is_some() {
            self.private.workspace = workspace.name.clone();
            self.write_private()?;
        } else if self.private.workspace != workspace.name {
            let name = workspace.name.clone();
            self.update_private(|private| private.workspace = name)?;
        }
        workspace.declare_private_names(&self.private);
        let bytes = to_bytes(workspace)?;
        atomic_write(&self.path, &bytes).context("Could not save workspace")?;
        self.seen = Some(bytes);
        self.pending = None;
        Ok(Saved::Written)
    }
}
/// Converts older files. Every variable becomes private: a value that a teammate
/// has to ask for is a smaller mistake than a leaked credential.
fn upgrade(data: Value, version: u64, path: &Path) -> Result<(Workspace, Private)> {
    #[derive(Deserialize)]
    struct Profiles {
        active: String,
        profiles: BTreeMap<String, Variables>,
    }
    let list = |key: &str| {
        data.get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let requests = list("requests")
        .into_iter()
        .map(old_request)
        .collect::<Result<Vec<_>>>()?;
    let history = list("history")
        .into_iter()
        .map(|entry| {
            Ok(HistoryEntry {
                request: old_request(entry.get("request").cloned().unwrap_or_default())?,
                outcome: entry
                    .get("outcome")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .into(),
            })
        })
        .take(HISTORY_LIMIT)
        .collect::<Result<Vec<_>>>()?;
    let mut private = Private {
        history,
        ..Private::default()
    };
    let mut environments = vec![Environment::named("Local")];
    if version == 1 {
        let old: Profiles = serde_json::from_value(
            data.get("environments")
                .context("Missing legacy environment")?
                .clone(),
        )
        .context("Invalid legacy environments")?;
        if !old.profiles.contains_key(&old.active) {
            bail!("Missing active environment profile");
        }
        environments = old.profiles.keys().map(Environment::named).collect();
        private.active = Some(old.active);
        private.environments = old.profiles;
    } else if let Some(variables) = data.get("environment") {
        private.shared =
            serde_json::from_value(variables.clone()).context("Invalid workspace environment")?;
    }
    let name = match data.get("name").and_then(Value::as_str) {
        Some(name) if version == 2 => name.to_string(),
        _ => path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    };
    let mut workspace = Workspace {
        version: VERSION,
        id: new_id(),
        name,
        collections: list("collections")
            .iter()
            .filter_map(|name| name.as_str().map(str::to_string))
            .collect(),
        shared: Shared::default(),
        environments,
        requests,
    };
    workspace.declare_private_names(&private);
    Ok((workspace, private))
}
/// Older versions ignored unknown fields, so files may contain some.
fn old_request(mut value: Value) -> Result<Request> {
    let known = serde_json::to_value(Request::default())?;
    if let (Some(fields), Some(known)) = (value.as_object_mut(), known.as_object()) {
        fields.retain(|key, _| known.contains_key(key));
    }
    serde_json::from_value(value).context("Invalid request in workspace")
}
fn to_bytes(value: &impl Serialize) -> Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}
pub fn config_dir() -> Result<PathBuf> {
    Ok(directories::ProjectDirs::from("", "", "postrust")
        .context("No config directory")?
        .config_dir()
        .to_path_buf())
}
fn create_parent(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}
fn create_private_folder(folder: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(folder)
        .with_context(|| format!("Cannot create {}", folder.display()))
}
fn private_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .context("Cannot create file; choose an unused path")?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}
/// Replaces a file in one step. The temporary name is unique, so a leftover from
/// an interrupted save cannot block later ones.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = path.file_name().context("Path has no file name")?;
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = path.with_file_name(format!(
        ".{}.{}-{nanos}-{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = private_write(&temporary, bytes).and_then(|()| Ok(fs::rename(&temporary, path)?));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn directory(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("postrust-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn everything_under(folder: &Path) -> String {
        let mut text = String::new();
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.path().is_file() {
                text += &fs::read_to_string(entry.path()).unwrap();
            }
        }
        text
    }
    #[test]
    fn private_values_and_history_never_reach_the_workspace_file() {
        let dir = directory("private");
        let config = dir.join("config");
        let path = dir.join("api.json");
        let mut workspace = Workspace::default();
        let mut store = Store::create(&workspace, &path, &config).unwrap();
        store
            .update_private(|private| {
                private.shared.insert("api_key".into(), "SECRET-A".into());
                private
                    .values_mut(Some("Local"))
                    .insert("token".into(), "SECRET-B".into());
                private.remember(HistoryEntry {
                    request: Request {
                        bearer: "SECRET-C".into(),
                        ..Request::default()
                    },
                    outcome: "200 OK".into(),
                });
            })
            .unwrap();
        assert_eq!(store.save(&mut workspace, false).unwrap(), Saved::Written);
        let committed = fs::read_to_string(&path).unwrap();
        assert!(!committed.contains("SECRET"), "{committed}");
        assert!(committed.contains("api_key") && committed.contains("token"));
        assert!(committed.ends_with("}\n"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&store.private_path()), 0o600);
            assert_eq!(mode(&config.join("private")), 0o700);
        }
        let (reopened, again) = Store::open(&path, &config).unwrap();
        assert_eq!(reopened, workspace);
        assert_eq!(again.private(), store.private());
        assert!(again.notice().is_none());
        // A teammate has the names, but no values.
        let (theirs, store) = Store::open(&path, &dir.join("teammate")).unwrap();
        let error = theirs.lookup(store.private()).require("token").unwrap_err();
        assert!(error.to_string().contains("no value on this machine"));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn upgrading_a_single_environment_makes_values_private_and_keeps_a_private_backup() {
        let dir = directory("upgrade2");
        let config = dir.join("config");
        let repository = dir.join("repository");
        fs::create_dir_all(&repository).unwrap();
        let path = repository.join("api.json");
        let source = r#"{"version":2,"name":"API","collections":["Users"],"requests":[{"collection":"Users","name":"List","extra":1}],"environment":{"token":"SECRET"},"history":[{"request":{"bearer":"SECRET"},"outcome":"200 OK"}]}"#;
        fs::write(&path, source).unwrap();
        let (mut workspace, mut store) = Store::open(&path, &config).unwrap();
        assert!(store.notice().unwrap().contains("private until"));
        assert_eq!(workspace.requests[0].name, "List");
        assert_eq!(
            workspace
                .lookup(store.private())
                .resolve("{{token}}")
                .unwrap(),
            "SECRET"
        );
        store
            .update_private(|private| private.active = Some("Local".into()))
            .unwrap();
        // Opening and using it must not change anything on disk.
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
        assert!(!config.exists());
        assert_eq!(store.save(&mut workspace, false).unwrap(), Saved::Written);
        assert!(store.notice().is_none());
        assert!(!everything_under(&repository).contains("SECRET"));
        let backup = config
            .join("private")
            .join(format!("{}.v2-backup.json", workspace.id));
        assert_eq!(fs::read_to_string(backup).unwrap(), source);
        let (reopened, store) = Store::open(&path, &config).unwrap();
        assert_eq!(reopened.shared.private, ["token"]);
        assert_eq!(store.private().shared["token"], "SECRET");
        assert_eq!(store.private().history.len(), 1);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn upgrading_the_first_format_restores_every_profile() {
        let dir = directory("upgrade1");
        let path = dir.join("legacy.json");
        let source = r#"{"version":1,"requests":[{"collection":"API","name":"Echo"}],"environments":{"active":"Staging","profiles":{"Local":{"token":"local"},"Staging":{"token":"staging"}}}}"#;
        fs::write(&path, source).unwrap();
        let (mut workspace, mut store) = Store::open(&path, &dir.join("config")).unwrap();
        assert_eq!(workspace.name, "legacy");
        assert_eq!(workspace.collections, ["API"]);
        let names: Vec<_> = workspace.environments.iter().map(|e| &e.name).collect();
        assert_eq!(names, ["Local", "Staging"]);
        let token = |workspace: &Workspace, store: &Store| {
            workspace
                .lookup(store.private())
                .resolve("{{token}}")
                .unwrap()
        };
        assert_eq!(token(&workspace, &store), "staging");
        store.save(&mut workspace, false).unwrap();
        store
            .update_private(|private| private.active = Some("Local".into()))
            .unwrap();
        assert_eq!(token(&workspace, &store), "local");
        assert!(!fs::read_to_string(&path).unwrap().contains("staging"));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn unknown_fields_and_versions_are_refused_instead_of_dropped() {
        let dir = directory("newer");
        let path = dir.join("api.json");
        for (source, message) in [
            (r#"{"version":9}"#, "Unsupported workspace version 9"),
            (
                r#"{"version":3,"id":"a","requests":[{"future":"x"}]}"#,
                "newer version",
            ),
            (r#"{"version":3,"id":"../x"}"#, "Workspace id"),
            ("<<<<<<< HEAD", "Invalid workspace JSON"),
        ] {
            fs::write(&path, source).unwrap();
            let error = Store::open(&path, &dir).unwrap_err();
            assert!(format!("{error:#}").contains(message), "{error:#}");
            assert_eq!(fs::read_to_string(&path).unwrap(), source);
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn saving_reports_changes_made_by_others_and_overwrites_only_when_asked() {
        let dir = directory("conflict");
        let path = dir.join("workspace.json");
        let open = || Store::open(&path, &dir).unwrap();
        assert!(Store::open(&path, &dir).is_err());
        Store::create(&Workspace::default(), &path, &dir).unwrap();
        assert!(Store::create(&Workspace::default(), &path, &dir).is_err());
        let ((mut first, mut first_store), (mut second, mut second_store)) = (open(), open());
        first.add_collection("First").unwrap();
        second.add_collection("Second").unwrap();
        assert_eq!(first_store.save(&mut first, false).unwrap(), Saved::Written);
        assert_eq!(
            second_store.save(&mut second, false).unwrap(),
            Saved::ChangedOnDisk
        );
        assert!(open().0.collections.contains(&"First".into()));
        for overwrite in [true, false] {
            assert_eq!(
                second_store.save(&mut second, overwrite).unwrap(),
                Saved::Written
            );
        }
        assert!(open().0.collections.contains(&"Second".into()));
        fs::remove_file(&path).unwrap();
        assert_eq!(
            second_store.save(&mut second, false).unwrap(),
            Saved::Written
        );
        fs::write(&path, "invalid").unwrap();
        assert_eq!(
            second_store.save(&mut second, false).unwrap(),
            Saved::ChangedOnDisk
        );
        assert!(second_store.save(&mut second, true).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "invalid");
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn two_windows_do_not_lose_each_others_private_changes() {
        let dir = directory("windows");
        let path = dir.join("workspace.json");
        Store::create(&Workspace::default(), &path, &dir).unwrap();
        let (_, mut first) = Store::open(&path, &dir).unwrap();
        let (_, mut second) = Store::open(&path, &dir).unwrap();
        let set = |store: &mut Store, name: &str| {
            store
                .update_private(|p| {
                    p.shared.insert(name.into(), "value".into());
                })
                .unwrap()
        };
        set(&mut first, "a");
        set(&mut second, "b");
        assert_eq!(second.private().shared.len(), 2);
        // A damaged private file is reported and left as it is.
        fs::write(first.private_path(), "broken").unwrap();
        assert!(first.update_private(|p| p.active = None).is_err());
        assert!(Store::open(&path, &dir).is_err());
        assert_eq!(fs::read_to_string(first.private_path()).unwrap(), "broken");
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn removing_the_id_from_a_copy_separates_its_private_data() {
        let dir = directory("copy");
        let (path, copy) = (dir.join("a.json"), dir.join("b.json"));
        let mut workspace = Workspace::default();
        let mut store = Store::create(&workspace, &path, &dir).unwrap();
        store
            .update_private(|p| p.active = Some("Local".into()))
            .unwrap();
        store.save(&mut workspace, false).unwrap();
        let mut data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        data.as_object_mut().unwrap().remove("id");
        fs::write(&copy, data.to_string()).unwrap();
        let (mut workspace, mut store) = Store::open(&copy, &dir).unwrap();
        assert!(store.notice().unwrap().contains("new id"));
        store
            .update_private(|p| {
                p.shared.insert("only".into(), "copy".into());
            })
            .unwrap();
        assert!(!store.private_path().exists());
        store.save(&mut workspace, false).unwrap();
        let (_, again) = Store::open(&copy, &dir).unwrap();
        assert_eq!(again.private().shared["only"], "copy");
        let (_, original) = Store::open(&path, &dir).unwrap();
        assert!(original.private().shared.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn leftovers_from_an_interrupted_save_do_not_block_saving() {
        let dir = directory("leftover");
        let path = dir.join("workspace.json");
        fs::write(path.with_extension("json.tmp"), "partial").unwrap();
        for _ in 0..2 {
            atomic_write(&path, b"{}").unwrap();
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
}
