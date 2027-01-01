// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code-action and refactoring provider contracts shared by edit providers,
//! signature refactorings, extract refactorings, and the fix registry.

use std::cell::OnceCell;
use std::collections::BTreeMap;

use rowan::TextRange;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{ExprId, FunctionLoc};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, VlieDatabase};

pub mod level;
pub mod options;

pub use level::{LanguageLevel, supports};
pub use options::{Answers, OptionKind, RefactoringOption, check_identifier, checked};

use crate::formatting::{FormatOptions, ImportLayout};
use crate::imports::{ImportBlock, declares_type};
use crate::symbol::SymbolId;
use crate::transaction::{RefactoringTransaction, TransactionError};

/// Why the parameters or signature of a function stay as they are.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The declaration or a call has a syntax error.
    #[error("the code has a syntax error")]
    SyntaxError,
    /// The function is declared in generated source or by a plugin.
    #[error("the function is generated")]
    Generated,
    /// A launcher or the Java runtime calls the function.
    #[error("the runtime calls the function by its name and parameters")]
    EntryPoint,
    /// Native code implements the function.
    #[error("native code implements the function")]
    Native,
    /// The function is an `expect` or an `actual`.
    #[error("an `expect` function and its `actual` functions share their parameters")]
    ExpectActual,
    /// An operator or infix call passes the arguments.
    #[error("an operator or infix function has fixed parameters")]
    Convention,
    /// The function has a context parameter.
    #[error("the function has a context parameter")]
    ContextParameter,
    /// The inserted parameter would duplicate an existing parameter name.
    #[error("the function already has a parameter with that name")]
    DuplicateParameter,
    /// Only a Kotlin function can declare a default value.
    #[error("only a Kotlin function takes a parameter with a default value")]
    NotKotlin,
    /// The inserted parameter's index is past the end of the list.
    #[error("the function has too few parameters for that position")]
    ParameterPosition,
    /// The inserted parameter gives no default expression.
    #[error("the added parameter needs a default value")]
    MissingDefault,
    /// Kotlin rejects the inserted parameter's default expression, or its type
    /// can't be told from the source.
    #[error("the added parameter can't have that default value: {0}")]
    InvalidDefault(SmolStr),
    /// An omitted default cannot be expressed as a Java constant.
    #[error("a Java call needs a default value that cannot be written as a constant")]
    DefaultValue,
    /// A default would read its own parameter or one after it.
    #[error("a default value depends on a parameter that would come after it")]
    DefaultDependency,
    /// Removing an omitted argument would skip evaluation of its default.
    #[error("removing the parameter would skip a default value's effects")]
    DefaultEffect,
    /// The function overrides or implements another, or the other way round.
    #[error("the function overrides or implements another one, or is overridden")]
    Overrides,
    /// A supertype that doesn't resolve can declare the function.
    #[error("a supertype of the function's class doesn't resolve")]
    UnknownSupertype,
    /// A lambda can implement the function.
    #[error("a lambda can implement the function")]
    Lambda,
    /// The function has no body to read the parameter in.
    #[error("the function has no body")]
    NoBody,
    /// The function uses the parameter.
    #[error("the function uses the parameter")]
    Used,
    /// The parameter decides a type argument of a call.
    #[error("the parameter's type decides a type argument of the function")]
    TypeArgument,
    /// A `vararg` parameter keeps its place.
    #[error("a parameter can't move past a `vararg` parameter")]
    Vararg,
    /// A method reference or another use passes no arguments.
    #[error("a use of the function isn't a call, such as a method reference")]
    NotACall,
    /// Generated source calls the function.
    #[error("generated code calls the function")]
    GeneratedCall,
    /// The arguments of a call don't fit the parameters.
    #[error("the arguments of a call don't match the parameters")]
    ArgumentMismatch,
    /// The meaning of a call isn't known.
    #[error("a call doesn't resolve")]
    UnresolvedCall,
    /// An argument has side effects and can't be a statement.
    #[error("an argument with side effects can't stand as a statement")]
    NoStatement,
    /// The call has no place for a statement before it.
    #[error("an argument has side effects, and no statement can go before its call")]
    NoStatementBefore,
    /// The rewrite would change the order of side effects.
    #[error("the arguments of a call would be evaluated in another order")]
    EvaluationOrder,
    /// A name can't be given to an argument of a call.
    #[error("the arguments of a call can't be named")]
    Unnameable,
    /// The inserted parameter would capture a name in the declaration.
    #[error("the added parameter would shadow an existing name")]
    Shadowing,
    /// Another declaration has the new signature.
    #[error("another declaration has the new parameters")]
    SignatureTaken,
    /// The function would override or be overridden.
    #[error("the function would override or be overridden by another one")]
    WouldOverride,
    /// A call could mean another overload.
    #[error("a call could mean another overload of `{0}`")]
    OtherOverload(SmolStr),
    /// A member of the override family is outside workspace sources.
    #[error("an overridden or overriding method is outside workspace sources")]
    LibraryMember,
    /// A method or callable reference would change its functional shape.
    #[error("a method or callable reference would change its signature")]
    MethodReference,
    /// A caller-supplied refactoring option is invalid.
    #[error("invalid signature option: {0}")]
    InvalidOption(SmolStr),
    /// The requested access modifier is illegal for this declaration or family.
    #[error("the requested access modifier is not allowed for this method")]
    InvalidAccess,
    /// A semantic type needed for a generated declaration or local cannot be written.
    #[error("a required type cannot be written in this scope")]
    UnrepresentableType,
    /// The requested signature is identical to the current signature.
    #[error("the new signature matches the current signature")]
    NoChange,
    /// A caller does not catch or declare a newly added checked exception.
    #[error("a caller does not handle newly added checked exception `{0}`")]
    UnhandledException(SmolStr),
}

