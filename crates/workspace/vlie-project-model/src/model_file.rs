// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads, validates, and atomically publishes the project model.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::discovery::{DiskPathIdentitySource, PathIdentitySource};
use crate::model::{PROJECT_CONFIG_VERSION, ProjectConfig};
use crate::path_map::SessionPaths;
use crate::refinement::{ExtractionScope, ModelViolation};
use vlie_core::path::canonical_target_from;

/// The path of the project model under a project root.
pub const PROJECT_CONFIG_PATH: &str = ".vlie/project.json";

/// Failure while validating, serializing, writing, or discarding `.vlie/project.json`.
#[derive(Debug, Error)]
pub enum ModelWriteError {
    /// Filesystem I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// Serialization failure.
    #[error("failed to serialize project model: {0}")]
    Serialize(String),
    /// The model broke a loader invariant.
    #[error("{0}")]
    Invalid(#[from] ModelViolation),
}

/// Authorized model publication storage and path identity.
pub trait ModelFileStore {
    /// Path resolution supplies identity without opening a file.
    fn identity(&self) -> &dyn PathIdentitySource;
    /// The current session, if the model was read by a daemon worker.
    fn session(&self) -> io::Result<Option<&SessionPaths>>;
    /// Read the model as UTF-8.
    fn read(&self, path: &Path) -> io::Result<String>;
    /// Publish the contents atomically.
    fn write_atomic(
        &self,
        path: &Path,
        write: &mut dyn FnMut(&mut dyn Write) -> Result<(), ModelWriteError>,
    ) -> Result<(), ModelWriteError>;
    /// Remove the published model.
    fn remove(&self, path: &Path) -> io::Result<()>;
}

/// Local model publication using the regular-file and atomic-write adapters.
pub struct DiskModelFileStore;

impl ModelFileStore for DiskModelFileStore {
    fn identity(&self) -> &dyn PathIdentitySource {
        &DiskPathIdentitySource
    }
    fn session(&self) -> io::Result<Option<&SessionPaths>> {
        SessionPaths::in_worker()
    }
    fn read(&self, path: &Path) -> io::Result<String> {
        crate::regular_file::read_workspace_text(path, u64::MAX)
    }
    fn write_atomic(
        &self,
        path: &Path,
        write: &mut dyn FnMut(&mut dyn Write) -> Result<(), ModelWriteError>,
    ) -> Result<(), ModelWriteError> {
        vlie_runtime::fs::write_atomic(path, |file| write(file))
    }
    fn remove(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }
}

/// Write `config` to `.vlie/project.json` under `root`.
///
/// The working set is the user's, not the build's, so a model that names
/// none is written with the one the file on disk names (REQ-9907). The model
/// is written beside the file and renamed over it, so a write killed midway
/// leaves the previous model whole rather than a truncated one.
///
/// # Errors
///
/// [`ModelWriteError::Io`] when the directory or the file can't be written,
/// [`ModelWriteError::Serialize`] when the model doesn't serialize, and
/// [`ModelWriteError::Invalid`] when it breaks a rule [`load_project_config`]
/// enforces, in which case nothing is written.
pub fn write_project_config_raw(
    root: &Path,
    config: &ProjectConfig,
) -> Result<(), ModelWriteError> {
    write_project_config_raw_from(&DiskModelFileStore, root, config)
}

/// Apply the model publication policy using supplied storage.
///
/// # Errors
/// Returns a write error if validation, serialization or publication fails.
pub fn write_project_config_raw_from(
    store: &dyn ModelFileStore,
    root: &Path,
    config: &ProjectConfig,
) -> Result<(), ModelWriteError> {
    match working_set_on_disk(store, root, config) {
        // The caller keeps its model, so the one written is a copy of it
        // that differs in the working set.
        Some(working_set) => write_model(
            store,
            root,
            &ProjectConfig {
                working_set,
                ..config.clone()
            },
        ),
        None => write_model(store, root, config),
    }
}

/// Write the model a sync built to `.vlie/project.json` under `root`, as
/// [`write_project_config_raw`] does, and return it as written: with the working
/// set the file on disk names when the sync gave it none, so the model a
/// sync returns is the one it left on disk (REQ-9907).
///
/// # Errors
///
/// What [`write_project_config_raw`] gives.
pub fn write_synced_raw(
    root: &Path,
    config: ProjectConfig,
) -> Result<ProjectConfig, ModelWriteError> {
    write_synced_raw_from(&DiskModelFileStore, root, config)
}

/// Apply the model publication policy using supplied storage.
///
/// # Errors
/// Returns a write error if validation, serialization or publication fails.
pub fn write_synced_raw_from(
    store: &dyn ModelFileStore,
    root: &Path,
    mut config: ProjectConfig,
) -> Result<ProjectConfig, ModelWriteError> {
    if let Some(working_set) = working_set_on_disk(store, root, &config) {
        config.working_set = working_set;
    }
    write_model(store, root, &config)?;
    Ok(config)
}

/// The working set `config` is written with in place of its own: the one the
/// model on disk under `root` names, when `config` names none and that model
/// names one. A model that doesn't parse names none, and the log says so.
fn working_set_on_disk(
    store: &dyn ModelFileStore,
    root: &Path,
    config: &ProjectConfig,
) -> Option<Vec<String>> {
    if !config.working_set.is_empty() {
        return None;
    }
    let stored = working_set_or_warn(store, root);
    (!stored.is_empty()).then_some(stored)
}

/// The working set the model on disk under `root` names, whether or not the
/// rest of that model breaks a rule.
fn stored_working_set(
    store: &dyn ModelFileStore,
    root: &Path,
) -> Result<Vec<String>, ProjectConfigError> {
    #[derive(Deserialize)]
    struct Stored {
        #[serde(default)]
        working_set: Vec<String>,
    }
    let stored = load_project_config_with_from(store, root, |bytes| {
        Ok(serde_json::from_slice::<Stored>(bytes)?.working_set)
    })?;
    Ok(stored.unwrap_or_default())
}

/// [`stored_working_set`], or none and a warning where the model that names
/// it can't be read.
fn working_set_or_warn(store: &dyn ModelFileStore, root: &Path) -> Vec<String> {
    stored_working_set(store, root).unwrap_or_else(|error| {
        tracing::warn!(
            root = %root.display(),
            %error,
            "the working set of the model this sync replaces can't be read, so it is lost"
        );
        Vec::new()
    })
}

/// The error of a file operation that failed to `action` the file at `path`.
fn file_error(action: &str, path: &Path, error: &std::io::Error) -> ModelWriteError {
    ModelWriteError::Io(std::io::Error::new(
        error.kind(),
        format!("can't {action} {}: {error}", path.display()),
    ))
}

/// Write `config` as it stands to `.vlie/project.json` under `root`, beside
/// the file and renamed over it, once it passes the check the reader applies:
/// a model the loader would reject is never written, so a sync that reports
/// success leaves a model that loads.
fn write_model(
    store: &dyn ModelFileStore,
    root: &Path,
    config: &ProjectConfig,
) -> Result<(), ModelWriteError> {
    validate_for_write(store, root, config)?;
    let path = vlie_core::join_path(root, Path::new(PROJECT_CONFIG_PATH));
    #[derive(Serialize)]
    struct WrittenModel<'a> {
        writer_version: &'static str,
        #[serde(flatten)]
        config: &'a ProjectConfig,
    }
    let written = WrittenModel {
        writer_version: env!("CARGO_PKG_VERSION"),
        config,
    };
    store
        .write_atomic(&path, &mut |file| {
            serde_json::to_writer_pretty(file, &written).map_err(|error| {
                if error.is_io() {
                    ModelWriteError::Io(error.into())
                } else {
                    ModelWriteError::Serialize(error.to_string())
                }
            })
        })
        .map_err(|error| match error {
            ModelWriteError::Io(error) => file_error("write", &path, &error),
            other => other,
        })
}

