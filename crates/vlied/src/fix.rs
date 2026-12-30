// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie fix` (`SPC-0750`, `SPC-0370`, `REQ-0732`): preview or apply one fix
//! by its stable identifier, and recover interrupted write runs.

use std::fmt;
use std::path::{Path, PathBuf};

use vlie_common::{Diagnostic, FileId, Severity};
use vlie_parser::LineIndex;
use vlie_project::FormatConfigs;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_service::diagnostics::reported_severity;
use vlie_service::fixes::{ActionKind, CodeAction, code_actions, compute_fix};
use vlie_vfs::Vfs;
use vlie_workspace::write::{RestoreOutcome, WriteError, WriteOptions, WriteOutcome};

use crate::output::line_col_utf16;
use crate::transaction::{ConvertError, render_unified_diff, to_write_batch};
use crate::{fmt as fmt_cli, load, relativize};

/// Parsed `<target>` argument of `vlie fix`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixTarget {
    /// Whole-file target `<path>` for file-level fixes (`organize-imports`, `fix-all`).
    File(PathBuf),
    /// Diagnostic position target `<path>:<line>:<column>` (1-indexed line and UTF-16 column).
    Position {
        /// File path portion of the target.
        path: PathBuf,
        /// 1-indexed line number.
        line: u32,
        /// 1-indexed UTF-16 column number.
        column: u32,
    },
}

impl FixTarget {
    /// The file path portion of the target.
    pub fn path(&self) -> &Path {
        match self {
            FixTarget::File(path) | FixTarget::Position { path, .. } => path,
        }
    }
}

/// Invalid `<target>` syntax (usage error, exit code 2).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct FixTargetError(String);

/// Split `<target>` into its path portion and any trailing `:<line>:<column>` suffix.
///
/// Only recognizes a trailing `:<digits>:<digits>` when preceded by a non-empty path,
/// so Windows drive letters (`C:\Foo.java`) stay intact as file paths.
pub fn split_target_path(raw: &str) -> (&str, &str) {
    if let Some((before_col, col_str)) = raw.rsplit_once(':')
        && !col_str.is_empty()
        && col_str.bytes().all(|b| b.is_ascii_digit())
        && let Some((path_part, line_str)) = before_col.rsplit_once(':')
        && !path_part.is_empty()
        && !line_str.is_empty()
        && line_str.bytes().all(|b| b.is_ascii_digit())
    {
        return (path_part, &raw[path_part.len()..]);
    }
    (raw, "")
}

/// Parse `<target>` as `<path>:<line>:<column>` (1-indexed) or `<path>`.
///
/// # Errors
///
/// Returns [`FixTargetError`] if the target is empty or has a zero/overflowing
/// line or column number.
pub fn parse_target(raw: &str) -> Result<FixTarget, FixTargetError> {
    if raw.is_empty() {
        return Err(FixTargetError("target must not be empty".to_owned()));
    }
    let (path_part, suffix) = split_target_path(raw);
    if suffix.is_empty() {
        return Ok(FixTarget::File(PathBuf::from(path_part)));
    }
    let rest = &suffix[1..];
    let (line_str, col_str) = rest
        .split_once(':')
        .expect("invariant: split_target_path returned :<line>:<col>");
    let line: u32 = line_str
        .parse()
        .map_err(|_| FixTargetError(format!("invalid line number '{line_str}' in '{raw}'")))?;
    let column: u32 = col_str
        .parse()
        .map_err(|_| FixTargetError(format!("invalid column number '{col_str}' in '{raw}'")))?;
    if line == 0 || column == 0 {
        return Err(FixTargetError(format!(
            "line and column numbers are 1-indexed in '{raw}'"
        )));
    }
    Ok(FixTarget::Position {
        path: PathBuf::from(path_part),
        line,
        column,
    })
}

/// Request parameters for [`run_fix`].
pub struct FixRequest<'a> {
    /// Workspace root directory.
    pub project_dir: &'a Path,
    /// Optional explicit `.vlie.toml` path (`--config`).
    pub config_path: Option<&'a Path>,
    /// Working directory for resolving relative target paths.
    pub cwd: &'a Path,
    /// Parsed file or position target.
    pub target: &'a FixTarget,
    /// Stable identifier of the fix (`--fix <id>`).
    pub fix_id: &'a str,
    /// Whether to write to disk (`--apply`) instead of previewing a diff.
    pub apply: bool,
    /// Whether to pass `allow_dirty` to the shared atomic writer.
    pub allow_dirty: bool,
    /// Stop after commit before removing `.vlie/transactions/<run>/` (test hook).
    pub inject_stop: bool,
}

