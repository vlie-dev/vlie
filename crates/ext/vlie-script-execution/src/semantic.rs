// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic validation of a transform's merged transaction against the workspace and a private trial.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rowan::TextSize;
use rustc_hash::{FxHashMap, FxHashSet};
use salsa::Cancelled;
use smol_str::SmolStr;
use vlie_analysis::{Jobs, Schedule};
use vlie_core::FileId;
use vlie_diagnostics::{Diagnostic, Severity};
use vlie_ide_edit::transaction::{FileEdits, RefactoringTransaction, TextEdit, apply};
use vlie_ide_invalidation::{ChangedFile, dependent_files};
use vlie_parse_queries::{LineIndex, SyntaxNode};
use vlie_runtime::scheduler::{Lane, Scheduler};
use vlie_salsa::{AnalysisDraft, CallCancellation, Db, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;
use vlie_vfs::Vfs;
use vlie_workspace::{SourceLayout, TemporarySource, stage_temporary_sources};

use crate::snapshot::StagedTrial;
use crate::watch::watched;
use crate::{DiagnosticsDelta, ScriptError};

/// Semantic validation against the workspace and an independently owned analysis draft.
/// The workspace keeps its inputs and live read handles throughout the gate.
pub struct SemanticGate<'a> {
    /// Workspace root used to resolve create targets.
    pub root: &'a Path,
    /// File table of the snapshot the transaction was built against.
    pub vfs: &'a Vfs,
    /// Source-root placement of newly created files.
    pub layout: &'a SourceLayout,
    /// Use each analyzed revision's installed primary configuration.
    /// Otherwise use each file's effective configuration.
    pub use_workspace_config: bool,
    /// The analysis worker budget.
    pub jobs: Jobs,
    /// The start and wall-clock limit of the script attempt, if bounded.
    pub deadline: Option<(Instant, Duration)>,
}

