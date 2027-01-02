// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Coalesce sole `quickfix` code actions into a validated source action and run the shared
//! fixpoint batch loop (`SPC-0370`, `REQ-8881`, `REQ-8882`, `REQ-9802`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rowan::TextSize;
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::{Database as _, Setter as _};
use smol_str::SmolStr;
use vlie_core::{ContentHash, FileId};
use vlie_diagnostics::{Diagnostic, Severity};
use vlie_salsa::{AnalysisDraft, Db, SourceFile, VlieDatabase};

use super::diagnostic::{Site, site_edits};
use super::{
    CodeActionData, CodeActionKind, CodeActionProvider, SourceContext, actions_of,
    diagnostic_code_action_allowed, indices,
};
use crate::formatting::{FormatOptions, ImportLayout};
use crate::imports::ImportBlock;
use crate::transaction::{RefactoringTransaction, TextEdit, TransactionError, apply};
use vlie_ide_edit::diagnostic_correspondence::{Change, Finding, introduced, resolved_count};

/// Default maximum number of fixpoint passes in [`FixpointOptions`].
const DEFAULT_MAX_ROUNDS: usize = 8;

/// Configuration for [`run_fixpoint`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixpointOptions {
    /// Maximum number of fixpoint passes, 8 by default.
    pub max_rounds: usize,
}

impl Default for FixpointOptions {
    fn default() -> Self {
        Self {
            max_rounds: DEFAULT_MAX_ROUNDS,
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
    /// Original content before any pass ran.
    pub original_text: Arc<str>,
    /// Hash of `original_text` (for atomic write pre-flight checks).
    pub original_hash: ContentHash,
    /// Final text after all accepted passes.
    pub final_text: Arc<str>,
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
    registry: &[&dyn CodeActionProvider],
    db: &VlieDatabase,
    file: SourceFile,
    shown: &[Diagnostic],
) -> Vec<CodeActionData> {
    let code_action = |kind| kind == CodeActionKind::QuickFix;
    // `quickfix` code actions order no imports, so no layout is read.
    let source = SourceContext {
        shown: &[],
        layout: &ImportLayout::default,
    };
    actions_of(registry, db, file, None, shown, &source, &code_action)
        .into_iter()
        .filter(|action| action.preferred)
        .map(|action| action.data)
        .collect()
}

/// What a batch changes in the import block.
#[derive(Clone)]
struct ImportChanges {
    /// The indices of the imports to remove.
    remove: BTreeSet<usize>,
    /// The types to import.
    add: BTreeSet<SmolStr>,
}

impl ImportChanges {
    /// These changes to `block`, changed so that an import binds the type
    /// `fqn`: an import that stays, one that would have been removed, or a new
    /// one. `None` when an import that stays gives the simple name to another
    /// type.
    fn binding(&self, block: &ImportBlock, fqn: &SmolStr) -> Option<Self> {
        let imports = || block.imports().iter().enumerate();
        let kept = || imports().filter(|(i, _)| !self.remove.contains(i));
        let name = simple_name(fqn);
        if kept().any(|(_, import)| import.takes_name(name, fqn)) {
            return None;
        }
        let mut changes = self.clone();
        if self.add.contains(fqn) || kept().any(|(_, import)| import.binds_type(fqn)) {
            return Some(changes);
        }
        // An import of the type alone says more than one of its package.
        let spared = imports()
            .filter(|(_, import)| import.binds_type(fqn))
            .min_by_key(|(_, import)| import.is_on_demand());
        match spared {
            Some((index, _)) => changes.remove.remove(&index),
            None => changes.add.insert(fqn.clone()),
        };
        Some(changes)
    }
}

/// The last name of the dotted `fqn`.
fn simple_name(fqn: &str) -> &str {
    fqn.rsplit('.').next().unwrap_or(fqn)
}

/// The edits one batch makes to a file: its import changes as one edit, and
/// the edits at the sites, none of which overlap.
struct Batch<'a> {
    db: &'a dyn Db,
    file: SourceFile,
    options: &'a FormatOptions,
    block: ImportBlock,
    changes: ImportChanges,
    import: Option<TextEdit>,
    /// The type that each simple name stands for in what the batch writes
    /// and imports.
    named: FxHashMap<SmolStr, SmolStr>,
    /// The accepted edits by their start.
    sites: BTreeMap<TextSize, TextEdit>,
}

impl<'a> Batch<'a> {
    fn new(
        db: &'a dyn Db,
        file: SourceFile,
        remove: &[(u32, u32)],
        add: BTreeSet<SmolStr>,
        options: &'a FormatOptions,
    ) -> Self {
        let block = ImportBlock::of(db, file);
        let mut named = FxHashMap::default();
        let mut changes = ImportChanges {
            remove: indices(&block, remove).into_iter().collect(),
            add: BTreeSet::new(),
        };
        for fqn in add {
            let simple = SmolStr::new(simple_name(&fqn));
            if named.contains_key(&simple) {
                continue;
            }
            let Some(updated) = changes.binding(&block, &fqn) else {
                continue;
            };
            changes = updated;
            named.insert(simple, fqn);
        }
        let mut batch = Batch {
            db,
            file,
            options,
            named,
            changes,
            block,
            import: None,
            sites: BTreeMap::new(),
        };
        batch.import = batch.import_edit(&batch.changes);
        batch
    }

