// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Builds the extension host a project loads (ADR-0686, REQ-1457).
//!
//! The bundled extensions and each directory under the project's
//! `.vlie/extensions/` that holds a `vlie-extension.toml` are read here, the
//! same way for `vlie check` and the language server. Every manifest and
//! entry file is untrusted input: the manifest is validated before its
//! entry is read, the entry must sit inside the extension's directory and
//! be reached through no symbolic link, and an extension that fails any
//! check is left out and reported (REQ-1459).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use salsa::Setter;
use smol_str::SmolStr;
use std::io::Read as _;
use vlie_extension_starlark::{
    ExtensionOrigin, ExtensionSource, MANIFEST_FILE, Manifest, StarlarkHost,
    manifest::MAX_SOURCE_BYTES,
};
use vlie_project_model::Config;
use vlie_salsa::{Db, ExtensionConfigFile, ExtensionConfigFiles, VlieDatabase};

/// The directory, under a project's root, that holds its own extensions.
pub const PROJECT_EXTENSIONS_DIR: &str = ".vlie/extensions";

/// An extension that wasn't loaded, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusedExtension {
    /// The source directory or the identity of a bundled extension or pack.
    pub location: String,
    pub reason: String,
}

impl RefusedExtension {
    pub(crate) fn project(dir: &Path, reason: String) -> Self {
        Self {
            location: dir.display().to_string(),
            reason,
        }
    }
}

impl std::fmt::Display for RefusedExtension {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "extension {} wasn't loaded: {}",
            self.location, self.reason
        )
    }
}

/// One in-project extension's manifest, read and validated.
pub(crate) struct ProjectManifest {
    /// The extension's directory.
    pub(crate) dir: PathBuf,
    /// The manifest file's text.
    pub(crate) text: Arc<str>,
    /// What the text declares.
    pub(crate) manifest: Manifest,
}

/// The valid manifests under a trusted project's `.vlie/extensions/`.
pub(crate) struct ProjectManifests {
    /// The one extension each ID names.
    pub(crate) by_id: BTreeMap<SmolStr, ProjectManifest>,
    /// Extensions with an invalid manifest or an ID another one has.
    pub(crate) refused: Vec<RefusedExtension>,
    /// Extension directories skipped for lack of trust.
    pub(crate) skipped: Vec<PathBuf>,
}

/// Read every manifest `project_root` holds, of any extension kind. Two
/// extensions with the same ID are both refused.
pub(crate) fn project_manifests(project_root: &Path, trust: ExtensionTrust) -> ProjectManifests {
    let (dirs, mut refused) = project_extension_dirs(project_root);
    if trust == ExtensionTrust::Untrusted {
        return ProjectManifests {
            by_id: BTreeMap::new(),
            refused,
            skipped: dirs,
        };
    }
    let mut found: BTreeMap<SmolStr, Vec<ProjectManifest>> = BTreeMap::new();
    for dir in dirs {
        let read = read_regular_file(&dir.join(MANIFEST_FILE))
            .and_then(|text| Ok((Manifest::parse(&text).map_err(|e| e.to_string())?, text)));
        match read {
            Ok((manifest, text)) => {
                found
                    .entry(manifest.id.clone())
                    .or_default()
                    .push(ProjectManifest {
                        dir,
                        text: Arc::from(text),
                        manifest,
                    });
            }
            Err(reason) => refused.push(RefusedExtension::project(&dir, reason)),
        }
    }
    let mut by_id = BTreeMap::new();
    for (id, mut same) in found {
        if same.len() == 1 {
            by_id.extend(same.pop().map(|one| (id, one)));
            continue;
        }
        refused.extend(same.iter().map(|one| {
            RefusedExtension::project(
                &one.dir,
                format!("another extension in the project also has id `{id}`"),
            )
        }));
    }
    ProjectManifests {
        by_id,
        refused,
        skipped: Vec::new(),
    }
}

/// The text of the entry file `entry` names in the extension's directory.
/// The manifest's entry is a relative path with no `..`; a symbolic link
/// anywhere on it could still leave the directory, so one is refused.
pub(crate) fn read_entry(dir: &Path, entry: &str) -> Result<String, String> {
    let mut walked = dir.to_path_buf();
    for segment in Path::new(entry).components() {
        walked.push(segment);
        let meta = std::fs::symlink_metadata(&walked)
            .map_err(|e| format!("can't read {}: {e}", walked.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "{} is a symbolic link, which an extension may not use",
                walked.display()
            ));
        }
    }
    read_regular_file(&dir.join(entry))
}

/// The text of the regular file `path`, refusing a symbolic link and a file
/// over the size cap.
pub(crate) fn read_regular_file(path: &Path) -> Result<String, String> {
    let file = vlie_runtime::filesystem::open_read_no_follow(path)
        .map_err(|e| format!("can't read {}: {e}", path.display()))?;
    read_source_handle(path, file)
}

/// The text of the Starlark source `path` names, following a symbolic link.
/// It never reads more than the size cap, whatever the file does meanwhile.
///
/// # Errors
///
/// Says why the path can't be read, isn't a regular file, isn't UTF-8 or is
/// larger than [`MAX_SOURCE_BYTES`].
pub fn read_source_file(path: &Path) -> Result<String, String> {
    let file = vlie_runtime::filesystem::open_read(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::InvalidInput {
            format!("{} isn't a regular file", path.display())
        } else {
            format!("can't read {}: {error}", path.display())
        }
    })?;
    read_source_handle(path, file)
}

fn read_source_handle(path: &Path, file: std::fs::File) -> Result<String, String> {
    let unreadable = |e: std::io::Error| format!("can't read {}: {e}", path.display());
    let mut bytes = Vec::new();
    file.take(MAX_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err(format!(
            "{} is larger than {MAX_SOURCE_BYTES} bytes",
            path.display()
        ));
    }
    String::from_utf8(bytes).map_err(|_| format!("{} isn't UTF-8", path.display()))
}