/// The side a parameter moves to.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MoveDirection {
    /// Before its left neighbor.
    Left,
    /// After its right neighbor.
    Right,
}

/// What kind of action a [`CodeAction`] is, which an editor filters by.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CodeActionKind {
    /// A fix for the diagnostic it's offered for, `quickfix`.
    QuickFix,
    /// Organize the file's import block, `source.organizeImports` (REQ-9931).
    OrganizeImports,
    /// Apply every fix that needs no choice, `source.fixAll` (REQ-9932).
    FixAll,
    /// Move code into a new declaration, `refactor.extract`.
    Extract,
    /// Replace a use with what it names, `refactor.inline`.
    Inline,
    /// Rewrite code in place, `refactor.rewrite`.
    Rewrite,
    /// Move a declaration elsewhere, `refactor.move`.
    Move,
}

impl CodeActionKind {
    /// The canonical LSP/CLI kind name for this action kind.
    pub fn as_str(self) -> &'static str {
        match self {
            CodeActionKind::QuickFix => "quickfix",
            CodeActionKind::OrganizeImports => "source.organizeImports",
            CodeActionKind::FixAll => "source.fixAll",
            CodeActionKind::Extract => "refactor.extract",
            CodeActionKind::Inline => "refactor.inline",
            CodeActionKind::Rewrite => "refactor.rewrite",
            CodeActionKind::Move => "refactor.move",
        }
    }

    /// Whether its actions are refactorings, whose edit an editor groups as
    /// one undoable change (REQ-9872), offered for a selection rather than
    /// a diagnostic or a whole file.
    pub fn is_refactoring(self) -> bool {
        matches!(
            self,
            CodeActionKind::Extract
                | CodeActionKind::Inline
                | CodeActionKind::Rewrite
                | CodeActionKind::Move
        )
    }
}

/// The data of a code action, as the editor hands it back to resolve.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "codeAction", rename_all = "camelCase")]
pub enum CodeActionData {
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
        /// The type the new text names by its simple name, which an import has
        /// to bind.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        import: Option<SmolStr>,
    },
    /// A refactoring of a range that may need [`RefactoringOption`]s
    /// answered before it computes its edit.
    Refactoring {
        /// The identifier of the action, which its provider recognizes.
        action: SmolStr,
        /// The refactoring kind of the action.
        kind: CodeActionKind,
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
        expression_hash: vlie_core::ContentHash,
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
    /// Apply `codeActions`, each its diagnostic's only fix, as one transaction.
    FixAll {
        /// The fixes, in their diagnostics' order.
        fixes: Vec<CodeActionData>,
    },
}

impl CodeActionData {
    /// The kind of the action that offers it.
    pub fn kind(&self) -> CodeActionKind {
        match self {
            CodeActionData::AddImport { .. }
            | CodeActionData::QualifyName { .. }
            | CodeActionData::RemoveImport { .. }
            | CodeActionData::ReplaceText { .. } => CodeActionKind::QuickFix,
            CodeActionData::AddOverride { .. }
            | CodeActionData::ExpandOnDemandImport { .. }
            | CodeActionData::ExpandStaticImport { .. }
            | CodeActionData::RemoveParameter { .. }
            | CodeActionData::MoveParameter { .. }
            | CodeActionData::ChangeSignature { .. } => CodeActionKind::Rewrite,
            CodeActionData::Refactoring { kind, .. } => *kind,
            CodeActionData::ExtractLocal { .. } => CodeActionKind::Extract,
            CodeActionData::OrganizeImports { .. } => CodeActionKind::OrganizeImports,
            CodeActionData::FixAll { .. } => CodeActionKind::FixAll,
        }
    }

