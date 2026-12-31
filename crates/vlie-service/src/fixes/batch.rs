// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Coalesce sole quick fixes into a validated source action and run the shared
//! fixpoint batch loop (`SPC-0370`, `REQ-8881`, `REQ-8882`, `REQ-9802`).

use std::sync::Arc;

use rowan::TextRange;
use salsa::Setter as _;
use smol_str::SmolStr;
use vlie_common::{ContentHash, Diagnostic, FileId, Severity};
use vlie_salsa::{Db, SourceFile, VlieDatabase};

use super::correspond::{Change, Finding, introduced, moved, resolved_count};
use super::{
    ActionKind, FixData, FixProvider, PROVIDERS, SourceContext, actions_of, compute_with, indices,
    quick_fix_allowed,
};
use crate::formatting::{FormatOptions, ImportLayout};
use crate::imports::ImportBlock;
use crate::transaction::{RefactoringTransaction, TextEdit, TransactionError, apply};

/// Default maximum number of fixpoint passes in [`FixpointOptions`].
pub const DEFAULT_MAX_ROUNDS: usize = 8;

/// Configuration for [`run_fixpoint`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixpointOptions {
    /// Maximum number of fixpoint passes (defaults to `DEFAULT_MAX_ROUNDS`).
    pub max_rounds: usize,
    /// Optional byte range restricting which diagnostics' fixes are eligible
    /// (`None` fixes the whole file).
    pub scope: Option<TextRange>,
}

impl Default for FixpointOptions {
    fn default() -> Self {
        Self {
            max_rounds: DEFAULT_MAX_ROUNDS,
            scope: None,
        }
    }
}

/// One logical file to fix in [`run_fixpoint`].
///
/// A logical file may have multiple compilation views (`views`); the first
/// view supplies path and language identity, and every view receives the same
/// in-memory text overlay on each pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixpointTarget {
    /// All compilation-view [`FileId`]s belonging to this logical file (non-empty).
    pub views: Vec<FileId>,
    /// Formatting and import-layout options for this file.
    pub format: FormatOptions,
}

/// Analyzed diagnostics for one compilation view, supplied by the caller's
/// analysis callback.
#[derive(Clone, Debug, Default)]
pub struct AnalyzedDiagnostics {
    /// Enabled, non-suppressed diagnostics paired with their effective severity.
    pub diagnostics: Vec<(Diagnostic, Severity)>,
    /// Whether analysis of this view was incomplete, including a panic or cap.
    pub partial: bool,
}

/// One file whose text changed during [`run_fixpoint`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixedFile {
    /// The primary [`FileId`] (first entry of [`FixpointTarget::views`]).
    pub file: FileId,
    /// All compilation-view [`FileId`]s updated for this file.
    pub views: Vec<FileId>,
    /// Original content before any pass ran.
    pub original_text: Arc<str>,
    /// Hash of `original_text` (for atomic write pre-flight checks).
    pub original_hash: ContentHash,
    /// Final text after all accepted passes.
    pub final_text: Arc<str>,
    /// Number of diagnostics resolved in this file.
    pub fixes_applied: usize,
}

/// Summary of a [`run_fixpoint`] execution.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FixpointResult {
    /// Files whose text changed, in target order.
    pub changed_files: Vec<FixedFile>,
    /// Total number of diagnostics resolved across all changed files.
    pub fixed_count: usize,
    /// Number of fixpoint passes that applied at least one edit.
    pub rounds: usize,
}

/// The only fix each of `shown` offers, for the diagnostics that offer
/// exactly one, which needs no choice from the user (REQ-9932).
pub(super) fn sole_fixes(
    registry: &[&dyn FixProvider],
    db: &dyn Db,
    file: SourceFile,
    shown: &[Diagnostic],
) -> Vec<FixData> {
    let quick_fix = |kind| kind == ActionKind::QuickFix;
    // Quick fixes order no imports, so no layout is read.
    let source = SourceContext {
        shown: &[],
        layout: &ImportLayout::default,
    };
    actions_of(registry, db, file, None, shown, &source, &quick_fix)
        .into_iter()
        .filter(|action| action.preferred)
        .map(|action| action.data)
        .collect()
}

