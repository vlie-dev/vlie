// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Daemon formatting and import organization for workspace documents.
//!
//! `vlie fmt` implementation (`SPC-0340`, `SPC-0750`, `REQ-3203`, `REQ-8202`,
//! `REQ-8216`, `REQ-8723`, `REQ-8851`, `REQ-8854`, `REQ-8861`).
//!
//! Discovers Java and Kotlin source files recursively (populating the Salsa
//! workspace for each owning project per `REQ-8723` and respecting
//! `.gitignore`), filters by `--changed-since <REF>` when requested, and runs
//! per-file formatting outside Salsa (`SPC-0110`) through `vlie-formatter`.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Formatter option resolution honors `.vlie.toml` and `.editorconfig` and falls back to defaults on malformed config for non-fmt callers. | configuration, project-model or command-line parsing | REQ-8872 | `tests/crates/vlied-tests/tests/it/format_cli_options_contract.rs::options_for_and_options_or_default_handle_valid_and_malformed_configs` |
//! | `--changed-since`, `--diff`, `--check`, and `--stdin` enforce flag compatibility and unified diff headers. | configuration, project-model or command-line parsing | REQ-8202 | `tests/crates/vlied-tests/tests/it/format_cli_options_contract.rs::changed_since_diff_check_and_stdin_cover_git_and_usage_paths` |
//! | Target discovery honors glob patterns and `.gitignore`, propagates workspace config warnings, and reports non-UTF-8 I/O errors. | an error path that no source file can reach | REQ-8852, REQ-3203 | `tests/crates/vlied-tests/tests/it/format_cli_options_contract.rs::discover_targets_and_organize_cover_errors_panics_and_happy_path` |
//! | Import organization skips malformed, partial, or capped files without touching disk and reuses twin source entries in O(1) content checks. | a pure data structure or algorithm | REQ-9931 | `tests/crates/vlied-tests/tests/it/format_organization.rs::omitted_formatter_copies_check_only_matching_content` |
//! | Formatting refuses files modified since read or held in unsaved editor buffers before committing atomic writes. | concurrency or cancellation | REQ-8723 | `tests/crates/vlied-tests/tests/it/fmt_engine.rs::formatting_refuses_a_file_with_an_unsaved_editor_buffer` |
//!
//! ## Review exclusions
//!
//! - `--changed-since` delegates Git revision diffing to `git`; replacing
//!   live Git invocation with a VCS port is tracked in the v0.0.7 design
//!   follow-up issue.

mod options;
pub mod organize;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

pub use options::{options_for, options_or_default};
use rustc_hash::FxHashSet;
use vlie_core::{ContentHash, Language};
use vlie_salsa::VlieDatabase;
use vlie_sync_dispatch::{ConfigError, FormatConfigs};
use vlie_vfs::{FileLanguage, Vfs};
use vlie_workspace_writes::write::{
    self, FileReplacement, UnsavedBuffer, WriteBatch, WriteError, WriteOptions,
};

/// Options driving a `vlie fmt` invocation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FmtOptions {
    /// Files, directories, or glob patterns to format (defaults to `[.]` when empty).
    pub paths: Vec<PathBuf>,
    /// Configuration file to apply to every target, including stdin.
    pub config: Option<PathBuf>,
    /// Exit `1` if any file would change, without modifying files on disk.
    pub check: bool,
    /// Print unified diffs of changes to stdout without modifying files on disk.
    pub diff: bool,
    /// Organize each file's imports before formatting it: remove the
    /// duplicate imports, in Java the unused ones too, and order the rest
    /// (`REQ-9931`).
    pub organize_imports: bool,
    /// Bypass the format cache (`REQ-8216`). `vlie fmt` keeps no
    /// formatted-file cache, so every run formats every target and the
    /// flag changes nothing.
    pub no_cache: bool,
    /// Restrict formatting to files changed since `git merge-base HEAD <REF>`.
    pub changed_since: Option<String>,
    /// Read input from stdin and write formatted text (or diff) to stdout.
    pub stdin: bool,
    /// Explicit language for `--stdin` (`java` or `kotlin`).
    pub language: Option<String>,
    /// Logical path of the `--stdin` input. Settings resolve against it, it
    /// need not exist, and its extension names the language unless
    /// `language` is given.
    pub stdin_filepath: Option<PathBuf>,
}

