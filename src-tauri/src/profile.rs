//! Relay's local catalog. A new key becomes visible only when the settings
//! file referring to it is atomically replaced. Codex owns completed chat history.
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};
use url::Url;
use uuid::Uuid;

mod chats;
mod images;
#[cfg(windows)]
mod windows;
pub use chats::ChatIndex;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    Storage,
    InvalidName,
    InvalidUrl,
    InvalidModel,
    InvalidKey,
    ImageLimit,
    InvalidImage,
    MissingImage,
    TextOnlyModel,
    MissingProvider,
    MissingWorkspace,
}

impl From<io::Error> for Problem {
    fn from(_: io::Error) -> Self {
        Self::Storage
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub id: Uuid,
    pub name: String,
    pub base_url: String,
    pub models: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text_only_models: Vec<String>,
}

impl Provider {
    pub(crate) fn codex_id(&self) -> String {
        format!("relay_{}", self.id.simple())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInput {
    id: Option<Uuid>,
    name: String,
    base_url: String,
    models: Vec<String>,
    #[serde(default)]
    text_only_models: Vec<String>,
    key: Option<String>,
}

impl ProviderInput {
    fn normalize(self) -> Result<Self, Problem> {
        let name = self.name.trim();
        if name.is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
            return Err(Problem::InvalidName);
        }
        let base_url = normalize_url(self.base_url.trim())?;
        let mut models = Vec::new();
        for raw in self.models {
            let model = raw.trim();
            if model.is_empty()
                || model.len() > 256
                || model
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control() || c == ',')
            {
                return Err(Problem::InvalidModel);
            }
            if !models.iter().any(|m| m == model) {
                models.push(model.to_owned());
            }
        }
        if models.is_empty() {
            return Err(Problem::InvalidModel);
        }
        let key = self.key.as_deref().map(str::trim);
        if key.is_some_and(|k| {
            k.is_empty() || k.len() > 8192 || !k.bytes().all(|b| b.is_ascii_graphic())
        }) {
            return Err(Problem::InvalidKey);
        }
        let text_only_models = models
            .iter()
            .filter(|id| self.text_only_models.contains(id))
            .cloned()
            .collect();
        Ok(Self {
            id: self.id,
            text_only_models,
            name: name.to_owned(),
            base_url,
            models,
            key: key.map(str::to_owned),
        })
    }
}

#[derive(Deserialize, Serialize)]
struct Entry {
    provider: Provider,
    credential: Uuid,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Workspace {
    pub id: Uuid,
    pub path: PathBuf,
}

#[derive(Default, Deserialize, Serialize)]
struct Catalog {
    providers: Vec<Entry>,
    workspaces: Vec<Workspace>,
    selected: Option<Uuid>,
}

#[derive(Serialize)]
pub struct Settings {
    pub providers: Vec<Provider>,
    pub workspaces: Vec<Workspace>,
    pub selected: Option<Uuid>,
}

/// A workspace and provider resolved from private settings for one submission.
pub(crate) struct Target {
    pub(crate) provider: Provider,
    pub(crate) model: String,
    pub(crate) cwd: PathBuf,
    pub(crate) auth_dir: PathBuf,
}

pub struct Profile {
    root: PathBuf,
    catalog: Catalog,
    _lock: File,
}

impl Profile {
    // Keep the lock only for a single local operation, never while a turn runs.
    pub fn open(root: PathBuf) -> Result<Self, Problem> {
        private_dir(&root)?;
        let lock = private_writer().create(true).open(root.join(".lock"))?;
        lock.lock()?;
        let catalog = read_catalog(&root)?;
        Ok(Self {
            root,
            catalog,
            _lock: lock,
        })
    }

    /// The window receives a complete snapshot after every successful mutation.
    /// Older catalogs used the last added workspace as their startup selection.
    pub fn settings(self) -> Settings {
        Settings {
            selected: self
                .catalog
                .selected
                .or_else(|| self.catalog.workspaces.last().map(|w| w.id)),
            providers: self
                .catalog
                .providers
                .into_iter()
                .map(|e| e.provider)
                .collect(),
            workspaces: self.catalog.workspaces,
        }
    }

