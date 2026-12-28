// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K27001 — SealedInterfaceBelowMinVersion
//! K27002 — ValueClassBelowMinVersion
//! K27003 — FunInterfaceBelowMinVersion
//! K27004 — DataObjectBelowMinVersion
//! K27005 — WhenGuardBelowMinVersion
//! K27006 — ContextReceiverBelowMinVersion
//! K27007 — DefinitelyNonNullTypeBelowMinVersion
//! K27008 — RangeUntilOperatorBelowMinVersion
//! K27009 — NestedTypeAliasBelowMinVersion
//! K27012 — JvmAnnotationInInterfaceCompanionBelowMinVersion
//! K27018 — NameBasedDestructuringBelowMinVersion
//!
//! Checks that a language feature requiring a newer Kotlin version than the
//! project's target does not appear in the source. A compilation whose
//! kotlinc arguments opt into a feature early (`-Xwhen-guards`,
//! `-Xnested-type-aliases`, `-Xcontext-parameters`, `-Xcontext-receivers`,
//! or `-XXLanguage:+Feature`) is admitted below the stable threshold, as
//! [`vlie_common::KotlinFeatures`] records. See
//! `project/specs/SPC-0180-target-language-versions.md` for the full version
//! catalog and the rationale behind each threshold.
//!
//! `when` guards (`is Type if cond -> ...`, KEEP-371) parse into a dedicated
//! `KT_WHEN_GUARD` node (`vlie-parser/src/parser/kotlin/expressions/07_when_expression.rs::parse_when_guard`),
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
//! Definitely non-nullable types (`T & Any`, KEEP `definitely-non-nullable-types`)
//! parse into a dedicated `KT_DEFINITELY_NON_NULL_TYPE` node
//! (`vlie-parser/src/parser/kotlin/types/01_public_api.rs`), so
//! [`DefinitelyNonNullTypeVersionCheck`] scopes to that node kind. Stable
//! since Kotlin 1.7.0 (kotlinlang.org/docs/whatsnew17.html: "definitely
//! non-nullable types have been promoted to Stable").
//!
//! The range-until operator (`..<`, KEEP `range-until`, KT-15613) lexes to a
//! dedicated `RANGE_UNTIL` token and parses into the same `KT_RANGE_EXPR`
//! shape as `..`, distinguished only by the operator token
//! ([`InfixKind::Range`] in `02_pratt_loop.rs`), so
//! [`RangeUntilOperatorVersionCheck`] scans a `KT_RANGE_EXPR`'s direct
//! tokens for `RANGE_UNTIL`. Previewed in 1.7.20 (needs
//! `-language-version 1.8`), Stable since Kotlin 1.8.0
//! (kotlinlang.org/docs/whatsnew19.html: "...introduced in Kotlin 1.7.20 and
//! became Stable in 1.8.0").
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
//!
//! A trailing comma (`f(a, b,)`, stable since Kotlin 1.4,
//! kotlinlang.org/docs/whatsnew14.html) is the last significant element of
//! its list node before the closing delimiter, so
//! [`TrailingCommaVersionCheck`] scopes to the list node kinds and inspects
//! their direct tokens. Multi-dollar interpolation (`$$"..."`, stable since
//! Kotlin 2.2, kotlinlang.org/docs/whatsnew22.html) lexes to a leading
//! `INTERPOLATION_PREFIX` token under `KT_STRING_TEMPLATE_EXPR`, which
//! [`MultiDollarInterpolationVersionCheck`] reports once per string.
//!
//! `@JvmStatic` and `@JvmField` on a member of an interface's companion object
//! (stable since Kotlin 1.3, kotlinlang.org/docs/whatsnew13.html) parse into a
//! `KT_ANNOTATION` inside the member's `KT_MODIFIER_LIST`; the member's parent
//! is the companion's `KT_CLASS_BODY`, whose `KT_OBJECT_DECL` carries the
//! `companion` modifier and sits in an interface's `KT_CLASS_BODY`.
//! [`JvmAnnotationInInterfaceCompanionVersionCheck`] walks that chain from the
//! annotation.

use vlie_common::{Diagnostic, DiagnosticKind, FileId, KotlinVersion, Language, SyntaxKind};

use crate::analysis::kotlin::is_interface;
use crate::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use crate::parser::SyntaxNode;

