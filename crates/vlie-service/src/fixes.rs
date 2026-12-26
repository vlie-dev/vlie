// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code actions (SPC-0370): the fixes the analysis's diagnostics offer, and
//! the edits that apply them.
//!
//! An action comes back with the data that names its fix and no edit, so
//! listing actions costs a search, and `compute_fix` computes the edit, as
//! a validated transaction (ADR-0454), when the editor applies one. The
//! service doesn't run the analysis, so each caller passes the diagnostics
//! that overlap the range it asks about. A refactoring can declare options,
//! whose answers its data carries to `compute_fix`.

use std::collections::BTreeMap;

use rowan::TextRange;
use smol_str::{SmolStr, format_smolstr};
use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_salsa::{Db, SourceFile};

mod batch;
mod compute;
mod correspond;
mod import;
mod level;
mod options;
mod organize;
mod quick;
mod registry;

pub use batch::{
    AnalyzedDiagnostics, FixedFile, FixpointOptions, FixpointResult, FixpointTarget, run_fixpoint,
    set_overlay,
};
pub use compute::{compute_fix, compute_fix_with_options};
use compute::{compute_with, quick_fix_allowed, quick_owner};
pub(crate) use import::lowered_expr_in_file;
pub use level::LanguageLevel;
use level::supports;
pub use options::{Answers, OptionKind, RefactoringOption, check_identifier};
pub use organize::organized_text;
use organize::{missing_imports, removable_imports};
pub use quick::{QuickFixContext, ResolvedFix, resolve_quick_fixes};
pub use registry::{FixRegistry, Listing, code_actions, code_actions_with_options};
use registry::{SourceContext, actions_of, quick_actions};

use crate::formatting::{FormatOptions, ImportLayout};
use crate::imports::{Changes, ImportBlock, organized_edit};
use crate::refactor::change_signature::MoveDirection;
use crate::symbol::SymbolId;
use crate::transaction::{RefactoringTransaction, TransactionError};