/// The directories under `root`'s `.vlie/extensions/` that hold a
/// manifest, in path order so every run reads them alike, alongside any
/// symlink or I/O refusal encountered along `.vlie/extensions/`.
fn project_extension_dirs(root: &Path) -> (Vec<PathBuf>, Vec<RefusedExtension>) {
    if vlie_runtime::filesystem::is_confined() {
        let base = root.join(PROJECT_EXTENSIONS_DIR);
        let entries = match vlie_runtime::filesystem::read_directory(&base) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return (Vec::new(), Vec::new());
            }
            Err(err) => {
                return (
                    Vec::new(),
                    vec![RefusedExtension::project(
                        &base,
                        format!("can't read {}: {err}", base.display()),
                    )],
                );
            }
        };
        let mut dirs = Vec::new();
        let mut refused = Vec::new();
        for entry in entries {
            let path = base.join(entry.name);
            match entry.kind {
                vlie_runtime::filesystem::EntryKind::Directory => {
                    let manifest_path = path.join(MANIFEST_FILE);
                    match vlie_runtime::filesystem::read_path_exists(&manifest_path) {
                        Ok(true) => dirs.push(path),
                        Ok(false) => {}
                        Err(err) => {
                            refused.push(RefusedExtension::project(
                                &path,
                                format!("can't read {}: {err}", manifest_path.display()),
                            ));
                        }
                    }
                }
                vlie_runtime::filesystem::EntryKind::Other => {
                    refused.push(RefusedExtension::project(
                        &path,
                        format!(
                            "{} is a symbolic link, which an extension may not use",
                            path.display()
                        ),
                    ));
                }
                vlie_runtime::filesystem::EntryKind::File => {}
            }
        }
        dirs.sort();
        refused.sort_by(|a, b| a.location.cmp(&b.location));
        return (dirs, refused);
    }

    let mut walked = root.to_path_buf();
    for segment in Path::new(PROJECT_EXTENSIONS_DIR).components() {
        walked.push(segment);
        let meta = match std::fs::symlink_metadata(&walked) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return (Vec::new(), Vec::new());
            }
            Err(err) => {
                return (
                    Vec::new(),
                    vec![RefusedExtension::project(
                        &walked,
                        format!("can't read {}: {err}", walked.display()),
                    )],
                );
            }
        };
        if meta.file_type().is_symlink() {
            // If an intermediate directory (`.vlie`) is a symlink but
            // `.vlie/extensions` does not exist behind it, a project without
            // extensions should not get a warning on every load.
            let target_dir = root.join(PROJECT_EXTENSIONS_DIR);
            if walked != target_dir
                && matches!(
                    std::fs::symlink_metadata(&target_dir),
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound
                )
            {
                return (Vec::new(), Vec::new());
            }
            return (
                Vec::new(),
                vec![RefusedExtension::project(
                    &walked,
                    format!(
                        "{} is a symbolic link, which an extension may not use",
                        walked.display()
                    ),
                )],
            );
        }
        if !meta.file_type().is_dir() {
            return (
                Vec::new(),
                vec![RefusedExtension::project(
                    &walked,
                    format!("{} isn't a directory", walked.display()),
                )],
            );
        }
    }
    let entries = match std::fs::read_dir(&walked) {
        Ok(entries) => entries,
        Err(err) => {
            return (
                Vec::new(),
                vec![RefusedExtension::project(
                    &walked,
                    format!("can't read {}: {err}", walked.display()),
                )],
            );
        }
    };
    let mut dirs = Vec::new();
    let mut refused = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => {
                refused.push(RefusedExtension::project(
                    &walked,
                    format!("can't read {}: {err}", walked.display()),
                ));
                continue;
            }
        };
        let path = entry.path();
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            Err(err) => {
                refused.push(RefusedExtension::project(
                    &path,
                    format!("can't read {}: {err}", path.display()),
                ));
                continue;
            }
        };
        if kind.is_symlink() {
            refused.push(RefusedExtension::project(
                &path,
                format!(
                    "{} is a symbolic link, which an extension may not use",
                    path.display()
                ),
            ));
            continue;
        }
        if !kind.is_dir() {
            continue;
        }
        let manifest_path = path.join(MANIFEST_FILE);
        match std::fs::symlink_metadata(&manifest_path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                refused.push(RefusedExtension::project(
                    &path,
                    format!(
                        "{} is a symbolic link, which an extension may not use",
                        manifest_path.display()
                    ),
                ));
            }
            Ok(_) => dirs.push(path),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                refused.push(RefusedExtension::project(
                    &path,
                    format!("can't read {}: {err}", manifest_path.display()),
                ));
            }
        }
    }
    dirs.sort();
    refused.sort_by(|a, b| a.location.cmp(&b.location));
    (dirs, refused)
}

/// Whether workspace-supplied extensions may be evaluated.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExtensionTrust {
    /// The workspace is trusted.
    Trusted,
    /// The workspace is untrusted.
    Untrusted,
}

impl From<bool> for ExtensionTrust {
    fn from(trusted: bool) -> Self {
        if trusted {
            Self::Trusted
        } else {
            Self::Untrusted
        }
    }
}

/// The extensions available to the workspace and the sources omitted.
pub struct CollectedExtensions {
    /// Runtime hosts ready for analysis.
    pub host: crate::ExtensionHosts,
    /// Extensions refused because loading failed.
    pub refused: Vec<RefusedExtension>,
    /// Extension directories skipped for lack of trust.
    pub skipped: Vec<PathBuf>,
}

impl CollectedExtensions {
    /// Admit a pinned binary component and record a refused pack in the same
    /// report as other extension load failures. A refusal leaves admitted
    /// extensions available.
    pub fn admit_pack(&mut self, pack: vlie_extension_wasm::PackSource<'_>) {
        if let Err(refusal) = self.host.admit_pack(pack) {
            self.refused.push(refusal);
        }
    }
}

/// The extensions omitted when installing workspace inputs.
pub struct ExtensionReport {
    /// Extensions refused because loading failed.
    pub refused: Vec<RefusedExtension>,
    /// Extension directories skipped for lack of trust.
    pub skipped: Vec<PathBuf>,
}

