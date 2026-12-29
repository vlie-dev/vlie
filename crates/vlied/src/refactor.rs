// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie refactor` implementation (`SPC-0750`, `SPC-0370`, `REQ-6221`).
//!
//! Resolves `<path>:<line>:<col>[-<line>:<col>]`, queries the registered
//! [`vlie_service::fixes::FixProvider`] refactoring providers via
//! [`vlie_service::fixes::code_actions_with_options`], previews a unified diff
//! by default, or validates, admits, and writes the edits to disk through
//! [`crate::transaction::write_batch`] with `--apply`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rowan::{TextRange, TextSize};
use vlie_project::FormatConfigs;
use vlie_salsa::Db;
use vlie_service::fixes::{CodeAction, code_actions_with_options, compute_fix_with_options};
use vlie_service::transaction::{
    AdmitError, RefactoringTransaction, TransactionError, admit, apply,
};
use vlie_vfs::{DiskReader, Vfs};
use vlie_workspace::write::{WriteError, WriteOptions};

use crate::fmt::{options_for, write_unified_diff};
use crate::transaction::{ConvertError, to_write_batch_with_reader, write_batch};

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

    let configs = FormatConfigs::new(request.config_path)?;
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
    let shown = path
        .strip_prefix(&canonical_cwd)
        .or_else(|_| path.strip_prefix(cwd))
        .unwrap_or(path);
    vlie_common::logical_path(shown).to_string()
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
        let label = display_label(
            &vlie_common::path_from_logical(source.path(db).as_str()),
            cwd,
        );
        write_unified_diff(&mut out, &label, old_text, &new_text);
    }
    for (path, text) in &tx.creates {
        let label = display_label(&vlie_common::path_from_logical(path), cwd);
        write_unified_diff(&mut out, &label, "", text);
    }
    for &file in &tx.deletes {
        let source = db
            .lookup_file(file)
            .ok_or(TransactionError::MissingFile(file))?;
        let label = display_label(
            &vlie_common::path_from_logical(source.path(db).as_str()),
            cwd,
        );
        write_unified_diff(&mut out, &label, source.content(db), "");
    }
    for (file, new_name) in &tx.moves {
        let source = db
            .lookup_file(*file)
            .ok_or(TransactionError::MissingFile(*file))?;
        let from = vlie_common::path_from_logical(source.path(db).as_str());
        let to = from.with_file_name(new_name);
        let _ = writeln!(out, "rename from {}", display_label(&from, cwd));
        let _ = writeln!(out, "rename to {}", display_label(&to, cwd));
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
fn write_to_disk(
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use vlie_common::{ContentHash, Language};
    use vlie_salsa::{SourceFile, VlieDatabase};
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
            vlie_salsa::SourceText::from(text),
            ContentHash::of(text),
            Language::Java,
            vlie_common::logical_path(vfs.file_path(id)),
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
            allow_dirty: false,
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
        assert!(preview.contains("rename from Old.java\n"), "{preview}");
        assert!(preview.contains("rename to New.java\n"), "{preview}");
    }

    #[test]
    fn apply_refuses_stale_disk_and_admit_rejects_generated_files() {
        let dirty = WriteOptions {
            allow_dirty: true,
            ..WriteOptions::default()
        };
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
        let err = write_to_disk(&db, &vfs.disk_reader(), dir.path(), &tx, &dirty);
        assert!(
            matches!(
                err,
                Err(RefactorError::Write(WriteError::HashMismatch { .. }))
            ),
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
        let dirty = WriteOptions {
            allow_dirty: true,
            ..WriteOptions::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let root = Vfs::canonical_path(dir.path());
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let [a, b, c, e] = ["A", "B", "C", "E"].map(|name| {
            let path = root.join(format!("{name}.java"));
            let text = format!("class {name} {{}}\n");
            std::fs::write(&path, &text).unwrap();
            add_disk_file(&mut db, &mut vfs, &path, &text)
        });
        let read = |name: &str| std::fs::read_to_string(root.join(name)).ok();
        let created = root.join("D.java").to_string_lossy().into_owned();

        let mut tx = RefactoringTransaction::new("multi");
        tx.edit(&db, a, TextRange::new(0.into(), 5.into()), "public class")
            .unwrap();
        tx.creates.push((created, "class D {}\n".to_owned()));
        tx.deletes.push(b);
        tx.moves.push((c, "C2.java".to_owned()));

        // The second move fails under a parent that is a file, after the edit,
        // the create and the first move have been made.
        let mut failing = tx.clone();
        failing.moves.push((e, "D.java/E.java".to_owned()));
        let err = write_to_disk(&db, &vfs.disk_reader(), &root, &failing, &dirty);
        assert!(
            matches!(
                err,
                Err(RefactorError::Write(WriteError::RolledBack { .. }))
            ),
            "{err:?}"
        );
        for name in ["A", "B", "C", "E"] {
            let original = format!("class {name} {{}}\n");
            assert_eq!(read(&format!("{name}.java")), Some(original));
        }
        assert_eq!(read("C2.java"), None);
        assert_eq!(read("D.java"), None);

        write_to_disk(&db, &vfs.disk_reader(), &root, &tx, &dirty).unwrap();
        assert_eq!(read("A.java").as_deref(), Some("public class A {}\n"));
        assert_eq!(read("B.java"), None);
        assert_eq!(read("C.java"), None);
        assert_eq!(read("C2.java").as_deref(), Some("class C {}\n"));
        assert_eq!(read("D.java").as_deref(), Some("class D {}\n"));
    }
}
