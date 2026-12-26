// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Prepare independent quick fixes for one compilation file view. The batch
//! shares syntax validation, while each action still edits only its own site.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use smol_str::{SmolStr, format_smolstr};
use vlie_common::{Diagnostic, DiagnosticKind, FileId};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, SourceFile};

use super::import::{ImportCandidate, import_candidates};
use super::{ActionKind, FixData, LanguageLevel, PROVIDERS, quick_actions, supports};
use crate::formatting::FormatOptions;
use crate::imports::{ImportBlock, declares_top_level, declares_type};
use crate::transaction::{
    FileEdit, FileValidator, RefactoringTransaction, TextEdit, TransactionError,
};

/// Lazily shared facts about one compilation view during quick-fix listing.
pub struct QuickFixContext<'a> {
    db: &'a dyn Db,
    file: SourceFile,
    imports: OnceCell<ImportBlock>,
    root: OnceCell<SyntaxNode>,
    choices: FxHashMap<(&'static str, SmolStr), Vec<(SmolStr, bool)>>,
    declared_types: FxHashMap<SmolStr, bool>,
}

impl<'a> QuickFixContext<'a> {
    pub(super) fn new(db: &'a dyn Db, file: SourceFile) -> Self {
        Self {
            db,
            file,
            imports: OnceCell::new(),
            root: OnceCell::new(),
            choices: FxHashMap::default(),
            declared_types: FxHashMap::default(),
        }
    }

    /// The database and compilation file view the diagnostics belong to.
    pub fn file(&self) -> (&'a dyn Db, SourceFile) {
        (self.db, self.file)
    }

    /// The import block, read once if a provider needs it.
    pub fn imports(&self) -> &ImportBlock {
        self.imports
            .get_or_init(|| ImportBlock::of(self.db, self.file))
    }

    /// The file's full syntax tree, parsed once if a provider needs it.
    fn root(&self) -> &SyntaxNode {
        self.root.get_or_init(|| {
            let parse = vlie_parser::queries::full_cst(self.db, self.file);
            SyntaxNode::new_root(parse.green().clone())
        })
    }

    pub(crate) fn declares_type(&mut self, name: &str) -> bool {
        if let Some(&declared) = self.declared_types.get(name) {
            return declared;
        }
        let declared = declares_type(self.db, self.file, name);
        self.declared_types.insert(name.into(), declared);
        declared
    }

    pub(super) fn choices(
        &mut self,
        diagnostic: &Diagnostic,
        name: &SmolStr,
    ) -> Cow<'_, [(SmolStr, bool)]> {
        let resolve = |candidates: Vec<ImportCandidate>,
                       block: &ImportBlock,
                       local: bool|
         -> Vec<(SmolStr, bool)> {
            candidates
                .into_iter()
                .filter_map(|candidate| {
                    let conflict = block.conflicting(name, &candidate.fqn).is_some();
                    if !candidate.qualifiable {
                        // An extension cannot be written as a qualified name, so
                        // skip it when another import already claims the name.
                        return (!conflict).then_some((candidate.fqn, false));
                    }
                    let qualify = local || conflict;
                    Some((candidate.fqn, qualify))
                })
                .collect()
        };

        // Kotlin use-site diagnostics depend on the explicit or implicit
        // receiver at `diagnostic.range`, so compute them per diagnostic site.
        if diagnostic.kind == DiagnosticKind::KUnresolvedReference
            && self.file.language(self.db).is_kotlin()
        {
            let root = self.root();
            let candidates = import_candidates(
                self.db,
                self.file,
                Some(root),
                diagnostic.kind,
                diagnostic.range,
                name,
            );
            if candidates.is_empty() {
                return Cow::Owned(Vec::new());
            }
            let block = self
                .imports
                .get_or_init(|| ImportBlock::of(self.db, self.file));
            let local = declares_top_level(self.db, self.file, name);
            return Cow::Owned(resolve(candidates, block, local));
        }

        let key = (diagnostic.code(), name.clone());
        let list = self.choices.entry(key).or_insert_with(|| {
            let candidates = import_candidates(
                self.db,
                self.file,
                None,
                diagnostic.kind,
                diagnostic.range,
                name,
            );
            if candidates.is_empty() {
                return Vec::new();
            }
            let block = self
                .imports
                .get_or_init(|| ImportBlock::of(self.db, self.file));
            let local = declares_top_level(self.db, self.file, name);
            resolve(candidates, block, local)
        });
        Cow::Borrowed(list)
    }
}

/// One validated quick fix of a diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedFix<T> {
    /// Its stable identifier (REQ-0732).
    pub id: SmolStr,
    /// The title an editor shows.
    pub title: String,
    /// The rendered edit.
    pub edit: T,
}