impl SemanticGate<'_> {
    /// Returns the admitted physical transaction whose trial revision passed
    /// the semantic gate. Callers must use this transaction for disk writes
    /// so multiple compilation views of a file become one edit. The gate runs
    /// until `cancelled`, which a watching thread asks repeatedly, says to
    /// stop. The owned draft is discarded before the gate returns, including on
    /// cancellation or unwind.
    ///
    /// # Errors
    /// Refuses new error-level diagnostics in touched or dependent files, or
    /// a transaction or analysis that cannot be validated.
    ///
    /// # Panics
    /// Propagates unexpected analysis panics. The owned draft is dropped on unwind.
    pub fn validate_for_write(
        &self,
        workspace: &VlieDatabase,
        tx: &RefactoringTransaction,
        cancelled: impl Fn() -> bool + Send + Sync,
    ) -> Result<RefactoringTransaction, ScriptError> {
        self.validate_for_write_with_trial(workspace, tx, None, cancelled)
    }

    /// Admit a transaction, reusing a matching final staged draft when one
    /// already exists. The caller must pass a trial built from this same
    /// admitted workspace revision.
    ///
    /// # Errors
    /// As [`Self::validate_for_write`].
    ///
    /// # Panics
    /// Propagates unexpected analysis panics.
    pub fn validate_for_write_with_trial(
        &self,
        workspace: &VlieDatabase,
        tx: &RefactoringTransaction,
        trial: Option<StagedTrial>,
        cancelled: impl Fn() -> bool + Send + Sync,
    ) -> Result<RefactoringTransaction, ScriptError> {
        let Outcome {
            tx, mut displays, ..
        } = self.run_gate(workspace, tx, trial, cancelled, |_, _, _| Vec::new())?;
        displays.sort();
        // Compilation views may report the same error at the same place.
        displays.dedup();
        if displays.is_empty() {
            Ok(tx)
        } else {
            Err(ScriptError::Raised(format!(
                "transform introduces error-level diagnostics:\n{}",
                displays.join("\n")
            )))
        }
    }

    /// Computes the semantic diagnostic delta (`fixed` count and `introduced`
    /// error-level diagnostics rendered via `render`) in touched, created, and
    /// dependent files. The gate runs until `cancelled`, which a watching
    /// thread asks repeatedly, says to stop. The owned draft is discarded
    /// before this returns, including on cancellation or unwind.
    ///
    /// # Errors
    /// Returns a script error when the transaction or analysis cannot be
    /// validated, or when cancelled or past the attempt deadline.
    ///
    /// # Panics
    /// Propagates unexpected analysis panics. The owned draft is dropped on unwind.
    pub fn check_delta(
        &self,
        workspace: &VlieDatabase,
        tx: &RefactoringTransaction,
        cancelled: impl Fn() -> bool + Send + Sync,
        render: impl FnOnce(&VlieDatabase, &Vfs, &[(FileId, Diagnostic)]) -> Vec<serde_json::Value>,
    ) -> Result<DiagnosticsDelta, ScriptError> {
        self.check_delta_with_trial(workspace, tx, None, cancelled, render)
    }

    /// Compute the diagnostic delta using a matching final staged draft, if
    /// available. The caller must pass a trial built from this same
    /// admitted workspace revision.
    ///
    /// # Errors
    /// As [`Self::check_delta`].
    ///
    /// # Panics
    /// Propagates unexpected analysis panics.
    pub fn check_delta_with_trial(
        &self,
        workspace: &VlieDatabase,
        tx: &RefactoringTransaction,
        trial: Option<StagedTrial>,
        cancelled: impl Fn() -> bool + Send + Sync,
        render: impl FnOnce(&VlieDatabase, &Vfs, &[(FileId, Diagnostic)]) -> Vec<serde_json::Value>,
    ) -> Result<DiagnosticsDelta, ScriptError> {
        let Outcome {
            fixed, introduced, ..
        } = self.run_gate(workspace, tx, trial, cancelled, render)?;
        Ok(DiagnosticsDelta { fixed, introduced })
    }

    fn run_gate(
        &self,
        workspace: &VlieDatabase,
        tx: &RefactoringTransaction,
        trial: Option<StagedTrial>,
        cancelled: impl Fn() -> bool + Send + Sync,
        render: impl FnOnce(&VlieDatabase, &Vfs, &[(FileId, Diagnostic)]) -> Vec<serde_json::Value>,
    ) -> Result<Outcome, ScriptError> {
        let deadline = self.deadline;
        let stop = || {
            if cancelled() {
                return Some(ScriptError::Cancelled);
            }
            if let Some((started, limit)) = deadline
                && started.elapsed() >= limit
            {
                return Some(ScriptError::Deadline {
                    seconds: limit.as_secs(),
                    single_call: true,
                });
            }
            None
        };
        if let Some(error) = stop() {
            return Err(error);
        }
        let call = Arc::new(CallCancellation::default());
        watched(
            || {
                if stop().is_some() {
                    call.cancel();
                }
            },
            || {
                let answer = self.check(workspace, tx, trial, &call, render);
                let interrupted = call.finish();
                if let Some(error) = stop() {
                    Err(error)
                } else if interrupted {
                    Err(ScriptError::Cancelled)
                } else {
                    answer
                }
            },
        )?
    }

    fn check(
        &self,
        workspace: &VlieDatabase,
        tx: &RefactoringTransaction,
        trial: Option<StagedTrial>,
        call: &Arc<CallCancellation>,
        render: impl FnOnce(&VlieDatabase, &Vfs, &[(FileId, Diagnostic)]) -> Vec<serde_json::Value>,
    ) -> Result<Outcome, ScriptError> {
        // The gate completes a transaction check, so it takes the batch workers that
        // are free. It waits for none, because this thread analyzes as well.
        let _batch = Scheduler::current()
            .filter(|(_, lane)| *lane == Lane::Interactive)
            .map(|(scheduler, _)| scheduler.enter(Lane::Batch));
        let (tx, trial) = read(workspace, call, |db| {
            // Validate against the same snapshot before computing any trial text.
            let tx = self.physical_transaction(db, tx)?;
            let Changes {
                changed,
                staged,
                mut files,
            } = self.changes(db, &tx)?;
            if staged.is_empty() {
                return Ok((tx, None));
            }
            let dependents = dependent_files(db, &changed);
            if dependents.whole_workspace_reason.is_some() {
                if let Some(workspace) = db.workspace() {
                    files.extend(workspace.files(db).iter().copied());
                }
            } else {
                files.extend(dependents.files);
            }
            let baseline = self.diagnostics(db, &files, Some(&tx))?;
            // The workspace supplied the warm before-state. The exact
            // staged inputs may already have their own analyzed draft.
            let (draft, trial_vfs) =
                if let Some(trial) = trial.filter(|trial| trial.matches_sources(&staged)) {
                    for source in &staged {
                        if let TemporarySource::Create { path, .. } = source {
                            let native = vlie_core::path_from_logical(path.as_str());
                            let file = trial
                                .vfs
                                .lookup(&native)
                                .ok_or_else(|| raised(format!("missing trial source {path}")))?;
                            files.extend(trial.vfs.ids_of(file));
                        }
                    }
                    (trial.db, trial.vfs)
                } else {
                    let mut draft = AnalysisDraft::from_workspace(db);
                    let (trial_vfs, created) =
                        stage_temporary_sources(&mut draft, self.vfs, self.layout, &staged)
                            .map_err(raised)?;
                    files.extend(created);
                    (draft, Arc::new(trial_vfs))
                };
            Ok((tx, Some((draft, trial_vfs, files, baseline))))
        })?;
        let Some((draft, trial_vfs, mut files, baseline)) = trial else {
            return Ok(Outcome {
                tx,
                fixed: 0,
                introduced: Vec::new(),
                displays: Vec::new(),
            });
        };
        // Deleted files have no diagnostics in the resulting workspace.
        files.retain(|&id| draft.lookup_file(id).is_some());
        read(draft.database(), call, |db| {
            let after = self.diagnostics(db, &files, None)?;
            let mut remaining: FxHashSet<_> =
                baseline.into_iter().map(|error| error.identity).collect();
            let mut displays = Vec::new();
            let mut introduced_raw = Vec::new();
            for error in after {
                let mut identity = error.identity;
                if remaining.remove(&identity) {
                    continue;
                }
                identity.declaration = error.fallback;
                if remaining.remove(&identity) {
                    continue;
                }
                displays.push(error.display);
                introduced_raw.push((error.file, error.diagnostic));
            }
            let fixed_physical: FxHashSet<_> = remaining
                .into_iter()
                .map(|id| {
                    (
                        self.vfs.file_of(id.file),
                        id.declaration,
                        id.code,
                        id.message,
                        id.ordinal,
                    )
                })
                .collect();
            let introduced = if introduced_raw.is_empty() {
                Vec::new()
            } else {
                render(db, &trial_vfs, &introduced_raw)
            };
            Ok(Outcome {
                tx,
                fixed: fixed_physical.len(),
                introduced,
                displays,
            })
        })
    }

    // A physical source can have more than one compilation view. Validate
    // their union and stage that text in every view of the same source.
    fn physical_transaction(
        &self,
        db: &VlieDatabase,
        tx: &RefactoringTransaction,
    ) -> Result<RefactoringTransaction, ScriptError> {
        let mut tx = tx.clone().validate(db).map_err(raised)?;
        let mut changed = false;
        let mut edits = FileEdits::default();
        for mut edit in std::mem::take(&mut tx.file_edits) {
            let physical = self.vfs.file_of(edit.file);
            if physical != edit.file {
                edit.file = physical;
                changed = true;
            }
            changed |= edits.join(edit).map_err(raised)?;
        }
        tx.file_edits = edits;
        for (file, _) in &mut tx.moves {
            let physical = self.vfs.file_of(*file);
            if physical != *file {
                *file = physical;
                changed = true;
            }
        }
        let prev_moves = tx.moves.len();
        tx.moves.sort_unstable();
        tx.moves.dedup();
        changed |= tx.moves.len() != prev_moves;
        for file in &mut tx.deletes {
            let physical = self.vfs.file_of(*file);
            if physical != *file {
                *file = physical;
                changed = true;
            }
        }
        let prev_deletes = tx.deletes.len();
        tx.deletes.sort_unstable();
        tx.deletes.dedup();
        changed |= tx.deletes.len() != prev_deletes;
        for placeholder in &mut tx.placeholders {
            let physical = self.vfs.file_of(placeholder.file);
            if physical != placeholder.file {
                placeholder.file = physical;
                changed = true;
            }
        }
        if !tx.creates.is_empty() {
            let canonical_root = Vfs::canonical_path(self.root);
            for (path, _) in &mut tx.creates {
                let target = vlie_core::join_path(self.root, &vlie_core::path_from_logical(path));
                let canonical = Vfs::canonical_path(&target);
                if !canonical.starts_with(&canonical_root) {
                    return Err(raised(format!(
                        "create target `{path}` resolves outside the workspace root"
                    )));
                }
                let normalized = vlie_core::logical_path(&canonical).to_string();
                if *path != normalized {
                    *path = normalized;
                    changed = true;
                }
            }
        }
        let tx = if changed {
            tx.validate(db).map_err(raised)?
        } else {
            tx
        };
        vlie_ide_edit::transaction::admit(db, &tx).map_err(raised)?;
        Ok(tx)
    }

    fn changes(
        &self,
        db: &VlieDatabase,
        tx: &RefactoringTransaction,
    ) -> Result<Changes, ScriptError> {
        let mut edits_by_file: FxHashMap<FileId, &[TextEdit]> = FxHashMap::default();
        for edit in &tx.file_edits {
            edits_by_file.insert(self.vfs.file_of(edit.file), edit.edits.as_slice());
        }
        let mut moves_by_file: FxHashMap<FileId, &str> = FxHashMap::default();
        for (file, name) in &tx.moves {
            moves_by_file.insert(self.vfs.file_of(*file), name.as_str());
        }
        let deletes_set: FxHashSet<FileId> = tx
            .deletes
            .iter()
            .map(|&file| self.vfs.file_of(file))
            .collect();
        let mut touched: FxHashSet<FileId> = FxHashSet::default();
        touched.extend(edits_by_file.keys().copied());
        touched.extend(moves_by_file.keys().copied());
        touched.extend(deletes_set.iter().copied());
        let mut changed = Vec::new();
        let mut staged = Vec::new();
        let mut files = FxHashSet::default();
        let mut touched: Vec<_> = touched.into_iter().collect();
        touched.sort_unstable();
        for file in touched {
            let source = db
                .lookup_file(file)
                .ok_or_else(|| raised(format!("missing file {file:?}")))?;
            let path = source.path(db).clone();
            let before = source.content(db).clone();
            if deletes_set.contains(&file) {
                files.extend(self.vfs.ids_of(file));
                changed.push(ChangedFile {
                    path,
                    before: Some(before),
                    after: None,
                });
                staged.push(TemporarySource::Delete(file));
                continue;
            }
            let text: Arc<str> = edits_by_file
                .get(&file)
                .map_or_else(|| before.clone(), |edits| apply(&before, edits).into());
            let target = moves_by_file.get(&file).map(|name| {
                vlie_core::logical_path(
                    &vlie_core::path_from_logical(path.as_str()).with_file_name(name),
                )
            });
            let target = target.filter(|target| target != &path);
            if target.is_none() && text == before {
                continue;
            }
            files.extend(self.vfs.ids_of(file));
            let after_path = if let Some(target) = target {
                changed.push(ChangedFile {
                    path,
                    before: Some(before),
                    after: None,
                });
                changed.push(ChangedFile {
                    path: target.clone(),
                    before: None,
                    after: Some(text.clone()),
                });
                target
            } else {
                changed.push(ChangedFile {
                    path: path.clone(),
                    before: Some(before),
                    after: Some(text.clone()),
                });
                path
            };
            staged.push(TemporarySource::Edit {
                file,
                path: after_path,
                text,
            });
        }
        for (path, text) in &tx.creates {
            let path = SmolStr::new(path);
            let text: Arc<str> = Arc::from(text.as_str());
            changed.push(ChangedFile {
                path: path.clone(),
                before: None,
                after: Some(text.clone()),
            });
            staged.push(TemporarySource::Create {
                path,
                text,
                file: None,
            });
        }
        Ok(Changes {
            changed,
            staged,
            files,
        })
    }

    fn diagnostics(
        &self,
        db: &VlieDatabase,
        files: &FxHashSet<FileId>,
        before: Option<&RefactoringTransaction>,
    ) -> Result<Vec<Error>, ScriptError> {
        let mut files: Vec<_> = files.iter().copied().collect();
        files.sort_unstable();
        let units: Vec<_> = files
            .into_iter()
            .filter_map(|file| db.lookup_file(file))
            .collect();
        let reports =
            vlie_analysis::diagnostics_for(db, &units, &Schedule::LongestFirst, self.jobs)
                .map_err(|_| ScriptError::Cancelled)?;
        let edits_by_file: FxHashMap<FileId, &[TextEdit]> = before
            .map(|tx| {
                tx.file_edits
                    .iter()
                    .map(|edit| (edit.file, edit.edits.as_slice()))
                    .collect()
            })
            .unwrap_or_default();
        let need_fallback = before.is_none();
        let mut errors = Vec::new();
        for report in reports {
            if report.partial || report.capped {
                return Err(raised(format!(
                    "cannot validate incomplete analysis of {}",
                    report.unit.path(db)
                )));
            }
            let file = report.unit;
            let config = self
                .use_workspace_config
                .then(|| db.diagnostics_config())
                .flatten();
            let findings: Vec<_> = vlie_ide_diagnostic_reports::report_view(db, &report, config)
                .filter(|(_, severity)| *severity == Severity::Error)
                .map(|(diagnostic, _)| diagnostic)
                .collect();
            if findings.is_empty() {
                continue;
            }
            let root = SyntaxNode::new_root(
                vlie_parse_queries::queries::full_cst(db, file)
                    .green()
                    .clone(),
            );
            let edits = edits_by_file
                .get(&self.vfs.file_of(file.file_id(db)))
                .copied()
                .unwrap_or(&[]);
            let lines = LineIndex::new(file.content(db));
            let mut ordinals = FxHashMap::default();
            for diagnostic in findings {
                let code = diagnostic.code();
                let message = diagnostic.message().into_owned();
                let (declaration, fallback) =
                    enclosing(&root, diagnostic.range.start(), edits, need_fallback);
                let ordinal = ordinals
                    .entry((code, message.clone(), declaration.clone()))
                    .or_insert(0);
                let (line, column) = lines.line_col(diagnostic.range.start().into());
                let file_id = file.file_id(db);
                errors.push(Error {
                    display: format!(
                        "{}:{}:{}: error[{code}]: {message}",
                        file.path(db),
                        line + 1,
                        column + 1
                    ),
                    fallback,
                    identity: Identity {
                        file: file_id,
                        declaration,
                        code,
                        message,
                        ordinal: *ordinal,
                    },
                    file: file_id,
                    diagnostic,
                });
                *ordinal += 1;
            }
        }
        Ok(errors)
    }
}