    /// The answers the fix carries, for a fix that can take options.
    pub fn answers(&self) -> Option<&Answers> {
        match self {
            CodeActionData::Refactoring { options, .. }
            | CodeActionData::ChangeSignature { options, .. } => Some(options),
            _ => None,
        }
    }

    /// Put `answers` in the fix, or do nothing for a fix that takes no
    /// option.
    pub fn set_answers(&mut self, answers: Answers) {
        match self {
            CodeActionData::Refactoring { options, .. }
            | CodeActionData::ChangeSignature { options, .. } => {
                *options = answers;
            }
            _ => {}
        }
    }
}

/// A diagnostic's place among equal reports in the entire document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// [`CodeActionProvider::id`] gives it.
    pub id: SmolStr,
    /// The title the editor shows.
    pub title: String,
    /// What kind of action it is.
    pub kind: CodeActionKind,
    /// The index, in the diagnostics passed in, of the one this fixes.
    pub diagnostic: Option<usize>,
    /// Whether it's its diagnostic's only fix, which an editor may apply
    /// from one keystroke (REQ-9933).
    pub preferred: bool,
    /// The action data, which computes a transaction on resolve.
    pub data: CodeActionData,
}

/// Lazily shared facts about one compilation view during `quickfix` code action listing.
pub struct CodeActionContext<'a> {
    db: &'a dyn Db,
    file: SourceFile,
    imports: OnceCell<ImportBlock>,
    root: OnceCell<SyntaxNode>,
    /// Cached import candidate choices keyed by `(code, name)`.
    pub choices_cache: FxHashMap<(&'static str, SmolStr), Vec<(SmolStr, bool)>>,
    declared_types: FxHashMap<SmolStr, bool>,
}

impl<'a> CodeActionContext<'a> {
    /// Create a `quickfix` code action context for `file`.
    pub fn new(db: &'a dyn Db, file: SourceFile) -> Self {
        Self {
            db,
            file,
            imports: OnceCell::new(),
            root: OnceCell::new(),
            choices_cache: FxHashMap::default(),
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
    pub fn root(&self) -> &SyntaxNode {
        self.root.get_or_init(|| {
            let parse = vlie_parse_queries::queries::full_cst(self.db, self.file);
            SyntaxNode::new_root(parse.green().clone())
        })
    }

    /// Whether `file` declares a type named `name`.
    pub fn declares_type(&mut self, name: &str) -> bool {
        if let Some(&declared) = self.declared_types.get(name) {
            return declared;
        }
        let declared = declares_type(self.db, self.file, name);
        self.declared_types.insert(name.into(), declared);
        declared
    }
}

/// A code action provider: its kind, the diagnostic codes it repairs in the
/// languages it serves, the actions it offers, and the transaction it
/// computes when the editor applies one (SPC-0370, ADR-0459, ADR-0465).
pub trait CodeActionProvider: Sync {
    /// The implementing type, by which the harness matches a registered
    /// provider to its fixtures.
    #[cfg(feature = "test-utils")]
    fn type_name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }

    /// Its kind: diagnostic repair (`quickfix`), source action for the whole file,
    /// or refactoring action for the requested range.
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::QuickFix
    }