/// Compute the normalized import-block [`TextEdit`] for `add` and `remove`, if
/// any change is needed.
fn build_import_edit(
    db: &dyn Db,
    file: SourceFile,
    add: &[SmolStr],
    remove: &[(u32, u32)],
    options: &FormatOptions,
) -> Option<TextEdit> {
    if add.is_empty() && remove.is_empty() {
        return None;
    }
    let block = ImportBlock::of(db, file);
    let (range, text) = block.edit(
        file.content(db),
        &indices(&block, remove),
        add,
        options.imports,
    )?;
    let (range, text) = crate::formatting::normalize_generated_edit(
        file.content(db),
        range,
        text,
        file.language(db),
        options,
    );
    Some(TextEdit {
        range,
        new_text: SmolStr::new(text),
    })
}

/// Split an import-bearing `ReplaceText` into a site-only fix and its optional
/// import, leaving other site fixes unchanged.
fn split_site_import(fix: &FixData) -> (FixData, Option<SmolStr>) {
    match fix {
        FixData::ReplaceText {
            start,
            end,
            text,
            import: Some(fqn),
        } => (
            FixData::ReplaceText {
                start: *start,
                end: *end,
                text: text.clone(),
                import: None,
            },
            Some(fqn.clone()),
        ),
        other => (other.clone(), None),
    }
}

fn any_overlaps(edits: &[TextEdit], against: &[TextEdit]) -> bool {
    edits
        .iter()
        .any(|edit| against.iter().any(|existing| existing.overlaps(edit)))
}

/// Validate each member against the registry and combine its edits.
pub(super) fn compute(
    registry: &[&dyn FixProvider],
    db: &dyn Db,
    file: SourceFile,
    fixes: &[FixData],
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let id = file.file_id(db);
    let mut remove = Vec::new();
    let mut add = Vec::new();
    let mut sites = Vec::new();
    for fix in fixes {
        if !quick_fix_allowed(registry, db, file, fix) {
            return Err(TransactionError::StaleContent(id));
        }
        match fix {
            FixData::AddImport { fqn } => add.push(fqn.clone()),
            FixData::RemoveImport { start, end } => remove.push((*start, *end)),
            FixData::QualifyName { .. } | FixData::ReplaceText { .. } => {
                sites.push(split_site_import(fix));
            }
            // Only quick fixes can be part of a diagnostic batch.
            FixData::OrganizeImports { .. }
            | FixData::FixAll { .. }
            | FixData::ExtractLocal { .. }
            | FixData::RemoveParameter { .. }
            | FixData::MoveParameter { .. }
            | FixData::ChangeSignature { .. }
            | FixData::AddOverride { .. }
            | FixData::ExpandOnDemandImport { .. }
            | FixData::ExpandStaticImport { .. }
            | FixData::Refactoring { .. } => return Err(TransactionError::StaleContent(id)),
        }
    }

    let mut import_edit = build_import_edit(db, file, &add, &remove, options);
    let mut accepted_sites: Vec<TextEdit> = Vec::new();

    for (site_fix, opt_import) in &sites {
        let candidate = compute_with(registry, db, file, site_fix, options)?;
        let [change] = candidate.file_edits.as_slice() else {
            return Err(TransactionError::StaleContent(id));
        };
        if change.file != id
            || !candidate.creates.is_empty()
            || !candidate.deletes.is_empty()
            || !candidate.moves.is_empty()
        {
            return Err(TransactionError::StaleContent(id));
        }
        if any_overlaps(&change.edits, &accepted_sites) {
            continue;
        }
        if let Some(fqn) = opt_import {
            let mut next_add = add.clone();
            next_add.push(fqn.clone());
            let next_import = build_import_edit(db, file, &next_add, &remove, options);
            if let Some(ref imp) = next_import
                && (any_overlaps(std::slice::from_ref(imp), &accepted_sites)
                    || any_overlaps(std::slice::from_ref(imp), &change.edits))
            {
                continue;
            }
            add = next_add;
            import_edit = next_import;
            accepted_sites.extend(change.edits.iter().cloned());
        } else {
            if let Some(ref imp) = import_edit
                && any_overlaps(&change.edits, std::slice::from_ref(imp))
            {
                continue;
            }
            accepted_sites.extend(change.edits.iter().cloned());
        }
    }

    let mut transaction = RefactoringTransaction::new("Fix all");
    if let Some(imp) = import_edit {
        transaction.edit(db, id, imp.range, imp.new_text.to_string())?;
    }
    for edit in accepted_sites {
        transaction.edit(db, id, edit.range, edit.new_text.to_string())?;
    }
    if transaction.is_empty() {
        return Err(TransactionError::StaleContent(id));
    }
    transaction.validate(db)
}

