// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie refactor` implementation (`SPC-0750`, `SPC-0370`, `REQ-6221`).
//!
//! Resolves `<path>:<line>:<col>[-<line>:<col>]`, queries the registered
//! [`vlie_service::fixes::FixProvider`] refactoring providers via
//! [`vlie_service::fixes::code_actions_with_options`], previews a unified diff
//! by default, or validates, admits, and writes the edits to disk with
//! `--apply`.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rowan::{TextRange, TextSize};
use vlie_common::ContentHash;
use vlie_project::FormatConfigs;
use vlie_salsa::{Db, SourceFile};
use vlie_service::fixes::{CodeAction, code_actions_with_options, compute_fix_with_options};
use vlie_service::transaction::{
    AdmitError, RefactoringTransaction, TransactionError, admit, apply,
};
use vlie_vfs::Vfs;

use crate::fmt::{options_for, write_unified_diff};

/// Exit code when a range offers no matching refactoring or multiple
/// refactorings match the requested kind (`REQ-0729`).
pub const NO_MATCH_EXIT: i32 = 3;

/// Monotonic suffix for unique `create_new` temporary files.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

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
    Config(#[from] vlie_project::ConfigError),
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
    /// A disk write precondition failed (stale content or symlink).
    #[error("{0}")]
    WriteRefused(String),
}

/// A 1-based line and Unicode scalar column position.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Position {
    line: usize,
    column: usize,
}