    /// The import block's edit that makes `changes`, laid out for the file.
    fn import_edit(&self, changes: &ImportChanges) -> Option<TextEdit> {
        if changes.add.is_empty() && changes.remove.is_empty() {
            return None;
        }
        let content = self.file.content(self.db);
        let remove: Vec<usize> = changes.remove.iter().copied().collect();
        let add: Vec<SmolStr> = changes.add.iter().cloned().collect();
        let (range, text) = self
            .block
            .edit(content, &remove, &add, self.options.imports)?;
        let (range, text) = crate::formatting::normalize_generated_edit(
            content,
            range,
            text,
            self.file.language(self.db),
            self.options,
        );
        Some(TextEdit {
            range,
            new_text: SmolStr::new(text),
        })
    }

    /// Whether `edit` overlaps an accepted site. The sites are disjoint and
    /// none is empty, so only the last one that starts before the end of
    /// `edit` can.
    fn overlaps_site(&self, edit: &TextEdit) -> bool {
        self.sites
            .range(..edit.range.end())
            .next_back()
            .is_some_and(|(_, site)| site.range.end() > edit.range.start())
    }

    /// Take `site` with the import it needs, or neither where an edit taken
    /// before overlaps one of them or gives the simple name of the type to
    /// another one.
    fn accept(&mut self, site: Site) {
        if self.overlaps_site(&site.edit) {
            return;
        }
        // A type named before has its import already.
        let mut imported = None;
        if let Some(fqn) = site.import {
            let name = simple_name(&fqn);
            match self.named.get(name) {
                Some(other) if *other != fqn => return,
                Some(_) => {}
                None => {
                    let Some(changes) = self.changes.binding(&self.block, &fqn) else {
                        return;
                    };
                    let edit = self.import_edit(&changes);
                    if edit.as_ref().is_some_and(|edit| self.overlaps_site(edit)) {
                        return;
                    }
                    imported = Some((SmolStr::new(name), fqn, changes, edit));
                }
            }
        }
        let block = match &imported {
            Some((.., edit)) => edit.as_ref(),
            None => self.import.as_ref(),
        };
        if block.is_some_and(|block| block.overlaps(&site.edit)) {
            return;
        }
        if let Some((name, fqn, changes, edit)) = imported {
            self.named.insert(name, fqn);
            self.changes = changes;
            self.import = edit;
        }
        self.sites.insert(site.edit.range.start(), site.edit);
    }