/// Check `config` as the reader checks the model it loads from `root`: with
/// its source paths made relative to `root` first.
fn validate_for_write(
    store: &dyn ModelFileStore,
    root: &Path,
    config: &ProjectConfig,
) -> Result<(), ModelViolation> {
    let mut as_read = config.clone();
    as_read.relativize_sources_from(root, |path| {
        crate::trust::paths::resolved_path_from(store.identity(), path)
    });
    crate::refinement::validate(&as_read)
}

/// Remove the model an earlier sync left under `root`, as a resync does
/// before anything else, so a resync that fails leaves no model behind
/// (REQ-8698), and return the working set it named, which is the user's and
/// goes into the model the resync writes (REQ-9907). A model that breaks a
/// rule still names its working set. One that doesn't parse names none to
/// keep, and is removed all the same.
///
/// # Errors
///
/// [`ModelWriteError::Io`] when the model is there and can't be removed.
pub fn discard_project_config_raw(root: &Path) -> Result<Vec<String>, ModelWriteError> {
    discard_project_config_raw_from(&DiskModelFileStore, root)
}

/// Apply the model publication policy using supplied storage.
///
/// # Errors
/// Returns a write error if an existing model cannot be removed.
pub fn discard_project_config_raw_from(
    store: &dyn ModelFileStore,
    root: &Path,
) -> Result<Vec<String>, ModelWriteError> {
    let working_set = working_set_or_warn(store, root);
    let path = vlie_core::join_path(root, Path::new(PROJECT_CONFIG_PATH));
    match store.remove(&path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(file_error("remove", &path, &error))
        }
        _ => Ok(working_set),
    }
}