    /// The codes a `quickfix` code action fixes.
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[]
    }

    /// The languages it serves.
    fn languages(&self) -> &'static [Language];

    /// The inclusive lowest language level the provider supports, if bounded.
    fn min_level(&self) -> Option<LanguageLevel> {
        None
    }

    /// The inclusive highest language level the provider supports, if bounded.
    fn max_level(&self) -> Option<LanguageLevel> {
        None
    }

    /// Whether this provider owns the data of a `quickfix` code action prepared by the
    /// shared `quickfix` code action edit engine.
    fn handles_diagnostic_code_action(&self, _data: &CodeActionData) -> bool {
        false
    }

    /// The stable identifier of the action `data` names.
    fn id(&self, data: &CodeActionData) -> SmolStr;

    /// The values the action `data` names needs from the user before
    /// [`compute`](Self::compute) can run.
    fn options(
        &self,
        _db: &VlieDatabase,
        _file: SourceFile,
        _data: &CodeActionData,
    ) -> Vec<RefactoringOption> {
        Vec::new()
    }

    /// The caller-supplied option keys accepted for this action on the CLI.
    fn cli_option_keys(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
    ) -> Vec<SmolStr> {
        self.options(db, file, data)
            .into_iter()
            .map(|option| option.key)
            .collect()
    }

    /// Whether the action `data` names needs an interactive option prompt to
    /// produce a meaningful edit.
    fn requires_input_prompt(&self, _data: &CodeActionData) -> bool {
        false
    }

    /// The `quickfix` code actions this provider offers for `diagnostic` in `file`.
    fn offer(
        &self,
        _context: &mut CodeActionContext<'_>,
        _diagnostic: &Diagnostic,
    ) -> Vec<(String, CodeActionData)> {
        Vec::new()
    }

    /// The source code actions this provider offers for `file`.
    fn offer_file(
        &self,
        _registry: &[&dyn CodeActionProvider],
        _db: &VlieDatabase,
        _file: SourceFile,
        _shown: &[Diagnostic],
        _layout: &dyn Fn() -> ImportLayout,
    ) -> Vec<(String, CodeActionData)> {
        Vec::new()
    }

    /// The refactoring code actions this provider offers for `range` of `file`.
    fn offer_range(
        &self,
        _db: &VlieDatabase,
        _file: SourceFile,
        _range: TextRange,
    ) -> Vec<(String, CodeActionData)> {
        Vec::new()
    }

    /// The actions a refactoring offers for `range` of `file` when caller
    /// options are supplied.
    fn offer_range_with_options(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        range: TextRange,
        _refactor_options: &[(String, String)],
    ) -> Vec<(String, CodeActionData)> {
        self.offer_range(db, file, range)
    }

    /// The transaction for a source action or refactoring, or `None`
    /// for data another provider offered.
    fn compute(
        &self,
        _registry: &[&dyn CodeActionProvider],
        _db: &VlieDatabase,
        _file: SourceFile,
        _data: &CodeActionData,
        _options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        None
    }

    /// The transaction for a source action or refactoring with caller-supplied
    /// `key=value` options, or `None` for data another provider offered.
    fn compute_with_options(
        &self,
        registry: &[&dyn CodeActionProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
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

/// Resolve a refactoring or source code action from `providers`, validating
/// declared options and merging any CLI `refactor_options`.
pub fn compute_refactoring_with_options(
    providers: &[&dyn CodeActionProvider],
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
    options: &FormatOptions,
    refactor_options: &[(String, String)],
) -> Result<RefactoringTransaction, TransactionError> {
    use std::borrow::Cow;
    let level = LanguageLevel::of_file(db, file);
    let stale = || TransactionError::StaleContent(file.file_id(db));
    let mut data = Cow::Borrowed(data);
    let declared: Vec<RefactoringOption> = providers
        .iter()
        .copied()
        .filter(|provider| supports(*provider, file.language(db), level))
        .find_map(|provider| {
            let opts = provider.options(db, file, &data);
            (!opts.is_empty()).then_some(opts)
        })
        .unwrap_or_default();
    if !declared.is_empty()
        && let Some(answers) = data.answers()
    {
        let answers = checked(db, file, &declared, answers)?;
        data.to_mut().set_answers(answers);
    }
    let tx = providers
        .iter()
        .copied()
        .filter(|provider| supports(*provider, file.language(db), level))
        .find_map(|provider| {
            provider.compute_with_options(providers, db, file, &data, options, refactor_options)
        })
        .ok_or_else(stale)??;
    tx.validate(db)
}

/// Find the lowered HIR expression corresponding to CST node `node` in `file`.
pub fn lowered_expr_in_file<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    node: &SyntaxNode,
) -> Option<(FunctionLoc<'db>, ExprId<'db>)> {
    let core = core_range(node);
    for func in crate::cursor_scope::bodies_at(db, file, node) {
        if let Some(expr) = lowered_expr(db, func, core) {
            return Some((func, expr));
        }
    }
    None
}

fn core_range(node: &SyntaxNode) -> TextRange {
    let start = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
        .map_or(node.text_range().start(), |t| t.text_range().start());
    TextRange::new(start, node.text_range().end())
}

fn lowered_expr<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    core: TextRange,
) -> Option<ExprId<'db>> {
    let body = vlie_hir_queries::function_body(db, func);
    let body_base = vlie_hir_queries::body_base_offset(db, func);
    body.source_map
        .expr_sources()
        .filter(|(ptr, _)| {
            ptr.file_range(body_base).end() == core.end()
                && ptr.file_range(body_base).contains_range(core)
        })
        .min_by_key(|(ptr, _)| ptr.file_range(body_base).len())
        .map(|(_, &expr)| expr)
}
