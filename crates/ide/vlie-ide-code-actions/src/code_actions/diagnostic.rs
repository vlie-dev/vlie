// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Prepare independent `quickfix` code actions for one compilation file view. The batch
//! shares syntax validation, while each action still edits only its own site.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use smol_str::{SmolStr, format_smolstr};
use vlie_core::FileId;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::{Db, SourceFile, VlieDatabase};

use super::import::{ImportCandidate, import_candidates};
use super::qualify::NameUse;
use super::{
    CodeActionContext, CodeActionData, CodeActionKind, LanguageLevel, PROVIDERS, quick_actions,
    supports,
};
use crate::formatting::FormatOptions;
use crate::imports::{ImportBlock, declares_top_level};
use crate::transaction::{
    FileEdit, FileValidator, RefactoringTransaction, TextEdit, TransactionError,
};

pub(super) fn diagnostic_code_action_choices<'a>(
    ctx: &'a mut CodeActionContext<'_>,
    diagnostic: &Diagnostic,
    name: &SmolStr,
) -> Cow<'a, [(SmolStr, bool)]> {
    let resolve = |candidates: Vec<ImportCandidate>,
                   block: &ImportBlock,
                   local: bool|
     -> Vec<(SmolStr, bool)> {
        candidates
            .into_iter()
            .filter_map(|candidate| {
                let conflict = block.conflicting(name, &candidate.fqn).is_some();
                if !candidate.qualifiable {
                    return (!conflict).then_some((candidate.fqn, false));
                }
                let qualify = local || conflict;
                Some((candidate.fqn, qualify))
            })
            .collect()
    };

    let (db, file) = ctx.file();
    if diagnostic.kind == DiagnosticKind::KUnresolvedReference && file.language(db).is_kotlin() {
        let root = ctx.root();
        let candidates = import_candidates(
            db,
            file,
            Some(root),
            diagnostic.kind,
            diagnostic.range,
            name,
        );
        if candidates.is_empty() {
            return Cow::Owned(Vec::new());
        }
        let block = ctx.imports();
        let local = declares_top_level(db, file, name);
        return Cow::Owned(resolve(candidates, block, local));
    }

    let key = (diagnostic.code(), name.clone());
    if !ctx.choices_cache.contains_key(&key) {
        let candidates = import_candidates(db, file, None, diagnostic.kind, diagnostic.range, name);
        let built = if candidates.is_empty() {
            Vec::new()
        } else {
            let block = ctx.imports();
            let local = declares_top_level(db, file, name);
            resolve(candidates, block, local)
        };
        ctx.choices_cache.insert(key.clone(), built);
    }
    Cow::Borrowed(ctx.choices_cache.get(&key).map_or(&[], Vec::as_slice))
}

/// One validated `quickfix` code action of a diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedCodeAction<T> {
    /// Its stable identifier (REQ-0732).
    pub id: SmolStr,
    /// The title an editor shows.
    pub title: String,
    /// The rendered edit.
    pub edit: T,
}

/// Resolve `quickfix` code actions in diagnostic order for one file view. Each returned
/// group corresponds to one input diagnostic, with the identifier, title and
/// rendered result for each validated fix. Identical fixes render once. The caller
/// can return `None` if it cannot represent a transaction in its output.
pub fn resolve_diagnostic_code_actions<'a, T: Clone>(
    db: &VlieDatabase,
    file: SourceFile,
    diagnostics: impl ExactSizeIterator<Item = &'a Diagnostic>,
    options: &FormatOptions,
    mut render: impl FnMut(&RefactoringTransaction) -> Option<T>,
) -> Vec<Vec<ResolvedCodeAction<T>>> {
    let mut output = vec![Vec::new(); diagnostics.len()];
    if diagnostics.len() == 0 || !crate::semantic(db) {
        return output;
    }
    let mut context = CodeActionContext::new(db, file);
    let language = file.language(db);
    let level = LanguageLevel::of_file(db, file);
    let actions = quick_actions(PROVIDERS, &mut context, diagnostics, &|provider| {
        provider.kind() == CodeActionKind::QuickFix && supports(**provider, language, level)
    });
    if actions.is_empty() {
        return output;
    }

    let file_id = file.file_id(db);
    let Ok(source) = FileValidator::new(db, file_id) else {
        return output;
    };
    let mut prepare = Prepare::new(&context, options);
    let mut unique = FxHashMap::default();
    let mut fixes = Vec::new();
    let action_fixes: Vec<_> = actions
        .iter()
        .map(|action| {
            *unique.entry(&action.data).or_insert_with(|| {
                let index = fixes.len();
                fixes.push(prepare.fix(&action.data));
                index
            })
        })
        .collect();
    let accepted = validate_batch(db, &source, &fixes);
    let rendered: Vec<_> = fixes
        .into_iter()
        .zip(accepted)
        .map(|(fix, edits)| render(&transaction(&source, file_id, fix?.label, edits?)))
        .collect();
    for (action, index) in actions.into_iter().zip(action_fixes) {
        if let (Some(diagnostic), Some(edit)) = (action.diagnostic, &rendered[index]) {
            output[diagnostic].push(ResolvedCodeAction {
                id: action.id,
                title: action.title,
                edit: edit.clone(),
            });
        }
    }
    output
}