/// Compute one non-overlapping fixpoint pass for a logical file, accepting
/// edits (and any import a replacement requires) atomically in source order
/// while deferring conflicting or uncomputable site edits.
fn compute_pass(
    registry: &[&dyn FixProvider],
    db: &dyn Db,
    primary_sf: SourceFile,
    fixes: &[(SourceFile, FixData)],
    options: &FormatOptions,
) -> Option<RefactoringTransaction> {
    let primary_id = primary_sf.file_id(db);
    let mut remove = Vec::new();
    let mut add = Vec::new();
    let mut sites: Vec<(SourceFile, FixData, Option<SmolStr>)> = Vec::new();

    for (view_sf, fix) in fixes {
        if !quick_fix_allowed(registry, db, *view_sf, fix) {
            continue;
        }
        match fix {
            FixData::AddImport { fqn } => add.push(fqn.clone()),
            FixData::RemoveImport { start, end } => remove.push((*start, *end)),
            FixData::QualifyName { .. } | FixData::ReplaceText { .. } => {
                let (site_only, opt_import) = split_site_import(fix);
                sites.push((*view_sf, site_only, opt_import));
            }
            FixData::OrganizeImports { .. }
            | FixData::FixAll { .. }
            | FixData::AddOverride { .. }
            | FixData::ExpandOnDemandImport { .. }
            | FixData::ExpandStaticImport { .. }
            | FixData::Refactoring { .. }
            | FixData::ExtractLocal { .. }
            | FixData::RemoveParameter { .. }
            | FixData::MoveParameter { .. }
            | FixData::ChangeSignature { .. } => {}
        }
    }

    let mut import_edit = build_import_edit(db, primary_sf, &add, &remove, options);
    let mut accepted_sites: Vec<TextEdit> = Vec::new();

    for (view_sf, site_fix, opt_import) in &sites {
        let view_id = view_sf.file_id(db);
        let Ok(candidate) = compute_with(registry, db, *view_sf, site_fix, options) else {
            continue;
        };
        let [change] = candidate.file_edits.as_slice() else {
            continue;
        };
        if change.file != view_id
            || !candidate.creates.is_empty()
            || !candidate.deletes.is_empty()
            || !candidate.moves.is_empty()
            || change.edits.is_empty()
        {
            continue;
        }
        if any_overlaps(&change.edits, &accepted_sites) {
            continue;
        }
        if let Some(fqn) = opt_import {
            let mut next_add = add.clone();
            next_add.push(fqn.clone());
            let next_import = build_import_edit(db, primary_sf, &next_add, &remove, options);
            if let Some(ref imp) = next_import
                && (any_overlaps(std::slice::from_ref(imp), &accepted_sites)
                    || any_overlaps(std::slice::from_ref(imp), &change.edits))
            {
                continue;
            }
            add = next_add;
            import_edit = next_import;
            accepted_sites.extend(change.edits.iter().cloned());
        } else {
            if let Some(ref imp) = import_edit
                && any_overlaps(&change.edits, std::slice::from_ref(imp))
            {
                continue;
            }
            accepted_sites.extend(change.edits.iter().cloned());
        }
    }

    let mut transaction = RefactoringTransaction::new("Fix all");
    if let Some(imp) = import_edit {
        transaction
            .edit(db, primary_id, imp.range, imp.new_text.to_string())
            .ok()?;
    }
    for edit in accepted_sites {
        transaction
            .edit(db, primary_id, edit.range, edit.new_text.to_string())
            .ok()?;
    }
    if transaction.is_empty() {
        return None;
    }
    transaction.validate(db).ok()
}

/// Apply sole safe quick fixes across `targets` in memory until a pass changes
/// nothing or `options.max_rounds` is reached (`REQ-8881`, `REQ-8882`, `REQ-9802`).
///
/// - Skips files under generated-source roots (`vlie_salsa::is_generated`),
///   files with error-level syntax diagnostics, and files with incomplete analysis.
/// - On each pass, collects each enabled, non-suppressed diagnostic's sole safe
///   quick fix in source order, drops overlapping edits in source order, applies
///   the edits as in-memory overlays in `db`, and re-analyzes.
/// - Drops a file's pass edits (restoring its overlay, halting further passes
///   on that file, and re-validating remaining candidates) if the pass
///   introduces any new error-level diagnostic or parse error in any view
///   (`REQ-9802`).
/// - Leaves the accepted overlays in `db` so the caller can report remaining
///   diagnostics or preview/write the final file contents.
pub fn run_fixpoint(
    db: &mut VlieDatabase,
    targets: &[FixpointTarget],
    options: &FixpointOptions,
    analyze: impl FnMut(&VlieDatabase, FileId) -> AnalyzedDiagnostics,
) -> FixpointResult {
    run_fixpoint_with(PROVIDERS, db, targets, options, analyze)
}