/// Returns true if `node`'s `KT_MODIFIER_LIST` contains an `IDENT` soft
/// keyword modifier matching `keyword` (e.g. `"sealed"`, `"value"`, `"data"`).
fn has_modifier(node: &SyntaxNode, keyword: &str) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|modifier_list| {
            modifier_list.children_with_tokens().any(|e| {
                e.into_token()
                    .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == keyword)
                    .unwrap_or(false)
            })
        })
}

/// Returns true if `node`'s `KT_MODIFIER_LIST` contains the `fun` keyword
/// (`fun interface Foo`) — `fun` is a real token (`KT_FUN_KW`), not a soft
/// `IDENT` keyword like the other modifiers.
fn has_fun_modifier(node: &SyntaxNode) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|modifier_list| {
            modifier_list.children_with_tokens().any(|e| {
                e.into_token()
                    .is_some_and(|t| t.kind() == SyntaxKind::KT_FUN_KW)
            })
        })
}

/// Gates three `KT_CLASS_DECL` modifiers, each with its own minimum version:
/// `sealed interface` (1.5+), `value class` (1.5+), and `fun interface` (1.4+).
pub(super) struct ClassModifierVersionCheck;

impl SyntaxCheck for ClassModifierVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KSealedInterfaceBelowMinVersion,
            DiagnosticKind::KValueClassBelowMinVersion,
            DiagnosticKind::KFunInterfaceBelowMinVersion,
        ]
    }

    fn name(&self) -> &'static str {
        "KClassModifierVersionCheck"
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
        if node.kind() != SyntaxKind::KT_CLASS_DECL {
            return;
        }
        if context.kotlin_version() >= KotlinVersion::V1_5 {
            return;
        }
        if is_interface(node) && has_modifier(node, "sealed") {
            out.push(Diagnostic::new(
                DiagnosticKind::KSealedInterfaceBelowMinVersion,
                node.text_range(),
            ));
        }
        if has_modifier(node, "value") {
            out.push(Diagnostic::new(
                DiagnosticKind::KValueClassBelowMinVersion,
                node.text_range(),
            ));
        }
        if is_interface(node)
            && has_fun_modifier(node)
            && context.kotlin_version() < KotlinVersion::V1_4
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KFunInterfaceBelowMinVersion,
                node.text_range(),
            ));
        }
    }
}

pub(super) struct DataObjectVersionCheck;

impl SyntaxCheck for DataObjectVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDataObjectBelowMinVersion]
    }

    fn name(&self) -> &'static str {
        "KDataObjectVersionCheck"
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
        if node.kind() != SyntaxKind::KT_OBJECT_DECL {
            return;
        }
        if context.kotlin_version() < KotlinVersion::V1_9 && has_modifier(node, "data") {
            out.push(Diagnostic::new(
                DiagnosticKind::KDataObjectBelowMinVersion,
                node.text_range(),
            ));
        }
    }
}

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

pub(super) struct DefinitelyNonNullTypeVersionCheck;

impl SyntaxCheck for DefinitelyNonNullTypeVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDefinitelyNonNullTypeBelowMinVersion]
    }

    fn name(&self) -> &'static str {
        "KDefinitelyNonNullTypeVersionCheck"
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
        if node.kind() == SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE
            && context.kotlin_version() < KotlinVersion::V1_7
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KDefinitelyNonNullTypeBelowMinVersion,
                node.text_range(),
            ));
        }
    }
}

/// Returns true if `node`'s direct tokens include the `..<` operator
/// (`RANGE_UNTIL`). `node` is expected to be a `KT_RANGE_EXPR`; the
/// operator sits directly under it, alongside the LHS/RHS operand nodes.
fn has_range_until_operator(node: &SyntaxNode) -> bool {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .any(|t| t.kind() == SyntaxKind::RANGE_UNTIL)
}

pub(super) struct RangeUntilOperatorVersionCheck;

impl SyntaxCheck for RangeUntilOperatorVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KRangeUntilOperatorBelowMinVersion]
    }

    fn name(&self) -> &'static str {
        "KRangeUntilOperatorVersionCheck"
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
        if node.kind() == SyntaxKind::KT_RANGE_EXPR
            && context.kotlin_version() < KotlinVersion::V1_8
            && has_range_until_operator(node)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KRangeUntilOperatorBelowMinVersion,
                node.text_range(),
            ));
        }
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

/// The simple name of an annotation entry's type: its last `KT_NAME_REF`, so
/// `@JvmStatic` and `@kotlin.jvm.JvmStatic` both yield `JvmStatic`.
fn annotation_simple_name(entry: &SyntaxNode) -> Option<String> {
    entry
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_NAME_REF)
        .last()
        .map(|n| n.text().to_string().trim().to_owned())
}