    pub fn add_workspace(mut self, path: &Path) -> Result<Settings, Problem> {
        let path = directory(path)?;
        let id = match self.catalog.workspaces.iter().find(|w| w.path == path) {
            Some(existing) => existing.id,
            None => {
                let id = Uuid::new_v4();
                self.catalog.workspaces.push(Workspace { id, path });
                id
            }
        };
        self.select_workspace(id)
    }

    pub fn select_workspace(mut self, id: Uuid) -> Result<Settings, Problem> {
        if !self.catalog.workspaces.iter().any(|w| w.id == id) {
            return Err(Problem::MissingWorkspace);
        }
        if self.catalog.selected != Some(id) {
            self.catalog.selected = Some(id);
            self.commit()?;
        }
        Ok(self.settings())
    }

    pub fn save_provider(mut self, input: ProviderInput) -> Result<Settings, Problem> {
        let input = input.normalize()?;
        let index = input.id.map(|id| self.provider_index(id)).transpose()?;
        let previous = index.map(|i| &self.catalog.providers[i]);
        // An existing thread can never follow an edit to another endpoint.
        let same = previous.filter(|p| p.provider.base_url == input.base_url);
        let provider = Provider {
            id: same.map_or_else(Uuid::new_v4, |e| e.provider.id),
            name: input.name,
            base_url: input.base_url,
            models: input.models,
            text_only_models: input.text_only_models,
        };
        let old_key = previous.map(|e| e.credential);
        let credential = match input.key {
            Some(key) => {
                let id = Uuid::new_v4();
                write_private(&key_path(&self.root, id), key.as_bytes())?;
                id
            }
            None => {
                let id = same.ok_or(Problem::InvalidKey)?.credential;
                check_key(&key_path(&self.root, id))?;
                id
            }
        };
        let entry = Entry {
            provider,
            credential,
        };
        match index {
            Some(i) => self.catalog.providers[i] = entry,
            None => self.catalog.providers.push(entry),
        }
        if let Err(err) = self.commit() {
            if Some(credential) != old_key {
                self.retire(credential);
            }
            return Err(err);
        }
        if let Some(id) = old_key.filter(|id| *id != credential) {
            self.retire(id);
        }
        Ok(self.settings())
    }

    /// The first provider supplies defaults only for new chats.
    pub fn default_provider(mut self, id: Uuid) -> Result<Settings, Problem> {
        let index = self.provider_index(id)?;
        self.catalog.providers[..=index].rotate_right(1);
        self.commit()?;
        Ok(self.settings())
    }

    pub fn remove_provider(mut self, id: Uuid) -> Result<Settings, Problem> {
        let index = self.provider_index(id)?;
        let entry = self.catalog.providers.remove(index);
        self.commit()?;
        self.retire(entry.credential);
        Ok(self.settings())
    }

    pub(crate) fn target(
        &self,
        workspace: Uuid,
        provider: Uuid,
        model: String,
    ) -> Result<Target, Problem> {
        let path = &self
            .catalog
            .workspaces
            .iter()
            .find(|w| w.id == workspace)
            .ok_or(Problem::MissingWorkspace)?
            .path;
        let cwd = directory(path)?;
        if &cwd != path {
            return Err(Problem::MissingWorkspace);
        }
        let entry = &self.catalog.providers[self.provider_index(provider)?];
        if !entry.provider.models.contains(&model) {
            return Err(Problem::InvalidModel);
        }
        check_key(&key_path(&self.root, entry.credential))?;
        Ok(Target {
            provider: entry.provider.clone(),
            model,
            cwd,
            auth_dir: self.root.clone(),
        })
    }

    fn provider_index(&self, id: Uuid) -> Result<usize, Problem> {
        self.catalog
            .providers
            .iter()
            .position(|e| e.provider.id == id)
            .ok_or(Problem::MissingProvider)
    }

    fn commit(&self) -> Result<(), Problem> {
        self.replace("settings.json", &self.catalog)
    }

    fn replace(&self, name: &str, value: &impl Serialize) -> Result<(), Problem> {
        let data = serde_json::to_vec_pretty(value).map_err(|_| Problem::Storage)?;
        let tmp = self.root.join(format!("{}.tmp", Uuid::new_v4()));
        write_private(&tmp, &data)?;
        if let Err(err) = fs::rename(&tmp, self.root.join(name)) {
            let _ = fs::remove_file(tmp);
            return Err(err.into());
        }
        Ok(())
    }