/// Result of a `vlie fmt` run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FmtOutcome {
    /// Total files examined.
    pub files_checked: usize,
    /// Files whose formatted text differed from input.
    pub files_changed: Vec<PathBuf>,
    /// What the loaded project models lack, to emit on stderr (REQ-8661).
    pub warnings: Vec<String>,
    /// Text to emit on stdout (formatted stdin output or unified diffs).
    pub stdout: String,
    /// Process exit code (`0` = clean/formatted, `1` = `--check` unformatted).
    pub exit_code: i32,
}

/// Errors that cause `vlie fmt` to exit with status `2` (`REQ-3203`).
#[derive(Debug, thiserror::Error)]
pub enum FmtError {
    /// Invalid CLI flag combination or unsupported language name.
    #[error("{0}")]
    Usage(String),
    /// Filesystem or stdin read/write error.
    #[error("i/o error for {path}")]
    Io {
        /// Target path or `<stdin>`.
        path: String,
        /// Underlying OS error.
        #[source]
        source: std::io::Error,
    },
    /// Error invoking `git` for `--changed-since`.
    #[error("git error: {0}")]
    Git(String),
    /// The nearest `.vlie.toml` of a file is malformed. The message already
    /// carries the parser's cause, so the error reports no separate source.
    #[error("{0}")]
    Config(ConfigError),
    /// Atomic workspace writer refused or could not commit the edit.
    #[error("formatting write failed")]
    Write(#[from] WriteError),
    /// Formatter rejected the file's language.
    #[error("formatting failed")]
    Format(#[from] vlie_formatter::FormatError),
}

/// Executes `vlie fmt` for `options`, reading from `stdin_reader` when
/// `options.stdin` is set.
///
/// # Errors
///
/// Returns [`FmtError`] for usage errors, missing paths, I/O errors, or `git`
/// failures (all of which map to CLI exit code `2`).
pub fn run_fmt<R: std::io::Read>(
    options: &FmtOptions,
    stdin_reader: R,
) -> Result<FmtOutcome, FmtError> {
    run_fmt_with_buffers(options, stdin_reader, |_| Ok(Vec::new()))
}

/// Execute formatting with the host's unsaved-editor-buffer query.
/// # Errors
/// Returns the same errors as [`run_fmt`], including a refused workspace write.
pub fn run_fmt_with_buffers<R: std::io::Read>(
    options: &FmtOptions,
    stdin_reader: R,
    unsaved_buffers: impl Fn(&[PathBuf]) -> std::io::Result<Vec<UnsavedBuffer>>,
) -> Result<FmtOutcome, FmtError> {
    format_with(
        options,
        stdin_reader,
        |db, file| {
            vlie_analysis::compute_file_diagnostics(
                db,
                file,
                vlie_salsa::AvailabilityLevel::FullSemantic,
            )
        },
        unsaved_buffers,
    )
}

/// Execute formatting using a caller-provided semantic diagnostic report.
/// The provider is used only when organizing imports.
///
/// # Errors
/// Returns the same errors as [`run_fmt`].
pub fn run_fmt_with_analysis<R: std::io::Read>(
    options: &FmtOptions,
    stdin_reader: R,
    analyze: impl Fn(&VlieDatabase, vlie_salsa::SourceFile) -> vlie_analysis::DiagnosticReport,
) -> Result<FmtOutcome, FmtError> {
    format_with(options, stdin_reader, analyze, |_| Ok(Vec::new()))
}

fn format_with<R: std::io::Read>(
    options: &FmtOptions,
    mut stdin_reader: R,
    analyze: impl Fn(&VlieDatabase, vlie_salsa::SourceFile) -> vlie_analysis::DiagnosticReport,
    unsaved_buffers: impl Fn(&[PathBuf]) -> std::io::Result<Vec<UnsavedBuffer>>,
) -> Result<FmtOutcome, FmtError> {
    let configs = FormatConfigs::new(options.config.as_deref()).map_err(FmtError::Config)?;
    if options.stdin {
        return run_stdin(options, &mut stdin_reader, &configs);
    }
    if options.language.is_some() {
        return Err(FmtError::Usage(
            "--language can only be used together with --stdin".to_owned(),
        ));
    }
    if options.stdin_filepath.is_some() {
        return Err(FmtError::Usage(
            "--stdin-filepath can only be used together with --stdin".to_owned(),
        ));
    }

    let raw_paths = if options.paths.is_empty() {
        vec![PathBuf::from(".")]
    } else {
        options.paths.clone()
    };

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let mut warnings = Vec::new();
    let mut roots = Vec::new();
    let mut targets = discover_targets(&raw_paths, &mut db, &mut vfs, &mut warnings, &mut roots)?;

    if let Some(git_ref) = &options.changed_since {
        let base_dir = first_directory(&raw_paths);
        let repo = vlie_sync_dispatch::discover_git_dirs(&base_dir).ok_or_else(|| {
            FmtError::Git(vlie_workspace_git::GitFallback::NotWorkTree.to_string())
        })?;
        let reader = vlie_workspace_git::GitScope::new(&repo.top)
            .map_err(|error| FmtError::Git(error.to_string()))?;
        let changed: FxHashSet<_> = reader
            .changed_since(git_ref)
            .map_err(|error| FmtError::Git(error.to_string()))?
            .into_iter()
            .filter_map(|path| {
                let full = reader.root().join(path);
                let canonical = full.canonicalize().unwrap_or(full);
                canonical.starts_with(reader.root()).then_some(canonical)
            })
            .collect();
        targets.retain(|(path, _)| {
            let canon = path.canonicalize().unwrap_or_else(|_| path.clone());
            changed.contains(&canon)
        });
    }

    if options.organize_imports {
        warnings.extend(organize::prepare(&mut db, &roots));
    }

    let mut outcome = FmtOutcome {
        files_checked: targets.len(),
        warnings,
        ..FmtOutcome::default()
    };
    let cwd = std::env::current_dir().ok();
    let mut twins = None;
    let mut batches = BTreeMap::<PathBuf, WriteBatch>::new();

    for (path, language) in targets {
        let io_error = |source| FmtError::Io {
            path: path.display().to_string(),
            source,
        };
        let content = vfs.read_for_edit(&path).map_err(io_error)?;
        let fmt_opts = options_for(&configs, &path, language)?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let organized = if options.organize_imports {
            let file = organize::analyzed_file(
                &mut db,
                &mut vfs,
                &mut twins,
                &path,
                language,
                &content.text,
            );
            let Ok(organized) =
                organize::organized_text_with(&db, file, &fmt_opts, || analyze(&db, file))
            else {
                continue;
            };
            organized
        } else {
            None
        };
        let source = organized.as_deref().unwrap_or(&content.text);
        let printed = vlie_formatter::format_source_at(file_name, source, language, &fmt_opts)?;
        if printed.code == content.text {
            continue;
        }
        let display_path = cwd
            .as_deref()
            .and_then(|dir| path.strip_prefix(dir).ok())
            .unwrap_or(&path);
        if options.diff {
            write_unified_diff(
                &mut outcome.stdout,
                &display_path.display().to_string(),
                &content.text,
                &printed.code,
            );
        } else if !options.check {
            // The writer re-reads this file under its workspace lock and
            // checks the hash before touching any source. It preserves the
            // encoding and stages rollback data before replacing files.
            let canonical = Vfs::canonical_path(&path);
            let root = roots
                .iter()
                .filter(|root| canonical.starts_with(root))
                .max_by_key(|root| root.components().count())
                .cloned()
                .or_else(|| canonical.parent().map(Path::to_path_buf))
                .ok_or_else(|| FmtError::Usage(format!("no workspace for {}", path.display())))?;
            let replacement = FileReplacement {
                path: std::path::absolute(&path).map_err(io_error)?,
                expected_hash: ContentHash::of(&content.text),
                new_text: printed.code,
                encoding: vfs.disk_reader().encoding_for(&canonical),
            };
            batches
                .entry(root)
                .or_default()
                .replacements
                .push(replacement);
        }
        outcome.files_changed.push(path);
    }

    for (root, batch) in batches {
        // Formatting is explicitly requested even for an uncommitted file;
        // hash and unsaved-buffer checks still apply.
        let write_options = WriteOptions {
            allow_dirty: true,
            trust_config_dir: None,
        };
        write::write_batch(&root, &batch, &write_options, &unsaved_buffers)?;
    }
    outcome.warnings.extend(configs.daemon_warnings());
    outcome.exit_code = if options.check && !outcome.files_changed.is_empty() {
        1
    } else {
        0
    };
    Ok(outcome)
}

fn run_stdin<R: std::io::Read>(
    options: &FmtOptions,
    reader: &mut R,
    configs: &FormatConfigs,
) -> Result<FmtOutcome, FmtError> {
    if !options.paths.is_empty() {
        return Err(FmtError::Usage(
            "--stdin cannot be combined with file or directory paths".to_owned(),
        ));
    }
    if options.changed_since.is_some() {
        return Err(FmtError::Usage(
            "--stdin cannot be combined with --changed-since".to_owned(),
        ));
    }
    let language = match (options.language.as_deref(), &options.stdin_filepath) {
        (Some(raw), _) => parse_language_flag(raw)?,
        (None, Some(path)) => language_from_file_language(FileLanguage::from_path(path))
            .ok_or_else(|| {
                FmtError::Usage(format!(
                    "cannot infer a language from --stdin-filepath {}; \
                     pass --language <java|kotlin>",
                    path.display()
                ))
            })?,
        (None, None) => {
            return Err(FmtError::Usage(
                "--stdin requires --language <java|kotlin> or --stdin-filepath <PATH>".to_owned(),
            ));
        }
    };
    if options.organize_imports {
        return Err(FmtError::Usage(
            "--organize-imports cannot be combined with --stdin".to_owned(),
        ));
    }
    let mut input = String::new();
    reader
        .read_to_string(&mut input)
        .map_err(|source| FmtError::Io {
            path: "<stdin>".to_owned(),
            source,
        })?;

    // Settings resolve against the logical path of the input. Without one,
    // standard input is a file of that language in the working directory, so
    // the nearest `.vlie.toml` and `.editorconfig` of that directory apply.
    let cwd = std::env::current_dir().unwrap_or_default();
    let notional = match &options.stdin_filepath {
        Some(path) => cwd.join(path),
        None => cwd.join(format!(
            "stdin.{}",
            match language {
                Language::Java => "java",
                Language::KotlinScript => "kts",
                _ => "kt",
            }
        )),
    };
    let fmt_opts = options_for(configs, &notional, language)?;
    let file_name = notional
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let printed = vlie_formatter::format_source_at(file_name, &input, language, &fmt_opts)?;
    let changed = printed.code != input;
    let mut stdout = String::new();
    if options.diff {
        if changed {
            write_unified_diff(&mut stdout, "<stdin>", &input, &printed.code);
        }
    } else if !options.check {
        stdout = printed.code;
    }

    Ok(FmtOutcome {
        files_checked: 1,
        files_changed: if changed {
            vec![PathBuf::from("<stdin>")]
        } else {
            Vec::new()
        },
        warnings: configs.daemon_warnings(),
        stdout,
        exit_code: if options.check && changed { 1 } else { 0 },
    })
}

fn parse_language_flag(raw: &str) -> Result<Language, FmtError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "java" => Ok(Language::Java),
        "kotlin" | "kt" => Ok(Language::Kotlin),
        "kts" => Ok(Language::KotlinScript),
        other => Err(FmtError::Usage(format!(
            "unsupported --language value {other:?}; expected 'java' or 'kotlin'"
        ))),
    }
}