/// Resolve quick fixes in diagnostic order for one file view. Each returned
/// group corresponds to one input diagnostic, with the identifier, title and
/// rendered result for each validated fix. Identical fixes render once. The caller
/// can return `None` if it cannot represent a transaction in its output.
pub fn resolve_quick_fixes<'a, T: Clone>(
    db: &dyn Db,
    file: SourceFile,
    diagnostics: impl ExactSizeIterator<Item = &'a Diagnostic>,
    options: &FormatOptions,
    mut render: impl FnMut(&RefactoringTransaction) -> Option<T>,
) -> Vec<Vec<ResolvedFix<T>>> {
    let mut output = vec![Vec::new(); diagnostics.len()];
    if diagnostics.len() == 0 || !crate::semantic(db) {
        return output;
    }
    let mut context = QuickFixContext::new(db, file);
    let language = file.language(db);
    let level = LanguageLevel::of_file(db, file);
    let actions = quick_actions(PROVIDERS, &mut context, diagnostics, &|provider| {
        provider.kind() == ActionKind::QuickFix && supports(**provider, language, level)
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
    let accepted = validate_batch(&source, &fixes);
    let rendered: Vec<_> = fixes
        .into_iter()
        .zip(accepted)
        .map(|(fix, edits)| render(&transaction(&source, file_id, fix?.label, edits?)))
        .collect();
    for (action, index) in actions.into_iter().zip(action_fixes) {
        if let (Some(diagnostic), Some(edit)) = (action.diagnostic, &rendered[index]) {
            output[diagnostic].push(ResolvedFix {
                id: action.id,
                title: action.title,
                edit: edit.clone(),
            });
        }
    }
    output
}

/// Resolve a single quick fix with the same edit preparation as a batch.
pub(super) fn compute(
    db: &dyn Db,
    file: SourceFile,
    data: &FixData,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let id = file.file_id(db);
    let context = QuickFixContext::new(db, file);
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
    context: &'view QuickFixContext<'db>,
    options: &'view FormatOptions,
    imports: FxHashMap<SmolStr, Option<TextEdit>>,
}

impl<'view, 'db> Prepare<'view, 'db> {
    fn new(context: &'view QuickFixContext<'db>, options: &'view FormatOptions) -> Self {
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

    fn fix(&mut self, data: &FixData) -> Option<PreparedFix> {
        let (db, file) = self.context.file();
        let content = file.content(db);
        let (label, edit, import) = match data {
            FixData::AddImport { fqn } => {
                (format_smolstr!("Import '{fqn}'"), self.import(fqn), None)
            }
            FixData::QualifyName { fqn, start, end } => {
                let (_, name) = fqn.rsplit_once('.')?;
                if name.is_empty() || content.get(*start as usize..*end as usize) != Some(name) {
                    return None;
                }
                let range = TextRange::new((*start).into(), (*end).into());
                // The qualified spelling replaces the name verbatim. It does
                // not introduce formatting that needs a whole-file pass.
                (
                    "Qualify name".into(),
                    Some(TextEdit {
                        range,
                        new_text: fqn.clone(),
                    }),
                    None,
                )
            }
            FixData::RemoveImport { start, end } => {
                if start > end {
                    return None;
                }
                let range = self
                    .context
                    .imports()
                    .remove_one(content, TextRange::new((*start).into(), (*end).into()))?;
                (
                    "Remove unused import".into(),
                    Some(TextEdit {
                        range,
                        new_text: SmolStr::default(),
                    }),
                    None,
                )
            }
            FixData::ReplaceText {
                start,
                end,
                text,
                import,
            } => {
                if start >= end || content.get(*start as usize..*end as usize).is_none() {
                    return None;
                }
                let import = import
                    .as_ref()
                    .filter(|fqn| !self.context.imports().imports_type(fqn))
                    .and_then(|fqn| self.import(fqn));
                let range = TextRange::new((*start).into(), (*end).into());
                (
                    "Simplify library call".into(),
                    Some(TextEdit {
                        range,
                        new_text: text.clone(),
                    }),
                    import,
                )
            }
            FixData::AddOverride { .. }
            | FixData::Refactoring { .. }
            | FixData::ExtractLocal { .. }
            | FixData::RemoveParameter { .. }
            | FixData::MoveParameter { .. }
            | FixData::ChangeSignature { .. }
            | FixData::OrganizeImports { .. }
            | FixData::ExpandOnDemandImport { .. }
            | FixData::ExpandStaticImport { .. }
            | FixData::FixAll { .. } => return None,
        };
        Some(PreparedFix {
            label,
            edit,
            import,
        })
    }
}

fn validate_batch(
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
            validate_group(source, import, &group, &mut accepted);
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
    source: &FileValidator<'_>,
    import: Option<&TextEdit>,
    group: &[(usize, &TextEdit)],
    accepted: &mut [Option<Vec<TextEdit>>],
) {
    let mut pending = vec![group];
    while let Some(sites) = pending.pop() {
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