/// Parsed `<path>:<line>:<col>[-<line>:<col>]` range specification.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RangeSpec {
    path: PathBuf,
    start: Position,
    end: Option<Position>,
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
    if let Some(enclosing) = vlie_project::enclosing_workspace(parent) {
        return Ok(enclosing);
    }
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

    let configs = FormatConfigs::default();
    let format_options = match options_for(&configs, &canonical_file, file.language(&loaded.db)) {
        Ok(options) => options,
        Err(crate::fmt::FmtError::Config(err)) => return Err(RefactorError::Config(err)),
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

    if request.list {
        let mut stdout = String::new();
        for action in &actions {
            let _ = writeln!(stdout, "{}", format_refactor_command(&action.id, request));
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
            format_offered(&mut stderr, &actions, request);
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
                let _ = writeln!(
                    stderr,
                    "  {}",
                    format_refactor_command(&candidate.id, request)
                );
            }
            return Ok(RefactorOutcome {
                stdout: String::new(),
                stderr,
                exit_code: NO_MATCH_EXIT,
            });
        }
    };

    let tx = compute_fix_with_options(
        &loaded.db,
        file,
        &action.data,
        &format_options,
        request.options,
    )?;
    let tx = tx.validate(&loaded.db)?;

    if request.apply {
        admit(&loaded.db, &tx)?;
        apply_transaction_to_disk(&loaded.db, &loaded.vfs, &tx)?;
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

fn format_refactor_command(action_id: &str, request: &RefactorRequest<'_>) -> String {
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
    let _ = write!(
        cmd,
        " {} {}",
        shell_quote(action_id),
        shell_quote(request.range)
    );
    cmd
}

fn format_offered(out: &mut String, actions: &[CodeAction], request: &RefactorRequest<'_>) {
    if actions.is_empty() {
        let _ = writeln!(out, "no refactorings are offered for this range");
        return;
    }
    let _ = writeln!(out, "offered refactorings:");
    for action in actions {
        let _ = writeln!(out, "  {}", format_refactor_command(&action.id, request));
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

fn parse_range_spec(input: &str) -> Result<RangeSpec, RefactorError> {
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

fn position_offset(text: &str, pos: Position) -> Option<TextSize> {
    let line_idx = pos.line.checked_sub(1)?;
    let col_idx = pos.column.checked_sub(1)?;
    let mut lines = text.split_inclusive('\n');
    let line_start: usize = lines.by_ref().take(line_idx).map(str::len).sum();
    let line = lines.next()?;
    let content = line.trim_end_matches(['\r', '\n']);
    let col_offset = match content.char_indices().nth(col_idx) {
        Some((offset, _)) => offset,
        None if col_idx == content.chars().count() => content.len(),
        None => return None,
    };
    Some(TextSize::from(u32::try_from(line_start + col_offset).ok()?))
}

fn resolve_text_range(text: &str, spec: &RangeSpec, raw: &str) -> Result<TextRange, RefactorError> {
    let start = position_offset(text, spec.start).ok_or_else(|| RefactorError::InvalidRange {
        input: raw.to_owned(),
        reason: format!(
            "position {}:{} is out of bounds",
            spec.start.line, spec.start.column
        ),
    })?;
    let end = match spec.end {
        Some(end_pos) => {
            position_offset(text, end_pos).ok_or_else(|| RefactorError::InvalidRange {
                input: raw.to_owned(),
                reason: format!(
                    "position {}:{} is out of bounds",
                    end_pos.line, end_pos.column
                ),
            })?
        }
        None => start,
    };
    Ok(TextRange::new(start, end))
}

fn display_label(path: &Path, cwd: &Path) -> String {
    let canonical_cwd = Vfs::canonical_path(cwd);
    path.strip_prefix(&canonical_cwd)
        .or_else(|_| path.strip_prefix(cwd))
        .unwrap_or(path)
        .display()
        .to_string()
}

fn render_preview(
    db: &dyn Db,
    tx: &RefactoringTransaction,
    cwd: &Path,
) -> Result<String, RefactorError> {
    let mut out = String::new();
    for file_edit in &tx.file_edits {
        if file_edit.edits.is_empty() {
            continue;
        }
        let source = db
            .lookup_file(file_edit.file)
            .ok_or(TransactionError::MissingFile(file_edit.file))?;
        let old_text = source.content(db);
        let new_text = apply(old_text, &file_edit.edits);
        let label = display_label(Path::new(source.path(db).as_str()), cwd);
        write_unified_diff(&mut out, &label, old_text, &new_text);
    }
    for (path, text) in &tx.creates {
        let label = display_label(Path::new(path), cwd);
        write_unified_diff(&mut out, &label, "", text);
    }
    for &file in &tx.deletes {
        let source = db
            .lookup_file(file)
            .ok_or(TransactionError::MissingFile(file))?;
        let label = display_label(Path::new(source.path(db).as_str()), cwd);
        write_unified_diff(&mut out, &label, source.content(db), "");
    }
    for (file, new_name) in &tx.moves {
        let source = db
            .lookup_file(*file)
            .ok_or(TransactionError::MissingFile(*file))?;
        let from = Path::new(source.path(db).as_str());
        let to = from.with_file_name(new_name);
        let _ = writeln!(out, "rename from {}", display_label(from, cwd));
        let _ = writeln!(out, "rename to {}", display_label(&to, cwd));
    }
    Ok(out)
}

struct StagedWrite {
    path: PathBuf,
    original_bytes: Vec<u8>,
    new_bytes: Vec<u8>,
    permissions: std::fs::Permissions,
}

struct StagedDelete {
    path: PathBuf,
    original_bytes: Vec<u8>,
    permissions: std::fs::Permissions,
}

struct StagedMove {
    from: PathBuf,
    to: PathBuf,
}

enum RollbackOp {
    RestoreFile {
        path: PathBuf,
        original_bytes: Vec<u8>,
        permissions: std::fs::Permissions,
    },
    RemoveCreated(PathBuf),
    UndoMove {
        from: PathBuf,
        to: PathBuf,
    },
}

#[derive(Default)]
struct RollbackJournal {
    ops: Vec<RollbackOp>,
}

impl RollbackJournal {
    fn rollback(self) {
        for op in self.ops.into_iter().rev() {
            match op {
                RollbackOp::RestoreFile {
                    path,
                    original_bytes,
                    permissions,
                } => {
                    let _ = write_atomic_bytes(&path, &original_bytes, &permissions);
                }
                RollbackOp::RemoveCreated(path) => {
                    let _ = std::fs::remove_file(&path);
                }
                RollbackOp::UndoMove { from, to } => {
                    let _ = std::fs::rename(&to, &from);
                }
            }
        }
    }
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

fn apply_transaction_to_disk(
    db: &dyn Db,
    vfs: &Vfs,
    tx: &RefactoringTransaction,
) -> Result<(), RefactorError> {
    let mut staged_writes = Vec::with_capacity(tx.file_edits.len());
    for file_edit in &tx.file_edits {
        if file_edit.edits.is_empty() {
            continue;
        }
        let source: SourceFile = db
            .lookup_file(file_edit.file)
            .ok_or(TransactionError::MissingFile(file_edit.file))?;
        let path = PathBuf::from(source.path(db).as_str());
        let io_err = |source| RefactorError::Io {
            path: path.display().to_string(),
            source,
        };
        vlie_common::filesystem::check_workspace(&path).map_err(io_err)?;
        refuse_symlink(&path)?;
        let metadata = std::fs::metadata(&path).map_err(io_err)?;
        let original_bytes = std::fs::read(&path).map_err(io_err)?;
        let editable = vfs.read_for_edit(&path).map_err(io_err)?;
        if ContentHash::of(&editable.text) != file_edit.content_hash {
            return Err(RefactorError::WriteRefused(format!(
                "{} changed on disk since the refactoring was computed",
                path.display()
            )));
        }
        let new_text = apply(&editable.text, &file_edit.edits);
        let new_bytes = editable.encode(&new_text).map_err(io_err)?;
        staged_writes.push(StagedWrite {
            path,
            original_bytes,
            new_bytes,
            permissions: metadata.permissions(),
        });
    }

    for (path_str, _) in &tx.creates {
        let path = Path::new(path_str);
        vlie_common::filesystem::check_workspace(path).map_err(|source| RefactorError::Io {
            path: path_str.clone(),
            source,
        })?;
        if path.exists() {
            return Err(RefactorError::WriteRefused(format!(
                "{path_str} already exists"
            )));
        }
    }

    let mut staged_deletes = Vec::with_capacity(tx.deletes.len());
    for &file_id in &tx.deletes {
        let source = db
            .lookup_file(file_id)
            .ok_or(TransactionError::MissingFile(file_id))?;
        let path = PathBuf::from(source.path(db).as_str());
        let io_err = |source| RefactorError::Io {
            path: path.display().to_string(),
            source,
        };
        vlie_common::filesystem::check_workspace(&path).map_err(io_err)?;
        refuse_symlink(&path)?;
        let metadata = std::fs::metadata(&path).map_err(io_err)?;
        let original_bytes = std::fs::read(&path).map_err(io_err)?;
        staged_deletes.push(StagedDelete {
            path,
            original_bytes,
            permissions: metadata.permissions(),
        });
    }

    let mut staged_moves = Vec::with_capacity(tx.moves.len());
    for (file_id, new_name) in &tx.moves {
        let source = db
            .lookup_file(*file_id)
            .ok_or(TransactionError::MissingFile(*file_id))?;
        let from = PathBuf::from(source.path(db).as_str());
        let to = from.with_file_name(new_name);
        let io_err = |source| RefactorError::Io {
            path: from.display().to_string(),
            source,
        };
        vlie_common::filesystem::check_workspace(&from).map_err(io_err)?;
        vlie_common::filesystem::check_workspace(&to).map_err(io_err)?;
        refuse_symlink(&from)?;
        if to.exists() {
            return Err(RefactorError::WriteRefused(format!(
                "{} already exists",
                to.display()
            )));
        }
        staged_moves.push(StagedMove { from, to });
    }

    let mut journal = RollbackJournal::default();
    if let Err(err) = execute_staged(
        staged_writes,
        &tx.creates,
        staged_deletes,
        staged_moves,
        &mut journal,
    ) {
        journal.rollback();
        return Err(err);
    }
    Ok(())
}

fn execute_staged(
    writes: Vec<StagedWrite>,
    creates: &[(String, String)],
    deletes: Vec<StagedDelete>,
    moves: Vec<StagedMove>,
    journal: &mut RollbackJournal,
) -> Result<(), RefactorError> {
    for item in writes {
        write_atomic_bytes(&item.path, &item.new_bytes, &item.permissions)?;
        journal.ops.push(RollbackOp::RestoreFile {
            path: item.path,
            original_bytes: item.original_bytes,
            permissions: item.permissions,
        });
    }

    for (path_str, text) in creates {
        let path = PathBuf::from(path_str);
        let io_err = |source| RefactorError::Io {
            path: path_str.clone(),
            source,
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io_err)?;
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(io_err)?;
        file.write_all(text.as_bytes()).map_err(io_err)?;
        file.sync_all().map_err(io_err)?;
        journal.ops.push(RollbackOp::RemoveCreated(path));
    }

    for item in deletes {
        std::fs::remove_file(&item.path).map_err(|source| RefactorError::Io {
            path: item.path.display().to_string(),
            source,
        })?;
        journal.ops.push(RollbackOp::RestoreFile {
            path: item.path,
            original_bytes: item.original_bytes,
            permissions: item.permissions,
        });
    }

    for item in moves {
        std::fs::rename(&item.from, &item.to).map_err(|source| RefactorError::Io {
            path: item.from.display().to_string(),
            source,
        })?;
        journal.ops.push(RollbackOp::UndoMove {
            from: item.from,
            to: item.to,
        });
    }

    Ok(())
}

fn write_atomic_bytes(
    path: &Path,
    bytes: &[u8],
    permissions: &std::fs::Permissions,
) -> Result<(), RefactorError> {
    let io_err = |source| RefactorError::Io {
        path: path.display().to_string(),
        source,
    };
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("source");
    let pid = std::process::id();
    let (tmp_path, mut tmp) = loop {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = path.with_file_name(format!(".{file_name}.{pid}.{seq}.vlie-tmp"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => break (candidate, file),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(io_err(err)),
        }
    };
    if let Err(err) = tmp
        .write_all(bytes)
        .and_then(|()| tmp.sync_all())
        .and_then(|()| std::fs::set_permissions(&tmp_path, permissions.clone()))
    {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(io_err(err));
    }
    drop(tmp);
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(io_err(err));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use vlie_common::Language;
    use vlie_salsa::VlieDatabase;
    use vlie_vfs::FileLanguage;

    fn add_disk_file(
        db: &mut VlieDatabase,
        vfs: &mut Vfs,
        path: &Path,
        text: &str,
    ) -> vlie_common::FileId {
        let id = vfs.intern_file(path, FileLanguage::Java);
        let file = SourceFile::new(
            &*db,
            id,
            Arc::from(text),
            ContentHash::of(text),
            Language::Java,
            path.to_string_lossy().as_ref().into(),
        );
        db.insert_file(id, file);
        id
    }

    #[test]
    fn parses_cursor_and_explicit_ranges_with_hyphens_and_drive_letters() {
        assert_eq!(
            parse_range_spec("src/my-pkg/My-File.java:4:10").unwrap(),
            RangeSpec {
                path: PathBuf::from("src/my-pkg/My-File.java"),
                start: Position {
                    line: 4,
                    column: 10
                },
                end: None,
            }
        );
        assert_eq!(
            parse_range_spec("src/my-pkg/My-File.java:4:10-4:18").unwrap(),
            RangeSpec {
                path: PathBuf::from("src/my-pkg/My-File.java"),
                start: Position {
                    line: 4,
                    column: 10
                },
                end: Some(Position {
                    line: 4,
                    column: 18
                }),
            }
        );
        assert_eq!(
            parse_range_spec(r"C:\work\my-app\Main.kt:2:5-3:9").unwrap(),
            RangeSpec {
                path: PathBuf::from(r"C:\work\my-app\Main.kt"),
                start: Position { line: 2, column: 5 },
                end: Some(Position { line: 3, column: 9 }),
            }
        );
    }

    #[test]
    fn rejects_malformed_and_inverted_ranges() {
        for bad in [
            "Main.java",
            "Main.java:1",
            ":1:1",
            "Main.java:0:1",
            "Main.java:1:0",
            "Main.java:4:10-4:5",
            "Main.java:5:1-4:9",
            "Main.java:1:a",
        ] {
            assert!(parse_range_spec(bad).is_err(), "input: {bad:?}");
        }
    }

    #[test]
    fn resolves_unicode_columns_and_line_end_positions() {
        let text = "val s = \"αβ\"\nval x = 1 + 2\n";
        let spec = parse_range_spec("A.kt:2:9-2:14").unwrap();
        let range = resolve_text_range(text, &spec, "A.kt:2:9-2:14").unwrap();
        assert_eq!(
            &text[usize::from(range.start())..usize::from(range.end())],
            "1 + 2"
        );
        let unicode_spec = parse_range_spec("A.kt:1:9-1:13").unwrap();
        let unicode_range = resolve_text_range(text, &unicode_spec, "A.kt:1:9-1:13").unwrap();
        assert_eq!(
            &text[usize::from(unicode_range.start())..usize::from(unicode_range.end())],
            "\"αβ\""
        );
    }

    #[test]
    fn formats_commands_with_shell_quoting_and_context_flags() {
        let root = PathBuf::from("/tmp/my workspace");
        let cfg = PathBuf::from("/tmp/my config/vlie.toml");
        let req = RefactorRequest {
            list: true,
            kind: None,
            range: "my dir/Calc.java:3:16-3:23",
            apply: false,
            options: &[],
            root: Some(&root),
            config_path: Some(&cfg),
            no_sync: true,
        };
        assert_eq!(
            format_refactor_command("extract-local-variable", &req),
            "vlie refactor --config '/tmp/my config/vlie.toml' --root '/tmp/my workspace' \
             --no-sync extract-local-variable 'my dir/Calc.java:3:16-3:23'"
        );
    }

    #[test]
    fn preview_renders_moves_alongside_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Old.java");
        let text = "class Old {}\n";
        std::fs::write(&path, text).unwrap();
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let id = add_disk_file(&mut db, &mut vfs, &path, text);
        let mut tx = RefactoringTransaction::new("move");
        tx.moves.push((id, "New.java".to_owned()));
        let preview = render_preview(&db, &tx, dir.path()).unwrap();
        assert!(preview.contains("rename from "), "{preview}");
        assert!(preview.contains("Old.java"), "{preview}");
        assert!(preview.contains("rename to "), "{preview}");
        assert!(preview.contains("New.java"), "{preview}");
    }

    #[test]
    fn apply_refuses_stale_disk_and_admit_rejects_generated_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("A.java");
        let text = "class A {}\n";
        std::fs::write(&path, text).unwrap();
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let id = add_disk_file(&mut db, &mut vfs, &path, text);
        let mut tx = RefactoringTransaction::new("edit");
        tx.edit(&db, id, TextRange::new(0.into(), 5.into()), "final class")
            .unwrap();
        std::fs::write(&path, "class A { int x; }\n").unwrap();
        let err = apply_transaction_to_disk(&db, &vfs, &tx);
        assert!(
            matches!(err, Err(RefactorError::WriteRefused(_))),
            "{err:?}"
        );

        let gen_dir = dir.path().join("build/generated/src");
        std::fs::create_dir_all(&gen_dir).unwrap();
        let gen_file = gen_dir.join("Gen.java");
        std::fs::write(&gen_file, text).unwrap();
        let gen_id = add_disk_file(&mut db, &mut vfs, &gen_file, text);
        let mut gen_tx = RefactoringTransaction::new("gen");
        gen_tx
            .edit(
                &db,
                gen_id,
                TextRange::new(0.into(), 5.into()),
                "public class",
            )
            .unwrap();
        assert!(admit(&db, &gen_tx).is_err());
    }

    #[test]
    fn apply_handles_create_delete_move_and_rolls_back_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let a_path = dir.path().join("A.java");
        let b_path = dir.path().join("B.java");
        let c_path = dir.path().join("C.java");
        let d_path = dir.path().join("D.java");
        std::fs::write(&a_path, "class A {}\n").unwrap();
        std::fs::write(&b_path, "class B {}\n").unwrap();
        std::fs::write(&c_path, "class C {}\n").unwrap();

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let a_id = add_disk_file(&mut db, &mut vfs, &a_path, "class A {}\n");
        let b_id = add_disk_file(&mut db, &mut vfs, &b_path, "class B {}\n");
        let c_id = add_disk_file(&mut db, &mut vfs, &c_path, "class C {}\n");

        let mut tx = RefactoringTransaction::new("multi");
        tx.edit(
            &db,
            a_id,
            TextRange::new(0.into(), 5.into()),
            "public class",
        )
        .unwrap();
        tx.creates.push((
            d_path.to_string_lossy().into_owned(),
            "class D {}\n".to_owned(),
        ));
        tx.deletes.push(b_id);
        tx.moves.push((c_id, "C2.java".to_owned()));

        apply_transaction_to_disk(&db, &vfs, &tx).unwrap();
        assert_eq!(
            std::fs::read_to_string(&a_path).unwrap(),
            "public class A {}\n"
        );
        assert_eq!(std::fs::read_to_string(&d_path).unwrap(), "class D {}\n");
        assert!(!b_path.exists());
        assert!(!c_path.exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("C2.java")).unwrap(),
            "class C {}\n"
        );

        // Rollback when a later step fails: create fails because target already exists
        // in `execute_staged` when a duplicate create path is passed.
        let mut journal = RollbackJournal::default();
        let orig_a = std::fs::read(&a_path).unwrap();
        let perms = std::fs::metadata(&a_path).unwrap().permissions();
        let dup_target = dir.path().join("New.java").to_string_lossy().into_owned();
        let res = execute_staged(
            vec![StagedWrite {
                path: a_path.clone(),
                original_bytes: orig_a.clone(),
                new_bytes: b"class A { int changed; }\n".to_vec(),
                permissions: perms,
            }],
            &[
                (dup_target.clone(), "class New {}\n".to_owned()),
                (dup_target.clone(), "class New {}\n".to_owned()),
            ],
            Vec::new(),
            Vec::new(),
            &mut journal,
        );
        assert!(res.is_err());
        journal.rollback();
        assert_eq!(std::fs::read(&a_path).unwrap(), orig_a);
        assert!(!Path::new(&dup_target).exists());
    }
}
