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
//! see `project/research/RES-0180-version-gate-thresholds.md`.
//!
//! `KT_CONTEXT_RECEIVER_LIST` (`context(...)` before a declaration) covers
//! two distinct, version-unrelated Kotlin features under one CST shape: the
//! old "context receivers" (`context(Type)`, no parameter names,
//! experimental since 1.6.20, never stabilized, now deprecated) and the new
//! "context parameters" (`context(name: Type)`, Stable since 2.4). Since the
//! old form never stabilized, [`ContextReceiverVersionCheck`] gates on the
//! only version either form is unconditionally safe to use:
//! `KotlinVersion::V2_4`. See the research doc above for the full sourcing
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
//! `NameBasedDestructuring` (`val (name = a) = ...`, sinceVersion 2.5) is a
//! deliberately *not*-yet-implemented gate: 2.5 exceeds this codebase's own
//! [`KotlinVersion::LATEST`] (2.4), so it would fire unconditionally under
//! every default-target fixture — including `tests/pipeline/kotlin/02-statements/DestructuringFor.kt`,
//! a fixture that specifically demonstrates the syntax parsing validly. Revisit
//! once `LATEST` reaches 2.5.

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
}