/// Collect the bundled plugins and, for trusted workspaces, the project's.
/// A trusted project extension replaces a bundled extension of the same ID.
/// Two project extensions with the same ID are both refused. An extension
/// that only holds a script is left to [`crate::collect_scripts`].
pub fn collect_extensions(project_root: &Path, trust: ExtensionTrust) -> CollectedExtensions {
    let ProjectManifests {
        by_id,
        mut refused,
        skipped,
    } = project_manifests(project_root, trust);
    let mut host = StarlarkHost::default();
    for bundled in StarlarkHost::bundled_sources() {
        let id = match Manifest::parse(&bundled.manifest) {
            Ok(m) => m.id,
            Err(e) => {
                refused.push(RefusedExtension {
                    location: "bundled".into(),
                    reason: e.to_string(),
                });
                continue;
            }
        };
        if by_id.contains_key(&id) {
            continue;
        }
        if let Err(e) = host.load_source(&bundled) {
            refused.push(RefusedExtension {
                location: id.to_string(),
                reason: e.to_string(),
            });
            continue;
        }
    }
    for project in by_id.into_values() {
        let Some(plugin) = &project.manifest.plugin else {
            continue;
        };
        // Evaluating the entry file is what finds an unbound name, a
        // `load`, or a budget overrun, so a refusal reaches the user
        // here, once, rather than a log line per analysis.
        let loaded = read_entry(&project.dir, &plugin.entry).and_then(|entry| {
            let source = ExtensionSource {
                origin: ExtensionOrigin::Project(project.dir.clone()),
                manifest: project.text,
                entry: Arc::from(entry),
            };
            host.load_source(&source).map_err(|e| e.to_string())
        });
        if let Err(reason) = loaded {
            refused.push(RefusedExtension::project(&project.dir, reason));
        }
    }
    CollectedExtensions {
        host: host.into(),
        refused,
        skipped,
    }
}

/// Sets the extension host and structural input from trusted workspace
/// extensions, bundled extensions, and the configuration's `[extensions]`
/// table. Returns refused extensions and directories skipped for lack of
/// trust, for the caller to report (REQ-1459).
pub fn apply_extensions(
    db: &mut VlieDatabase,
    config: &Config,
    project_root: &Path,
    trust: ExtensionTrust,
) -> ExtensionReport {
    let collected = collect_extensions(project_root, trust);
    apply_collected_extensions(db, config, project_root, collected)
}

/// Install a discovered collection, including any pinned packs its caller
/// admitted, and return its load refusals for the workspace's diagnostic report.
pub fn apply_collected_extensions(
    db: &mut VlieDatabase,
    config: &Config,
    project_root: &Path,
    collected: CollectedExtensions,
) -> ExtensionReport {
    let CollectedExtensions {
        host,
        refused,
        skipped,
    } = collected;
    let enable: BTreeSet<SmolStr> = config.extensions.enable.iter().map(SmolStr::new).collect();
    let disable: BTreeSet<SmolStr> = config.extensions.disable.iter().map(SmolStr::new).collect();
    db.set_extension_host(Arc::new(host), enable, disable);
    let config_names = ConfigNames::of_db(db);
    let config = read_extension_config(project_root, &config_names);
    if let Some(input) = db.extension_config_files() {
        if input.root(db) != &config.root {
            input.set_root(db).to(config.root);
        }
        if input.files(db) != &config.files {
            input.set_files(db).to(config.files);
        }
        if input.imported(db) != &config.imported {
            input.set_imported(db).to(config.imported);
        }
    } else {
        let input = ExtensionConfigFiles::builder(config.root, config.files, config.imported)
            .durability(vlie_salsa::Durability::MEDIUM)
            .new(db);
        db.set_extension_config_files(input);
    }
    ExtensionReport { refused, skipped }
}

/// Explain that skipped extensions can affect generated member diagnostics.
pub fn skipped_extensions_notice(
    skipped: &[PathBuf],
    policy: vlie_project_model::TrustPolicy,
) -> String {
    let advice = match policy {
        vlie_project_model::TrustPolicy::UserList => " Run `vlie trust --grant` in the workspace.",
        vlie_project_model::TrustPolicy::ClientUntrusted => {
            " Grant workspace trust in your editor."
        }
        vlie_project_model::TrustPolicy::ClientTrusted => "",
    };
    format!(
        "Workspace extensions skipped until trusted: {}.{} Diagnostics about generated members may be wrong until then.",
        skipped
            .iter()
            .map(|path| path.to_string_lossy().escape_debug().to_string())
            .collect::<Vec<_>>()
            .join(", "),
        advice,
    )
}

/// The configuration file names the loaded extensions read, each with the
/// keyword its import lines start with, if any (ADR-0687, ADR-0688).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfigNames {
    keywords: BTreeMap<SmolStr, Option<SmolStr>>,
}

impl ConfigNames {
    fn insert_keyword(
        keywords: &mut BTreeMap<SmolStr, Option<SmolStr>>,
        name: SmolStr,
        import: Option<SmolStr>,
    ) {
        keywords
            .entry(name)
            .and_modify(|existing| {
                if existing.is_none() {
                    *existing = import.clone();
                }
            })
            .or_insert(import);
    }

    /// Configuration names of bundled manifests, before workspace discovery
    /// installs a host. Startup watchers use these to cover early changes.
    pub fn bundled() -> Self {
        let mut keywords = BTreeMap::new();
        for source in StarlarkHost::bundled_sources() {
            let manifest = Manifest::parse(&source.manifest).ok();
            if let Some(plugin) = manifest.and_then(|m| m.plugin) {
                for name in plugin.config {
                    Self::insert_keyword(&mut keywords, name, plugin.config_import.clone());
                }
            }
        }
        Self { keywords }
    }

    /// Configuration names of bundled manifests plus, when trusted, any project
    /// extensions under `project_root/.vlie/extensions/`. A trusted project
    /// extension overriding a bundled ID replaces its config names.
    pub fn for_workspace(project_root: &Path, trust: ExtensionTrust) -> Self {
        if trust == ExtensionTrust::Untrusted {
            return Self::bundled();
        }
        let manifests = project_manifests(project_root, ExtensionTrust::Trusted);
        let mut keywords = BTreeMap::new();
        for source in StarlarkHost::bundled_sources() {
            let Some(manifest) = Manifest::parse(&source.manifest).ok() else {
                continue;
            };
            if manifests.by_id.contains_key(&manifest.id) {
                continue;
            }
            if let Some(plugin) = manifest.plugin {
                for name in plugin.config {
                    Self::insert_keyword(&mut keywords, name, plugin.config_import.clone());
                }
            }
        }
        for manifest in manifests.by_id.into_values() {
            if let Some(plugin) = manifest.manifest.plugin {
                for name in plugin.config {
                    Self::insert_keyword(&mut keywords, name, plugin.config_import.clone());
                }
            }
        }
        Self { keywords }
    }