/// One fix offered at a line or file, reported when the requested fix is absent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferedFix {
    /// Stable fix identifier.
    pub id: String,
    /// Human-readable fix title.
    pub title: String,
    /// 1-indexed `(line, column)` for a diagnostic fix, or `None` for a file-level fix.
    pub position: Option<(u32, u32)>,
}

/// Result of a successful [`run_fix`] invocation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixOutcome {
    /// Preview mode (without `--apply`): unified diff text, no disk writes.
    Preview {
        /// Unified diff rendered for stdout.
        diff: String,
    },
    /// Apply mode (`--apply`): written atomically through `vlie-workspace`.
    Applied {
        /// Summary of files replaced, created, moved, or deleted.
        outcome: WriteOutcome,
    },
}

/// Errors returned by [`run_fix`].
#[derive(Debug)]
pub enum FixError {
    /// Target path matched no indexed source file (exit 3).
    FileNotFound {
        /// The target path requested by the caller.
        path: PathBuf,
    },
    /// No diagnostic at the target (or file) offered the requested fix ID (exit 3).
    FixNotOffered {
        /// Display path of the target file.
        path: PathBuf,
        /// 1-indexed `(line, column)` when targeting a position, or `None` for a file target.
        position: Option<(u32, u32)>,
        /// The fix identifier requested by the caller.
        requested: String,
        /// Fixes offered on that line (for a position target) or for that file.
        offered: Vec<OfferedFix>,
    },
    /// Analysis of the target file was interrupted by a panic (exit 2).
    PartialAnalysis {
        /// Display path of the target file.
        path: PathBuf,
    },
    /// Configuration error when loading `.vlie.toml` (exit 2).
    Config(vlie_project::ConfigError),
    /// Failed to compute the fix transaction (exit 2).
    Compute(vlie_service::transaction::TransactionError),
    /// Failed to convert the transaction for preview or writing (exit 2).
    Convert(ConvertError),
    /// Atomic writer refused or failed to write (exit 2).
    Write(WriteError),
}

impl From<vlie_project::ConfigError> for FixError {
    fn from(err: vlie_project::ConfigError) -> Self {
        Self::Config(err)
    }
}

impl From<vlie_service::transaction::TransactionError> for FixError {
    fn from(err: vlie_service::transaction::TransactionError) -> Self {
        Self::Compute(err)
    }
}

impl From<ConvertError> for FixError {
    fn from(err: ConvertError) -> Self {
        Self::Convert(err)
    }
}

impl From<WriteError> for FixError {
    fn from(err: WriteError) -> Self {
        Self::Write(err)
    }
}

impl std::error::Error for FixError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            FixError::Config(err) => Some(err),
            FixError::Compute(err) => Some(err),
            FixError::Convert(err) => Some(err),
            FixError::Write(err) => Some(err),
            FixError::FileNotFound { .. }
            | FixError::FixNotOffered { .. }
            | FixError::PartialAnalysis { .. } => None,
        }
    }
}

impl FixError {
    /// The CLI exit code for this error (`3` for missing target/fix, `2` for failures).
    pub fn exit_code(&self) -> i32 {
        match self {
            FixError::FileNotFound { .. } | FixError::FixNotOffered { .. } => 3,
            FixError::PartialAnalysis { .. }
            | FixError::Config(_)
            | FixError::Compute(_)
            | FixError::Convert(_)
            | FixError::Write(_) => 2,
        }
    }
}

