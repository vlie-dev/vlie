// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code actions (SPC-0370): the fixes the analysis's diagnostics offer, and
//! the edits that apply them.
//!
//! An action comes back with the data that names its fix and no edit, so
//! listing actions costs a search, and `compute_fix` computes the edit, as
//! a validated transaction (ADR-0454), when the editor applies one. The
//! service doesn't run the analysis, so each caller passes the diagnostics
//! that overlap the range it asks about.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_salsa::{Db, SourceFile};

use crate::formatting::{FormatOptions, ImportLayout};
use crate::importable;
use crate::imports::{ImportBlock, declares_top_level};
use crate::symbol::SymbolId;
use crate::transaction::{RefactoringTransaction, TransactionError};

/// What kind of action a [`CodeAction`] is, which an editor filters by.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ActionKind {
    /// A fix for the diagnostic it's offered for, `quickfix`.
    QuickFix,
    /// Organize the file's import block, `source.organizeImports`
    /// (REQ-9931).
    OrganizeImports,
    /// Apply every fix that needs no choice, `source.fixAll` (REQ-9932).
    FixAll,
    /// Move code into a new declaration, `refactor.extract`, such as
    /// extract interface (#787).
    Extract,
    /// Replace a use with what it names, `refactor.inline` (#778).
    Inline,
    /// Rewrite code in place, `refactor.rewrite`, such as a change of
    /// signature (#788).
    Rewrite,
    /// Move a declaration elsewhere, `refactor.move`, such as a type to its
    /// own file (#789).
    Move,
}

impl ActionKind {
    /// Whether its actions are refactorings, whose edit an editor groups as
    /// one undoable change (REQ-9872), offered for a selection rather than
    /// a diagnostic or a whole file.
    pub fn is_refactoring(self) -> bool {
        matches!(
            self,
            ActionKind::Extract | ActionKind::Inline | ActionKind::Rewrite | ActionKind::Move
        )
    }
}

/// The fix an action applies, as the editor hands it back to resolve.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "fix", rename_all = "camelCase")]
pub enum FixData {
    /// Import the type `fqn`.
    AddImport {
        /// The qualified name of the type to import.
        fqn: SmolStr,
    },
    /// Replace the simple name at the use site with the candidate's qualified name.
    QualifyName {
        /// The type to name.
        fqn: SmolStr,
        /// The first byte of the name.
        start: u32,
        /// The offset past the name.
        end: u32,
    },
    /// Annotate a Java method that overrides a supertype method.
    AddOverride {
        /// The declaring type and erased method signature.
        method: SymbolId,
    },
    /// Delete the import declaration at `start..end`, with its line.
    RemoveImport {
        /// The declaration's start offset.
        start: u32,
        /// The declaration's end offset.
        end: u32,
    },
    /// Organize the import block, dropping the imports at the ranges
    /// `remove`, which the unused-import diagnostics report.
    OrganizeImports {
        /// The unused imports' ranges, as start and end offsets.
        remove: Vec<(u32, u32)>,
    },
    /// Apply `fixes`, each its diagnostic's only fix, as one transaction.
    FixAll {
        /// The fixes, in their diagnostics' order.
        fixes: Vec<FixData>,
    },
}

impl FixData {
    /// The kind of the action that offers it.
    pub fn kind(&self) -> ActionKind {
        match self {
            FixData::AddImport { .. }
            | FixData::QualifyName { .. }
            | FixData::RemoveImport { .. } => ActionKind::QuickFix,
            FixData::AddOverride { .. } => ActionKind::Rewrite,
            FixData::OrganizeImports { .. } => ActionKind::OrganizeImports,
            FixData::FixAll { .. } => ActionKind::FixAll,
        }
    }
}

/// A diagnostic's place among equal reports in the entire document.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ActionAnchor {
    /// The server diagnostic code.
    pub code: SmolStr,
    /// Message arguments before rendering.
    pub args: Vec<SmolStr>,
    /// Zero-based index among diagnostics with this code and arguments.
    pub ordinal: u32,
    /// Size of that group when the action was offered.
    pub count: u32,
}