/// Why `.vlie/project.json` exists but gives no model.
#[derive(Debug, Error)]
pub enum ProjectConfigError {
    /// The decoded project violates a model invariant.
    #[error("invalid project model at {}: {reason}", path.display())]
    InvalidModel {
        /// Configuration file containing the invalid model.
        path: PathBuf,
        /// The rule the model breaks, and the module it breaks it in.
        reason: ModelViolation,
    },
    /// The file exists but couldn't be read.
    #[error("can't read {}: {reason}", path.display())]
    Unreadable {
        /// The model's path.
        path: PathBuf,
        /// What reading it gave.
        reason: std::io::Error,
    },
    /// The file isn't a project model, as one a killed sync truncated or a
    /// hand edit broke is.
    #[error("{} isn't a valid project model: {reason}", path.display())]
    Malformed {
        /// The model's path.
        path: PathBuf,
        /// Where and why it doesn't parse.
        reason: serde_json::Error,
    },
}

/// Load the project model from `.vlie/project.json` under `root`; `None`
/// where no sync has written one.
///
/// A version-1 file's `java_release` may be a `-source` level, so it loads as
/// one: the module keeps its language level and reads the running JDK, never
/// the `ct.sym` view of a release it might not compile with. A file of a
/// version newer than [`PROJECT_CONFIG_VERSION`] loads with every field this
/// reader knows and keeps its version, so a caller can say so through
/// [`ProjectConfig::from_newer_schema`] (REQ-1127).
///
/// # Errors
///
/// [`ProjectConfigError::Unreadable`] when the file exists but can't be read,
/// [`ProjectConfigError::Malformed`] when it doesn't parse as a model, and
/// [`ProjectConfigError::InvalidModel`] when the model breaks a rule.
pub fn load_project_config(root: &Path) -> Result<Option<ProjectConfig>, ProjectConfigError> {
    load_project_config_from(&DiskModelFileStore, root)
}

/// Apply the model publication policy using supplied storage.
///
/// # Errors
/// Returns a project configuration error if the model cannot be read or validated.
pub fn load_project_config_from(
    store: &dyn ModelFileStore,
    root: &Path,
) -> Result<Option<ProjectConfig>, ProjectConfigError> {
    load_project_config_with_from(store, root, |bytes| {
        read_model_at_with_scope_from(store, bytes, Some(root), ExtractionScope::Published)
    })
}