fn language_from_file_language(lang: FileLanguage) -> Option<Language> {
    match lang {
        FileLanguage::Java => Some(Language::Java),
        FileLanguage::Kotlin => Some(Language::Kotlin),
        FileLanguage::KotlinScript => Some(Language::KotlinScript),
        _ => None,
    }
}

/// Discover the selected source files and load their owning project models
/// into the supplied workspace while retaining diagnostics for the caller.
///
/// # Errors
/// Returns invalid paths, glob patterns and workspace discovery errors.
pub fn discover_targets(
    raw_paths: &[PathBuf],
    db: &mut VlieDatabase,
    vfs: &mut Vfs,
    warnings: &mut Vec<String>,
    roots: &mut Vec<PathBuf>,
) -> Result<Vec<(PathBuf, Language)>, FmtError> {
    let mut seen = FxHashSet::default();
    let mut directories = FxHashSet::default();
    let mut projects = FxHashSet::default();
    let mut targets = Vec::new();

    for operand in raw_paths {
        let ExpandedOperand { base, files } = expand_operand(operand)?;
        let fallback = Vfs::canonical_path(&base);
        for (path, file_lang) in files {
            let Some(language) = language_from_file_language(file_lang) else {
                return Err(FmtError::Usage(format!(
                    "unsupported file extension for {}: expected .java, .kt, or .kts",
                    path.display()
                )));
            };
            let canonical = Vfs::canonical_path(&path);
            let dir = canonical.parent().unwrap_or(&fallback);
            if directories.insert(dir.to_path_buf()) {
                let root = owning_project(dir).unwrap_or(&fallback);
                if projects.insert(root.to_path_buf()) {
                    roots.push(root.to_path_buf());
                    let report = vlie_workspace::bootstrap_workspace(db, vfs, root);
                    tracing::debug!(target: "vlied_engine::fmt", files = report.files_indexed.len(), root = %root.display(),
                        "populated the workspace before formatting");
                    warnings.extend(report.model_warning);
                }
            }
            if seen.insert(canonical) {
                targets.push((path, language));
            }
        }
    }

    targets.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(targets)
}

