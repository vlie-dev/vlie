// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie refactor` implementation (`SPC-0750`, `SPC-0370`, `REQ-6221`).
//!
//! Resolves `<path>:<line>:<col>[-<line>:<col>]`, queries the registered
//! [`vlie_ide_edit::code_action_api::CodeActionProvider`] refactoring providers via
//! [`vlie_ide_code_actions::code_actions::code_actions_with_options`], previews a unified diff
//! by default, or validates, admits, and writes the edits to disk through
//! [`crate::transaction::write_batch`] with `--apply`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rowan::{TextRange, TextSize};
use vlie_ide_edit::transaction::{
    AdmitError, RefactoringTransaction, TransactionError, admit, apply,
};
use vlie_parse_queries::LineIndex;
use vlie_salsa::Db;
use vlie_sync_dispatch::FormatConfigs;
use vlie_vfs::{DiskReader, Vfs};
use vlie_workspace_writes::write::{WriteError, WriteOptions};
use {
    vlie_ide_code_actions::code_actions::{
        CodeActionRegistry, code_actions_with_options, compute_code_action_with_options,
    },
    vlie_ide_edit::code_action_api::CodeAction,
};

use crate::transaction::{ConvertError, to_write_batch_with_reader, write_batch};
use vlied_format::{options_for, write_unified_diff};

/// Exit code when a range offers no matching refactoring or multiple
/// refactorings match the requested kind (`REQ-0729`).
pub const NO_MATCH_EXIT: i32 = 3;

/// Input for one `vlie refactor` invocation.
pub struct RefactorRequest<'a> {
    /// List offered refactorings as complete commands instead of running one.
    pub list: bool,
    /// Provider identifier or action kind (`None` when `list` is true).
    pub kind: Option<&'a str>,
    /// Raw `<path>:<line>:<col>[-<line>:<col>]` range argument.
    pub range: &'a str,
    /// Write the validated and admitted edits to disk instead of previewing.
    pub apply: bool,
    /// Let `apply` write files with uncommitted changes, or a workspace that
    /// Git can't check.
    pub allow_dirty: bool,
    /// Caller-supplied `key=value` options validated by the owning provider.
    pub options: &'a [(String, String)],
    /// Optional explicit workspace root (`--root`).
    pub root: Option<&'a Path>,
    /// Optional explicit `.vlie.toml` path (`--config`).
    pub config_path: Option<&'a Path>,
    /// Whether `--no-sync` was supplied on the command line.
    pub no_sync: bool,
}

/// Result of a completed `vlie refactor` run.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RefactorOutcome {
    /// Standard output (unified diff preview or `--list` commands).
    pub stdout: String,
    /// Standard error guidance (for example, offered refactorings on exit `3`).
    pub stderr: String,
    /// Process exit code: `0` on success, `3` when no unique refactoring matches.
    pub exit_code: i32,
}

