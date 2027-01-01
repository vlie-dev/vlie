// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The set of fix providers a caller offers and computes actions with, and
//! the listing over it (SPC-0370).

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_diagnostics::Diagnostic;
use vlie_salsa::{AnalysisDraft, SourceFile, VlieDatabase};

use super::{
    CodeAction, CodeActionContext, CodeActionData, CodeActionKind, CodeActionProvider,
    LanguageLevel, PROVIDERS, RefactoringOption, compute_with, quick_owner, supports,
};
use crate::formatting::{FormatOptions, ImportLayout};
use crate::transaction::{RefactoringTransaction, TransactionError};

/// What a listing of actions asks about, as [`code_actions`] takes it.
pub struct Listing<'a> {
    /// The selection or cursor the refactorings are offered for.
    pub range: Option<TextRange>,
    /// The diagnostics the `quickfix` code actions are offered for.
    pub diagnostics: &'a [Diagnostic],
    /// Every diagnostic the client was sent for the file.
    pub shown: &'a [Diagnostic],
    /// The kinds of action to list.
    pub wanted: &'a dyn Fn(CodeActionKind) -> bool,
    /// The file's import layout.
    pub layout: &'a dyn Fn() -> ImportLayout,
}

/// The providers that offer and compute actions. [`CodeActionRegistry::default`]
/// holds the built-in ones.
#[derive(Copy, Clone)]
pub struct CodeActionRegistry(&'static [&'static dyn CodeActionProvider]);

impl Default for CodeActionRegistry {
    fn default() -> Self {
        CodeActionRegistry(PROVIDERS)
    }
}

impl CodeActionRegistry {
    /// A registry of `providers` alone.
    pub fn new(providers: &'static [&'static dyn CodeActionProvider]) -> Self {
        CodeActionRegistry(providers)
    }

    /// The providers of this registry, for composing the built-in actions
    /// with additional providers while retaining their registration order.
    pub fn providers(self) -> &'static [&'static dyn CodeActionProvider] {
        self.0
    }

    /// Run the same validated diagnostic repair fixpoint with this registry.
    pub fn run_fixpoint(
        self,
        workspace: &VlieDatabase,
        draft: &mut Option<AnalysisDraft>,
        targets: &[super::FixpointTarget],
        options: &super::FixpointOptions,
        analyze: impl FnMut(&VlieDatabase, vlie_core::FileId) -> super::AnalyzedDiagnostics,
    ) -> super::FixpointResult {
        super::batch::run_fixpoint_with(
            self.providers(),
            workspace,
            draft,
            targets,
            options,
            analyze,
        )
    }

    /// The kinds the registry's providers offer, once each in registry
    /// order, which the editor server registers, so a new provider's kind
    /// is registered with it.
    pub fn offered_kinds(self) -> Vec<CodeActionKind> {
        let mut kinds = Vec::new();
        for provider in self.providers() {
            if !kinds.contains(&provider.kind()) {
                kinds.push(provider.kind());
            }
        }
        kinds
    }

    /// The actions `file` offers whose kind `wanted` accepts, as
    /// [`code_actions`] lists them over the built-in providers.
    pub fn code_actions(
        self,
        db: &VlieDatabase,
        file: SourceFile,
        listing: &Listing<'_>,
    ) -> Vec<CodeAction> {
        self.code_actions_with_options(db, file, listing, &[])
    }

    /// [`Self::code_actions`] with caller-supplied refactoring options that may
    /// influence whether a refactoring provider offers an action for `range`.
    pub fn code_actions_with_options(
        self,
        db: &VlieDatabase,
        file: SourceFile,
        listing: &Listing<'_>,
        refactor_options: &[(String, String)],
    ) -> Vec<CodeAction> {
        if !crate::semantic(db) {
            return Vec::new();
        }
        let source = SourceContext {
            shown: listing.shown,
            layout: listing.layout,
        };
        actions_of_with_options(
            self.0,
            db,
            file,
            listing.range,
            listing.diagnostics,
            &source,
            listing.wanted,
            refactor_options,
        )
    }

    /// The options the action `data` names needs answered, empty when it
    /// needs none or no longer applies to `file`.
    pub fn options(
        self,
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
    ) -> Vec<RefactoringOption> {
        declared_options(self.0, db, file, data)
    }

    /// The CLI option keys the owning provider accepts for this action.
    pub fn cli_option_keys(
        self,
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
    ) -> Vec<SmolStr> {
        let level = LanguageLevel::of_file(db, file);
        self.0
            .iter()
            .filter(|provider| supports(**provider, file.language(db), level))
            .map(|provider| isolated(|| provider.cli_option_keys(db, file, data), "CLI options"))
            .find(|keys| !keys.is_empty())
            .unwrap_or_default()
    }

    /// Whether the action `data` names requires an interactive option prompt
    /// from the editor to run meaningfully.
    pub fn requires_input_prompt(
        self,
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
    ) -> bool {
        let level = LanguageLevel::of_file(db, file);
        self.0
            .iter()
            .filter(|provider| supports(**provider, file.language(db), level))
            .any(|provider| provider.requires_input_prompt(data))
    }

    /// The transaction that applies the fix `data` to `file`, validated
    /// against its current text (ADR-0454). Generated text follows
    /// `options`, the settings resolved for `file`.
    ///
    /// # Errors
    ///
    /// [`TransactionError::StaleContent`] when the fix no longer applies,
    /// [`TransactionError::InvalidOption`] when an answer the fix carries is
    /// missing or refused, and any error of the transaction's validation.
    pub fn compute_code_action(
        self,
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
        options: &FormatOptions,
    ) -> Result<RefactoringTransaction, TransactionError> {
        compute_with(self.0, db, file, data, options)
    }
}