    /// The names of the database's loaded extensions.
    pub fn of_db(db: &dyn Db) -> ConfigNames {
        let mut keywords = BTreeMap::new();
        for extension in &*db.active_extensions().extensions {
            for name in &extension.config_files {
                Self::insert_keyword(&mut keywords, name.clone(), extension.config_import.clone());
            }
        }
        ConfigNames { keywords }
    }

    /// Whether a file of this name is a configuration file.
    pub fn contains(&self, name: &str) -> bool {
        self.keywords.contains_key(name)
    }

    /// The configuration file names, in order.
    pub fn names(&self) -> impl Iterator<Item = &SmolStr> {
        self.keywords.keys()
    }
}

/// What the bootstrap read for the extensions' configuration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtensionConfig {
    /// The project root's logical path.
    pub root: SmolStr,
    pub files: Arc<[ExtensionConfigFile]>,
    pub imported: Arc<[ExtensionConfigFile]>,
}

impl ExtensionConfig {
    /// The files on the disk an edit to which changes this configuration:
    /// each file read, each named import even before it exists, and for
    /// an archive entry the archive.
    pub fn watched_paths(&self) -> BTreeSet<PathBuf> {
        self.files
            .iter()
            .chain(self.imported.iter())
            .flat_map(|file| std::iter::once(file.path()).chain(file.imports.iter().cloned()))
            .map(|path| {
                let disk = path.split_once("!/").map_or(path.as_str(), |(a, _)| a);
                vlie_core::path_from_logical(disk)
            })
            .collect()
    }
}

/// Reads every configuration file `names` names under `project_root`, and
/// every file their import lines name, logging each file it refuses
/// (REQ-1484, REQ-1498). The language server calls it again when one of
/// them changes (REQ-1497).
pub fn read_extension_config(project_root: &Path, names: &ConfigNames) -> ExtensionConfig {
    read_extension_config_with_env(project_root, names, &|name| std::env::var(name))
}

fn read_extension_config_with_env(
    project_root: &Path,
    names: &ConfigNames,
    env: &dyn Fn(&str) -> Result<String, std::env::VarError>,
) -> ExtensionConfig {
    let root = std::fs::canonicalize(project_root).unwrap_or_else(|_| project_root.to_path_buf());
    let (mut files, mut skipped) = collect_config_files(&root, &names.names().cloned().collect());
    let imported = read_imports(&mut files, names, &mut skipped, env);
    for reason in &skipped {
        tracing::warn!(%reason, "extension configuration file refused");
    }
    ExtensionConfig {
        root: vlie_core::logical_path(&root),
        files: Arc::from(files),
        imported: Arc::from(imported),
    }
}

/// The path an import line of `keyword` names, or `None` for any other
/// line.
fn import_target<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    let line = line.trim();
    let rest = line.strip_prefix(keyword)?;
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let target = rest.trim();
    (!target.is_empty()).then_some(target)
}

/// `written` with each `<NAME>` replaced by the environment variable
/// `NAME`, and a leading `~` by the home directory.
fn expand(
    written: &str,
    env: &dyn Fn(&str) -> Result<String, std::env::VarError>,
) -> Result<String, String> {
    let mut out = String::new();
    let mut rest = written;
    while let Some(start) = rest.find('<') {
        let Some(len) = rest[start..].find('>') else {
            break;
        };
        let name = &rest[start + 1..start + len];
        let value = env(name).map_err(|_| format!("environment variable `{name}` isn't set"))?;
        out.push_str(&rest[..start]);
        out.push_str(&value);
        rest = &rest[start + len + 1..];
    }
    out.push_str(rest);
    if let Some(tail) = out.strip_prefix('~')
        && (tail.is_empty() || tail.starts_with('/'))
    {
        let home = env("HOME").map_err(|_| "the home directory isn't known".to_string())?;
        out = format!("{home}{tail}");
    }
    Ok(out)
}

/// A file an import names: on the disk, or an entry of an archive.
struct ImportTarget {
    disk: PathBuf,
    entry: Option<String>,
}

impl ImportTarget {
    fn resolve(
        dir: &Path,
        written: &str,
        env: &dyn Fn(&str) -> Result<String, std::env::VarError>,
    ) -> Result<ImportTarget, String> {
        let expanded = expand(written, env)?;
        let (disk, entry) = match expanded.split_once("!/") {
            Some((archive, entry)) if !entry.is_empty() => (archive, Some(entry.to_string())),
            _ => (expanded.as_str(), None),
        };
        let disk = vlie_core::join_path(dir, Path::new(disk));
        // A confined worker records in `watched_paths` only a name its grants
        // reach without a link, and resolves nothing afterwards. Reading the
        // import authorizes its own handle.
        if vlie_runtime::filesystem::is_confined() {
            let disk = vlie_project_model::normalize_path(&disk);
            vlie_runtime::filesystem::read_path_exists(&disk)
                .map_err(|e| format!("can't read {}: {e}", disk.display()))?;
            return Ok(ImportTarget { disk, entry });
        }
        let disk = match std::fs::canonicalize(&disk) {
            Ok(canonical) => canonical,
            // A missing import has no text to deliver, but its path must
            // remain visible to the watcher so creation can be observed.
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                vlie_vfs::Vfs::canonical_path(&vlie_project_model::normalize_path(&disk))
            }
            Err(error) => return Err(format!("can't read {}: {error}", disk.display())),
        };
        Ok(ImportTarget { disk, entry })
    }

    /// The logical directory and name the file is recorded under.
    fn location(&self) -> (SmolStr, SmolStr) {
        match &self.entry {
            Some(entry) => (
                smol_str::format_smolstr!("{}!", vlie_core::logical_path(&self.disk)),
                entry.into(),
            ),
            None => (
                self.disk
                    .parent()
                    .map(vlie_core::logical_path)
                    .unwrap_or_default(),
                self.disk
                    .file_name()
                    .map(|n| n.to_string_lossy().into())
                    .unwrap_or_default(),
            ),
        }
    }

    fn read(&self) -> Result<String, String> {
        let Some(entry) = &self.entry else {
            return read_config_file(&self.disk);
        };
        let file = vlie_runtime::filesystem::open_read(&self.disk).map_err(|e| {
            if e.kind() == std::io::ErrorKind::InvalidInput {
                format!(
                    "{} isn't a regular file, so no extension reads it",
                    self.disk.display()
                )
            } else {
                format!("can't read {}: {e}", self.disk.display())
            }
        })?;
        let mut archive = vlie_binary_archives::open_archive_file(file)
            .map_err(|e| format!("can't read {}: {e}", self.disk.display()))?;
        let file = archive
            .by_name(entry)
            .map_err(|e| format!("can't read {entry} in {}: {e}", self.disk.display()))?;
        if file.size() > MAX_CONFIG_BYTES {
            return Err(format!(
                "{entry} in {} is larger than {MAX_CONFIG_BYTES} bytes, so no extension reads it",
                self.disk.display()
            ));
        }
        let mut bytes = Vec::new();
        file.take(MAX_CONFIG_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("can't read {entry} in {}: {e}", self.disk.display()))?;
        if bytes.len() as u64 > MAX_CONFIG_BYTES {
            return Err(format!(
                "{entry} in {} is larger than {MAX_CONFIG_BYTES} bytes, so no extension reads it",
                self.disk.display()
            ));
        }
        String::from_utf8(bytes).map_err(|_| {
            format!(
                "{entry} in {} isn't UTF-8, so no extension reads it",
                self.disk.display()
            )
        })
    }
}