impl fmt::Display for FixError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FixError::FileNotFound { path } => {
                write!(f, "no source file matches '{}'", path.display())
            }
            FixError::FixNotOffered {
                path,
                position,
                requested,
                offered,
            } => match position {
                Some((line, column)) => {
                    write!(
                        f,
                        "no fix '{requested}' offered at {}:{line}:{column}",
                        path.display()
                    )?;
                    if offered.is_empty() {
                        write!(f, " (no fixes offered on line {line})")
                    } else {
                        writeln!(f, "\noffered fixes on line {line}:")?;
                        for fix in offered {
                            if let Some((fl, fc)) = fix.position {
                                writeln!(
                                    f,
                                    "  {}:{fl}:{fc} --fix {} ({})",
                                    path.display(),
                                    fix.id,
                                    fix.title
                                )?;
                            } else {
                                writeln!(f, "  --fix {} ({})", fix.id, fix.title)?;
                            }
                        }
                        Ok(())
                    }
                }
                None => {
                    write!(f, "no fix '{requested}' offered for {}", path.display())?;
                    if offered.is_empty() {
                        write!(f, " (no file-level fixes offered)")
                    } else {
                        writeln!(f, "\noffered fixes:")?;
                        for fix in offered {
                            writeln!(f, "  --fix {} ({})", fix.id, fix.title)?;
                        }
                        Ok(())
                    }
                }
            },
            FixError::PartialAnalysis { path } => {
                write!(
                    f,
                    "cannot compute fix for {}: analysis was partial",
                    path.display()
                )
            }
            FixError::Config(err) => write!(f, "{err}"),
            FixError::Compute(err) => write!(f, "failed to compute fix: {err}"),
            FixError::Convert(err) => write!(f, "failed to prepare fix edit: {err}"),
            FixError::Write(err) => write!(f, "{err}"),
        }
    }
}

/// Preview or apply one fix identified by `request.fix_id` at `request.target`.
///
/// # Errors
///
/// Returns [`FixError::FileNotFound`] or [`FixError::FixNotOffered`] (exit 3)
/// when the target file or fix identifier does not match, or another
/// [`FixError`] variant (exit 2) on configuration, compute, or write errors.
pub fn run_fix(
    request: &FixRequest<'_>,
    on_warning: &mut dyn FnMut(&str),
) -> Result<FixOutcome, FixError> {
    let (loaded, _) = load(
        request.project_dir,
        request.config_path,
        None,
        None,
        on_warning,
    )?;
    let raw_path = request.target.path();
    let vfs_file = lookup_target_file(&loaded.vfs, request.cwd, &loaded.project_root, raw_path)
        .ok_or_else(|| FixError::FileNotFound {
            path: raw_path.to_path_buf(),
        })?;
    let file_ids = loaded.vfs.ids_of(vfs_file);
    if file_ids.is_empty() {
        return Err(FixError::FileNotFound {
            path: raw_path.to_path_buf(),
        });
    }

    let formats = FormatConfigs::new(request.config_path)?;
    let mut views: Vec<AnalyzedView> = Vec::with_capacity(file_ids.len());
    let mut rel_display = raw_path.to_path_buf();

    // Analyze every compilation view of the file first so a partial report in
    // any view rejects fixes, matching `merge_views` in `vlie check`.
    for file_id in file_ids {
        let Some(sf) = loaded.db.lookup_file(file_id) else {
            continue;
        };
        let abs_path = loaded.vfs.file_path(file_id);
        rel_display = relativize(abs_path, &loaded.project_root);
        let report = vlie_analysis::compute_file_diagnostics(
            &loaded.db,
            sf,
            vlie_salsa::AvailabilityLevel::FullSemantic,
        );
        if report.partial {
            return Err(FixError::PartialAnalysis { path: rel_display });
        }

        let config = crate::installed_diagnostics_config(&loaded.db).for_file(&loaded.db, file_id);
        let shown: Vec<(Diagnostic, Severity)> = report
            .diagnostics
            .iter()
            .filter_map(|d| {
                let base = vlie_salsa::diagnostic_level(&loaded.db, file_id, d.kind);
                let severity = reported_severity(
                    &loaded.db,
                    Some(&config),
                    d.kind,
                    base,
                    vlie_salsa::source_origin(&loaded.db, file_id),
                )?;
                Some((d.clone(), severity))
            })
            .collect();

        views.push(AnalyzedView { file_id, sf, shown });
    }

    let mut offered_on_target: Vec<OfferedFix> = Vec::new();
    let selected = select_view_action(
        &loaded.db,
        &loaded.vfs,
        &formats,
        &views,
        request.target,
        request.fix_id,
        &mut offered_on_target,
    );

    if let Some((sf, action, options)) = selected {
        let tx = compute_fix(&loaded.db, sf, &action.data, &options)?;
        if !request.apply {
            let diff = render_unified_diff(&loaded.db, &tx, Some(&loaded.project_root))?;
            return Ok(FixOutcome::Preview { diff });
        }
        let batch = to_write_batch(&loaded.db, &tx)?;
        let write_opts = WriteOptions {
            allow_dirty: request.allow_dirty,
            trust_config_dir: None,
        };
        let outcome = if request.inject_stop {
            vlie_workspace::write::write_batch_stopping_after_commit(
                &loaded.project_root,
                &batch,
                &write_opts,
            )?
        } else {
            crate::transaction::write_batch(&loaded.project_root, &batch, &write_opts)?
        };
        return Ok(FixOutcome::Applied { outcome });
    }

    let position = match request.target {
        FixTarget::File(_) => None,
        FixTarget::Position { line, column, .. } => Some((*line, *column)),
    };
    Err(FixError::FixNotOffered {
        path: rel_display,
        position,
        requested: request.fix_id.to_owned(),
        offered: offered_on_target,
    })
}