/// Read one published model with the caller's parser and common error context.
///
/// # Errors
/// Returns [`ProjectConfigError`] if reading or parsing fails.
pub fn load_project_config_with<T>(
    root: &Path,
    parse: impl FnOnce(&[u8]) -> Result<T, ModelError>,
) -> Result<Option<T>, ProjectConfigError> {
    load_project_config_with_from(&DiskModelFileStore, root, parse)
}

/// Read the published model through the supplied storage and parser.
///
/// # Errors
/// Returns a project configuration error if reading or parsing fails.
pub fn load_project_config_with_from<T>(
    store: &dyn ModelFileStore,
    root: &Path,
    parse: impl FnOnce(&[u8]) -> Result<T, ModelError>,
) -> Result<Option<T>, ProjectConfigError> {
    let path = vlie_core::join_path(root, Path::new(PROJECT_CONFIG_PATH));
    let contents = match store.read(&path) {
        Ok(contents) => contents,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(reason) => return Err(ProjectConfigError::Unreadable { path, reason }),
    };
    parse(contents.as_bytes())
        .map(Some)
        .map_err(|error| match error {
            ModelError::Json(reason) => ProjectConfigError::Malformed { path, reason },
            ModelError::Invalid(reason) => ProjectConfigError::InvalidModel { path, reason },
            ModelError::Path(reason) => ProjectConfigError::Unreadable { path, reason },
        })
}

/// Error produced while reading and validating a project model stream.
#[derive(Debug, Error)]
pub enum ModelError {
    /// JSON deserialization failure.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// Model invariant violation.
    #[error("{0}")]
    Invalid(ModelViolation),
    /// Path translation or I/O error.
    #[error(transparent)]
    Path(#[from] std::io::Error),
}

/// Read an extracted build model, validating source paths under `scope`.
///
/// # Errors
/// Returns [`ModelError`] on malformed JSON or invariant violations.
pub fn read_model_with_scope(
    reader: impl std::io::Read,
    scope: ExtractionScope,
) -> Result<ProjectConfig, ModelError> {
    read_model_at_with_scope(reader, None, scope)
}

/// Read a published model, whose relative archive, output and JDK paths
/// start at `root`.
///
/// # Errors
/// Returns [`ModelError`] on malformed JSON or invariant violations.
pub fn read_model_at(
    reader: impl std::io::Read,
    root: Option<&Path>,
) -> Result<ProjectConfig, ModelError> {
    read_model_at_from(&DiskModelFileStore, reader, root)
}

/// Read and validate a published model with the supplied session and path identity.
///
/// # Errors
/// Returns a model error for invalid JSON, path translation or model invariants.
pub fn read_model_at_from(
    store: &dyn ModelFileStore,
    reader: impl io::Read,
    root: Option<&Path>,
) -> Result<ProjectConfig, ModelError> {
    read_model_at_with_scope_from(store, reader, root, ExtractionScope::Published)
}

fn read_model_at_with_scope(
    reader: impl std::io::Read,
    root: Option<&Path>,
    scope: ExtractionScope,
) -> Result<ProjectConfig, ModelError> {
    read_model_at_with_scope_from(&DiskModelFileStore, reader, root, scope)
}

fn read_model_at_with_scope_from(
    store: &dyn ModelFileStore,
    reader: impl io::Read,
    root: Option<&Path>,
    scope: ExtractionScope,
) -> Result<ProjectConfig, ModelError> {
    let mut config: ProjectConfig = serde_json::from_reader(reader)?;
    crate::refinement::validate_version(config.version).map_err(ModelError::Invalid)?;
    if config.version == 1 {
        // A version-1 model named the language level `java_release` whether
        // the build passed `--release` or `-source`, so the level reads as a
        // source level, unless the module's own javac arguments pass
        // `--release` with it, which says it was one.
        for compiler in config
            .modules
            .iter_mut()
            .filter_map(|m| m.compiler.as_mut())
        {
            let passed_release = compiler
                .java_release
                .is_some_and(|level| release_argument(&compiler.java_compiler_args) == Some(level));
            if !passed_release {
                compiler.java_source = compiler.java_source.or(compiler.java_release.take());
            }
        }
    }
    if config.version < 3 {
        for module in &mut config.modules {
            let names: rustc_hash::FxHashSet<_> =
                module.compilations.iter().map(|c| c.name.clone()).collect();
            for root in &mut module.source_roots {
                if root.path.is_empty() {
                    root.path.push('.');
                }
            }
            for c in &mut module.compilations {
                c.depends_on
                    .retain(|name| name != &c.name && names.contains(name));
                for path in &mut c.source_roots {
                    if path.is_empty() {
                        path.push('.');
                    }
                }
                if c.compiles_tests() && c.depends_on.iter().any(|name| name == "main") {
                    c.friend_compilations = vec!["main".into()];
                }
            }
        }
        config.version = PROJECT_CONFIG_VERSION;
    }
    if let Some(root) = root {
        if let Some(session) = store.session()? {
            translate_model_from(store.identity(), &mut config, root, session)?;
        }
        config.relativize_sources_from(root, |path| {
            crate::trust::paths::resolved_path_from(store.identity(), path)
        });
        resolve_archives(&mut config, root);
    }
    crate::refinement::validate_with_scope(&config, scope).map_err(ModelError::Invalid)?;
    Ok(config)
}

/// Make each relative archive, output and JDK path of a model start at its
/// workspace `root`, not at the directory the reading process runs in. An
/// empty one stays for the validation to refuse.
fn resolve_archives(config: &mut ProjectConfig, root: &Path) {
    for path in config.path_fields_mut() {
        if !path.is_empty() && !Path::new(path).has_root() {
            *path = vlie_core::join_path(root, Path::new(path))
                .to_string_lossy()
                .into_owned();
        }
    }
}

/// The level the last `--release N`, `--release=N` or `-release N` of
/// javac's arguments `args` names.
fn release_argument(args: &[String]) -> Option<u8> {
    let mut level = None;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let value = match word.as_str() {
            "--release" | "-release" => words.next().map(String::as_str),
            w => w.strip_prefix("--release="),
        };
        if let Some(value) = value {
            level = value.trim().parse().ok().or(level);
        }
    }
    level
}