impl ActionAnchor {
    /// Find the same occurrence only when the group size is unchanged.
    pub fn locate<'a>(&self, all: &'a [Diagnostic]) -> Option<&'a Diagnostic> {
        let mut matches = all
            .iter()
            .filter(|d| d.code() == self.code.as_str() && d.args.as_ref() == self.args.as_slice());
        if matches.clone().count() != self.count as usize {
            return None;
        }
        matches.nth(self.ordinal as usize)
    }
}

/// One action the editor can offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeAction {
    /// The title the editor shows.
    pub title: String,
    /// What kind of action it is.
    pub kind: ActionKind,
    /// The index, in the diagnostics passed in, of the one this fixes.
    pub diagnostic: Option<usize>,
    /// Whether it's its diagnostic's only fix, which an editor may apply
    /// from one keystroke (REQ-9933).
    pub preferred: bool,
    /// The fix, which [`compute_fix`] turns into a transaction.
    pub data: FixData,
}

/// One fix: its kind, the diagnostic codes a quick fix fixes in the
/// languages it serves, the actions it offers, and the transaction it
/// computes when the editor applies one (SPC-0370, ADR-0459, ADR-0465).
/// Offering is cheap, a title and the data that names the fix; computing
/// runs only on resolve.
pub trait FixProvider: Sync {
    /// Its kind; a quick fix offers for one diagnostic, a source action
    /// for the whole file, and a refactoring for the requested range.
    fn kind(&self) -> ActionKind {
        ActionKind::QuickFix
    }

    /// The codes a quick fix fixes.
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[]
    }

    /// The languages it serves; a fix for one language's code has a
    /// counterpart for the other's wherever both have the construct
    /// (REQ-9930).
    fn languages(&self) -> &'static [Language];

    /// The actions a quick fix offers for `diagnostic` in `file`, each a
    /// title and its data.
    fn offer(
        &self,
        _db: &dyn Db,
        _file: SourceFile,
        _diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        Vec::new()
    }

    /// The actions a source action offers for `file`, given every
    /// diagnostic the client was sent for it and, lazily, the file's
    /// import layout.
    fn offer_file(
        &self,
        _db: &dyn Db,
        _file: SourceFile,
        _shown: &[Diagnostic],
        _layout: &dyn Fn() -> ImportLayout,
    ) -> Vec<(String, FixData)> {
        Vec::new()
    }

    /// The actions a refactoring offers for `range` of `file`, the
    /// selection or, when empty, the cursor.
    fn offer_range(
        &self,
        _db: &dyn Db,
        _file: SourceFile,
        _range: TextRange,
    ) -> Vec<(String, FixData)> {
        Vec::new()
    }

    /// The transaction applying `data` to `file`, or `None` for data
    /// another provider offered.
    fn compute(
        &self,
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>>;
}

/// Every fix the server offers. Adding a fix adds one provider here.
static PROVIDERS: &[&dyn FixProvider] = &[
    &AddImport,
    &RemoveImport,
    &OrganizeImports,
    &FixAll,
    &crate::add_override::AddOverride,
];

/// The kinds the registry's providers offer, once each in registry order,
/// which the editor server registers, so a new provider's kind is
/// registered with it.
pub fn offered_kinds() -> Vec<ActionKind> {
    let mut kinds = Vec::new();
    for provider in PROVIDERS {
        if !kinds.contains(&provider.kind()) {
            kinds.push(provider.kind());
        }
    }
    kinds
}

/// The actions `file` offers whose kind `wanted` accepts: the quick fixes
/// of `diagnostics`, in their order, each listing its candidates in name
/// order (REQ-8756, REQ-1465), then the source actions over `shown`, every
/// diagnostic the client was sent for the file, then the refactorings of
/// `range`, when the request has one. The caller passes the diagnostics
/// the client was sent, so a code the configuration turns off offers
/// nothing (REQ-9925). `layout` gives the file's import layout, which only
/// a source action that orders imports calls (REQ-3313).
pub fn code_actions(
    db: &dyn Db,
    file: SourceFile,
    range: Option<TextRange>,
    diagnostics: &[Diagnostic],
    shown: &[Diagnostic],
    wanted: &dyn Fn(ActionKind) -> bool,
    layout: &dyn Fn() -> ImportLayout,
) -> Vec<CodeAction> {
    if !crate::semantic(db) {
        return Vec::new();
    }
    let source = SourceContext { shown, layout };
    actions_of(PROVIDERS, db, file, range, diagnostics, &source, wanted)
}