struct TargetSnapshot {
    per_view_shown: Vec<Vec<(Diagnostic, Severity)>>,
    per_view_errors: Vec<Finding>,
    per_view_parse_errors: Vec<Finding>,
    merged_findings: Vec<Finding>,
}

struct TargetState {
    views: Vec<FileId>,
    format: FormatOptions,
    scope: Option<TextRange>,
    original_text: Arc<str>,
    original_hash: ContentHash,
    current_text: Arc<str>,
    fixes_applied: usize,
    active: bool,
    snapshot: TargetSnapshot,
}

struct PassCandidate {
    idx: usize,
    new_text: Arc<str>,
    edits: Vec<TextEdit>,
    rolled_back: bool,
    validated: Option<TargetSnapshot>,
}

fn run_fixpoint_with(
    registry: &[&dyn FixProvider],
    db: &mut VlieDatabase,
    targets: &[FixpointTarget],
    options: &FixpointOptions,
    mut analyze: impl FnMut(&VlieDatabase, FileId) -> AnalyzedDiagnostics,
) -> FixpointResult {
    if !crate::semantic(db) || options.max_rounds == 0 {
        return FixpointResult::default();
    }

    let mut states = init_targets(db, targets, options.scope, &mut analyze);
    let mut rounds = 0usize;

    for _round in 0..options.max_rounds {
        let mut candidates = collect_pass_candidates(registry, db, &states);
        if candidates.is_empty() {
            break;
        }

        // Apply all candidate overlays before re-analyzing so cross-file
        // references observe the full pass consistently.
        for candidate in &candidates {
            set_overlay(db, &states[candidate.idx].views, &candidate.new_text);
        }

        validate_candidates(db, &mut states, &mut candidates, &mut analyze);

        let mut accepted_indices = Vec::new();
        for candidate in candidates {
            if candidate.rolled_back {
                continue;
            }
            let Some(new_snapshot) = candidate.validated else {
                continue;
            };
            let state = &mut states[candidate.idx];
            let logical_change = Change {
                before: &state.current_text,
                after: &candidate.new_text,
                edits: &candidate.edits,
            };
            let resolved = resolved_count(
                std::slice::from_ref(&logical_change),
                &state.snapshot.merged_findings,
                &new_snapshot.merged_findings,
            );
            state.current_text = candidate.new_text;
            state.fixes_applied += resolved;
            state.scope = state.scope.map(|r| moved(&candidate.edits, r));
            state.snapshot = new_snapshot;
            accepted_indices.push(candidate.idx);
        }

        if accepted_indices.is_empty() {
            break;
        }

        // Refresh every other active target against the new consistent revision
        // so cross-file edits update their diagnostics before the next pass.
        refresh_other_active_targets(db, &mut states, &accepted_indices, &mut analyze);
        rounds += 1;
    }

    let mut changed_files = Vec::new();
    let mut fixed_count = 0usize;
    for state in states {
        if state.current_text != state.original_text {
            fixed_count += state.fixes_applied;
            changed_files.push(FixedFile {
                file: state.views[0],
                views: state.views,
                original_text: state.original_text,
                original_hash: state.original_hash,
                final_text: state.current_text,
                fixes_applied: state.fixes_applied,
            });
        }
    }

    FixpointResult {
        changed_files,
        fixed_count,
        rounds,
    }
}