/// Interpret each model path in the filesystem that produced the model.
pub fn translate_model(
    config: &mut ProjectConfig,
    root: &Path,
    session: &SessionPaths,
) -> std::io::Result<()> {
    translate_model_from(&DiskPathIdentitySource, config, root, session)
}

/// Translate a model using supplied filesystem identity observations.
///
/// # Errors
/// Returns an error when a model path is invalid or unauthorized.
pub fn translate_model_from(
    identity: &dyn PathIdentitySource,
    config: &mut ProjectConfig,
    root: &Path,
    session: &SessionPaths,
) -> io::Result<()> {
    // Translated paths are canonical, and an editor may name the root otherwise.
    let root = &canonical_target_from(identity, root)?;
    for path in config.path_fields_mut() {
        *path = session
            .model_target_from(identity, root, Path::new(path))?
            .to_string_lossy()
            .into_owned();
    }
    let source = |path: &mut String| -> std::io::Result<()> {
        let target = session.workspace_model_target_from(identity, root, Path::new(path))?;
        let relative = target.strip_prefix(root).map_err(std::io::Error::other)?;
        *path = if relative.as_os_str().is_empty() {
            ".".into()
        } else {
            relative.to_string_lossy().into_owned()
        };
        Ok(())
    };
    for module in &mut config.modules {
        if let Some(path) = &mut module.path {
            source(path)?;
        }
        let module_dir = root.join(module.path.as_deref().unwrap_or("."));
        if let Some(compiler) = &mut module.compiler {
            translate_compiler_paths_from(
                identity,
                &mut compiler.java_compiler_args,
                &module_dir,
                session,
            )?;
            translate_compiler_paths_from(
                identity,
                &mut compiler.kotlin_compiler_args,
                &module_dir,
                session,
            )?;
        }
        for compilation in &mut module.compilations {
            if let Some(args) = &mut compilation.java_compiler_args {
                translate_compiler_paths_from(identity, args, &module_dir, session)?;
            }
            if let Some(args) = &mut compilation.kotlin_compiler_args {
                translate_compiler_paths_from(identity, args, &module_dir, session)?;
            }
        }
        for path in module
            .source_roots
            .iter_mut()
            .map(|source| &mut source.path)
            .chain(
                module
                    .compilations
                    .iter_mut()
                    .flat_map(|compilation| &mut compilation.source_roots),
            )
        {
            source(path)?;
        }
    }
    for path in config
        .included_builds
        .iter_mut()
        .chain(config.failed_builds.iter_mut().map(|build| &mut build.path))
    {
        source(path)?;
    }
    if let Some(files) = &mut config.build_files {
        let previous = std::mem::take(files);
        for (path, hash) in previous {
            let target = session.model_target_from(identity, root, Path::new(&path))?;
            let path = match target.strip_prefix(root) {
                Ok(relative) => relative
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/"),
                Err(_) => target.to_string_lossy().into_owned(),
            };
            files.insert(path, hash);
        }
    }
    Ok(())
}