/// What a source action reads besides the file: every diagnostic the client
/// was sent for it and, lazily, its import layout.
struct SourceContext<'a> {
    shown: &'a [Diagnostic],
    layout: &'a dyn Fn() -> ImportLayout,
}

fn actions_of(
    registry: &[&dyn FixProvider],
    db: &dyn Db,
    file: SourceFile,
    range: Option<TextRange>,
    diagnostics: &[Diagnostic],
    source: &SourceContext<'_>,
    wanted: &dyn Fn(ActionKind) -> bool,
) -> Vec<CodeAction> {
    let language = file.language(db);
    let serves = |provider: &&&dyn FixProvider| {
        wanted(provider.kind()) && provider.languages().contains(&language)
    };
    let mut actions = Vec::new();
    for (index, diagnostic) in diagnostics.iter().enumerate() {
        let start = actions.len();
        let providers = registry.iter().filter(serves).filter(|provider| {
            provider.kind() == ActionKind::QuickFix && provider.codes().contains(&diagnostic.kind)
        });
        for provider in providers {
            let offer = || provider.offer(db, file, diagnostic);
            for (title, data) in offered(offer, diagnostic.code()) {
                actions.push(CodeAction {
                    title,
                    kind: ActionKind::QuickFix,
                    diagnostic: Some(index),
                    preferred: false,
                    data,
                });
            }
        }
        if actions.len() == start + 1 {
            actions[start].preferred = true;
        }
    }
    let sources = registry
        .iter()
        .filter(serves)
        .filter(|provider| provider.kind() != ActionKind::QuickFix)
        .filter(|provider| !provider.kind().is_refactoring());
    for provider in sources {
        let offer = || provider.offer_file(db, file, source.shown, source.layout);
        for (title, data) in offered(offer, "source action") {
            actions.push(CodeAction {
                title,
                kind: provider.kind(),
                diagnostic: None,
                preferred: false,
                data,
            });
        }
    }
    let refactorings = registry
        .iter()
        .filter(serves)
        .filter(|provider| provider.kind().is_refactoring());
    for provider in refactorings {
        let Some(range) = range else {
            break;
        };
        let offer = || provider.offer_range(db, file, range);
        for (title, data) in offered(offer, "refactoring") {
            actions.push(CodeAction {
                title,
                kind: provider.kind(),
                diagnostic: None,
                preferred: false,
                data,
            });
        }
    }
    actions
}

/// What `offer` offers, or nothing when it panics, which is logged so the
/// other providers still offer theirs (REQ-1460). A cancellation unwinds
/// on, because it cancels the whole request.
fn offered(offer: impl FnOnce() -> Vec<(String, FixData)>, what: &str) -> Vec<(String, FixData)> {
    match vlie_common::isolation::catch(std::panic::AssertUnwindSafe(offer)) {
        Ok(offered) => offered,
        Err(payload) if payload.is::<salsa::Cancelled>() => std::panic::resume_unwind(payload),
        Err(_) => {
            tracing::warn!(code = what, "a fix provider panicked and was skipped");
            Vec::new()
        }
    }
}

/// The only fix each of `shown` offers, for the diagnostics that offer
/// exactly one, which needs no choice from the user (REQ-9932).
fn sole_fixes(db: &dyn Db, file: SourceFile, shown: &[Diagnostic]) -> Vec<FixData> {
    let quick_fix = |kind| kind == ActionKind::QuickFix;
    // Quick fixes order no imports, so no layout is read.
    let source = SourceContext {
        shown: &[],
        layout: &ImportLayout::default,
    };
    actions_of(PROVIDERS, db, file, None, shown, &source, &quick_fix)
        .into_iter()
        .filter(|action| action.preferred)
        .map(|action| action.data)
        .collect()
}