/// Reads the files the import lines of `files` name, and the files theirs
/// name, filling each file's `imports`, and returns the imported files. A
/// file named twice is read once, which also ends an import cycle; a file
/// past [`MAX_CONFIG_FILES`] in all, or one that can't be read, is refused
/// with its reason (REQ-1498).
fn read_imports(
    files: &mut [ExtensionConfigFile],
    names: &ConfigNames,
    skipped: &mut Vec<String>,
    env: &dyn Fn(&str) -> Result<String, std::env::VarError>,
) -> Vec<ExtensionConfigFile> {
    let mut reader = ImportReader {
        seen: files.iter().map(ExtensionConfigFile::path).collect(),
        total: files.len(),
        imported: Vec::new(),
        pending: Vec::new(),
        skipped,
        env,
    };
    for file in files.iter_mut() {
        let Some(Some(keyword)) = names.keywords.get(&file.name) else {
            continue;
        };
        let dir = vlie_core::path_from_logical(file.dir.as_str());
        file.imports = reader.imports_of(&dir, &file.text, keyword);
    }
    // An imported file's own imports, in the order the files were read.
    let mut next = 0;
    while next < reader.pending.len() {
        let (dir, keyword) = reader.pending[next].clone();
        let text = reader.imported[next].text.clone();
        reader.imported[next].imports = reader.imports_of(&dir, &text, &keyword);
        next += 1;
    }
    reader.imported
}

/// The state of [`read_imports`]: what was read, in order, with each
/// imported file's directory on the disk and keyword in `pending`.
struct ImportReader<'a> {
    seen: BTreeSet<SmolStr>,
    total: usize,
    imported: Vec<ExtensionConfigFile>,
    pending: Vec<(PathBuf, SmolStr)>,
    skipped: &'a mut Vec<String>,
    env: &'a dyn Fn(&str) -> Result<String, std::env::VarError>,
}

impl ImportReader<'_> {
    /// The paths the import lines of `text`, a file in `dir`, name, each
    /// file not read before read and queued.
    fn imports_of(&mut self, dir: &Path, text: &str, keyword: &str) -> Box<[SmolStr]> {
        let mut out = Vec::new();
        for written in text.lines().filter_map(|l| import_target(l, keyword)) {
            let target = match ImportTarget::resolve(dir, written, self.env) {
                Ok(t) => t,
                Err(reason) => {
                    self.skipped
                        .push(format!("an import of `{written}` was skipped: {reason}"));
                    continue;
                }
            };
            let (tdir, tname) = target.location();
            let mut file = ExtensionConfigFile {
                dir: tdir,
                name: tname,
                text: Arc::from(""),
                imports: Box::default(),
            };
            let path = file.path();
            out.push(path.clone());
            if !self.seen.insert(path.clone()) {
                continue;
            }
            if self.total >= MAX_CONFIG_FILES {
                self.skipped.push(format!(
                    "{path} is past the first {MAX_CONFIG_FILES} configuration files, so no extension reads it"
                ));
                continue;
            }
            match target.read() {
                Ok(text) => {
                    self.total += 1;
                    file.text = Arc::from(text);
                    let parent = target
                        .disk
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_default();
                    self.pending.push((parent, keyword.into()));
                    self.imported.push(file);
                }
                Err(reason) => self.skipped.push(reason),
            }
        }
        out.into_boxed_slice()
    }
}

/// The largest configuration file an extension may read (ADR-0687).
const MAX_CONFIG_BYTES: u64 = 64 * 1024;

/// The most configuration files a project may give its extensions.
const MAX_CONFIG_FILES: usize = 1000;

/// Directories never searched for configuration files: hidden ones and the
/// usual build output and dependency caches.
fn skipped_dir(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "target" | "build" | "out" | "node_modules")
}

/// Every file under `root` whose name is in `names`, read as untrusted
/// input: a symbolic link, a file over [`MAX_CONFIG_BYTES`], one that isn't
/// UTF-8, and any past the first [`MAX_CONFIG_FILES`] are left out, each
/// with its reason (REQ-1484). Directories are read in name order, so every
/// run finds the same files.
fn collect_config_files(
    root: &Path,
    names: &BTreeSet<SmolStr>,
) -> (Vec<ExtensionConfigFile>, Vec<String>) {
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    if names.is_empty() {
        return (files, skipped);
    }
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        let Ok(mut entries) = vlie_runtime::filesystem::read_directory(&dir) else {
            continue;
        };
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        let mut subdirs = Vec::new();
        for entry in entries {
            let name = entry.name.to_string_lossy().into_owned();
            let path = dir.join(&entry.name);
            if entry.kind == vlie_runtime::filesystem::EntryKind::Directory {
                if !skipped_dir(&name) {
                    subdirs.push(path);
                }
                continue;
            }
            if !names.contains(name.as_str()) {
                continue;
            }
            if files.len() >= MAX_CONFIG_FILES {
                skipped.push(format!(
                    "{} is past the first {MAX_CONFIG_FILES} configuration files, so no extension reads it",
                    path.display()
                ));
                continue;
            }
            match read_config_file(&path) {
                Ok(text) => files.push(ExtensionConfigFile {
                    dir: vlie_core::logical_path(&dir),
                    name: name.into(),
                    text: Arc::from(text),
                    imports: Box::default(),
                }),
                Err(reason) => skipped.push(reason),
            }
        }
        // Popped in reverse, so the walk reads directories in name order.
        stack.extend(subdirs.into_iter().rev());
    }
    (files, skipped)
}