/// Translate the compiler options whose values Vlie interprets as filesystem paths.
pub fn translate_compiler_paths(
    args: &mut [String],
    module: &Path,
    session: &SessionPaths,
) -> std::io::Result<()> {
    translate_compiler_paths_from(&DiskPathIdentitySource, args, module, session)
}

/// Translate compiler path options using supplied identity observations.
///
/// # Errors
/// Returns an error when a compiler path cannot be translated or authorized.
pub fn translate_compiler_paths_from(
    identity: &dyn PathIdentitySource,
    args: &mut [String],
    module: &Path,
    session: &SessionPaths,
) -> io::Result<()> {
    fn mapped_list(
        identity: &dyn PathIdentitySource,
        value: &str,
        module: &Path,
        session: &SessionPaths,
    ) -> std::io::Result<String> {
        let paths = std::env::split_paths(value)
            .filter(|path| !path.as_os_str().is_empty())
            .map(|path| session.model_target_from(identity, module, &path))
            .collect::<std::io::Result<Vec<_>>>()?;
        std::env::join_paths(paths)
            .map_err(std::io::Error::other)
            .map(|paths| paths.to_string_lossy().into_owned())
    }
    let path_option = |name: &str| {
        matches!(
            name,
            "--module-path"
                | "-p"
                | "--class-path"
                | "-classpath"
                | "-cp"
                | "--boot-class-path"
                | "-bootclasspath"
                | "--source-path"
                | "-sourcepath"
                | "--processor-path"
                | "-processorpath"
                | "--processor-module-path"
                | "--module-source-path"
                | "--patch-module"
                | "--system"
                | "-Xplugin"
                | "-Xfriend-paths"
        )
    };
    let translate = |name: &str, value: &str| -> std::io::Result<String> {
        if name == "--system" && value == "none" {
            return Ok(value.to_owned());
        }
        if matches!(name, "-Xplugin" | "-Xfriend-paths") {
            let paths = value
                .split(',')
                .filter(|path| !path.is_empty())
                .map(|path| session.model_target_from(identity, module, Path::new(path)))
                .collect::<std::io::Result<Vec<_>>>()?;
            return Ok(paths
                .iter()
                .map(|path| path.to_string_lossy())
                .collect::<Vec<_>>()
                .join(","));
        }
        if (name == "--patch-module" || name == "--module-source-path")
            && let Some((module_name, paths)) = value.split_once('=')
        {
            return Ok(format!(
                "{module_name}={}",
                mapped_list(identity, paths, module, session)?
            ));
        }
        mapped_list(identity, value, module, session)
    };
    let mut words = args.iter_mut();
    while let Some(word) = words.next() {
        if let Some(value) = word.strip_prefix("-Xbootclasspath:") {
            *word = format!(
                "-Xbootclasspath:{}",
                mapped_list(identity, value, module, session)?
            );
        } else if let Some((name, value)) = word.split_once('=')
            && path_option(name)
        {
            *word = format!("{name}={}", translate(name, value)?);
        } else if path_option(word)
            && let Some(value) = words.next()
        {
            *value = translate(word, value)?;
        }
    }
    Ok(())
}