/// The ranges of the imports the unused-import diagnostics of `shown`
/// report.
fn unused_imports(shown: &[Diagnostic]) -> Vec<(u32, u32)> {
    shown
        .iter()
        .filter(|d| RemoveImport.codes().contains(&d.kind))
        .map(|d| (d.range.start().into(), d.range.end().into()))
        .collect()
}

/// The unused imports organizing may remove. A file with an unresolved name
/// keeps every import, because the import that would resolve the name may be
/// the one the file lost, and the analysis can't tell it from an unused one.
fn removable_imports(shown: &[Diagnostic]) -> Vec<(u32, u32)> {
    if shown.iter().any(|d| AddImport.codes().contains(&d.kind)) {
        return Vec::new();
    }
    unused_imports(shown)
}

/// The text of `file` with its import block organized, laid out by
/// `options`, or `None` when the block is organized already or the file
/// can't be organized. `shown` holds the diagnostics of `file` (REQ-9931).
pub fn organized_text(
    db: &dyn Db,
    file: SourceFile,
    shown: &[Diagnostic],
    options: &FormatOptions,
) -> Option<String> {
    let layout = || options.imports;
    let actions = code_actions(
        db,
        file,
        None,
        &[],
        shown,
        &|kind| kind == ActionKind::OrganizeImports,
        &layout,
    );
    let action = actions.first()?;
    let transaction = compute_fix(db, file, &action.data, options).ok()?;
    let edits = &transaction.file_edits.first()?.edits;
    Some(crate::transaction::apply(file.content(db), edits))
}

/// The indices, in `block`, of the imports at `ranges`.
fn indices(block: &ImportBlock, ranges: &[(u32, u32)]) -> Vec<usize> {
    ranges
        .iter()
        .filter(|(start, end)| start <= end)
        .filter_map(|&(start, end)| block.at(TextRange::new(start.into(), end.into())))
        .collect()
}

/// The transaction titled `label` that makes `edit` to `file`, normalizing
/// generated edits through `vlie-formatter` (`SPC-0370`, `SPC-0340`), or a
/// stale content error when there's no edit to make.
fn transaction_of(
    db: &dyn Db,
    file: SourceFile,
    label: &str,
    edit: Option<(TextRange, String)>,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let id = file.file_id(db);
    let (range, text) = edit.ok_or(TransactionError::StaleContent(id))?;
    let (range, text) = crate::formatting::normalize_generated_edit(
        file.content(db),
        range,
        text,
        file.language(db),
        options,
    );
    let mut transaction = RefactoringTransaction::new(label);
    transaction.edit(db, id, range, text)?;
    transaction.validate(db)
}

/// The transaction that applies the fix `data` to `file`, validated
/// against its current text (ADR-0454). Generated text follows `options`,
/// the settings resolved for `file`.
pub fn compute_fix(
    db: &dyn Db,
    file: SourceFile,
    data: &FixData,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    compute_with(PROVIDERS, db, file, data, options)
}

/// [`compute_fix`] over `providers`.
fn compute_with(
    providers: &[&dyn FixProvider],
    db: &dyn Db,
    file: SourceFile,
    data: &FixData,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    providers
        .iter()
        .find_map(|provider| provider.compute(db, file, data, options))
        .unwrap_or(Err(TransactionError::StaleContent(file.file_id(db))))
}

/// Import a type an unresolved name names (REQ-8770), in Java and Kotlin.
struct AddImport;