fn read_config_file(path: &Path) -> Result<String, String> {
    let unreadable = |e: std::io::Error| format!("can't read {}: {e}", path.display());
    let file = vlie_runtime::filesystem::open_read_no_follow(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::InvalidInput {
            format!(
                "{} isn't a regular file, so no extension reads it",
                path.display()
            )
        } else {
            unreadable(e)
        }
    })?;
    let len = file.metadata().map_err(unreadable)?.len();
    if len > MAX_CONFIG_BYTES {
        return Err(format!(
            "{} is larger than {MAX_CONFIG_BYTES} bytes, so no extension reads it",
            path.display()
        ));
    }
    // Read at most one byte past the cap, and refuse a file whose content
    // isn't the length its metadata states: a `/proc` file reports 0.
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("can't read {}: {e}", path.display()))?;
    if bytes.len() as u64 != len {
        return Err(format!(
            "{} doesn't hold the {len} bytes it reports, so no extension reads it",
            path.display()
        ));
    }
    String::from_utf8(bytes)
        .map_err(|_| format!("{} isn't UTF-8, so no extension reads it", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::ExtensionHost;

    const MANIFEST: &str = r#"
[extension]
id = "lombok"
version = "2.0.0"
api = ">=1.0, <2.0"
kinds = ["plugin"]

[plugin]
entry = "main.star"

[enable]
always = true
"#;

    fn write_extension(root: &Path, dir: &str, manifest: &str) {
        let dir = root.join(PROJECT_EXTENSIONS_DIR).join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MANIFEST_FILE), manifest).unwrap();
        std::fs::write(
            dir.join("main.star"),
            "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
        )
        .unwrap();
    }

    #[test]
    fn configuration_files_are_read_as_untrusted_input() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let write = |rel: &str, bytes: &[u8]| {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };
        write("lombok.config", b"lombok.accessors.chain = true\n");
        write("src/p/lombok.config", b"config.stopBubbling = true\n");
        write("src/q/lombok.config", &[0xff, 0xfe]);
        write(
            "src/r/lombok.config",
            &vec![b'#'; MAX_CONFIG_BYTES as usize + 1],
        );
        write(".hidden/lombok.config", b"x = y\n");
        write("build/lombok.config", b"x = y\n");
        write("src/other.config", b"x = y\n");
        let names = BTreeSet::from([SmolStr::new("lombok.config")]);
        let (files, skipped) = collect_config_files(root, &names);
        let canonical = std::fs::canonicalize(root).unwrap();
        let rel: Vec<String> = files
            .iter()
            .map(|f| {
                f.dir
                    .strip_prefix(vlie_core::logical_path(&canonical).as_str())
                    .unwrap()
                    .to_string()
            })
            .collect();
        assert_eq!(rel, ["", "/src/p"]);
        assert_eq!(skipped.len(), 2, "{skipped:?}");
        assert!(skipped.iter().any(|s| s.contains("isn't UTF-8")));
        assert!(skipped.iter().any(|s| s.contains("larger than")));
    }

    #[test]
    fn a_project_without_extensions_loads_the_bundled_ones() {
        let tmp = tempfile::TempDir::new().unwrap();
        let CollectedExtensions {
            host,
            refused,
            skipped,
        } = collect_extensions(tmp.path(), ExtensionTrust::Trusted);
        assert!(skipped.is_empty());
        assert!(refused.is_empty());
        assert_eq!(host.extensions().len(), vlie_extension_starlark::BUNDLED.len());
        let bundled = StarlarkHost::from_sources(&StarlarkHost::bundled_sources()).unwrap();
        assert_eq!(host.extensions(), bundled.extensions());
    }

    #[test]
    fn untrusted_extensions_leave_bundled_extensions_active() {
        let tmp = tempfile::TempDir::new().unwrap();
        write_extension(tmp.path(), "my-lombok", MANIFEST);
        let dir = tmp.path().join(PROJECT_EXTENSIONS_DIR).join("my-lombok");
        std::fs::write(dir.join("main.star"), "invalid entry").unwrap();
        let CollectedExtensions {
            host,
            refused,
            skipped,
        } = collect_extensions(tmp.path(), ExtensionTrust::Untrusted);
        assert!(refused.is_empty());
        assert_eq!(skipped, [dir]);
        let bundled = StarlarkHost::from_sources(&StarlarkHost::bundled_sources()).unwrap();
        assert_eq!(host.extensions(), bundled.extensions());
    }

    #[test]
    fn an_in_project_extension_replaces_the_bundled_one_of_its_id() {
        let tmp = tempfile::TempDir::new().unwrap();
        write_extension(tmp.path(), "my-lombok", MANIFEST);
        let CollectedExtensions {
            host,
            refused,
            skipped,
        } = collect_extensions(tmp.path(), ExtensionTrust::Trusted);
        assert!(skipped.is_empty());
        assert!(refused.is_empty(), "{refused:?}");
        assert_eq!(host.extensions().len(), vlie_extension_starlark::BUNDLED.len());
        assert!(
            host.extensions()
                .iter()
                .any(|info| info.id == "lombok" && info.processor.is_none())
        );
    }

    #[test]
    fn an_invalid_or_duplicate_extension_is_refused_and_named() {
        let tmp = tempfile::TempDir::new().unwrap();
        write_extension(tmp.path(), "a", &MANIFEST.replace("lombok", "dup"));
        write_extension(tmp.path(), "b", &MANIFEST.replace("lombok", "dup"));
        write_extension(tmp.path(), "c", &MANIFEST.replace(">=1.0, <2.0", ">=9.0"));
        let CollectedExtensions {
            host,
            refused,
            skipped,
        } = collect_extensions(tmp.path(), ExtensionTrust::Trusted);
        assert!(skipped.is_empty());
        assert_eq!(host.extensions().len(), vlie_extension_starlark::BUNDLED.len());
        assert_eq!(refused.len(), 3, "{refused:?}");
        assert!(refused.iter().any(|r| r.reason.contains("API")));
    }

    /// REQ-8814: an extension whose entry file fails when evaluated is
    /// refused with the reason, so the user sees it, and the others load.
    #[test]
    fn an_extension_that_fails_to_evaluate_is_refused_and_named() {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = tmp.path().join(PROJECT_EXTENSIONS_DIR).join("hostile");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(MANIFEST_FILE),
            MANIFEST.replace("lombok", "hostile"),
        )
        .unwrap();
        for (entry, reason) in [
            ("PLUGIN = plugin(members = lambda cls: [open])\n", "open"),
            ("load(\"x.star\", \"y\")\n", "load"),
            (
                "x = [0 for i in range(2147483647) if False]\nPLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
                "budget",
            ),
        ] {
            std::fs::write(dir.join("main.star"), entry).unwrap();
            let CollectedExtensions {
                host,
                refused,
                skipped,
            } = collect_extensions(tmp.path(), ExtensionTrust::Trusted);
            assert!(skipped.is_empty());
            assert_eq!(
                host.extensions().len(),
                vlie_extension_starlark::BUNDLED.len(),
                "{reason}"
            );
            assert_eq!(refused.len(), 1, "{reason}: {refused:?}");
            assert!(refused[0].location.ends_with("hostile"), "{refused:?}");
        }
    }

    /// REQ-8810: an import never reads a file whose content isn't the length
    /// it reports, such as a `/proc` file holding the process environment.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_procfs_file_is_not_read_as_configuration() {
        let path = Path::new("/proc/self/environ");
        assert!(read_config_file(path).is_err());
    }

    /// A missing directory before a parent component must not turn `..`
    /// into an extra directory in the recorded import path.
    #[test]
    fn watch_coverage_missing_import_normalizes_parent_components() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let src = root.join("src");
        std::fs::create_dir(&src).unwrap();
        std::fs::write(
            src.join("lombok.config"),
            "import ../missing/sub/../lombok.properties\n",
        )
        .unwrap();
        let names = ConfigNames {
            keywords: BTreeMap::from([(SmolStr::new("lombok.config"), Some("import".into()))]),
        };
        let config = read_extension_config(&root, &names);
        let imported = root.join("missing").join("lombok.properties");
        assert!(
            config.watched_paths().contains(&imported),
            "{:?}",
            config.watched_paths()
        );
        assert!(config.imported.is_empty());
        std::fs::create_dir(imported.parent().unwrap()).unwrap();
        std::fs::write(&imported, "lombok.addLombokGeneratedAnnotation = true\n").unwrap();
        let recovered = read_extension_config(&root, &names);
        assert_eq!(recovered.watched_paths(), config.watched_paths());
        assert_eq!(recovered.imported.len(), 1);
        assert_eq!(
            recovered.imported[0].text.as_ref(),
            "lombok.addLombokGeneratedAnnotation = true\n"
        );
    }

    /// REQ-1498: an import line names a file relative to its own, an
    /// absolute one, one through an environment variable and an archive's
    /// entry; each is read once, a cycle ends, and a missing file is skipped.
    #[test]
    fn import_lines_read_the_files_they_name() {
        use std::io::Write as _;
        let tmp = tempfile::TempDir::new().unwrap();
        let outside = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        let write = |dir: &Path, rel: &str, text: &str| {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let archive = outside.path().join("conf.jar");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        zip.start_file(
            "lombok/base.config",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(b"from = archive\n").unwrap();
        zip.finish().unwrap();
        write(outside.path(), "abs.config", "from = absolute\n");
        write(outside.path(), "env.config", "from = env\n");
        write(root, "shared/a.config", "import b.config\nfrom = a\n");
        write(root, "shared/b.config", "import a.config\nfrom = b\n");
        let outside_dir = outside.path().to_string_lossy().into_owned();
        let env = |name: &str| match name {
            "VLIE_TEST_CONFIG_DIR" => Ok(outside_dir.clone()),
            _ => Err(std::env::VarError::NotPresent),
        };
        write(
            root,
            "src/lombok.config",
            &format!(
                "import ../shared/a.config\nimport {}\nimport <VLIE_TEST_CONFIG_DIR>/env.config\nimport {}!/lombok/base.config\nimport missing.config\n",
                outside.path().join("abs.config").display(),
                archive.display(),
            ),
        );
        let names = ConfigNames {
            keywords: BTreeMap::from([(SmolStr::new("lombok.config"), Some("import".into()))]),
        };
        let config = read_extension_config_with_env(root, &names, &env);
        let [file] = &config.files[..] else {
            panic!("{:?}", config.files);
        };
        assert_eq!(file.imports.len(), 5, "{:?}", file.imports);
        let texts: Vec<&str> = config.imported.iter().map(|f| f.text.trim()).collect();
        assert_eq!(
            texts,
            [
                "import b.config\nfrom = a",
                "from = absolute",
                "from = env",
                "from = archive",
                "import a.config\nfrom = b",
            ]
        );
        // b.config names a.config back, which isn't read again.
        assert_eq!(config.imported[4].imports.len(), 1);
        assert!(
            config.imported[3]
                .path()
                .ends_with("conf.jar!/lombok/base.config")
        );
        assert_eq!(config.watched_paths().len(), 7);
        assert!(
            config
                .watched_paths()
                .contains(&vlie_vfs::Vfs::canonical_path(
                    &root.join("src/missing.config")
                ))
        );
        write(root, "src/missing.config", "from = created\n");
        let recovered = read_extension_config_with_env(root, &names, &env);
        assert!(
            recovered
                .imported
                .iter()
                .any(|file| file.text.as_ref() == "from = created\n")
        );
        assert_eq!(recovered.watched_paths(), config.watched_paths());
    }

    #[test]
    fn extension_config_files_carries_medium_durability() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use vlie_salsa::Durability;

        #[salsa::tracked(returns(copy))]
        fn read_ext_cfg_inner(db: &dyn Db) -> usize {
            let cfg = db.extension_config_files().unwrap();
            let _ = cfg.root(db);
            let _ = cfg.files(db);
            let _ = cfg.imported(db);
            1
        }
        #[salsa::tracked(returns(copy))]
        fn read_ext_cfg(db: &dyn Db) -> usize {
            read_ext_cfg_inner(db)
        }

        #[salsa::tracked(returns(copy))]
        fn read_active_ext_inner(db: &dyn Db) -> usize {
            let _ = db.active_extensions();
            1
        }
        #[salsa::tracked(returns(copy))]
        fn read_active_ext(db: &dyn Db) -> usize {
            read_active_ext_inner(db)
        }

        let tmp = tempfile::tempdir().unwrap();
        let validations = Arc::new(AtomicUsize::new(0));
        let mut db = VlieDatabase::with_validation_count(validations.clone());
        let _ = apply_extensions(
            &mut db,
            &Config::default(),
            tmp.path(),
            ExtensionTrust::Untrusted,
        );

        assert_eq!(read_ext_cfg(&db), 1);
        assert_eq!(read_active_ext(&db), 1);

        salsa::Database::synthetic_write(&mut db, Durability::LOW);
        let before = validations.load(Ordering::Relaxed);
        assert_eq!(read_ext_cfg(&db), 1);
        assert_eq!(validations.load(Ordering::Relaxed) - before, 1);
        let before = validations.load(Ordering::Relaxed);
        assert_eq!(read_active_ext(&db), 1);
        assert_eq!(validations.load(Ordering::Relaxed) - before, 1);

        salsa::Database::synthetic_write(&mut db, Durability::MEDIUM);
        let before = validations.load(Ordering::Relaxed);
        assert_eq!(read_active_ext(&db), 1);
        assert_eq!(
            validations.load(Ordering::Relaxed) - before,
            1,
            "ActiveExtensions must stay HIGH durability across MEDIUM writes"
        );
        let before = validations.load(Ordering::Relaxed);
        assert_eq!(read_ext_cfg(&db), 1);
        assert_eq!(
            validations.load(Ordering::Relaxed) - before,
            2,
            "ExtensionConfigFiles must be MEDIUM durability and revalidate after a MEDIUM write"
        );

        salsa::Database::synthetic_write(&mut db, Durability::HIGH);
        let before = validations.load(Ordering::Relaxed);
        assert_eq!(read_active_ext(&db), 1);
        assert_eq!(validations.load(Ordering::Relaxed) - before, 2);
    }

    #[test]
    fn config_names_respects_trust_and_preserves_import_keyword() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest = r#"
[extension]
id = "custom-ext"
version = "0.1.0"
api = ">=1.0, <2.0"
kinds = ["plugin"]

[plugin]
entry = "main.star"
config = ["custom.config", "lombok.config"]

[enable]
always = true
"#;
        write_extension(tmp.path(), "custom", manifest);
        let untrusted = ConfigNames::for_workspace(tmp.path(), ExtensionTrust::Untrusted);
        assert!(!untrusted.contains("custom.config"));
        assert!(untrusted.contains("lombok.config"));

        let trusted = ConfigNames::for_workspace(tmp.path(), ExtensionTrust::Trusted);
        assert!(trusted.contains("custom.config"));
        assert_eq!(
            trusted
                .keywords
                .get("lombok.config")
                .and_then(|v| v.as_deref()),
            Some("import"),
            "merging a None import keyword must not erase an existing Some(import)"
        );

        let notice = skipped_extensions_notice(
            &[tmp.path().join(".vlie/extensions/custom")],
            vlie_project_model::TrustPolicy::UserList,
        );
        assert!(
            !notice.contains("  "),
            "notice must not have double spaces: {notice}"
        );
    }

    #[test]
    fn oversized_multibyte_source_and_missing_config_error_messages_are_accurate() {
        let tmp = tempfile::tempdir().unwrap();
        // Multi-byte UTF-8 file slightly over MAX_SOURCE_BYTES: truncating at
        // MAX_SOURCE_BYTES + 1 splits a 3-byte char, yet must report "larger than".
        let big = tmp.path().join("big.star");
        let chunk = "€".repeat(vlie_extension_starlark::manifest::MAX_SOURCE_BYTES / 3 + 2);
        std::fs::write(&big, chunk).unwrap();
        let err = read_source_file(&big).unwrap_err();
        assert!(err.contains("larger than"), "{err}");

        // Non-existent path passed to read_config_file reports "can't read", not "larger than".
        let missing = tmp.path().join("missing.config");
        let err = read_config_file(&missing).unwrap_err();
        assert!(err.contains("can't read"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_extensions_dir_and_subdir_are_refused() {
        use std::os::unix::fs::symlink;

        let tmp = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join(MANIFEST_FILE), MANIFEST).unwrap();
        std::fs::write(
            outside.path().join("main.star"),
            "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
        )
        .unwrap();

        let ext_root = tmp.path().join(PROJECT_EXTENSIONS_DIR);
        std::fs::create_dir_all(&ext_root).unwrap();
        symlink(outside.path(), ext_root.join("linked-ext")).unwrap();

        let collected = collect_extensions(tmp.path(), ExtensionTrust::Trusted);
        assert_eq!(collected.refused.len(), 1, "{:?}", collected.refused);
        assert!(collected.refused[0].reason.contains("symbolic link"));

        // Untrusted workspaces also report symlink refusals instead of dropping them.
        let untrusted = collect_extensions(tmp.path(), ExtensionTrust::Untrusted);
        assert_eq!(untrusted.refused.len(), 1, "{:?}", untrusted.refused);
        assert!(untrusted.refused[0].reason.contains("symbolic link"));

        // Symlinked `.vlie/extensions` directory itself is also refused.
        let tmp2 = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp2.path().join(".vlie")).unwrap();
        symlink(outside.path(), tmp2.path().join(PROJECT_EXTENSIONS_DIR)).unwrap();
        let collected2 = collect_extensions(tmp2.path(), ExtensionTrust::Trusted);
        assert_eq!(collected2.refused.len(), 1, "{:?}", collected2.refused);
        assert!(collected2.refused[0].reason.contains("symbolic link"));

        // A symlinked `.vlie` with no `extensions` subdirectory behind it does
        // not emit a refusal warning.
        let tmp3 = tempfile::tempdir().unwrap();
        let empty_vlie = tempfile::tempdir().unwrap();
        symlink(empty_vlie.path(), tmp3.path().join(".vlie")).unwrap();
        let collected3 = collect_extensions(tmp3.path(), ExtensionTrust::Trusted);
        assert!(collected3.refused.is_empty(), "{:?}", collected3.refused);

        // Non-regular archive path (directory) fails the archive file-type check.
        let dir_archive = tempfile::tempdir().unwrap();
        let source = ImportTarget {
            disk: dir_archive.path().to_path_buf(),
            entry: Some("lombok.config".into()),
        };
        let err = source.read().unwrap_err();
        assert!(err.contains("isn't a regular file"), "{err}");
    }
}