struct AnalyzedView {
    file_id: FileId,
    sf: SourceFile,
    shown: Vec<(Diagnostic, Severity)>,
}

/// Select the matching action across all analyzed compilation views of a file,
/// applying the same severity precedence as `merge_views` (most severe view
/// wins; ties keep the first view in `vfs.ids_of` order).
fn select_view_action(
    db: &VlieDatabase,
    vfs: &Vfs,
    formats: &FormatConfigs,
    views: &[AnalyzedView],
    target: &FixTarget,
    fix_id: &str,
    offered: &mut Vec<OfferedFix>,
) -> Option<(SourceFile, CodeAction, vlie_formatter::FormatOptions)> {
    let mut best: Option<(
        Severity,
        SourceFile,
        CodeAction,
        vlie_formatter::FormatOptions,
    )> = None;

    for view in views {
        let abs_path = vfs.file_path(view.file_id);
        let language = view.sf.language(db);
        let options = fmt_cli::options_or_default(formats, abs_path, language);
        let layout = || options.imports;
        let shown_diags: Vec<Diagnostic> = view.shown.iter().map(|(d, _)| d.clone()).collect();

        match target {
            FixTarget::File(_) => {
                if best.is_none()
                    && let Some(action) =
                        find_file_action(db, view.sf, &shown_diags, &layout, fix_id, offered)
                {
                    return Some((view.sf, action, options));
                }
            }
            FixTarget::Position { line, column, .. } => {
                if let Some((severity, action)) = find_position_action(
                    db,
                    view.sf,
                    &view.shown,
                    &shown_diags,
                    *line,
                    *column,
                    &layout,
                    fix_id,
                    offered,
                ) {
                    let replaces = best
                        .as_ref()
                        .is_none_or(|(best_sev, ..)| severity < *best_sev);
                    if replaces {
                        best = Some((severity, view.sf, action, options));
                    }
                }
            }
        }
    }

    best.map(|(_, sf, action, options)| (sf, action, options))
}

/// Restore an interrupted run under `<project_dir>/.vlie/transactions/<run_id>/`.
///
/// # Errors
///
/// Returns [`WriteError`] if the run is missing or restoring fails.
pub fn run_restore(project_dir: &Path, run_id: &str) -> Result<RestoreOutcome, WriteError> {
    let root = project_dir
        .canonicalize()
        .unwrap_or_else(|_| project_dir.to_path_buf());
    vlie_workspace::write::restore(&root, run_id)
}

/// Discard the backup copies for `<run_id>` under `<project_dir>/.vlie/transactions/`.
///
/// # Errors
///
/// Returns [`WriteError`] if the run is missing or removal fails.
pub fn run_discard(project_dir: &Path, run_id: &str) -> Result<(), WriteError> {
    let root = project_dir
        .canonicalize()
        .unwrap_or_else(|_| project_dir.to_path_buf());
    vlie_workspace::write::discard(&root, run_id)
}