impl FixProvider for AddImport {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::UnresolvedName,
            DiagnosticKind::UnresolvedTypeRef,
            DiagnosticKind::UnresolvedQualifierSegment,
            DiagnosticKind::KUnresolvedTypeRef,
            DiagnosticKind::KUnresolvedReference,
        ]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    }

    fn offer(
        &self,
        db: &dyn Db,
        file: SourceFile,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        // An unresolved qualifier such as `Paths` in `Paths.get()` names a
        // type an import brings in; a dotted one is a package path.
        let Some(name) = diagnostic.args.first().filter(|name| !name.contains('.')) else {
            return Vec::new();
        };
        let candidates = import_candidates(db, file, name);
        if candidates.is_empty() {
            return Vec::new();
        }
        let block = ImportBlock::of(db, file);
        let local = declares_top_level(db, file, name);
        candidates
            .into_iter()
            .map(|fqn| {
                if local || block.conflicting(name, &fqn).is_some() {
                    let title = format!("Qualify as '{fqn}'");
                    let fix = FixData::QualifyName {
                        fqn,
                        start: diagnostic.range.start().into(),
                        end: diagnostic.range.end().into(),
                    };
                    (title, fix)
                } else {
                    (format!("Import '{fqn}'"), FixData::AddImport { fqn })
                }
            })
            .collect()
    }

    fn compute(
        &self,
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        match data {
            FixData::AddImport { fqn } => Some(crate::import_transaction(db, file, fqn, options)),
            FixData::QualifyName { fqn, start, end } => {
                let edit = fqn.rsplit_once('.').and_then(|(_, name)| {
                    let site = file.content(db).get(*start as usize..*end as usize)?;
                    (site == name && !site.is_empty()).then(|| {
                        (
                            TextRange::new((*start).into(), (*end).into()),
                            fqn.to_string(),
                        )
                    })
                });
                Some(transaction_of(db, file, "Qualify name", edit, options))
            }
            _ => None,
        }
    }
}

/// Remove an import nothing uses (REQ-8771). Java only until Kotlin reports
/// its unused imports, K50001 (ADR-0464).
struct RemoveImport;

impl FixProvider for RemoveImport {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnusedImport]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn offer(&self, _: &dyn Db, _: SourceFile, diagnostic: &Diagnostic) -> Vec<(String, FixData)> {
        let path = diagnostic.args.first().cloned().unwrap_or_default();
        vec![(
            format!("Remove unused import '{path}'"),
            FixData::RemoveImport {
                start: diagnostic.range.start().into(),
                end: diagnostic.range.end().into(),
            },
        )]
    }

    fn compute(
        &self,
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let FixData::RemoveImport { start, end } = data else {
            return None;
        };
        let block = ImportBlock::of(db, file);
        let edit = (*start <= *end)
            .then(|| TextRange::new((*start).into(), (*end).into()))
            .and_then(|range| block.at(range))
            .and_then(|i| block.edit(file.content(db), &[i], &[], options.imports));
        Some(transaction_of(
            db,
            file,
            "Remove unused import",
            edit,
            options,
        ))
    }
}

/// Organize the import block (REQ-9931), in Java and Kotlin; a Kotlin
/// file's unused imports join once K50001 reports them (BUG-0830).
struct OrganizeImports;

impl FixProvider for OrganizeImports {
    fn kind(&self) -> ActionKind {
        ActionKind::OrganizeImports
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    }

    fn offer_file(
        &self,
        db: &dyn Db,
        file: SourceFile,
        shown: &[Diagnostic],
        layout: &dyn Fn() -> ImportLayout,
    ) -> Vec<(String, FixData)> {
        let block = ImportBlock::of(db, file);
        let remove = removable_imports(shown);
        // An organized block offers nothing, because an editor runs this on
        // every save.
        match block.organize(file.content(db), &indices(&block, &remove), layout()) {
            Some(_) => vec![(
                "Organize imports".to_owned(),
                FixData::OrganizeImports { remove },
            )],
            None => Vec::new(),
        }
    }

    fn compute(
        &self,
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let FixData::OrganizeImports { remove } = data else {
            return None;
        };
        let block = ImportBlock::of(db, file);
        let edit = block.organize(file.content(db), &indices(&block, remove), options.imports);
        Some(transaction_of(db, file, "Organize imports", edit, options))
    }
}

/// Apply sole quick fixes together, coalescing import changes before adding site edits.
struct FixAll;

impl FixProvider for FixAll {
    fn kind(&self) -> ActionKind {
        ActionKind::FixAll
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    }