fn init_targets(
    db: &VlieDatabase,
    targets: &[FixpointTarget],
    scope: Option<TextRange>,
    analyze: &mut impl FnMut(&VlieDatabase, FileId) -> AnalyzedDiagnostics,
) -> Vec<TargetState> {
    let mut states = Vec::with_capacity(targets.len());
    for target in targets {
        let Some(&primary_id) = target.views.first() else {
            continue;
        };
        let Some(sf0) = db.lookup_file(primary_id) else {
            continue;
        };
        let original_text = sf0.content(db).clone();
        let original_hash = ContentHash::of(&original_text);

        // Skip generated-source files and files with error-level syntax diagnostics.
        if vlie_salsa::is_generated(db, sf0) || has_syntax_errors_in_views(db, &target.views) {
            continue;
        }

        let Some(snapshot) = analyze_target(db, &target.views, analyze) else {
            continue;
        };
        states.push(TargetState {
            views: target.views.clone(),
            format: target.format,
            scope,
            original_text: original_text.clone(),
            original_hash,
            current_text: original_text,
            fixes_applied: 0,
            active: true,
            snapshot,
        });
    }
    states
}

fn collect_pass_candidates(
    registry: &[&dyn FixProvider],
    db: &VlieDatabase,
    states: &[TargetState],
) -> Vec<PassCandidate> {
    let mut candidates = Vec::new();
    for (idx, state) in states.iter().enumerate() {
        if !state.active {
            continue;
        }
        let Some(sf0) = db.lookup_file(state.views[0]) else {
            continue;
        };
        let mut fixes: Vec<(SourceFile, FixData)> = Vec::new();
        for (view_idx, &view_id) in state.views.iter().enumerate() {
            let Some(view_sf) = db.lookup_file(view_id) else {
                continue;
            };
            let Some(shown) = state.snapshot.per_view_shown.get(view_idx) else {
                continue;
            };
            let eligible = eligible_diagnostics(shown, state.scope);
            if eligible.is_empty() {
                continue;
            }
            for fix in sole_fixes(registry, db, view_sf, &eligible) {
                if !fixes.iter().any(|(_, existing)| existing == &fix) {
                    fixes.push((view_sf, fix));
                }
            }
        }
        if fixes.is_empty() {
            continue;
        }
        let Some(tx) = compute_pass(registry, db, sf0, &fixes, &state.format) else {
            continue;
        };
        let Some(file_edit) = tx.file_edits.into_iter().next() else {
            continue;
        };
        if file_edit.edits.is_empty() {
            continue;
        }
        let new_text: Arc<str> = Arc::from(apply(&state.current_text, &file_edit.edits));
        if new_text == state.current_text {
            continue;
        }
        candidates.push(PassCandidate {
            idx,
            new_text,
            edits: file_edit.edits,
            rolled_back: false,
            validated: None,
        });
    }
    candidates
}

/// Validate all non-rolled-back candidates against the current consistent DB
/// revision. Whenever a candidate rolls back, re-validate every remaining
/// candidate so no accepted file silently inherits an error from a rollback.
fn validate_candidates(
    db: &mut VlieDatabase,
    states: &mut [TargetState],
    candidates: &mut [PassCandidate],
    analyze: &mut impl FnMut(&VlieDatabase, FileId) -> AnalyzedDiagnostics,
) {
    loop {
        let mut newly_rolled_back = false;
        for candidate in candidates.iter_mut() {
            if candidate.rolled_back {
                continue;
            }
            let state = &mut states[candidate.idx];
            let view_changes: Vec<Change<'_>> = (0..state.views.len())
                .map(|_| Change {
                    before: &state.current_text,
                    after: &candidate.new_text,
                    edits: &candidate.edits,
                })
                .collect();
            let new_parse_errors = parse_error_findings(db, &state.views);
            let introduced_parse = !introduced(
                &view_changes,
                &state.snapshot.per_view_parse_errors,
                &new_parse_errors,
            )
            .is_empty();

            let analyzed = if introduced_parse {
                None
            } else {
                analyze_target(db, &state.views, analyze)
            };

            let should_drop = match &analyzed {
                None => true,
                Some(snapshot) => !introduced(
                    &view_changes,
                    &state.snapshot.per_view_errors,
                    &snapshot.per_view_errors,
                )
                .is_empty(),
            };

            if should_drop {
                set_overlay(db, &state.views, &state.current_text);
                state.active = false;
                candidate.rolled_back = true;
                candidate.validated = None;
                newly_rolled_back = true;
            } else {
                candidate.validated = analyzed;
            }
        }
        if !newly_rolled_back {
            break;
        }
    }
}