/// Resolve a single `quickfix` code action with the same edit preparation as a batch.
pub(super) fn compute(
    db: &dyn Db,
    file: SourceFile,
    data: &CodeActionData,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let id = file.file_id(db);
    let context = CodeActionContext::new(db, file);
    let fix = Prepare::new(&context, options)
        .fix(data)
        .ok_or(TransactionError::StaleContent(id))?;
    let source = FileValidator::new(db, id)?;
    let mut edits = fix.edits();
    if !edits.is_empty() {
        source.validate(&mut edits)?;
    }
    Ok(transaction(&source, id, fix.label, edits))
}

fn transaction(
    source: &FileValidator<'_>,
    file: FileId,
    label: SmolStr,
    edits: Vec<TextEdit>,
) -> RefactoringTransaction {
    let mut tx = RefactoringTransaction::new(label);
    if !edits.is_empty() {
        tx.file_edits.push(FileEdit {
            file,
            content_hash: source.content_hash(),
            edits,
        });
    }
    tx
}

/// The edit of each of `codeActions` at its own site, with the type it needs
/// imported, or `None` for a fix that edits no site, that `file` no longer
/// has, or that would break its syntax.
pub(super) fn site_edits(
    db: &dyn Db,
    file: SourceFile,
    fixes: &[&CodeActionData],
) -> Result<Vec<Option<Site>>, TransactionError> {
    let source = FileValidator::new(db, file.file_id(db))?;
    let context = CodeActionContext::new(db, file);
    let sites: Vec<Option<Site>> = fixes.iter().map(|fix| fix_site(&context, fix)).collect();
    let edits: Vec<_> = sites
        .iter()
        .map(|site| {
            Some(PreparedFix {
                label: SmolStr::default(),
                edit: Some(site.as_ref()?.edit.clone()),
                import: None,
            })
        })
        .collect();
    let accepted = validate_batch(db, &source, &edits);
    Ok(sites
        .into_iter()
        .zip(accepted)
        .map(|(site, accepted)| accepted.and(site))
        .collect())
}

/// A fix's edit at its own site.
pub(super) struct Site {
    label: &'static str,
    pub(super) edit: TextEdit,
    /// The type the new text names by its simple name, which an import has to
    /// bind once every edit is made.
    pub(super) import: Option<SmolStr>,
}

/// The edit `data` makes at a site of the file, or `None` for a fix of the
/// import block or a site the file no longer has.
fn fix_site(context: &CodeActionContext<'_>, data: &CodeActionData) -> Option<Site> {
    let (db, file) = context.file();
    match data {
        CodeActionData::QualifyName { fqn, start, end } => {
            let (_, name) = fqn.rsplit_once('.')?;
            if name.is_empty() || start > end {
                return None;
            }
            let range = TextRange::new((*start).into(), (*end).into());
            let site = NameUse::find(context.root(), range, name)?;
            // The qualified spelling replaces the name verbatim. It does
            // not introduce formatting that needs a whole-file pass.
            (site.range == range).then(|| Site {
                label: "Qualify name",
                edit: site.qualify(fqn, file.language(db)),
                import: None,
            })
        }
        CodeActionData::ReplaceText {
            start,
            end,
            text,
            import,
        } => {
            let content = file.content(db);
            if start >= end || content.get(*start as usize..*end as usize).is_none() {
                return None;
            }
            Some(Site {
                label: "Simplify library call",
                edit: TextEdit {
                    range: TextRange::new((*start).into(), (*end).into()),
                    new_text: text.clone(),
                },
                import: import.clone(),
            })
        }
        CodeActionData::AddImport { .. }
        | CodeActionData::RemoveImport { .. }
        | CodeActionData::AddOverride { .. }
        | CodeActionData::Refactoring { .. }
        | CodeActionData::ExtractLocal { .. }
        | CodeActionData::RemoveParameter { .. }
        | CodeActionData::MoveParameter { .. }
        | CodeActionData::ChangeSignature { .. }
        | CodeActionData::OrganizeImports { .. }
        | CodeActionData::ExpandOnDemandImport { .. }
        | CodeActionData::ExpandStaticImport { .. }
        | CodeActionData::FixAll { .. } => None,
    }
}

struct PreparedFix {
    label: SmolStr,
    edit: Option<TextEdit>,
    import: Option<TextEdit>,
}

impl PreparedFix {
    fn edits(&self) -> Vec<TextEdit> {
        self.edit.iter().chain(&self.import).cloned().collect()
    }
}

struct Prepare<'view, 'db> {
    context: &'view CodeActionContext<'db>,
    options: &'view FormatOptions,
    imports: FxHashMap<SmolStr, Option<TextEdit>>,
}