fn lookup_target_file(
    vfs: &Vfs,
    cwd: &Path,
    project_root: &Path,
    raw_path: &Path,
) -> Option<vlie_common::FileId> {
    let candidates = if raw_path.is_absolute() {
        vec![raw_path.to_path_buf()]
    } else {
        vec![cwd.join(raw_path), project_root.join(raw_path)]
    };
    for candidate in candidates {
        let canonical = Vfs::canonical_path(&candidate);
        if let Some(file) = vfs.lookup(&canonical) {
            return Some(file);
        }
        if let Some(file) = vfs.lookup(&candidate) {
            return Some(file);
        }
    }
    None
}

fn find_file_action(
    db: &vlie_salsa::VlieDatabase,
    sf: vlie_salsa::SourceFile,
    shown: &[Diagnostic],
    layout: &dyn Fn() -> vlie_formatter::imports::ImportLayout,
    fix_id: &str,
    offered: &mut Vec<OfferedFix>,
) -> Option<CodeAction> {
    let actions = code_actions(
        db,
        sf,
        None,
        &[],
        shown,
        &|kind| matches!(kind, ActionKind::OrganizeImports | ActionKind::FixAll),
        layout,
    );
    for action in &actions {
        if action.id.as_str() == fix_id {
            return Some(action.clone());
        }
    }
    for action in actions {
        push_unique_offered(
            offered,
            OfferedFix {
                id: action.id.to_string(),
                title: action.title,
                position: None,
            },
        );
    }
    None
}

#[expect(
    clippy::too_many_arguments,
    reason = "resolves diagnostic quick fixes at a 1-indexed position in one pass"
)]
fn find_position_action(
    db: &VlieDatabase,
    sf: SourceFile,
    shown: &[(Diagnostic, Severity)],
    shown_diags: &[Diagnostic],
    line: u32,
    column: u32,
    layout: &dyn Fn() -> vlie_formatter::imports::ImportLayout,
    fix_id: &str,
    offered: &mut Vec<OfferedFix>,
) -> Option<(Severity, CodeAction)> {
    let source = sf.content(db);
    let index = LineIndex::new(source);

    let mut at_pos: Vec<(Diagnostic, Severity)> = Vec::new();
    let mut on_line: Vec<((u32, u32), Diagnostic)> = Vec::new();
    for (d, sev) in shown {
        let (dl, dc) = line_col_utf16(&index, source, d.range.start().into());
        let pos = (dl + 1, dc + 1);
        if pos == (line, column) {
            at_pos.push((d.clone(), *sev));
        }
        if pos.0 == line {
            on_line.push((pos, d.clone()));
        }
    }

    // Positional targets match only diagnostic quick fixes at the requested
    // position (never diagnostic-free range refactorings).
    let wanted = |kind: ActionKind| kind == ActionKind::QuickFix;
    if !at_pos.is_empty() {
        let at_pos_diags: Vec<Diagnostic> = at_pos.iter().map(|(d, _)| d.clone()).collect();
        let actions = code_actions(db, sf, None, &at_pos_diags, shown_diags, &wanted, layout);
        let mut best: Option<(Severity, CodeAction)> = None;
        for action in actions {
            if action.id.as_str() == fix_id
                && let Some(idx) = action.diagnostic
                && let Some((_, sev)) = at_pos.get(idx)
            {
                let replaces = best.as_ref().is_none_or(|(best_sev, _)| *sev < *best_sev);
                if replaces {
                    best = Some((*sev, action));
                }
            }
        }
        if best.is_some() {
            return best;
        }
    }

    // Collect every diagnostic fix offered on the requested line so the exit-3
    // message tells the caller what fixes are available there.
    if !on_line.is_empty() {
        let line_diags: Vec<Diagnostic> = on_line.iter().map(|(_, d)| d.clone()).collect();
        let line_actions = code_actions(db, sf, None, &line_diags, shown_diags, &wanted, layout);
        for action in line_actions {
            let pos = action
                .diagnostic
                .and_then(|idx| on_line.get(idx).map(|(pos, _)| *pos));
            push_unique_offered(
                offered,
                OfferedFix {
                    id: action.id.to_string(),
                    title: action.title,
                    position: pos,
                },
            );
        }
    }
    None
}

