// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reads, validates, and atomically publishes the project model.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use thiserror::Error;

use super::config::{PROJECT_CONFIG_VERSION, ProjectConfig};
use super::options::SyncError;
use super::refinement::ModelViolation;

static PROJECT_CONFIG_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// The path of the project model under a project root.
pub(super) const PROJECT_CONFIG_PATH: &str = ".vlie/project.json";

/// Write `config` to `.vlie/project.json` under `root`.
///
/// The working set is the user's, not the build's, so a model that names
/// none is written with the one the file on disk names (REQ-9907). The model
/// is written beside the file and renamed over it, so a write killed midway
/// leaves the previous model whole rather than a truncated one.
///
/// # Errors
///
/// [`SyncError::IoError`] when the directory or the file can't be written,
/// [`SyncError::WriteError`] when the model doesn't serialize, and
/// [`SyncError::InvalidModel`] when it breaks a rule [`load_project_config`]
/// enforces, in which case nothing is written.
pub fn write_project_config(root: &Path, config: &ProjectConfig) -> Result<(), SyncError> {
    match working_set_on_disk(root, config) {
        // The caller keeps its model, so the one written is a copy of it
        // that differs in the working set.
        Some(working_set) => write_model(
            root,
            &ProjectConfig {
                working_set,
                ..config.clone()
            },
        ),
        None => write_model(root, config),
    }
}

/// Write the model a sync built to `.vlie/project.json` under `root`, as
/// [`write_project_config`] does, and return it as written: with the working
/// set the file on disk names when the sync gave it none, so the model a
/// sync returns is the one it left on disk (REQ-9907).
///
/// # Errors
///
/// What [`write_project_config`] gives.
pub(super) fn write_synced(
    root: &Path,
    mut config: ProjectConfig,
) -> Result<ProjectConfig, SyncError> {
    if let Some(working_set) = working_set_on_disk(root, &config) {
        config.working_set = working_set;
    }
    write_model(root, &config)?;
    Ok(config)
}

/// The working set `config` is written with in place of its own: the one the
/// model on disk under `root` names, when `config` names none and that model
/// names one.
fn working_set_on_disk(root: &Path, config: &ProjectConfig) -> Option<Vec<String>> {
    if !config.working_set.is_empty() {
        return None;
    }
    let previous = load_project_config(root).ok()??;
    (!previous.working_set.is_empty()).then_some(previous.working_set)
}

/// Write `config` as it stands to `.vlie/project.json` under `root`, beside
/// the file and renamed over it, once it passes the check the reader applies:
/// a model the loader would reject is never written, so a sync that reports
/// success leaves a model that loads.
fn write_model(root: &Path, config: &ProjectConfig) -> Result<(), SyncError> {
    validate_for_write(root, config)?;
    let path = root.join(PROJECT_CONFIG_PATH);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let parent = path
        .parent()
        .ok_or_else(|| SyncError::WriteError("project.json path has no parent".into()))?;
    let seq = PROJECT_CONFIG_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".project.json.{}.{seq}.tmp", std::process::id()));
    let write_res = (|| -> Result<(), SyncError> {
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp)?;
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
        serde_json::to_writer_pretty(&mut file, &written)
            .map_err(|e| SyncError::WriteError(e.to_string()))?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(SyncError::IoError(err));
    }
    Ok(())
}

/// Check `config` as the reader checks the model it loads from `root`: with
/// its source paths made relative to `root` first.
fn validate_for_write(root: &Path, config: &ProjectConfig) -> Result<(), ModelViolation> {
    let mut as_read = config.clone();
    as_read.relativize_sources(root);
    super::refinement::validate(&as_read)
}

/// Remove the model an earlier sync left under `root`, as a resync does
/// before anything else, so a resync that fails leaves no model behind
/// (REQ-8698), and return the working set it named, which is the user's and
/// goes into the model the resync writes (REQ-9907). A model that doesn't
/// load names no working set to keep and is removed all the same.
///
/// # Errors
///
/// [`SyncError::IoError`] when the model is there and can't be removed.
pub(super) fn discard_project_config(root: &Path) -> Result<Vec<String>, SyncError> {
    let working_set = match load_project_config(root) {
        Ok(Some(previous)) => previous.working_set,
        Ok(None) => return Ok(Vec::new()),
        Err(error) => {
            tracing::warn!(
                root = %root.display(),
                %error,
                "the model a resync discards doesn't load, so its working set is lost"
            );
            Vec::new()
        }
    };
    match std::fs::remove_file(root.join(PROJECT_CONFIG_PATH)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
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
/// and [`ProjectConfigError::Malformed`] when it doesn't parse as a model.
pub fn load_project_config(root: &Path) -> Result<Option<ProjectConfig>, ProjectConfigError> {
    load_project_config_with(root, |bytes| read_model_at(bytes, Some(root)))
}

/// Read one published model with the caller's parser and common error context.
pub(super) fn load_project_config_with<T>(
    root: &Path,
    parse: impl FnOnce(&[u8]) -> Result<T, ModelError>,
) -> Result<Option<T>, ProjectConfigError> {
    let path = root.join(PROJECT_CONFIG_PATH);
    let contents = match std::fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(reason) => return Err(ProjectConfigError::Unreadable { path, reason }),
    };
    parse(contents.as_bytes())
        .map(Some)
        .map_err(|error| match error {
            ModelError::Json(reason) => ProjectConfigError::Malformed { path, reason },
            ModelError::Invalid(reason) => ProjectConfigError::InvalidModel { path, reason },
        })
}

#[derive(Debug, Error)]
pub(super) enum ModelError {
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Invalid(ModelViolation),
}

/// Read a model from either the build or the persistent project file.
pub(super) fn read_model(reader: impl std::io::Read) -> Result<ProjectConfig, ModelError> {
    read_model_at(reader, None)
}

pub(super) fn read_model_at(
    reader: impl std::io::Read,
    root: Option<&Path>,
) -> Result<ProjectConfig, ModelError> {
    let mut config: ProjectConfig = serde_json::from_reader(reader)?;
    super::refinement::validate_version(config.version).map_err(ModelError::Invalid)?;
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
        config.relativize_sources(root);
    }
    super::refinement::validate(&config).map_err(ModelError::Invalid)?;
    Ok(config)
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