/// Why `vlie refactor` failed before completing (exits `2`).
#[derive(Debug, thiserror::Error)]
pub enum RefactorError {
    /// The range argument did not match `<path>:<line>:<col>[-<line>:<col>]`
    /// or fell outside the file's text.
    #[error("invalid range `{input}`: {reason}")]
    InvalidRange {
        /// The raw range argument.
        input: String,
        /// Why parsing or offset resolution failed.
        reason: String,
    },
    /// The target path is missing or not a supported workspace source file.
    #[error("{0}")]
    TargetFile(String),
    /// `.vlie.toml` or workspace configuration failed to load.
    #[error(transparent)]
    Config(#[from] vlie_sync_dispatch::ConfigError),
    /// Computing or validating the refactoring transaction failed.
    #[error(transparent)]
    Transaction(#[from] TransactionError),
    /// Writing the transaction was refused because it touches a non-source file.
    #[error(transparent)]
    Admit(#[from] AdmitError),
    /// A filesystem or encoding error occurred while reading or writing a file.
    #[error("{path}: {source}")]
    Io {
        /// File path associated with the error.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The target operand is a symbolic link.
    #[error("{0}")]
    WriteRefused(String),
    /// The transaction no longer matches the loaded files.
    #[error(transparent)]
    Convert(#[from] ConvertError),
    /// The shared writer refused the edits, or failed while writing them.
    #[error(transparent)]
    Write(#[from] WriteError),
}

/// A 1-based line and Unicode scalar column position.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

/// Parsed `<path>:<line>:<col>[-<line>:<col>]` range specification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RangeSpec {
    pub path: PathBuf,
    pub start: Position,
    pub end: Option<Position>,
}

/// Resolve the workspace root for `range` and optional `--root` flag so the
/// CLI can ensure the build model is current before loading the workspace.
///
/// # Errors
///
/// Returns [`RefactorError::InvalidRange`] if `range` is malformed, or
/// [`RefactorError::TargetFile`] if the target file or explicit root is absent.
pub fn resolve_workspace_root(
    range: &str,
    explicit_root: Option<&Path>,
) -> Result<PathBuf, RefactorError> {
    let spec = parse_range_spec(range)?;
    let cwd = std::env::current_dir().map_err(|source| RefactorError::Io {
        path: ".".to_owned(),
        source,
    })?;
    resolve_root_from(&cwd, &spec.path, explicit_root)
}

fn resolve_root_from(
    cwd: &Path,
    raw_file: &Path,
    explicit_root: Option<&Path>,
) -> Result<PathBuf, RefactorError> {
    if let Some(root) = explicit_root {
        let resolved = if root.is_absolute() {
            root.to_path_buf()
        } else {
            cwd.join(root)
        };
        if !resolved.is_dir() {
            return Err(RefactorError::TargetFile(format!(
                "workspace directory {} is not a directory",
                root.display()
            )));
        }
        return Ok(Vfs::canonical_path(&resolved));
    }
    let file_path = if raw_file.is_absolute() {
        raw_file.to_path_buf()
    } else {
        cwd.join(raw_file)
    };
    if !file_path.is_file() {
        return Err(RefactorError::TargetFile(format!(
            "source file {} does not exist",
            raw_file.display()
        )));
    }
    let canonical = Vfs::canonical_path(&file_path);
    let parent = canonical.parent().unwrap_or(cwd);
    if let Some(enclosing) = vlie_sync_dispatch::enclosing_workspace(parent) {
        return Ok(enclosing);
    }
    #[cfg(feature = "test-utils")]
    tracing::trace!(
        target: "vlied_edit_commands::refactor::preview_root_lookup",
        "canonicalized preview root"
    );
    let canonical_cwd = Vfs::canonical_path(cwd);
    if canonical.starts_with(&canonical_cwd) {
        Ok(canonical_cwd)
    } else {
        Ok(parent.to_path_buf())
    }
}

/// Execute `vlie refactor` against the workspace.
///
/// # Errors
///
/// Returns [`RefactorError`] on invalid range syntax, missing or unsupported
/// source files, configuration errors, invalid refactoring options, validation
/// or admission failures, or disk I/O errors.
pub fn run_refactor(
    request: &RefactorRequest<'_>,
    mut on_warning: impl FnMut(&str),
) -> Result<RefactorOutcome, RefactorError> {
    let spec = parse_range_spec(request.range)?;
    let cwd = std::env::current_dir().map_err(|source| RefactorError::Io {
        path: ".".to_owned(),
        source,
    })?;
    let project_root = resolve_root_from(&cwd, &spec.path, request.root)?;
    let file_path = if spec.path.is_absolute() {
        spec.path.clone()
    } else {
        cwd.join(&spec.path)
    };
    if !file_path.is_file() {
        return Err(RefactorError::TargetFile(format!(
            "source file {} does not exist",
            spec.path.display()
        )));
    }
    if request.apply {
        refuse_symlink(&file_path)?;
    }
    let canonical_file = Vfs::canonical_path(&file_path);

    let (loaded, _timings) = crate::load(
        &project_root,
        request.config_path,
        None,
        None,
        &mut on_warning,
    )?;

    let file = loaded
        .vfs
        .lookup(&canonical_file)
        .and_then(|id| loaded.db.lookup_file(id))
        .ok_or_else(|| {
            RefactorError::TargetFile(format!(
                "{} is not an indexed Java or Kotlin source file in {}",
                spec.path.display(),
                project_root.display()
            ))
        })?;

    let text_range = resolve_text_range(file.content(&loaded.db), &spec, request.range)?;

    let configs = FormatConfigs::new(request.config_path)?;
    let format_options = match options_for(&configs, &canonical_file, file.language(&loaded.db)) {
        Ok(options) => options,
        Err(vlied_format::FmtError::Config(err)) => return Err(RefactorError::Config(err)),
        Err(err) => {
            return Err(RefactorError::TargetFile(err.to_string()));
        }
    };
    for warning in configs.daemon_warnings() {
        on_warning(&warning);
    }
    let import_layout = format_options.imports;

    let actions = code_actions_with_options(
        &loaded.db,
        file,
        Some(text_range),
        &[],
        &[],
        &|kind| kind.is_refactoring(),
        &|| import_layout,
        request.options,
    );

    let command = |action: &CodeAction| {
        let keys = if request.options.is_empty() {
            Vec::new()
        } else {
            CodeActionRegistry::default().cli_option_keys(&loaded.db, file, &action.data)
        };
        format_refactor_command(&action.id, request, |key| {
            keys.iter().any(|accepted| accepted.as_str() == key)
        })
    };

    if request.list {
        let mut stdout = String::new();
        for action in &actions {
            let _ = writeln!(stdout, "{}", command(action));
        }
        return Ok(RefactorOutcome {
            stdout,
            stderr: String::new(),
            exit_code: 0,
        });
    }

    let wanted = request.kind.unwrap_or_default();
    let action = match select_action(&actions, wanted) {
        SelectionResult::One(action) => action,
        SelectionResult::None => {
            let mut stderr = String::new();
            let _ = writeln!(
                stderr,
                "no refactoring matching `{wanted}` is offered for {}",
                request.range
            );
            format_offered(&mut stderr, &actions, command);
            return Ok(RefactorOutcome {
                stdout: String::new(),
                stderr,
                exit_code: NO_MATCH_EXIT,
            });
        }
        SelectionResult::Ambiguous(candidates) => {
            let mut stderr = String::new();
            let _ = writeln!(
                stderr,
                "multiple refactorings match `{wanted}` for {}; choose one:",
                request.range
            );
            for candidate in candidates {
                let _ = writeln!(stderr, "  {}", command(candidate));
            }
            return Ok(RefactorOutcome {
                stdout: String::new(),
                stderr,
                exit_code: NO_MATCH_EXIT,
            });
        }
    };

    let tx = compute_code_action_with_options(
        &loaded.db,
        file,
        &action.data,
        &format_options,
        request.options,
    )?;
    let tx = tx.validate(&loaded.db)?;

    if request.apply {
        admit(&loaded.db, &tx)?;
        let options = WriteOptions {
            allow_dirty: request.allow_dirty,
            ..WriteOptions::default()
        };
        write_to_disk(
            &loaded.db,
            &loaded.vfs.disk_reader(),
            &project_root,
            &tx,
            &options,
        )?;
        return Ok(RefactorOutcome {
            stdout: String::new(),
            stderr: String::new(),
            exit_code: 0,
        });
    }

    let stdout = render_preview(&loaded.db, &tx, &cwd)?;
    Ok(RefactorOutcome {
        stdout,
        stderr: String::new(),
        exit_code: 0,
    })
}

fn shell_quote(value: &str) -> String {
    let safe = !value.is_empty()
        && value.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b':' | b'@' | b'-')
        });
    if safe {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

pub fn format_refactor_command(
    action_id: &str,
    request: &RefactorRequest<'_>,
    accepts: impl Fn(&str) -> bool,
) -> String {
    let mut cmd = String::from("vlie refactor");
    if let Some(config) = request.config_path {
        let _ = write!(
            cmd,
            " --config {}",
            shell_quote(&config.display().to_string())
        );
    }
    if let Some(root) = request.root {
        let _ = write!(cmd, " --root {}", shell_quote(&root.display().to_string()));
    }
    if request.no_sync {
        cmd.push_str(" --no-sync");
    }
    for (key, value) in request.options {
        if accepts(key) {
            let _ = write!(cmd, " --option {}", shell_quote(&format!("{key}={value}")));
        }
    }
    let _ = write!(
        cmd,
        " {} {}",
        shell_quote(action_id),
        shell_quote(request.range)
    );
    cmd
}

fn format_offered(
    out: &mut String,
    actions: &[CodeAction],
    command: impl Fn(&CodeAction) -> String,
) {
    if actions.is_empty() {
        let _ = writeln!(out, "no refactorings are offered for this range");
        return;
    }
    let _ = writeln!(out, "offered refactorings:");
    for action in actions {
        let _ = writeln!(out, "  {}", command(action));
    }
}

enum SelectionResult<'a> {
    One(&'a CodeAction),
    None,
    Ambiguous(Vec<&'a CodeAction>),
}

fn select_action<'a>(actions: &'a [CodeAction], wanted: &str) -> SelectionResult<'a> {
    let by_id: Vec<_> = actions
        .iter()
        .filter(|action| action.id.as_str() == wanted)
        .collect();
    if !by_id.is_empty() {
        return match by_id.as_slice() {
            [only] => SelectionResult::One(only),
            _ => SelectionResult::Ambiguous(by_id),
        };
    }
    let by_kind: Vec<_> = actions
        .iter()
        .filter(|action| action.kind.as_str() == wanted)
        .collect();
    match by_kind.as_slice() {
        [] => SelectionResult::None,
        [only] => SelectionResult::One(only),
        _ => SelectionResult::Ambiguous(by_kind),
    }
}

fn parse_positive_usize(raw: &str) -> Option<usize> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: usize = raw.parse().ok()?;
    (value >= 1).then_some(value)
}

pub fn parse_range_spec(input: &str) -> Result<RangeSpec, RefactorError> {
    let invalid = |reason: &str| RefactorError::InvalidRange {
        input: input.to_owned(),
        reason: reason.to_owned(),
    };
    let (before_last_col, last_col_str) = input
        .rsplit_once(':')
        .ok_or_else(|| invalid("expected <path>:<line>:<col>[-<line>:<col>]"))?;
    let last_col =
        parse_positive_usize(last_col_str).ok_or_else(|| invalid("column must be >= 1"))?;

    if let Some((before_dash, end_line_str)) = before_last_col.rsplit_once('-')
        && let Some(end_line) = parse_positive_usize(end_line_str)
        && let Some((before_start_col, start_col_str)) = before_dash.rsplit_once(':')
        && let Some(start_col) = parse_positive_usize(start_col_str)
        && let Some((path_str, start_line_str)) = before_start_col.rsplit_once(':')
        && let Some(start_line) = parse_positive_usize(start_line_str)
    {
        if path_str.is_empty() {
            return Err(invalid("file path cannot be empty"));
        }
        let start = Position {
            line: start_line,
            column: start_col,
        };
        let end = Position {
            line: end_line,
            column: last_col,
        };
        if start > end {
            return Err(invalid("range start must not follow range end"));
        }
        return Ok(RangeSpec {
            path: PathBuf::from(path_str),
            start,
            end: Some(end),
        });
    }

    let (path_str, start_line_str) = before_last_col
        .rsplit_once(':')
        .ok_or_else(|| invalid("expected <path>:<line>:<col>[-<line>:<col>]"))?;
    if path_str.is_empty() {
        return Err(invalid("file path cannot be empty"));
    }
    let start_line =
        parse_positive_usize(start_line_str).ok_or_else(|| invalid("line must be >= 1"))?;
    Ok(RangeSpec {
        path: PathBuf::from(path_str),
        start: Position {
            line: start_line,
            column: last_col,
        },
        end: None,
    })
}

fn position_offset(index: &LineIndex, text: &str, pos: Position) -> Option<TextSize> {
    let line = u32::try_from(pos.line.checked_sub(1)?).ok()?;
    let column = u32::try_from(pos.column.checked_sub(1)?).ok()?;
    index.scalar_offset(text, line, column).map(TextSize::from)
}

pub fn resolve_text_range(
    text: &str,
    spec: &RangeSpec,
    raw: &str,
) -> Result<TextRange, RefactorError> {
    let index = LineIndex::new(text);
    let start =
        position_offset(&index, text, spec.start).ok_or_else(|| RefactorError::InvalidRange {
            input: raw.to_owned(),
            reason: format!(
                "position {}:{} is out of bounds",
                spec.start.line, spec.start.column
            ),
        })?;
    let end = match spec.end {
        Some(end_pos) => {
            position_offset(&index, text, end_pos).ok_or_else(|| RefactorError::InvalidRange {
                input: raw.to_owned(),
                reason: format!(
                    "position {}:{} is out of bounds",
                    end_pos.line, end_pos.column
                ),
            })?
        }
        None => start,
    };
    if end < start {
        return Err(RefactorError::InvalidRange {
            input: raw.to_owned(),
            reason: "end position precedes start position".to_owned(),
        });
    }
    Ok(TextRange::new(start, end))
}

fn display_label(path: &Path, cwd: &Path, canonical_cwd: &Path) -> String {
    let shown = path
        .strip_prefix(canonical_cwd)
        .or_else(|_| path.strip_prefix(cwd))
        .unwrap_or(path);
    vlie_core::logical_path(shown).to_string()
}

pub fn render_preview(
    db: &dyn Db,
    tx: &RefactoringTransaction,
    cwd: &Path,
) -> Result<String, RefactorError> {
    let mut out = String::new();
    #[cfg(feature = "test-utils")]
    tracing::trace!(
        target: "vlied_edit_commands::refactor::preview_root_lookup",
        "canonicalized preview root"
    );
    let canonical_cwd = Vfs::canonical_path(cwd);
    for file_edit in &tx.file_edits {
        if file_edit.edits.is_empty() {
            continue;
        }
        let source = db
            .lookup_file(file_edit.file)
            .ok_or(TransactionError::MissingFile(file_edit.file))?;
        let old_text = source.content(db);
        let new_text = apply(old_text, &file_edit.edits);
        let label = display_label(
            &vlie_core::path_from_logical(source.path(db).as_str()),
            cwd,
            &canonical_cwd,
        );
        write_unified_diff(&mut out, &label, old_text, &new_text);
    }
    for (path, text) in &tx.creates {
        let label = display_label(&vlie_core::path_from_logical(path), cwd, &canonical_cwd);
        write_unified_diff(&mut out, &label, "", text);
    }
    for &file in &tx.deletes {
        let source = db
            .lookup_file(file)
            .ok_or(TransactionError::MissingFile(file))?;
        let label = display_label(
            &vlie_core::path_from_logical(source.path(db).as_str()),
            cwd,
            &canonical_cwd,
        );
        write_unified_diff(&mut out, &label, source.content(db), "");
    }
    for (file, new_name) in &tx.moves {
        let source = db
            .lookup_file(*file)
            .ok_or(TransactionError::MissingFile(*file))?;
        let from = vlie_core::path_from_logical(source.path(db).as_str());
        let to = from.with_file_name(new_name);
        let _ = writeln!(
            out,
            "rename from {}",
            display_label(&from, cwd, &canonical_cwd)
        );
        let _ = writeln!(out, "rename to {}", display_label(&to, cwd, &canonical_cwd));
    }
    Ok(out)
}

fn refuse_symlink(path: &Path) -> Result<(), RefactorError> {
    let metadata = std::fs::symlink_metadata(path).map_err(|source| RefactorError::Io {
        path: path.display().to_string(),
        source,
    })?;
    if metadata.file_type().is_symlink() {
        return Err(RefactorError::WriteRefused(format!(
            "{} is a symbolic link and will not be modified",
            path.display()
        )));
    }
    Ok(())
}

/// Write `tx` as `vlie rename --apply` does.
pub fn write_to_disk(
    db: &dyn Db,
    reader: &DiskReader,
    project_root: &Path,
    tx: &RefactoringTransaction,
    options: &WriteOptions,
) -> Result<(), RefactorError> {
    let batch = to_write_batch_with_reader(db, tx, reader)?;
    write_batch(project_root, &batch, options)?;
    Ok(())
}
