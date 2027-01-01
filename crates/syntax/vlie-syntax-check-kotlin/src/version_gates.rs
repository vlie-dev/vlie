// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K27005 — WhenGuardBelowMinVersion
//! K27006 — ContextReceiverBelowMinVersion
//! K27009 — NestedTypeAliasBelowMinVersion
//! K27018 — NameBasedDestructuringBelowMinVersion
//!
//! Checks that a language feature requiring a newer Kotlin version than the
//! project's target does not appear in the source. A compilation whose
//! kotlinc arguments opt into a feature early (`-Xwhen-guards`,
//! `-Xnested-type-aliases`, `-Xcontext-parameters`, `-Xcontext-receivers`,
//! or `-XXLanguage:+Feature`) is admitted below the stable threshold, as
//! [`vlie_core::KotlinFeatures`] records. See
//! `project/specs/SPC-0180-target-language-versions.md` for the full version
//! catalog and the rationale behind each threshold.
//!
//! `when` guards (`is Type if cond -> ...`, KEEP-371) parse into a dedicated
//! `KT_WHEN_GUARD` node (`vlie-parse-queries/src/parser/kotlin/expressions/07_when_expression.rs::parse_when_guard`),
//! so [`WhenGuardVersionCheck`] simply scopes to that node kind. Guards
//! reached Stable in Kotlin 2.2 (preview behind `-Xwhen-guards` since 2.1) —
//! see the Kotlin 2.2 release notes (kotlinlang.org/docs/whatsnew22.html).
//!
//! `KT_CONTEXT_RECEIVER_LIST` (`context(...)` before a declaration) covers
//! two distinct, version-unrelated Kotlin features under one CST shape: the
//! old "context receivers" (`context(Type)`, no parameter names,
//! experimental since 1.6.20, never stabilized, now deprecated) and the new
//! "context parameters" (`context(name: Type)`, Stable since 2.4). Since the
//! old form never stabilized, [`ContextReceiverVersionCheck`] gates on the
//! only version either form is unconditionally safe to use:
//! `KotlinVersion::V2_4`. See `SPC-1780` for the sourcing
//! and the alternatives considered (e.g. splitting into two diagnostics by
//! parameter-colon presence) and rejected for this pass.
//!
//! A `typealias` nested inside a class/interface/object body (KEEP
//! `nested-type-aliases`) parses into an ordinary `KT_TYPEALIAS_DECL`
//! (`declarations/08_typealias.rs`, dispatched the same as a top-level one),
//! distinguished only by its parent — `KT_CLASS_BODY` for a nested one, the
//! source file's item list for a top-level one — so
//! [`NestedTypeAliasVersionCheck`] scopes on that parent kind. Left the
//! `-Xnested-type-aliases` opt-in and became Stable in Kotlin 2.3.
//! `NameBasedDestructuring` (the full form `(val x = y) = ...` and the bracket
//! form `val [x, y] = ...`, `sinceVersion = 2.5` in kotlinc's `LanguageFeature`)
//! is gated by [`NameBasedDestructuringVersionCheck`]. Bracket destructuring
//! reports once at `[`, and full-form parenthesized destructuring reports at
//! each component's `val`/`var`, matching `FirDestructuringDeclarationChecker`.
//! The short form `val (x = y) = ...` (`EnableNameBasedDestructuringShortForm`)
//! has no stable version and is left ungated.

use vlie_core::{FileId, KotlinVersion, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::SyntaxNode;

pub(super) struct WhenGuardVersionCheck;

impl SyntaxCheck for WhenGuardVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KWhenGuardBelowMinVersion]
    }

    fn name(&self) -> &'static str {
        "KWhenGuardVersionCheck"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() == SyntaxKind::KT_WHEN_GUARD
            && !context
                .target_versions()
                .kotlin_feature_enabled("WhenGuards")
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KWhenGuardBelowMinVersion,
                node.text_range(),
            ));
        }
    }
}

pub(super) struct ContextReceiverVersionCheck;