fn raised(error: impl std::fmt::Display) -> ScriptError {
    ScriptError::Raised(error.to_string())
}

/// The cancellation binding is scoped to a read handle. The owner is never
/// cancelled while restoring the trial revision.
pub fn read<R>(
    db: &VlieDatabase,
    call: &Arc<CallCancellation>,
    query: impl FnOnce(&VlieDatabase) -> Result<R, ScriptError>,
) -> Result<R, ScriptError> {
    if call.is_cancelled() {
        return Err(ScriptError::Cancelled);
    }
    let mut snapshot = db.clone();
    snapshot.set_call(Some(call.clone()));
    // The query returns owned data and its read handle is dropped after
    // an unwind, so no partially computed result is read again.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        call.scoped(|| query(&snapshot))
    }))
    .map_err(|payload| {
        if let Some(cancelled) = payload.downcast_ref::<Cancelled>() {
            if matches!(cancelled, Cancelled::PropagatedPanic)
                && !call.is_cancelled()
                && !snapshot.has_stale_load()
            {
                std::panic::resume_unwind(payload);
            }
            ScriptError::Cancelled
        } else if vlie_runtime::cancellation::is_checkpoint(payload.as_ref()) {
            ScriptError::Cancelled
        } else {
            std::panic::resume_unwind(payload);
        }
    })?
}