    fn offer_file(
        &self,
        db: &dyn Db,
        file: SourceFile,
        shown: &[Diagnostic],
        _layout: &dyn Fn() -> ImportLayout,
    ) -> Vec<(String, FixData)> {
        let fixes = sole_fixes(db, file, shown);
        if fixes.is_empty() {
            return Vec::new();
        }
        vec![("Fix all".to_owned(), FixData::FixAll { fixes })]
    }

    fn compute(
        &self,
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let FixData::FixAll { fixes } = data else {
            return None;
        };
        Some(batch(db, file, fixes, options))
    }
}

fn batch(
    db: &dyn Db,
    file: SourceFile,
    fixes: &[FixData],
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let id = file.file_id(db);
    let mut transaction = RefactoringTransaction::new("Fix all");
    let mut remove = Vec::new();
    let mut add = Vec::new();
    let mut sites = Vec::new();
    for fix in fixes {
        match fix {
            FixData::AddImport { fqn } => add.push(fqn.clone()),
            FixData::RemoveImport { start, end } => remove.push((*start, *end)),
            FixData::QualifyName { .. } => sites.push(fix),
            // Only quick fixes can be part of a diagnostic batch.
            FixData::OrganizeImports { .. }
            | FixData::FixAll { .. }
            | FixData::AddOverride { .. } => return Err(TransactionError::StaleContent(id)),
        }
    }
    if !add.is_empty() || !remove.is_empty() {
        let block = ImportBlock::of(db, file);
        if let Some((range, text)) = block.edit(
            file.content(db),
            &indices(&block, &remove),
            &add,
            options.imports,
        ) {
            let (range, text) = crate::formatting::normalize_generated_edit(
                file.content(db),
                range,
                text,
                file.language(db),
                options,
            );
            transaction.edit(db, id, range, text)?;
        }
    }
    for site in sites {
        let mut candidate = compute_fix(db, file, site, options)?;
        let [change] = candidate.file_edits.as_mut_slice() else {
            return Err(TransactionError::StaleContent(id));
        };
        if change.file != id
            || !candidate.creates.is_empty()
            || !candidate.deletes.is_empty()
            || !candidate.moves.is_empty()
        {
            return Err(TransactionError::StaleContent(id));
        }
        if let Some(accepted) = transaction.file_edits.first_mut() {
            if !change
                .edits
                .iter()
                .any(|edit| accepted.edits.iter().any(|e| e.overlaps(edit)))
            {
                accepted.edits.append(&mut change.edits);
            }
        } else {
            transaction.file_edits = candidate.file_edits;
        }
    }
    if transaction.is_empty() {
        return Err(TransactionError::StaleContent(id));
    }
    transaction.validate(db)
}

/// The qualified names of the types named `name` that `file` can import,
/// top-level and member types (REQ-9334), in the workspace and on the
/// classpath, sorted and without repeats. A top-level type of `file`'s own
/// package needs no import, and a type of the unnamed package can't have
/// one (JLS 7.5).
fn import_candidates(db: &dyn Db, file: SourceFile, name: &str) -> Vec<SmolStr> {
    let own_package = crate::navigation::file_package(db, file);
    let mut found: Vec<SmolStr> = Vec::new();
    for symbol in crate::workspace_symbols::workspace_types(db) {
        if symbol.name != name {
            continue;
        }
        let Some(source) = db.lookup_file(symbol.file) else {
            continue;
        };
        // A top-level type's container is its package.
        let package = crate::navigation::file_package(db, source);
        let top_level = symbol.container == package;
        if package.is_empty()
            || (top_level && package == own_package)
            || !importable::workspace_type_is_importable(db, file, symbol, &package)
        {
            continue;
        }
        found.push(format!("{}.{name}", symbol.container).into());
    }
    let classpath = importable::classpath_types(db);
    let start = classpath.partition_point(|ty| ty.simple.as_str() < name);
    for ty in classpath[start..].iter().take_while(|ty| ty.simple == name) {
        if ty.package.is_empty() || (ty.is_top_level() && ty.package == own_package) {
            continue;
        }
        if importable::classpath_type_is_nameable(db, file, &ty.fqn) {
            found.push(ty.fqn.clone());
        }
    }
    found.sort();
    found.dedup();
    found
}

#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod tests;