impl SyntaxCheck for ContextReceiverVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KContextReceiverBelowMinVersion]
    }

    fn name(&self) -> &'static str {
        "KContextReceiverVersionCheck"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() == SyntaxKind::KT_CONTEXT_RECEIVER_LIST
            && context.kotlin_version() < KotlinVersion::V2_4
            && !context_list_opted_in(node, context)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KContextReceiverBelowMinVersion,
                node.text_range(),
            ));
        }
    }
}

/// Whether the compilation opts into the form of context list `node` is:
/// `-Xcontext-parameters` for a list naming its
/// parameters (`context(logger: Logger)`), and `-Xcontext-receivers` for a
/// list of bare receiver types (`context(Logger)`).
fn context_list_opted_in(node: &SyntaxNode, context: &SyntaxContext) -> bool {
    let features = context.target_versions().kotlin_features;
    let named = node.children().any(|param| {
        param.kind() == SyntaxKind::KT_PARAM
            && param
                .children_with_tokens()
                .any(|t| t.kind() == SyntaxKind::COLON)
    });
    if named {
        features.enabled("ContextParameters", context.kotlin_version())
    } else {
        features.explicitly_enabled("ContextReceivers")
    }
}

/// A `typealias` (`KT_TYPEALIAS_DECL`) nested directly inside a class,
/// interface, or object body — all three share the same `KT_CLASS_BODY`
/// node kind (`declarations/04_class_interface.rs`'s single body-parsing
/// routine), so scoping on that one parent kind covers all three. A
/// top-level typealias's parent is the source file's item list, never
/// `KT_CLASS_BODY`.
pub(super) struct NestedTypeAliasVersionCheck;

impl SyntaxCheck for NestedTypeAliasVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KNestedTypeAliasBelowMinVersion]
    }

    fn name(&self) -> &'static str {
        "KNestedTypeAliasVersionCheck"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_TYPEALIAS_DECL {
            return;
        }
        let nested = node
            .parent()
            .is_some_and(|p| p.kind() == SyntaxKind::KT_CLASS_BODY);
        if nested
            && !context
                .target_versions()
                .kotlin_feature_enabled("NestedTypeAliases")
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KNestedTypeAliasBelowMinVersion,
                node.text_range(),
            ));
        }
    }
}

/// Returns the `val` or `var` keyword token of a `KT_DESTRUCTURING_COMPONENT`,
/// which sits inside its `KT_MODIFIER_LIST`.
fn destructuring_component_val_or_var(component: &SyntaxNode) -> Option<rowan::TextRange> {
    component
        .children()
        .filter(|child| child.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|list| list.children_with_tokens())
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|token| matches!(token.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW))
        .map(|token| token.text_range())
}

/// Name-based destructuring (Kotlin 2.5, `LanguageFeature.NameBasedDestructuring`):
/// reports the bracket form (`val [x, y] = ...`, `for ([x, y] in ...)`,
/// `{ [x, y] -> ... }`) at `[`, and the full parenthesized form
/// (`(val x = a, val y = b) = ...`, `for ((val x = a) in ...)`,
/// `{ (val x = a) -> ... }`) at each component's `val`/`var`.
/// The short form (`val (x = a) = ...`) is left ungated.
pub(super) struct NameBasedDestructuringVersionCheck;

impl SyntaxCheck for NameBasedDestructuringVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KNameBasedDestructuringBelowMinVersion]
    }

    fn name(&self) -> &'static str {
        "KNameBasedDestructuringVersionCheck"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_DESTRUCTURING_DECL
            || context
                .target_versions()
                .kotlin_feature_enabled("NameBasedDestructuring")
        {
            return;
        }
        if let Some(l_bracket) = node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::L_BRACKET)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KNameBasedDestructuringBelowMinVersion,
                l_bracket.text_range(),
            ));
            return;
        }
        for component in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_DESTRUCTURING_COMPONENT)
        {
            if let Some(range) = destructuring_component_val_or_var(&component) {
                out.push(Diagnostic::new(
                    DiagnosticKind::KNameBasedDestructuringBelowMinVersion,
                    range,
                ));
            }
        }
    }
}