    fn retire(&self, credential: Uuid) {
        let _ = fs::remove_file(key_path(&self.root, credential));
    }
}

fn normalize_url(value: &str) -> Result<String, Problem> {
    let url = Url::parse(value).map_err(|_| Problem::InvalidUrl)?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || value.chars().any(|c| c.is_whitespace() || c.is_control())
        || !value.split_once("://").is_some_and(|(scheme, rest)| {
            scheme.eq_ignore_ascii_case(url.scheme()) && !rest.starts_with('/')
        })
        || value.contains('\\')
    {
        return Err(Problem::InvalidUrl);
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

fn directory(path: &Path) -> Result<PathBuf, Problem> {
    let canonical = dunce::canonicalize(path).map_err(|_| Problem::MissingWorkspace)?;
    if !canonical.is_dir() || canonical.to_str().is_none() || fs::read_dir(&canonical).is_err() {
        return Err(Problem::MissingWorkspace);
    }
    Ok(canonical)
}

fn read_catalog(root: &Path) -> Result<Catalog, Problem> {
    match fs::read(root.join("settings.json")) {
        Ok(data) => serde_json::from_slice(&data).map_err(|_| Problem::Storage),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Catalog::default()),
        Err(_) => Err(Problem::Storage),
    }
}

fn key_path(root: &Path, id: Uuid) -> PathBuf {
    root.join(format!("{id}.key"))
}

const TOKEN_FLAG: &str = "--relay-provider-token";

pub(crate) fn token_args(provider: Uuid) -> [String; 2] {
    [TOKEN_FLAG.into(), provider.to_string()]
}

/// Codex runs Relay in the profile directory and captures stdout. A malformed
/// auth invocation must exit without opening a WebView or logging key material.
pub fn run_token_mode() -> Option<ExitCode> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != TOKEN_FLAG {
        return None;
    }
    let mut stdout = io::stdout().lock();
    let id = args.next().and_then(|s| s.to_str()?.parse::<Uuid>().ok());
    if !stdout.is_terminal()
        && args.next().is_none()
        && let Some(id) = id
        && let Ok(root) = std::env::current_dir()
        && write_token(&root, id, &mut stdout).is_ok()
    {
        Some(ExitCode::SUCCESS)
    } else {
        Some(ExitCode::FAILURE)
    }
}

fn write_token(root: &Path, provider: Uuid, mut output: impl Write) -> Result<(), Problem> {
    #[cfg(unix)]
    check_unix(&fs::symlink_metadata(root)?, 0o700)?;
    let lock = File::open(root.join(".lock"))?;
    lock.lock_shared()?;
    let catalog = read_catalog(root)?;
    let entry = catalog
        .providers
        .iter()
        .find(|e| e.provider.id == provider)
        .ok_or(Problem::MissingProvider)?;
    let path = key_path(root, entry.credential);
    check_key(&path)?;
    output.write_all(&fs::read(path)?)?;
    output.flush()?;
    Ok(())
}

fn check_key(path: &Path) -> Result<(), Problem> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > 8192 {
        return Err(Problem::Storage);
    }
    #[cfg(unix)]
    check_unix(&metadata, 0o600)?;
    Ok(())
}

fn private_writer() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    options
}

fn write_private(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut file = private_writer().create_new(true).open(path)?;
    let result = (|| {
        #[cfg(unix)]
        check_unix(&file.metadata()?, 0o600)?;
        file.write_all(data)?;
        file.sync_all()
    })();
    if result.is_err() {
        drop(file);
        let _ = fs::remove_file(path);
    }
    result
}

fn private_dir(root: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(root)?;
    let metadata = fs::symlink_metadata(root)?;
    if !metadata.is_dir() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    #[cfg(windows)]
    windows::protect(root)?;
    #[cfg(unix)]
    check_unix(&metadata, 0o700)?;
    Ok(())
}

#[cfg(unix)]
fn check_unix(metadata: &fs::Metadata, expected: u32) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    // SAFETY: geteuid takes no arguments and always returns the effective uid.
    if metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o777 != expected {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
