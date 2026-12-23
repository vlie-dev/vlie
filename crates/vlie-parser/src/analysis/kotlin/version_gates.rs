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
//! K27010 — TrailingCommaBelowMinVersion
//! K27011 — MultiDollarInterpolationBelowMinVersion
//! K27012 — JvmAnnotationInInterfaceCompanionBelowMinVersion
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
//! form `val [x, y] = ...`, sinceVersion 2.5; the short form `val (name = a)` has
//! no stable version) is a
//! deliberately *not*-yet-implemented gate: 2.5 exceeds this codebase's own
//! [`KotlinVersion::LATEST`] (2.4), so it would fire unconditionally under
//! every default-target fixture using the syntax — including `tests/pipeline/kotlin/02-statements/DestructuringFor.kt`,
//! a fixture that specifically demonstrates the syntax parsing validly. Revisit
//! once `LATEST` reaches 2.5.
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
        &[Language::Kotlin]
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
        &[Language::Kotlin]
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
        &[Language::Kotlin]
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
        &[Language::Kotlin]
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
        &[Language::Kotlin]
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
        &[Language::Kotlin]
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
        &[Language::Kotlin]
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

/// A trailing comma before the closing delimiter of an argument, parameter,
/// type-argument, type-parameter, destructuring, index, context, lambda
/// parameter, or `when`-condition list. Every such list keeps its commas as
/// direct tokens of the list node, so the check inspects the significant
/// element after each comma: a closing `)`, `]`, or `>`, the `->` of a
/// `when` entry, or (for a lambda parameter list, whose `->` belongs to the
/// enclosing lambda) the end of the list.
pub(super) struct TrailingCommaVersionCheck;

impl TrailingCommaVersionCheck {
    pub(super) const LIST_KINDS: &'static [SyntaxKind] = &[
        SyntaxKind::KT_PARAM_LIST,
        SyntaxKind::KT_CLASS_PARAM_LIST,
        SyntaxKind::KT_VALUE_ARG_LIST,
        SyntaxKind::KT_TYPE_ARG_LIST,
        SyntaxKind::KT_TYPE_PARAM_LIST,
        SyntaxKind::KT_LAMBDA_PARAM_LIST,
        SyntaxKind::KT_DESTRUCTURING_DECL,
        SyntaxKind::KT_INDEX_EXPR,
        SyntaxKind::KT_CONTEXT_RECEIVER_LIST,
        SyntaxKind::KT_COLLECTION_LITERAL_EXPR,
        SyntaxKind::KT_WHEN_ENTRY,
    ];
}

/// Returns the range of the comma that directly precedes the end of `list`,
/// ignoring trivia.
fn trailing_comma(list: &SyntaxNode) -> Option<rowan::TextRange> {
    let mut significant = list
        .children_with_tokens()
        .filter(|e| !e.kind().is_trivia())
        .peekable();
    while let Some(element) = significant.next() {
        let Some(comma) = element.as_token().filter(|t| t.kind() == SyntaxKind::COMMA) else {
            continue;
        };
        let closes = match significant.peek() {
            Some(next) => match next.as_token().map(|t| t.kind()) {
                Some(SyntaxKind::R_PAREN | SyntaxKind::R_BRACKET | SyntaxKind::GT) => true,
                Some(SyntaxKind::ARROW) => list.kind() == SyntaxKind::KT_WHEN_ENTRY,
                _ => false,
            },
            None => list.kind() == SyntaxKind::KT_LAMBDA_PARAM_LIST,
        };
        if closes {
            return Some(comma.text_range());
        }
    }
    None
}

impl SyntaxCheck for TrailingCommaVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KTrailingCommaBelowMinVersion]
    }

    fn name(&self) -> &'static str {
        "KTrailingCommaVersionCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Kotlin]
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
        if context.kotlin_version() >= KotlinVersion::V1_4
            || !Self::LIST_KINDS.contains(&node.kind())
        {
            return;
        }
        if let Some(range) = trailing_comma(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::KTrailingCommaBelowMinVersion,
                range,
            ));
        }
    }
}

/// A multi-dollar interpolation prefix (`$$"..."`): the lexer emits one
/// `INTERPOLATION_PREFIX` token directly under the string's
/// `KT_STRING_TEMPLATE_EXPR`, so each prefixed string is reported once,
/// anchored on its prefix.
pub(super) struct MultiDollarInterpolationVersionCheck;