    /// The validated transaction of the edits taken.
    fn transaction(self) -> Result<RefactoringTransaction, TransactionError> {
        let id = self.file.file_id(self.db);
        let mut transaction = RefactoringTransaction::new("Fix all");
        for edit in self.import.into_iter().chain(self.sites.into_values()) {
            transaction.edit(self.db, id, edit.range, edit.new_text.to_string())?;
        }
        if transaction.is_empty() {
            return Err(TransactionError::StaleContent(id));
        }
        transaction.validate(self.db)
    }
}

/// The transaction of the batch `codeActions`, each member of which `registry` has
/// to own and to serve at the file's language level.
pub(super) fn compute(
    registry: &[&dyn CodeActionProvider],
    db: &VlieDatabase,
    file: SourceFile,
    fixes: &[CodeActionData],
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    if !fixes
        .iter()
        .all(|fix| diagnostic_code_action_allowed(registry, db, file, fix))
    {
        return Err(TransactionError::StaleContent(file.file_id(db)));
    }
    combine(db, file, fixes, options)
}

/// The transaction of the `quickfix` code actions `codeActions`: the import changes as one edit,
/// then each edit at a site, with the import it needs, in the order given. A
/// fix that can't be made or that overlaps an earlier one is left out.
fn combine(
    db: &dyn Db,
    file: SourceFile,
    fixes: &[CodeActionData],
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let mut remove = Vec::new();
    let mut add = BTreeSet::new();
    let mut sites = Vec::new();
    for fix in fixes {
        match fix {
            CodeActionData::AddImport { fqn } => {
                add.insert(fqn.clone());
            }
            CodeActionData::RemoveImport { start, end } => remove.push((*start, *end)),
            _ => sites.push(fix),
        }
    }
    let mut batch = Batch::new(db, file, &remove, add, options);
    for site in site_edits(db, file, &sites)?.into_iter().flatten() {
        db.unwind_if_revision_cancelled();
        batch.accept(site);
    }
    batch.transaction()
}

/// Apply sole safe `quickfix` code actions across `targets` in memory until a pass changes
/// nothing or `options.max_rounds` is reached (`REQ-8881`, `REQ-8882`, `REQ-9802`).
///
/// - Skips files under generated-source roots (`vlie_salsa::is_generated`),
///   files with error-level syntax diagnostics, and files with incomplete analysis.
/// - On each pass, collects each enabled, non-suppressed diagnostic's sole safe
///   `quickfix` code action in source order, drops overlapping edits in source order, applies
///   the edits as in-memory overlays in `db`, and re-analyzes each file whose
///   text or neighbors changed since its last analysis.
/// - Drops a file's pass edits (restoring its overlay, halting further passes
///   on that file, and re-validating remaining candidates) if the pass
///   introduces any new error-level diagnostic or parse error in any view
///   (`REQ-9802`).
/// - Reads the original revision through `workspace`. The first trial writes
///   an independent `draft`; later passes reuse it. If no candidate changes
///   text, no draft is constructed.
/// - Leaves the accepted overlays in the draft so the caller can report
///   remaining diagnostics or preview/write the final file contents.
pub fn run_fixpoint(
    workspace: &VlieDatabase,
    draft: &mut Option<AnalysisDraft>,
    targets: &[FixpointTarget],
    options: &FixpointOptions,
    analyze: impl FnMut(&VlieDatabase, FileId) -> AnalyzedDiagnostics,
) -> FixpointResult {
    super::CodeActionRegistry::default().run_fixpoint(workspace, draft, targets, options, analyze)
}

struct TargetSnapshot {
    /// Each view's diagnostics in source order.
    per_view_shown: Vec<Vec<Diagnostic>>,
    per_view_errors: Vec<Finding>,
    per_view_parse_errors: Vec<Finding>,
    merged_findings: Vec<Finding>,
}

struct TargetState {
    views: Vec<FileId>,
    format: FormatOptions,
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
    verdict: Verdict,
}

/// What validation found out about a candidate.
enum Verdict {
    Pending,
    RolledBack,
    /// Sound in the workspace as it was after `rollbacks` rollbacks.
    Sound {
        rollbacks: usize,
        snapshot: TargetSnapshot,
    },
}

pub(super) fn run_fixpoint_with(
    registry: &[&dyn CodeActionProvider],
    workspace: &VlieDatabase,
    draft: &mut Option<AnalysisDraft>,
    targets: &[FixpointTarget],
    options: &FixpointOptions,
    mut analyze: impl FnMut(&VlieDatabase, FileId) -> AnalyzedDiagnostics,
) -> FixpointResult {
    let db = draft.as_deref().unwrap_or(workspace);
    if !crate::semantic(db) || options.max_rounds == 0 {
        return FixpointResult::default();
    }

    let mut states = init_targets(db, targets, &mut analyze);
    let mut rounds = 0usize;

    while rounds < options.max_rounds {
        let mut candidates =
            collect_pass_candidates(registry, draft.as_deref().unwrap_or(workspace), &states);
        if candidates.is_empty() {
            break;
        }

        // Apply all candidate overlays before re-analyzing so cross-file
        // references observe the full pass consistently. Only the first
        // actual trial needs an independent database.
        let db = draft.get_or_insert_with(|| AnalysisDraft::from_workspace(workspace));
        for candidate in &candidates {
            set_overlay(db, &states[candidate.idx].views, &candidate.new_text);
        }

        validate_candidates(db, &mut states, &mut candidates, &mut analyze);

        let mut accepted_indices = FxHashSet::default();
        for candidate in candidates {
            let Verdict::Sound {
                snapshot: new_snapshot,
                ..
            } = candidate.verdict
            else {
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
            state.snapshot = new_snapshot;
            accepted_indices.insert(candidate.idx);
        }

        if accepted_indices.is_empty() {
            break;
        }
        rounds += 1;
        if rounds == options.max_rounds {
            break;
        }

        // Refresh every other active target against the new consistent revision
        // so cross-file edits update their diagnostics before the next pass.
        refresh_other_active_targets(db, &mut states, &accepted_indices, &mut analyze);
    }

    let mut changed_files = Vec::new();
    let mut fixed_count = 0usize;
    for state in states {
        if state.current_text != state.original_text {
            fixed_count += state.fixes_applied;
            changed_files.push(FixedFile {
                file: state.views[0],
                original_text: state.original_text,
                original_hash: state.original_hash,
                final_text: state.current_text,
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
    registry: &[&dyn CodeActionProvider],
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
        let mut fixes: Vec<CodeActionData> = Vec::new();
        let mut seen = FxHashSet::default();
        for (&view_id, shown) in state.views.iter().zip(&state.snapshot.per_view_shown) {
            let Some(view_sf) = db.lookup_file(view_id) else {
                continue;
            };
            fixes.extend(
                sole_fixes(registry, db, view_sf, shown)
                    .into_iter()
                    .filter(|fix| seen.insert(fix.clone())),
            );
        }
        if fixes.is_empty() {
            continue;
        }
        let Ok(tx) = combine(db, sf0, &fixes, &state.format) else {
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
            verdict: Verdict::Pending,
        });
    }
    candidates
}

/// Validate all non-rolled-back candidates against the current consistent DB
/// revision. Whenever a candidate rolls back, re-validate each candidate found
/// sound before, so no accepted file silently inherits an error from a
/// rollback.
fn validate_candidates(
    db: &mut AnalysisDraft,
    states: &mut [TargetState],
    candidates: &mut [PassCandidate],
    analyze: &mut impl FnMut(&VlieDatabase, FileId) -> AnalyzedDiagnostics,
) {
    let mut rollbacks = 0usize;
    loop {
        let known = rollbacks;
        for candidate in candidates.iter_mut() {
            match candidate.verdict {
                Verdict::RolledBack => continue,
                Verdict::Sound { rollbacks: at, .. } if at == rollbacks => continue,
                Verdict::Sound { .. } | Verdict::Pending => {}
            }
            let state = &mut states[candidate.idx];
            let view_changes: Vec<Change<'_>> = (0..state.views.len())
                .map(|_| Change {
                    before: &state.current_text,
                    after: &candidate.new_text,
                    edits: &candidate.edits,
                })
                .collect();
            let new_parse_errors = parse_error_findings(db.database(), &state.views);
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

            let sound = analyzed.filter(|snapshot| {
                introduced(
                    &view_changes,
                    &state.snapshot.per_view_errors,
                    &snapshot.per_view_errors,
                )
                .is_empty()
            });

            candidate.verdict = match sound {
                Some(snapshot) => Verdict::Sound {
                    rollbacks,
                    snapshot,
                },
                None => {
                    set_overlay(db, &state.views, &state.current_text);
                    state.active = false;
                    rollbacks += 1;
                    Verdict::RolledBack
                }
            };
        }
        if rollbacks == known {
            break;
        }
    }
}

fn refresh_other_active_targets(
    db: &VlieDatabase,
    states: &mut [TargetState],
    accepted_indices: &FxHashSet<usize>,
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
pub fn set_overlay(draft: &mut AnalysisDraft, views: &[FileId], text: &Arc<str>) {
    let db = draft.database_mut();
    let hash = ContentHash::of(text);
    for &view_id in views {
        if let Some(sf) = db.lookup_file(view_id) {
            sf.set_text(db)
                .to(vlie_salsa::SourceText::Loaded(Arc::clone(text)));
            sf.set_content_hash(db).to(hash);
            sf.set_reparse_base(db).to(None);
            sf.set_shared(db).to(None);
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
            vlie_parse_queries::queries::syntax_diagnostics(db, sf)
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
        for d in vlie_parse_queries::queries::syntax_diagnostics(db, sf).iter() {
            if is_syntax_error(db, view_id, d) {
                out.push(finding(view_idx, d));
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
    let mut merged: FxHashSet<Finding> = FxHashSet::default();

    for (view_idx, &view_id) in views.iter().enumerate() {
        db.unwind_if_revision_cancelled();
        let report = analyze(db, view_id);
        if report.partial {
            return None;
        }
        for (diag, sev) in &report.diagnostics {
            if *sev == Severity::Error {
                per_view_errors.push(finding(view_idx, diag));
            }
            // The views are one file to whoever counts its diagnostics.
            merged.insert(finding(0, diag));
        }
        let mut shown: Vec<Diagnostic> = report.diagnostics.into_iter().map(|(d, _)| d).collect();
        shown.sort_by(|a, b| {
            let place = |d: &Diagnostic| (d.range.start(), d.range.end(), d.code());
            place(a).cmp(&place(b))
        });
        per_view_shown.push(shown);
    }

    let per_view_parse_errors = parse_error_findings(db, views);
    Some(TargetSnapshot {
        per_view_shown,
        per_view_errors,
        per_view_parse_errors,
        merged_findings: merged.into_iter().collect(),
    })
}

fn finding(file: usize, diagnostic: &Diagnostic) -> Finding {
    Finding {
        file,
        code: diagnostic.code(),
        args: diagnostic.args.to_vec(),
        range: diagnostic.range,
    }
}