fn push_unique_offered(offered: &mut Vec<OfferedFix>, candidate: OfferedFix) {
    if !offered
        .iter()
        .any(|existing| existing.id == candidate.id && existing.position == candidate.position)
    {
        offered.push(candidate);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_file_and_position_targets() {
        assert_eq!(
            parse_target("src/Main.java").unwrap(),
            FixTarget::File(PathBuf::from("src/Main.java"))
        );
        assert_eq!(
            parse_target("src/Main.java:42:15").unwrap(),
            FixTarget::Position {
                path: PathBuf::from("src/Main.java"),
                line: 42,
                column: 15,
            }
        );
        assert_eq!(
            parse_target("C:\\work\\Main.java").unwrap(),
            FixTarget::File(PathBuf::from("C:\\work\\Main.java"))
        );
        assert_eq!(
            parse_target("C:\\work\\Main.java:10:5").unwrap(),
            FixTarget::Position {
                path: PathBuf::from("C:\\work\\Main.java"),
                line: 10,
                column: 5,
            }
        );
        assert_eq!(
            parse_target("dir with space/Foo.kt:3:1").unwrap(),
            FixTarget::Position {
                path: PathBuf::from("dir with space/Foo.kt"),
                line: 3,
                column: 1,
            }
        );
    }

    #[test]
    fn rejects_empty_or_zero_indexed_targets() {
        assert!(parse_target("").is_err());
        assert!(parse_target("Foo.java:0:1").is_err());
        assert!(parse_target("Foo.java:1:0").is_err());
    }

    #[test]
    fn multi_view_selection_picks_most_severe_view_matching_merge_views() {
        use std::sync::Arc;
        use vlie_common::{ContentHash, DiagnosticKind, Language};
        use vlie_salsa::Db as _;
        use vlie_vfs::FileLanguage;

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let helper_text = "package dep;\npublic class Helper {}\n";
        let use_text = "package app;\npublic class Use {\n    Helper h;\n}\n";
        let helper_id = vfs.intern_file(Path::new("/ws/dep/Helper.java"), FileLanguage::Java);
        let view_low = vfs.intern_file(Path::new("/ws/app/Use.java"), FileLanguage::Java);
        let view_high = vfs.add_view(view_low);
        let helper_sf = SourceFile::new(
            &db,
            helper_id,
            vlie_salsa::SourceText::from(helper_text),
            ContentHash::of(helper_text),
            Language::Java,
            Default::default(),
        );
        let sf_low = SourceFile::new(
            &db,
            view_low,
            vlie_salsa::SourceText::from(use_text),
            ContentHash::of(use_text),
            Language::Java,
            Default::default(),
        );
        let sf_high = SourceFile::new(
            &db,
            view_high,
            vlie_salsa::SourceText::from(use_text),
            ContentHash::of(use_text),
            Language::Java,
            Default::default(),
        );
        db.insert_file(helper_id, helper_sf);
        db.insert_file(view_low, sf_low);
        db.insert_file(view_high, sf_high);
        let ws = vlie_salsa::Workspace::new(&db, Arc::from([helper_id, view_low, view_high]));
        db.set_workspace(ws);
        let cp = vlie_salsa::ClasspathInput::new(&db, Vec::new().into());
        db.set_classpath(cp);
        let versions =
            vlie_salsa::LanguageVersions::new(&db, Default::default(), Default::default());
        db.set_language_versions(versions);
        db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);

        let start = use_text.find("Helper").unwrap() as u32;
        let symbol = &use_text[start as usize..start as usize + "Helper".len()];
        let range = rowan::TextRange::at(start.into(), rowan::TextSize::of(symbol));
        let diag = Diagnostic::with_args(DiagnosticKind::UnresolvedTypeRef, range, [symbol.into()]);
        let views = vec![
            AnalyzedView {
                file_id: view_low,
                sf: sf_low,
                shown: vec![(diag.clone(), Severity::Warning)],
            },
            AnalyzedView {
                file_id: view_high,
                sf: sf_high,
                shown: vec![(diag, Severity::Error)],
            },
        ];
        let target = FixTarget::Position {
            path: PathBuf::from("app/Use.java"),
            line: 3,
            column: 5,
        };
        let mut offered = Vec::new();
        let (selected_sf, action, _) = select_view_action(
            &db,
            &vfs,
            &FormatConfigs::default(),
            &views,
            &target,
            "add-import:dep.Helper",
            &mut offered,
        )
        .expect("expected matching fix");
        assert_eq!(selected_sf.file_id(&db), view_high);
        assert_eq!(action.id.as_str(), "add-import:dep.Helper");
    }
}