/// What kind of action a [`CodeAction`] is, which an editor filters by.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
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
    /// The canonical LSP/CLI kind name for this action kind.
    pub fn as_str(self) -> &'static str {
        match self {
            ActionKind::QuickFix => "quickfix",
            ActionKind::OrganizeImports => "source.organizeImports",
            ActionKind::FixAll => "source.fixAll",
            ActionKind::Extract => "refactor.extract",
            ActionKind::Inline => "refactor.inline",
            ActionKind::Rewrite => "refactor.rewrite",
            ActionKind::Move => "refactor.move",
        }
    }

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
#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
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
        /// The types to import, each the only candidate for a name the file
        /// doesn't resolve.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        add: Vec<SmolStr>,
        /// Whether the on-demand thresholds apply, which they do when no
        /// name stays unresolved.
        #[serde(default)]
        thresholds: bool,
    },
    /// Replace the on-demand import at `start..end` with the single imports
    /// the file uses from it.
    ExpandOnDemandImport {
        /// The declaration's start offset.
        start: u32,
        /// The declaration's end offset.
        end: u32,
    },
    /// Qualify the uses of the statically imported members that the import
    /// or use at `start..end` names.
    ExpandStaticImport {
        /// The first byte of the import declaration or use.
        start: u32,
        /// The offset past it.
        end: u32,
    },
    /// Put `text` in place of `start..end`, importing `import` if set.
    ReplaceText {
        /// The first byte of the replaced text.
        start: u32,
        /// The offset past the replaced text.
        end: u32,
        /// The text that replaces it.
        text: SmolStr,
        /// The type the new text names that the file must import.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        import: Option<SmolStr>,
    },
    /// A refactoring of a range that may need [`RefactoringOption`]s
    /// answered before it computes its edit.
    Refactoring {
        /// The identifier of the action, which its provider recognizes.
        action: SmolStr,
        /// The refactoring kind of the action.
        kind: ActionKind,
        /// The first byte of the refactored range.
        start: u32,
        /// The offset past the refactored range.
        end: u32,
        /// The answers to the options the provider declares.
        #[serde(default, skip_serializing_if = "Answers::is_empty")]
        options: Answers,
    },
    /// Extract the expression at the anchored range into a local variable.
    ExtractLocal {
        /// First byte of the expression.
        start: u32,
        /// Offset past the expression.
        end: u32,
        /// Hash of the selected source text.
        expression_hash: vlie_common::ContentHash,
        /// Whether to replace equivalent occurrences too.
        #[serde(default)]
        replace_all_occurrences: bool,
    },
    /// Remove a parameter its function never uses, with its arguments.
    RemoveParameter {
        /// The function.
        function: SymbolId,
        /// The parameter's place in the list, from zero.
        index: u32,
        /// The parameter's name.
        name: SmolStr,
    },
    /// Swap a parameter with its neighbor, and their arguments.
    MoveParameter {
        /// The function.
        function: SymbolId,
        /// The parameter's place in the list, from zero.
        index: u32,
        /// The parameter's name.
        name: SmolStr,
        /// The side of the neighbor.
        direction: MoveDirection,
    },
    /// Change the signature of a Java method or constructor across its
    /// override family and every call site.
    ChangeSignature {
        /// The target method or constructor.
        target: SymbolId,
        /// Caller-supplied option answers keyed by option name.
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        options: BTreeMap<SmolStr, SmolStr>,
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
            | FixData::RemoveImport { .. }
            | FixData::ReplaceText { .. } => ActionKind::QuickFix,
            FixData::AddOverride { .. }
            | FixData::ExpandOnDemandImport { .. }
            | FixData::ExpandStaticImport { .. }
            | FixData::RemoveParameter { .. }
            | FixData::MoveParameter { .. }
            | FixData::ChangeSignature { .. } => ActionKind::Rewrite,
            FixData::Refactoring { kind, .. } => *kind,
            FixData::ExtractLocal { .. } => ActionKind::Extract,
            FixData::OrganizeImports { .. } => ActionKind::OrganizeImports,
            FixData::FixAll { .. } => ActionKind::FixAll,
        }
    }

    /// The answers the fix carries, for a fix that can take options.
    pub fn answers(&self) -> Option<&Answers> {
        match self {
            FixData::Refactoring { options, .. } | FixData::ChangeSignature { options, .. } => {
                Some(options)
            }
            _ => None,
        }
    }

    /// Put `answers` in the fix, or do nothing for a fix that takes no
    /// option.
    pub fn set_answers(&mut self, answers: Answers) {
        match self {
            FixData::Refactoring { options, .. } | FixData::ChangeSignature { options, .. } => {
                *options = answers;
            }
            _ => {}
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
    /// The stable identifier of the kind of fix (REQ-0732), as
    /// [`FixProvider::id`] gives it. The diagnostic's position says where.
    pub id: SmolStr,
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
    /// The implementing type, by which the harness matches a registered
    /// provider to its fixtures.
    #[cfg(test)]
    fn type_name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }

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

    /// The inclusive lowest language level the provider supports, if bounded.
    fn min_level(&self) -> Option<LanguageLevel> {
        None
    }

    /// The inclusive highest language level the provider supports, if bounded.
    fn max_level(&self) -> Option<LanguageLevel> {
        None
    }

    /// Whether this provider owns the data of a quick fix prepared by the
    /// shared quick-fix edit engine. Each quick-fix variant has one owner
    /// in a registry, independent of language or level.
    fn handles_quick_fix(&self, _data: &FixData) -> bool {
        false
    }

    /// The stable identifier of the action `data` names, which this
    /// provider offered (REQ-0732): `<provider>` for a provider that
    /// offers one fix per diagnostic, and `<provider>:<variant>`
    /// otherwise. A release that changes one breaks its callers.
    fn id(&self, data: &FixData) -> SmolStr;

    /// The values the action `data` names needs from the user before
    /// [`compute`](Self::compute) can run, empty for data another provider
    /// offered and for an action that needs none. `compute` reads the
    /// answers from `data`, completed with the defaults and checked against
    /// each option's kind.
    fn options(&self, _db: &dyn Db, _file: SourceFile, _data: &FixData) -> Vec<RefactoringOption> {
        Vec::new()
    }

    /// Whether the action `data` names needs an interactive option prompt to
    /// produce a meaningful edit, such as when all defaults match the current
    /// declaration and running with defaults alone can only fail.
    fn requires_input_prompt(&self, _data: &FixData) -> bool {
        false
    }

    /// The actions a quick fix offers for `diagnostic` in `file`, each a
    /// title and its data.
    fn offer(
        &self,
        _context: &mut QuickFixContext<'_>,
        _diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        Vec::new()
    }

    /// The actions a source action offers for `file`, given every
    /// diagnostic the client was sent for it and, lazily, the file's
    /// import layout.
    fn offer_file(
        &self,
        _registry: &[&dyn FixProvider],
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

    /// The actions a refactoring offers for `range` of `file` when caller
    /// options are supplied (for example, `vlie refactor --option key=value`).
    fn offer_range_with_options(
        &self,
        db: &dyn Db,
        file: SourceFile,
        range: TextRange,
        _refactor_options: &[(String, String)],
    ) -> Vec<(String, FixData)> {
        self.offer_range(db, file, range)
    }

    /// The transaction for a source action or refactoring, or `None`
    /// for data another provider offered.
    fn compute(
        &self,
        _registry: &[&dyn FixProvider],
        _db: &dyn Db,
        _file: SourceFile,
        _data: &FixData,
        _options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        None
    }

    /// The transaction for a source action or refactoring with caller-supplied
    /// `key=value` options, or `None` for data another provider offered.
    fn compute_with_options(
        &self,
        registry: &[&dyn FixProvider],
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
        refactor_options: &[(String, String)],
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let result = self.compute(registry, db, file, data, options)?;
        if let Some((key, _)) = refactor_options.first() {
            return match result {
                Ok(_) => Some(Err(TransactionError::InvalidOption {
                    key: SmolStr::from(key),
                    reason: format!(
                        "refactoring `{}` does not accept option `{key}`",
                        self.id(data)
                    ),
                })),
                Err(err) => Some(Err(err)),
            };
        }
        Some(result)
    }
}

/// Every fix the server offers. Adding a fix adds one provider here.
static PROVIDERS: &[&dyn FixProvider] = &[
    &AddImport,
    &RemoveImport,
    &OrganizeImports,
    &FixAll,
    &crate::add_override::AddOverride,
    &crate::replace_text::ReplaceText,
    &crate::imports::expand::ExpandOnDemandImport,
    &crate::imports::expand::ExpandStaticImport,
    &crate::refactor::ExtractLocal,
    &crate::refactor::RemoveParameter,
    &crate::refactor::MoveParameter,
    &crate::refactor::ChangeSignature,
];

/// The ranges of the imports the unused-import diagnostics of `shown`
/// report.
fn unused_imports(shown: &[Diagnostic]) -> Vec<(u32, u32)> {
    shown
        .iter()
        .filter(|d| RemoveImport.codes().contains(&d.kind))
        .map(|d| (d.range.start().into(), d.range.end().into()))
        .collect()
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

/// Import a type an unresolved name names (REQ-8770), in Java and Kotlin.
struct AddImport;

impl FixProvider for AddImport {
    fn handles_quick_fix(&self, data: &FixData) -> bool {
        matches!(
            data,
            FixData::AddImport { .. } | FixData::QualifyName { .. }
        )
    }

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

    fn id(&self, data: &FixData) -> SmolStr {
        match data {
            FixData::AddImport { fqn } => format_smolstr!("add-import:{fqn}"),
            FixData::QualifyName { fqn, .. } => format_smolstr!("add-import:qualify:{fqn}"),
            _ => SmolStr::new_static("add-import"),
        }
    }

    fn offer(
        &self,
        context: &mut QuickFixContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        // An unresolved qualifier such as `Paths` in `Paths.get()` names a
        // type an import brings in; a dotted one is a package path.
        let Some(name) = diagnostic.args.first().filter(|name| !name.contains('.')) else {
            return Vec::new();
        };
        let (db, file) = context.file();
        let qualify_range = {
            let content = file.content(db);
            let start: usize = diagnostic.range.start().into();
            let end: usize = diagnostic.range.end().into();
            if content.get(start..end) == Some(name.as_str()) {
                diagnostic.range
            } else if content
                .get(start..end)
                .is_some_and(|slice| slice.starts_with(name.as_str()))
            {
                TextRange::new(
                    diagnostic.range.start(),
                    diagnostic.range.start() + rowan::TextSize::of(name.as_str()),
                )
            } else {
                diagnostic.range
            }
        };
        context
            .choices(diagnostic, name)
            .iter()
            .map(|(fqn, qualify)| {
                if *qualify {
                    let title = format!("Qualify as '{fqn}'");
                    let fix = FixData::QualifyName {
                        fqn: fqn.clone(),
                        start: qualify_range.start().into(),
                        end: qualify_range.end().into(),
                    };
                    (title, fix)
                } else {
                    (
                        format!("Import '{fqn}'"),
                        FixData::AddImport { fqn: fqn.clone() },
                    )
                }
            })
            .collect()
    }
}

/// Remove an import nothing uses, in Java (J50001, REQ-8771) and Kotlin
/// (K50001, REQ-9930).
struct RemoveImport;

impl FixProvider for RemoveImport {
    fn handles_quick_fix(&self, data: &FixData) -> bool {
        matches!(data, FixData::RemoveImport { .. })
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnusedImport, DiagnosticKind::KUnusedImport]
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("remove-import")
    }

    fn offer(
        &self,
        _: &mut QuickFixContext<'_>,
        diagnostic: &Diagnostic,
    ) -> Vec<(String, FixData)> {
        let path = diagnostic.args.first().cloned().unwrap_or_default();
        vec![(
            format!("Remove unused import '{path}'"),
            FixData::RemoveImport {
                start: diagnostic.range.start().into(),
                end: diagnostic.range.end().into(),
            },
        )]
    }
}

/// Organize the import block, remove its unused imports (REQ-9931) and, in
/// Java, add the unambiguous missing ones and apply the on-demand
/// thresholds.
struct OrganizeImports;

impl FixProvider for OrganizeImports {
    fn kind(&self) -> ActionKind {
        ActionKind::OrganizeImports
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java, Language::Kotlin, Language::KotlinScript]
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("organize-imports")
    }

    fn offer_file(
        &self,
        _registry: &[&dyn FixProvider],
        db: &dyn Db,
        file: SourceFile,
        shown: &[Diagnostic],
        layout: &dyn Fn() -> ImportLayout,
    ) -> Vec<(String, FixData)> {
        let block = ImportBlock::of(db, file);
        let remove = removable_imports(shown);
        let missing = missing_imports(db, file, &block, shown);
        let changes = Changes {
            remove: &indices(&block, &remove),
            add: &missing.add,
            thresholds: missing.complete,
        };
        // An organized block offers nothing, because an editor runs this on
        // every save.
        match organized_edit(db, file, &block, &changes, layout()) {
            Some(_) => vec![(
                "Organize imports".to_owned(),
                FixData::OrganizeImports {
                    remove,
                    add: missing.add,
                    thresholds: missing.complete,
                },
            )],
            None => Vec::new(),
        }
    }

    fn compute(
        &self,
        _registry: &[&dyn FixProvider],
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let FixData::OrganizeImports {
            remove,
            add,
            thresholds,
        } = data
        else {
            return None;
        };
        let block = ImportBlock::of(db, file);
        let changes = Changes {
            remove: &indices(&block, remove),
            add,
            thresholds: *thresholds,
        };
        let edit = organized_edit(db, file, &block, &changes, options.imports);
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

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("fix-all")
    }

    fn offer_file(
        &self,
        registry: &[&dyn FixProvider],
        db: &dyn Db,
        file: SourceFile,
        shown: &[Diagnostic],
        _layout: &dyn Fn() -> ImportLayout,
    ) -> Vec<(String, FixData)> {
        let fixes = batch::sole_fixes(registry, db, file, shown);
        if fixes.is_empty() {
            return Vec::new();
        }
        vec![("Fix all".to_owned(), FixData::FixAll { fixes })]
    }

    fn compute(
        &self,
        registry: &[&dyn FixProvider],
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let FixData::FixAll { fixes } = data else {
            return None;
        };
        Some(batch::compute(registry, db, file, fixes, options))
    }
}

/// The qualified names of the types named `name` that `file` can import.
#[cfg(test)]
fn import_candidates(db: &dyn Db, file: SourceFile, name: &str) -> Vec<SmolStr> {
    let kind = if file.language(db).is_kotlin() {
        DiagnosticKind::KUnresolvedTypeRef
    } else {
        DiagnosticKind::UnresolvedTypeRef
    };
    import::import_candidates(db, file, None, kind, TextRange::default(), name)
        .into_iter()
        .map(|candidate| candidate.fqn)
        .collect()
}

#[cfg(test)]
mod harness;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod options_tests;
#[cfg(test)]
mod tests;
