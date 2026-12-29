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

use vlie_common::{Diagnostic, DiagnosticKind, FileId, KotlinVersion, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use crate::parser::SyntaxNode;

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
        let opted = kotlin_with(2, 0, &["-Xcontext-receivers"]);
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
            kotlin(2, 0),
        );
        assert!(diags.is_empty());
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