struct Changes {
    changed: Vec<ChangedFile>,
    staged: Vec<TemporarySource>,
    files: FxHashSet<FileId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum DeclarationId {
    File,
    // The declaration's name (or first token for an unnamed declaration),
    // mapped through the edits. The diagnostic's own range never enters its
    // identity. This also distinguishes overloads and preserves renames.
    Anchor(SyntaxKind, TextSize),
    // When a replacement consumes the anchor, match the declaration by its
    // enclosing names, parameter lists and same-signature sibling ordinals.
    Named(Vec<DeclarationPart>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct DeclarationPart {
    kind: SyntaxKind,
    name: SmolStr,
    parameters: SmolStr,
    ordinal: usize,
}

fn is_declaration(kind: SyntaxKind) -> bool {
    use SyntaxKind::*;
    matches!(
        kind,
        CLASS_DECL
            | INTERFACE_DECL
            | ENUM_DECL
            | RECORD_DECL
            | ANNOTATION_DECL
            | METHOD_DECL
            | FIELD_DECL
            | CONSTRUCTOR_DECL
            | ENUM_CONSTANT
            | RECORD_COMPONENT
            | INITIALIZER_BLOCK
            | LOCAL_VAR_DECL
            | DECLARATOR
            | ANNOTATION_ELEM
            | MODULE_DECL
            | PARAM
            | TYPE_PARAM
            | KT_CLASS_DECL
            | KT_OBJECT_DECL
            | KT_FUN_DECL
            | KT_PROPERTY_DECL
            | KT_TYPEALIAS_DECL
            | KT_SECONDARY_CONSTRUCTOR
            | KT_INIT_BLOCK
            | KT_ENUM_ENTRY
            | KT_PRIMARY_CONSTRUCTOR
            | KT_CLASS_PARAM
            | KT_GETTER
            | KT_SETTER
            | KT_PARAM
            | KT_TYPE_PARAM
            | KT_DESTRUCTURING_DECL
            | KT_DESTRUCTURING_COMPONENT
            | KT_LAMBDA_PARAM
    )
}

fn name(node: &SyntaxNode) -> Option<SyntaxNode> {
    let direct = node
        .children()
        .find(|child| matches!(child.kind(), SyntaxKind::NAME | SyntaxKind::KT_NAME));
    // The type of a Java field or local declaration lies outside its
    // declarators. Use its first declared name for diagnostics on that type.
    direct.or_else(|| {
        node.children()
            .find(|child| child.kind() == SyntaxKind::DECLARATOR)
            .and_then(|declarator| {
                declarator
                    .children()
                    .find(|child| child.kind() == SyntaxKind::NAME)
            })
    })
}

fn part(node: &SyntaxNode) -> DeclarationPart {
    let name = name(node).map_or_else(SmolStr::default, |name| {
        SmolStr::new(name.text().to_string().trim())
    });
    let parameters = node
        .children()
        .find(|child| {
            matches!(
                child.kind(),
                SyntaxKind::PARAM_LIST
                    | SyntaxKind::KT_PARAM_LIST
                    | SyntaxKind::KT_CLASS_PARAM_LIST
            )
        })
        .map_or_else(SmolStr::default, |list| {
            let tokens: Vec<_> = list
                .descendants_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .filter(|token| !token.kind().is_trivia())
                .collect();
            SmolStr::new(
                tokens
                    .iter()
                    .map(|token| token.text())
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        });
    DeclarationPart {
        kind: node.kind(),
        name,
        parameters,
        ordinal: 0,
    }
}

fn named(node: &SyntaxNode) -> DeclarationId {
    // Include the intervening syntax scopes as well as declarations. Two
    // unrelated blocks can declare locals with the same name and signature.
    let path = node
        .ancestors()
        .map(|ancestor| {
            let mut declaration = part(&ancestor);
            let mut ordinal = 0;
            let mut sibling = ancestor.prev_sibling();
            while let Some(previous) = sibling {
                if previous.kind() == declaration.kind && part(&previous) == declaration {
                    ordinal += 1;
                }
                sibling = previous.prev_sibling();
            }
            declaration.ordinal = ordinal;
            declaration
        })
        .collect();
    DeclarationId::Named(path)
}

fn mapped_anchor(anchor: TextSize, edits: &[TextEdit]) -> Option<TextSize> {
    let mut offset = i64::from(u32::from(anchor));
    for edit in edits {
        if edit.range.end() <= anchor {
            offset += i64::from(u32::from(TextSize::of(edit.new_text.as_str())))
                - i64::from(u32::from(edit.range.len()));
        } else {
            if edit.range.start() < anchor
                || (edit.range.start() == anchor && edit.new_text.is_empty())
            {
                return None;
            }
            // A replacement starting at a name can rename the declaration.
            break;
        }
    }
    u32::try_from(offset).ok().map(TextSize::from)
}

fn enclosing(
    root: &SyntaxNode,
    offset: TextSize,
    edits: &[TextEdit],
    need_fallback: bool,
) -> (DeclarationId, DeclarationId) {
    let Some(node) = vlie_parse_queries::positioning::token_at_offset(root, offset)
        .right_biased()
        .and_then(|token| {
            token
                .parent_ancestors()
                .find(|node| is_declaration(node.kind()))
        })
    else {
        return (DeclarationId::File, DeclarationId::File);
    };
    let anchor = name(&node)
        .and_then(|name| {
            name.descendants_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|token| !token.kind().is_trivia())
                .map(|token| token.text_range().start())
        })
        .or_else(|| {
            node.descendants_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|token| !token.kind().is_trivia())
                .map(|token| token.text_range().start())
        });
    if let Some(mapped) = anchor.and_then(|anchor| mapped_anchor(anchor, edits)) {
        let declaration = DeclarationId::Anchor(node.kind(), mapped);
        let fallback = if need_fallback {
            named(&node)
        } else {
            DeclarationId::File
        };
        (declaration, fallback)
    } else {
        let fallback = named(&node);
        (fallback.clone(), fallback)
    }
}

#[derive(Debug, PartialEq, Eq, Hash)]
struct Identity {
    file: FileId,
    declaration: DeclarationId,
    code: &'static str,
    message: String,
    ordinal: usize,
}

struct Outcome {
    tx: RefactoringTransaction,
    fixed: usize,
    introduced: Vec<serde_json::Value>,
    displays: Vec<String>,
}

struct Error {
    identity: Identity,
    fallback: DeclarationId,
    display: String,
    file: FileId,
    diagnostic: Diagnostic,
}