// A synced model can describe multiple build modules, each with its own
// build file. Prefer the model over convention detection inside a module.
fn owning_project(dir: &Path) -> Option<&Path> {
    let ancestors = || {
        dir.ancestors()
            .take_while(|path| vlie_runtime::filesystem::workspace_contains(path))
    };
    ancestors()
        .find(|p| vlie_runtime::filesystem::workspace_file_exists(&p.join(".vlie/project.json")))
        .or_else(|| ancestors().find(|p| vlie_sync_dispatch::detect_project(p).is_some()))
}

struct ExpandedOperand {
    base: PathBuf,
    files: Vec<(PathBuf, FileLanguage)>,
}

fn expand_operand(path: &Path) -> Result<ExpandedOperand, FmtError> {
    let io_error = |source| FmtError::Io {
        path: path.display().to_string(),
        source,
    };
    // Metadata answers only for a regular file or a directory.
    match vlie_runtime::filesystem::workspace_metadata(path) {
        Ok(meta) if meta.is_dir() => {
            return Ok(ExpandedOperand {
                base: path.to_owned(),
                files: vlie_vfs::walk_unignored_sources(path).map_err(io_error)?,
            });
        }
        Ok(_) => {
            return Ok(ExpandedOperand {
                base: path
                    .parent()
                    .filter(|dir| !dir.as_os_str().is_empty())
                    .unwrap_or(Path::new("."))
                    .to_path_buf(),
                files: vec![(path.to_owned(), FileLanguage::from_path(path))],
            });
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound && has_glob(path) => {}
        Err(err) => return Err(io_error(err)),
    }

    let prefix: PathBuf = path
        .components()
        .take_while(|part| !has_glob(part.as_ref()))
        .collect();
    let pattern = path
        .strip_prefix(&prefix)
        .unwrap_or(path)
        .to_str()
        .ok_or_else(|| FmtError::Usage("glob must be valid UTF-8".to_owned()))?;
    let matcher = globset::GlobBuilder::new(pattern)
        .literal_separator(true)
        .build()
        .map_err(|err| FmtError::Usage(format!("invalid glob {}: {err}", path.display())))?
        .compile_matcher();
    let base = if prefix.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        prefix
    };
    let mut files = vlie_vfs::walk_unignored_sources(&base).map_err(io_error)?;
    files.retain(|(file, _)| {
        file.strip_prefix(&base)
            .is_ok_and(|rel| matcher.is_match(rel))
    });
    Ok(ExpandedOperand { base, files })
}