/// The options the first eligible provider declares for `data`.
pub(super) fn declared_options(
    registry: &[&dyn CodeActionProvider],
    db: &VlieDatabase,
    file: SourceFile,
    data: &CodeActionData,
) -> Vec<RefactoringOption> {
    if data.answers().is_none() {
        return Vec::new();
    }
    let level = LanguageLevel::of_file(db, file);
    registry
        .iter()
        .filter(|provider| supports(**provider, file.language(db), level))
        .map(|provider| isolated(|| provider.options(db, file, data), "options"))
        .find(|options| !options.is_empty())
        .unwrap_or_default()
}

/// The actions `file` offers whose kind `wanted` accepts: the `quickfix` code actions
/// of `diagnostics`, in their order, each listing its candidates in name
/// order (REQ-8756, REQ-1465), then the source actions over `shown`, every
/// diagnostic the client was sent for the file, then the refactorings of
/// `range`, when the request has one. The caller passes the diagnostics
/// the client was sent, so a code the configuration turns off offers
/// nothing (REQ-9925). `layout` gives the file's import layout, which only
/// a source action that orders imports calls (REQ-3313).
pub fn code_actions(
    db: &VlieDatabase,
    file: SourceFile,
    range: Option<TextRange>,
    diagnostics: &[Diagnostic],
    shown: &[Diagnostic],
    wanted: &dyn Fn(CodeActionKind) -> bool,
    layout: &dyn Fn() -> ImportLayout,
) -> Vec<CodeAction> {
    code_actions_with_options(db, file, range, diagnostics, shown, wanted, layout, &[])
}

/// [`code_actions`] with caller-supplied refactoring options that may influence
/// whether a refactoring provider offers an action for `range`.
#[expect(
    clippy::too_many_arguments,
    reason = "matches code_actions signature plus refactor_options slice"
)]
pub fn code_actions_with_options(
    db: &VlieDatabase,
    file: SourceFile,
    range: Option<TextRange>,
    diagnostics: &[Diagnostic],
    shown: &[Diagnostic],
    wanted: &dyn Fn(CodeActionKind) -> bool,
    layout: &dyn Fn() -> ImportLayout,
    refactor_options: &[(String, String)],
) -> Vec<CodeAction> {
    let listing = Listing {
        range,
        diagnostics,
        shown,
        wanted,
        layout,
    };
    CodeActionRegistry::default().code_actions_with_options(db, file, &listing, refactor_options)
}