impl<'view, 'db> Prepare<'view, 'db> {
    fn new(context: &'view CodeActionContext<'db>, options: &'view FormatOptions) -> Self {
        Self {
            context,
            options,
            imports: FxHashMap::default(),
        }
    }

    fn import(&mut self, fqn: &SmolStr) -> Option<TextEdit> {
        self.imports
            .entry(fqn.clone())
            .or_insert_with(|| {
                let (db, file) = self.context.file();
                self.context
                    .imports()
                    .add_one(file.content(db), fqn, self.options)
                    .map(|(range, text)| TextEdit {
                        range,
                        new_text: text.into(),
                    })
            })
            .clone()
    }

    fn fix(&mut self, data: &CodeActionData) -> Option<PreparedFix> {
        match data {
            CodeActionData::AddImport { fqn } => Some(PreparedFix {
                label: format_smolstr!("Import '{fqn}'"),
                edit: self.import(fqn),
                import: None,
            }),
            CodeActionData::RemoveImport { start, end } => {
                if start > end {
                    return None;
                }
                let (db, file) = self.context.file();
                let range = self.context.imports().remove_one(
                    file.content(db),
                    TextRange::new((*start).into(), (*end).into()),
                )?;
                Some(PreparedFix {
                    label: "Remove unused import".into(),
                    edit: Some(TextEdit {
                        range,
                        new_text: SmolStr::default(),
                    }),
                    import: None,
                })
            }
            _ => {
                let site = fix_site(self.context, data)?;
                Some(PreparedFix {
                    label: SmolStr::new_static(site.label),
                    edit: Some(site.edit),
                    import: site
                        .import
                        .filter(|fqn| !self.context.imports().imports_type(fqn))
                        .and_then(|fqn| self.import(&fqn)),
                })
            }
        }
    }
}

fn validate_batch(
    db: &dyn Db,
    source: &FileValidator<'_>,
    fixes: &[Option<PreparedFix>],
) -> Vec<Option<Vec<TextEdit>>> {
    let mut accepted = vec![None; fixes.len()];
    // Rewrites that add the same import can share that insertion. Rewrites
    // with different import edits get their own validation groups.
    let mut by_import: FxHashMap<Option<&TextEdit>, Vec<(usize, &TextEdit)>> = FxHashMap::default();
    for (index, fix) in fixes
        .iter()
        .enumerate()
        .filter_map(|(i, fix)| Some((i, fix.as_ref()?)))
    {
        match &fix.edit {
            Some(edit) => by_import
                .entry(fix.import.as_ref())
                .or_default()
                .push((index, edit)),
            None => accepted[index] = Some(Vec::new()),
        }
    }
    for (import, sites) in by_import {
        for group in disjoint_groups(sites) {
            validate_group(db, source, import, &group, &mut accepted);
        }
    }
    accepted
}

/// Place alternatives at the same or touching ranges in different groups.
/// The earliest-ending group is the first one available for the next site.
fn disjoint_groups(mut sites: Vec<(usize, &TextEdit)>) -> Vec<Vec<(usize, &TextEdit)>> {
    sites.sort_by_key(|(_, edit)| (edit.range.start(), edit.range.end()));
    let mut groups = Vec::<Vec<_>>::new();
    let mut ends = BinaryHeap::<Reverse<(TextSize, usize)>>::new();
    for (index, edit) in sites {
        let group = match ends.peek() {
            Some(Reverse((end, group))) if *end < edit.range.start() => {
                let group = *group;
                ends.pop();
                group
            }
            _ => {
                groups.push(Vec::new());
                groups.len() - 1
            }
        };
        groups[group].push((index, edit));
        ends.push(Reverse((edit.range.end(), group)));
    }
    groups
}

fn validate_group(
    db: &dyn Db,
    source: &FileValidator<'_>,
    import: Option<&TextEdit>,
    group: &[(usize, &TextEdit)],
    accepted: &mut [Option<Vec<TextEdit>>],
) {
    let mut pending = vec![group];
    while let Some(sites) = pending.pop() {
        db.unwind_if_revision_cancelled();
        let mut edits: Vec<_> = sites
            .iter()
            .map(|(_, edit)| (*edit).clone())
            .chain(import.cloned())
            .collect();
        if sites.len() == 1 {
            if source.validate(&mut edits).is_ok() {
                accepted[sites[0].0] = Some(edits);
            }
        } else if source.original_errors() == 0 && source.validate(&mut edits).is_ok() {
            for &(index, edit) in sites {
                let mut edits: Vec<_> = std::iter::once(edit).chain(import).cloned().collect();
                edits.sort_by_key(|e| (e.range.start(), e.range.end()));
                accepted[index] = Some(edits);
            }
        } else {
            // One invalid edit must not hide the rest. Source files with
            // parse errors also need isolated checks so a syntax repair at
            // one site cannot hide a new parse error elsewhere.
            let (left, right) = sites.split_at(sites.len() / 2);
            pending.extend([left, right]);
        }
    }
}