/// Returns true if `member` is a direct member of a companion object that is
/// itself declared in an interface body.
fn is_interface_companion_member(member: &SyntaxNode) -> bool {
    let Some(body) = member
        .parent()
        .filter(|p| p.kind() == SyntaxKind::KT_CLASS_BODY)
    else {
        return false;
    };
    let Some(companion) = body
        .parent()
        .filter(|p| p.kind() == SyntaxKind::KT_OBJECT_DECL && has_modifier(p, "companion"))
    else {
        return false;
    };
    companion
        .parent()
        .and_then(|outer_body| outer_body.parent())
        .is_some_and(|owner| owner.kind() == SyntaxKind::KT_CLASS_DECL && is_interface(&owner))
}

/// `@JvmStatic` or `@JvmField` on a member of an interface's companion
/// object, reported once per annotation and anchored on the annotation entry.
pub(super) struct JvmAnnotationInInterfaceCompanionVersionCheck;

impl SyntaxCheck for JvmAnnotationInInterfaceCompanionVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KJvmAnnotationInInterfaceCompanionBelowMinVersion]
    }

    fn name(&self) -> &'static str {
        "KJvmAnnotationInInterfaceCompanionVersionCheck"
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
        if node.kind() != SyntaxKind::KT_ANNOTATION
            || context.target_versions().kotlin >= KotlinVersion::V1_3
        {
            return;
        }
        let on_companion_member = node
            .parent()
            .filter(|p| p.kind() == SyntaxKind::KT_MODIFIER_LIST)
            .and_then(|list| list.parent())
            .map(|owner| match owner.kind() {
                SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER => owner.parent().unwrap_or(owner),
                _ => owner,
            })
            .is_some_and(|member| is_interface_companion_member(&member));
        if !on_companion_member {
            return;
        }
        for entry in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION_ENTRY)
        {
            if matches!(
                annotation_simple_name(&entry).as_deref(),
                Some("JvmStatic" | "JvmField")
            ) {
                out.push(Diagnostic::new(
                    DiagnosticKind::KJvmAnnotationInInterfaceCompanionBelowMinVersion,
                    entry.text_range(),
                ));
            }
        }
    }
}