impl SyntaxCheck for MultiDollarInterpolationVersionCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KMultiDollarInterpolationBelowMinVersion]
    }

    fn name(&self) -> &'static str {
        "KMultiDollarInterpolationVersionCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Kotlin]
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
        if node.kind() != SyntaxKind::KT_STRING_TEMPLATE_EXPR
            || context
                .target_versions()
                .kotlin_feature_enabled("MultiDollarInterpolation")
        {
            return;
        }
        if let Some(prefix) = node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::INTERPOLATION_PREFIX)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KMultiDollarInterpolationBelowMinVersion,
                prefix.text_range(),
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
        &[Language::Kotlin]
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

    fn trailing_commas(source: &str, version: TargetVersions) -> Vec<Diagnostic> {
        check_kotlin_with_version(source, TrailingCommaVersionCheck, version)
    }

    #[test]
    fn trailing_comma_fires_below_1_4_in_every_list() {
        for source in [
            "fun f(a: Int,) {}",
            "class C(val a: Int,)",
            "val x = f(1, 2,)",
            "fun <T,> g() {}",
            "val y: Map<Int, Int,> = m",
            "val l = { a: Int, -> a }",
            "val (p, q,) = pair",
            "val i = arr[1, 2,]",
            "@N([1, 2,]) class K",
            "context(a: A,) fun c() {}",
            "val w = when (x) { 1, 2, -> 3 else -> 4 }",
            "val t: (Int, Int,) -> Unit = g",
            "@A(1,) class D",
            "fun h(x: Int,\n) {}",
        ] {
            let diags = trailing_commas(source, kotlin(1, 3));
            assert_eq!(diags.len(), 1, "{source}");
            assert_eq!(diags[0].kind, DiagnosticKind::KTrailingCommaBelowMinVersion);
        }
    }

    #[test]
    fn trailing_comma_ok_at_1_4() {
        let diags = trailing_commas("fun f(a: Int,) = f(1,)", kotlin(1, 4));
        assert!(diags.is_empty());
    }

    #[test]
    fn trailing_comma_ignores_ordinary_separators_and_nested_lists() {
        for source in [
            "fun f(a: Int, b: Int) = g(h(1, 2), 3)",
            "val w = when (x) { 1, 2 -> 3 else -> 4 }",
            "val l = { a: Int, b: Int -> a }",
            "val m: Map<Int, List<Int>> = m",
        ] {
            assert!(trailing_commas(source, kotlin(1, 3)).is_empty(), "{source}");
        }
    }

    #[test]
    fn trailing_comma_is_reported_once_at_the_comma() {
        let source = "val x = f(g(1,), 2,)";
        let diags = trailing_commas(source, kotlin(1, 3));
        assert_eq!(diags.len(), 2);
        for d in &diags {
            assert_eq!(&source[std::ops::Range::<usize>::from(d.range)], ",");
        }
    }

    #[test]
    fn trailing_comma_survives_malformed_input() {
        let diags = trailing_commas("fun f(a: Int,", kotlin(1, 3));
        assert!(diags.is_empty());
    }

    fn multi_dollar(source: &str, version: TargetVersions) -> Vec<Diagnostic> {
        check_kotlin_with_version(source, MultiDollarInterpolationVersionCheck, version)
    }

    #[test]
    fn multi_dollar_fires_below_2_2() {
        for source in [
            "val s = $$\"a$$b\"",
            "val s = $$$\"a\"",
            "val s = $\"a\"",
            "val s = $$\"\"\"a$$b\"\"\"",
        ] {
            let diags = multi_dollar(source, kotlin(2, 1));
            assert_eq!(diags.len(), 1, "{source}");
            assert_eq!(
                diags[0].kind,
                DiagnosticKind::KMultiDollarInterpolationBelowMinVersion
            );
            assert!(
                source[std::ops::Range::<usize>::from(diags[0].range)]
                    .chars()
                    .all(|c| c == '$'),
                "{source}"
            );
        }
    }

    #[test]
    fn multi_dollar_admitted_by_opt_in_below_2_2() {
        let mut versions = kotlin(2, 1);
        versions.kotlin_features =
            vlie_common::KotlinFeatures::from_compiler_args(&["-Xmulti-dollar-interpolation"]);
        assert!(multi_dollar("val s = $$\"a$$b\"", versions).is_empty());
    }

    #[test]
    fn multi_dollar_ok_at_2_2() {
        assert!(multi_dollar("val s = $$\"a$$b\"", kotlin(2, 2)).is_empty());
    }

    #[test]
    fn multi_dollar_ignores_ordinary_templates_and_literal_dollars() {
        for source in [
            "val s = \"a$b ${c}\"",
            "val s = \"\"\"$$ price\"\"\"",
            "val s = \"\\$\"",
        ] {
            assert!(multi_dollar(source, kotlin(2, 1)).is_empty(), "{source}");
        }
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
}