fn has_glob(path: &Path) -> bool {
    path.as_os_str()
        .as_encoded_bytes()
        .iter()
        .any(|b| matches!(b, b'*' | b'?' | b'[' | b'{'))
}

fn first_directory(paths: &[PathBuf]) -> PathBuf {
    paths
        .iter()
        .flat_map(|path| path.ancestors())
        .find(|dir| dir.is_dir())
        .unwrap_or(Path::new("."))
        .to_path_buf()
}

/// Appends a unified diff with three lines of context comparing `old` and
/// `new` for `label`, writing nothing when they are equal (`REQ-8202`).
pub fn write_unified_diff(out: &mut String, label: &str, old: &str, new: &str) {
    write_unified_diff_headers(out, label, label, old, new);
}

/// Appends a unified diff with three lines of context comparing `old` and
/// `new` with explicit `old_label` and `new_label` headers, writing nothing
/// when `old == new` (`REQ-8202`, `REQ-8755`).
pub fn write_unified_diff_headers(
    out: &mut String,
    old_label: &str,
    new_label: &str,
    old: &str,
    new: &str,
) {
    if old == new {
        return;
    }
    let diff = similar::TextDiff::from_lines(old, new);
    let _ = write!(
        out,
        "{}",
        diff.unified_diff()
            .context_radius(3)
            .header(old_label, new_label)
    );
}