/// Returns the `val` or `var` keyword token of a `KT_DESTRUCTURING_COMPONENT`,
/// whether it sits inside `KT_MODIFIER_LIST` (local/`for` declarations) or
/// directly under the component (lambda parameters).
fn destructuring_component_val_or_var(component: &SyntaxNode) -> Option<rowan::TextRange> {
    for element in component.children_with_tokens() {
        match element {
            rowan::NodeOrToken::Token(tok)
                if matches!(tok.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW) =>
            {
                return Some(tok.text_range());
            }
            rowan::NodeOrToken::Node(child) if child.kind() == SyntaxKind::KT_MODIFIER_LIST => {
                if let Some(tok) = child
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| matches!(t.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW))
                {
                    return Some(tok.text_range());
                }
            }
            _ => {}
        }
    }
    None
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::test_support::check_kotlin_with_version;
    use vlie_common::TargetVersions;

    fn kotlin(major: u8, minor: u8) -> TargetVersions {
        TargetVersions {
            kotlin: KotlinVersion::new(major, minor),
            ..TargetVersions::default()
        }
    }

    #[test]
    fn sealed_interface_fires_below_1_5() {
        let diags = check_kotlin_with_version(
            "sealed interface Shape {}",
            ClassModifierVersionCheck,
            kotlin(1, 4),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KSealedInterfaceBelowMinVersion
        );
    }

    #[test]
    fn sealed_interface_ok_at_1_5() {
        let diags = check_kotlin_with_version(
            "sealed interface Shape {}",
            ClassModifierVersionCheck,
            kotlin(1, 5),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn value_class_fires_below_1_5() {
        let diags = check_kotlin_with_version(
            "value class Id(val raw: Int)",
            ClassModifierVersionCheck,
            kotlin(1, 4),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KValueClassBelowMinVersion);
    }

    #[test]
    fn value_class_ok_at_1_5() {
        let diags = check_kotlin_with_version(
            "value class Id(val raw: Int)",
            ClassModifierVersionCheck,
            kotlin(1, 5),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn fun_interface_fires_below_1_4() {
        let diags = check_kotlin_with_version(
            "fun interface Callback { fun run() }",
            ClassModifierVersionCheck,
            kotlin(1, 3),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KFunInterfaceBelowMinVersion);
    }

    #[test]
    fn fun_interface_ok_at_1_4() {
        let diags = check_kotlin_with_version(
            "fun interface Callback { fun run() }",
            ClassModifierVersionCheck,
            kotlin(1, 4),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn data_object_fires_below_1_9() {
        let diags = check_kotlin_with_version(
            "data object Singleton",
            DataObjectVersionCheck,
            kotlin(1, 8),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KDataObjectBelowMinVersion);
    }

    #[test]
    fn data_object_ok_at_1_9() {
        let diags = check_kotlin_with_version(
            "data object Singleton",
            DataObjectVersionCheck,
            kotlin(1, 9),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn when_guard_fires_below_2_2() {
        let diags = check_kotlin_with_version(
            "fun f(x: Any) = when (x) { is String if x.length > 0 -> 1; else -> 0 }",
            WhenGuardVersionCheck,
            kotlin(2, 1),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KWhenGuardBelowMinVersion);
    }

    fn kotlin_with(major: u8, minor: u8, args: &[&str]) -> TargetVersions {
        TargetVersions {
            kotlin_features: vlie_common::KotlinFeatures::from_compiler_args(args),
            ..kotlin(major, minor)
        }
    }

    #[test]
    fn when_guard_ok_below_2_2_with_its_opt_in() {
        let diags = check_kotlin_with_version(
            "fun f(x: Any) = when (x) { is String if x.length > 0 -> 1; else -> 0 }",
            WhenGuardVersionCheck,
            kotlin_with(2, 1, &["-Xwhen-guards"]),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn context_parameters_follow_the_feature_switch() {
        let source = "context(logger: Logger) fun f() {}";
        let opted = kotlin_with(2, 2, &["-Xcontext-parameters"]);
        assert!(check_kotlin_with_version(source, ContextReceiverVersionCheck, opted).is_empty());
        for flag in ["-Xcontext-parameters", "-XXLanguage:+ContextParameters"] {
            let early = kotlin_with(2, 1, &[flag]);
            assert!(
                check_kotlin_with_version(source, ContextReceiverVersionCheck, early).is_empty()
            );
        }
        let receivers = kotlin_with(2, 3, &["-Xcontext-receivers"]);
        assert_eq!(
            check_kotlin_with_version(source, ContextReceiverVersionCheck, receivers).len(),
            1
        );
    }

    #[test]
    fn context_receivers_ok_with_their_opt_in() {
        let source = "context(Logger) fun f() {}";
        let opted = kotlin_with(1, 9, &["-Xcontext-receivers"]);
        assert!(check_kotlin_with_version(source, ContextReceiverVersionCheck, opted).is_empty());
        let other = kotlin_with(2, 3, &["-Xcontext-parameters"]);
        assert_eq!(
            check_kotlin_with_version(source, ContextReceiverVersionCheck, other).len(),
            1
        );
    }

    #[test]
    fn nested_type_alias_ok_below_2_3_with_its_opt_in() {
        let diags = check_kotlin_with_version(
            "class Box { typealias Id = Int }",
            NestedTypeAliasVersionCheck,
            kotlin_with(2, 2, &["-Xnested-type-aliases"]),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn when_guard_ok_at_2_2() {
        let diags = check_kotlin_with_version(
            "fun f(x: Any) = when (x) { is String if x.length > 0 -> 1; else -> 0 }",
            WhenGuardVersionCheck,
            kotlin(2, 2),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn context_receiver_fires_below_2_4() {
        let diags = check_kotlin_with_version(
            "context(logger: Logger) fun f() {}",
            ContextReceiverVersionCheck,
            kotlin(2, 3),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KContextReceiverBelowMinVersion
        );
    }

    #[test]
    fn context_receiver_ok_at_2_4() {
        let diags = check_kotlin_with_version(
            "context(logger: Logger) fun f() {}",
            ContextReceiverVersionCheck,
            kotlin(2, 4),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn definitely_non_null_type_fires_below_1_7() {
        let diags = check_kotlin_with_version(
            "fun <T> elvisLike(x: T, y: T & Any): T & Any = x ?: y",
            DefinitelyNonNullTypeVersionCheck,
            kotlin(1, 6),
        );
        assert_eq!(diags.len(), 2);
        assert!(
            diags
                .iter()
                .all(|d| d.kind == DiagnosticKind::KDefinitelyNonNullTypeBelowMinVersion)
        );
    }

    #[test]
    fn definitely_non_null_type_ok_at_1_7() {
        let diags = check_kotlin_with_version(
            "fun <T> elvisLike(x: T, y: T & Any): T & Any = x ?: y",
            DefinitelyNonNullTypeVersionCheck,
            kotlin(1, 7),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn plain_nullable_type_never_fires_definitely_non_null_gate() {
        // A plain nullable/non-nullable type parameter (no `& Any`
        // intersection) must not be confused with the definitely
        // non-nullable type shape.
        let diags = check_kotlin_with_version(
            "fun <T> identity(x: T): T = x",
            DefinitelyNonNullTypeVersionCheck,
            kotlin(1, 0),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn range_until_operator_fires_below_1_8() {
        let diags = check_kotlin_with_version(
            "val r = 0..<10",
            RangeUntilOperatorVersionCheck,
            kotlin(1, 7),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KRangeUntilOperatorBelowMinVersion
        );
    }

    #[test]
    fn range_until_operator_ok_at_1_8() {
        let diags = check_kotlin_with_version(
            "val r = 0..<10",
            RangeUntilOperatorVersionCheck,
            kotlin(1, 8),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn plain_range_operator_never_fires_range_until_gate() {
        // The classic `..` operator is a distinct, always-available
        // operator and must not be confused with `..<`.
        let diags = check_kotlin_with_version(
            "val r = 0..10",
            RangeUntilOperatorVersionCheck,
            kotlin(1, 0),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn nested_typealias_in_class_fires_below_2_3() {
        let diags = check_kotlin_with_version(
            "class C { typealias Id = Int }",
            NestedTypeAliasVersionCheck,
            kotlin(2, 2),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KNestedTypeAliasBelowMinVersion
        );
    }

    #[test]
    fn nested_typealias_in_interface_fires_below_2_3() {
        let diags = check_kotlin_with_version(
            "interface I { typealias Id = Int }",
            NestedTypeAliasVersionCheck,
            kotlin(2, 2),
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KNestedTypeAliasBelowMinVersion
        );
    }

    #[test]
    fn nested_typealias_ok_at_2_3() {
        let diags = check_kotlin_with_version(
            "class C { typealias Id = Int }",
            NestedTypeAliasVersionCheck,
            kotlin(2, 3),
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn top_level_typealias_never_fires_nested_gate() {
        let diags = check_kotlin_with_version(
            "typealias Id = Int",
            NestedTypeAliasVersionCheck,
            kotlin(1, 0),
        );
        assert!(diags.is_empty());
    }

    fn jvm_annotation_diags(source: &str, major: u8, minor: u8) -> Vec<Diagnostic> {
        check_kotlin_with_version(
            source,
            JvmAnnotationInInterfaceCompanionVersionCheck,
            kotlin(major, minor),
        )
    }

    const INTERFACE_COMPANION: &str =
        "interface I { companion object {\n  @JvmStatic fun f() {}\n  @JvmField val x = 1\n} }";

    #[test]
    fn jvm_annotations_in_interface_companion_fire_below_1_3() {
        let diags = jvm_annotation_diags(INTERFACE_COMPANION, 1, 2);
        assert_eq!(diags.len(), 2);
        assert!(diags.iter().all(|d| {
            d.kind == DiagnosticKind::KJvmAnnotationInInterfaceCompanionBelowMinVersion
        }));
    }

    #[test]
    fn jvm_annotations_in_interface_companion_ok_at_1_3() {
        assert!(jvm_annotation_diags(INTERFACE_COMPANION, 1, 3).is_empty());
    }

    #[test]
    fn jvm_annotations_fire_for_qualified_and_use_site_forms() {
        let source = "interface I { companion object {\n  @kotlin.jvm.JvmStatic fun f() {}\n  @field:JvmField val x = 1\n} }";
        assert_eq!(jvm_annotation_diags(source, 1, 2).len(), 2);
    }

    #[test]
    fn jvm_annotations_ok_in_class_companion_and_named_object() {
        for source in [
            "class C { companion object { @JvmStatic fun f() {}\n @JvmField val x = 1 } }",
            "object O { @JvmStatic fun f() {} }",
            "interface I { object Named { @JvmStatic fun f() {} } }",
        ] {
            assert!(jvm_annotation_diags(source, 1, 2).is_empty(), "{source}");
        }
    }

    #[test]
    fn bracketed_list_reports_every_jvm_entry() {
        let source = "interface I { companion object {\n  @[Suppress(\"x\") JvmStatic] fun f() {}\n  @[JvmField Deprecated(\"y\")] val x = 1\n} }";
        assert_eq!(jvm_annotation_diags(source, 1, 2).len(), 2);
    }

    #[test]
    fn accessor_annotations_fire() {
        let source = "interface I { companion object {\n  val y: Int @JvmStatic get() = 1\n  var z: Int = 0\n    @JvmStatic set(v) {}\n} }";
        assert_eq!(jvm_annotation_diags(source, 1, 2).len(), 2);
        assert!(jvm_annotation_diags(source, 1, 3).is_empty());
    }

    #[test]
    fn other_annotations_and_non_members_do_not_fire() {
        for source in [
            "interface I { companion object { @Deprecated(\"x\") fun f() {} } }",
            "interface I { @JvmStatic fun f() {} companion object {} }",
            "interface I { companion object { class N { @JvmField val x = 1 } } }",
        ] {
            assert!(jvm_annotation_diags(source, 1, 2).is_empty(), "{source}");
        }
    }

    fn name_based_destructuring_diags(source: &str, versions: TargetVersions) -> Vec<Diagnostic> {
        check_kotlin_with_version(source, NameBasedDestructuringVersionCheck, versions)
    }

    #[test]
    fn name_based_destructuring_full_and_bracket_fire_below_2_5() {
        let full = "fun f(p: Pair<Int, Int>) { (val x = first, var y = second) = p }";
        let diags = name_based_destructuring_diags(full, kotlin(2, 4));
        assert_eq!(diags.len(), 2);
        assert!(
            diags
                .iter()
                .all(|d| { d.kind == DiagnosticKind::KNameBasedDestructuringBelowMinVersion })
        );
        assert_eq!(&full[std::ops::Range::<usize>::from(diags[0].range)], "val");
        assert_eq!(&full[std::ops::Range::<usize>::from(diags[1].range)], "var");

        let bracket = "fun f(p: Pair<Int, Int>) { val [x, y] = p }";
        let diags = name_based_destructuring_diags(bracket, kotlin(2, 4));
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KNameBasedDestructuringBelowMinVersion
        );
        assert_eq!(
            &bracket[std::ops::Range::<usize>::from(diags[0].range)],
            "["
        );
    }

    #[test]
    fn name_based_destructuring_fires_in_for_loops_and_lambdas_below_2_5() {
        for (source, expected) in [
            (
                "fun f(xs: List<Pair<Int, Int>>) { for ([a, b] in xs) {} }",
                1,
            ),
            (
                "fun f(xs: List<Pair<Int, Int>>) { for ((val a = first, val b = second) in xs) {} }",
                2,
            ),
            (
                "fun f(xs: List<Pair<Int, Int>>) { xs.forEach { [a, b] -> a + b } }",
                1,
            ),
            (
                "fun f(xs: List<Pair<Int, Int>>) { xs.forEach { (val a = first) -> a } }",
                1,
            ),
        ] {
            let diags = name_based_destructuring_diags(source, kotlin(2, 4));
            assert_eq!(diags.len(), expected, "{source}");
        }
    }

    #[test]
    fn name_based_destructuring_ok_at_2_5_and_with_opt_in() {
        let source = "fun f(p: Pair<Int, Int>) { (val x = first) = p; val [u, v] = p }";
        assert!(name_based_destructuring_diags(source, kotlin(2, 5)).is_empty());
        assert!(name_based_destructuring_diags(source, TargetVersions::default()).is_empty());
        for flag in [
            "-Xname-based-destructuring",
            "-Xname-based-destructuring=only-syntax",
            "-Xname-based-destructuring=name-mismatch",
            "-Xname-based-destructuring=complete",
            "-XXLanguage:+NameBasedDestructuring",
        ] {
            assert!(
                name_based_destructuring_diags(source, kotlin_with(2, 4, &[flag])).is_empty(),
                "{flag}"
            );
        }
    }

    #[test]
    fn short_and_positional_paren_destructuring_stay_ungated() {
        for source in [
            "fun f(p: Pair<Int, Int>) { val (a, b) = p }",
            "fun f(p: Pair<Int, Int>) { val (x = first, y = second) = p }",
            "fun f(xs: List<Pair<Int, Int>>) { for ((a, b) in xs) {} }",
            "fun f(xs: List<Pair<Int, Int>>) { xs.forEach { (a, b) -> a + b } }",
        ] {
            assert!(
                name_based_destructuring_diags(source, kotlin(2, 4)).is_empty(),
                "{source}"
            );
        }
    }
}