fn refresh_other_active_targets(
    db: &VlieDatabase,
    states: &mut [TargetState],
    accepted_indices: &[usize],
    analyze: &mut impl FnMut(&VlieDatabase, FileId) -> AnalyzedDiagnostics,
) {
    for (idx, state) in states.iter_mut().enumerate() {
        if !state.active || accepted_indices.contains(&idx) {
            continue;
        }
        if has_syntax_errors_in_views(db, &state.views) {
            state.active = false;
            continue;
        }
        if let Some(snapshot) = analyze_target(db, &state.views, analyze) {
            state.snapshot = snapshot;
        } else {
            state.active = false;
        }
    }
}

/// Update every compilation view of a logical file in `db` to `text`.
pub fn set_overlay(db: &mut VlieDatabase, views: &[FileId], text: &Arc<str>) {
    let hash = ContentHash::of(text);
    for &view_id in views {
        if let Some(sf) = db.lookup_file(view_id) {
            sf.set_text(db)
                .to(vlie_salsa::SourceText::Loaded(Arc::clone(text)));
            sf.set_content_hash(db).to(hash);
        }
    }
}

/// Whether the syntax diagnostic `d` is an error in `file`, at the level its
/// language version gives it.
fn is_syntax_error(db: &dyn Db, file: FileId, d: &Diagnostic) -> bool {
    vlie_salsa::diagnostic_level(db, file, d.kind) == Severity::Error
}

fn has_syntax_errors_in_views(db: &dyn Db, views: &[FileId]) -> bool {
    views.iter().any(|&view_id| {
        db.lookup_file(view_id).is_some_and(|sf| {
            vlie_parser::queries::syntax_diagnostics(db, sf)
                .iter()
                .any(|d| is_syntax_error(db, view_id, d))
        })
    })
}

fn parse_error_findings(db: &dyn Db, views: &[FileId]) -> Vec<Finding> {
    let mut out = Vec::new();
    for (view_idx, &view_id) in views.iter().enumerate() {
        let Some(sf) = db.lookup_file(view_id) else {
            continue;
        };
        for d in vlie_parser::queries::syntax_diagnostics(db, sf).iter() {
            if is_syntax_error(db, view_id, d) {
                out.push(Finding {
                    file: view_idx,
                    code: d.code(),
                    args: d.args.to_vec(),
                    range: d.range,
                });
            }
        }
    }
    out
}

fn analyze_target(
    db: &VlieDatabase,
    views: &[FileId],
    analyze: &mut impl FnMut(&VlieDatabase, FileId) -> AnalyzedDiagnostics,
) -> Option<TargetSnapshot> {
    let mut per_view_shown = Vec::with_capacity(views.len());
    let mut per_view_errors = Vec::new();
    let mut merged: Vec<Diagnostic> = Vec::new();

    for (view_idx, &view_id) in views.iter().enumerate() {
        let report = analyze(db, view_id);
        if report.partial {
            return None;
        }
        for (diag, sev) in &report.diagnostics {
            if *sev == Severity::Error {
                per_view_errors.push(Finding {
                    file: view_idx,
                    code: diag.code(),
                    args: diag.args.to_vec(),
                    range: diag.range,
                });
            }
            if !merged.iter().any(|existing| existing == diag) {
                merged.push(diag.clone());
            }
        }
        per_view_shown.push(report.diagnostics);
    }

    let per_view_parse_errors = parse_error_findings(db, views);
    let merged_findings = merged
        .iter()
        .map(|d| Finding {
            file: 0,
            code: d.code(),
            args: d.args.to_vec(),
            range: d.range,
        })
        .collect();

    Some(TargetSnapshot {
        per_view_shown,
        per_view_errors,
        per_view_parse_errors,
        merged_findings,
    })
}

fn eligible_diagnostics(
    shown: &[(Diagnostic, Severity)],
    scope: Option<TextRange>,
) -> Vec<Diagnostic> {
    let mut eligible: Vec<Diagnostic> = shown
        .iter()
        .filter(|(d, _)| match scope {
            Some(range) => ranges_intersect(d.range, range),
            None => true,
        })
        .map(|(d, _)| d.clone())
        .collect();
    eligible.sort_by(|a, b| {
        a.range
            .start()
            .cmp(&b.range.start())
            .then_with(|| a.range.end().cmp(&b.range.end()))
            .then_with(|| a.code().cmp(b.code()))
    });
    eligible
}

fn ranges_intersect(a: TextRange, b: TextRange) -> bool {
    a.start() <= b.end() && b.start() <= a.end()
}

#[cfg(test)]
#[path = "batch_tests.rs"]
mod tests;