/// What a source action reads besides the file: every diagnostic the client
/// was sent for it and, lazily, its import layout.
pub(super) struct SourceContext<'a> {
    pub(super) shown: &'a [Diagnostic],
    pub(super) layout: &'a dyn Fn() -> ImportLayout,
}

pub(super) fn actions_of(
    registry: &[&dyn CodeActionProvider],
    db: &VlieDatabase,
    file: SourceFile,
    range: Option<TextRange>,
    diagnostics: &[Diagnostic],
    source: &SourceContext<'_>,
    wanted: &dyn Fn(CodeActionKind) -> bool,
) -> Vec<CodeAction> {
    actions_of_with_options(registry, db, file, range, diagnostics, source, wanted, &[])
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal helper mirroring code_actions_with_options"
)]
pub(super) fn actions_of_with_options(
    registry: &[&dyn CodeActionProvider],
    db: &VlieDatabase,
    file: SourceFile,
    range: Option<TextRange>,
    diagnostics: &[Diagnostic],
    source: &SourceContext<'_>,
    wanted: &dyn Fn(CodeActionKind) -> bool,
    refactor_options: &[(String, String)],
) -> Vec<CodeAction> {
    let language = file.language(db);
    let level = LanguageLevel::of_file(db, file);
    let serves = |provider: &&&dyn CodeActionProvider| {
        wanted(provider.kind()) && supports(**provider, language, level)
    };
    let mut context = CodeActionContext::new(db, file);
    let mut actions = quick_actions(registry, &mut context, diagnostics.iter(), &serves);
    let sources = registry
        .iter()
        .filter(serves)
        .filter(|provider| provider.kind() != CodeActionKind::QuickFix)
        .filter(|provider| !provider.kind().is_refactoring());
    for provider in sources {
        let offer = || provider.offer_file(registry, db, file, source.shown, source.layout);
        for (title, data) in isolated(offer, "source action") {
            actions.push(CodeAction {
                id: provider.id(&data),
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
        let offer = || provider.offer_range_with_options(db, file, range, refactor_options);
        for (title, data) in isolated(offer, "refactoring") {
            actions.push(CodeAction {
                id: provider.id(&data),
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

pub(super) fn quick_actions<'a>(
    registry: &[&dyn CodeActionProvider],
    context: &mut CodeActionContext<'_>,
    diagnostics: impl Iterator<Item = &'a Diagnostic>,
    serves: &dyn Fn(&&&dyn CodeActionProvider) -> bool,
) -> Vec<CodeAction> {
    let mut actions = Vec::new();
    for (index, diagnostic) in diagnostics.enumerate() {
        context.file().0.unwind_if_revision_cancelled();
        let start = actions.len();
        let providers = registry.iter().filter(serves).filter(|provider| {
            provider.kind() == CodeActionKind::QuickFix
                && provider.codes().contains(&diagnostic.kind)
        });
        for provider in providers {
            let offer = || provider.offer(context, diagnostic);
            for (title, data) in isolated(offer, diagnostic.code()) {
                if !provider.handles_diagnostic_code_action(&data)
                    || quick_owner(registry, &data).is_none()
                {
                    continue;
                }
                actions.push(CodeAction {
                    id: provider.id(&data),
                    title,
                    kind: CodeActionKind::QuickFix,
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
    actions
}

/// What `offer` offers, or nothing when it panics, which is logged so the
/// other providers still offer theirs (REQ-1460). A cancellation unwinds
/// on, because it cancels the whole request.
fn isolated<T>(offer: impl FnOnce() -> Vec<T>, what: &str) -> Vec<T> {
    match vlie_runtime::isolation::catch(std::panic::AssertUnwindSafe(offer)) {
        Ok(offered) => offered,
        Err(payload) if payload.is::<salsa::Cancelled>() => std::panic::resume_unwind(payload),
        Err(_) => {
            tracing::warn!(code = what, "a fix provider panicked and was skipped");
            Vec::new()
        }
    }
}
