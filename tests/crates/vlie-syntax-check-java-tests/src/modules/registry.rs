// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use vlie_core::{FileId, Language, TargetVersions};
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax::analysis::{ParentMap, SyntaxContext, run_checks};
use vlie_syntax_check_java::all_checks;
use vlie_syntax_kind::SyntaxKind;

use crate::modules::{
    at_release, direct_visit, find_check, parse_root, run_all_at, run_check, run_enabled_at,
    run_on_root,
};

#[test]
fn registry_count_identity_language_kinds_and_codes_invariants() {
    let registry = all_checks();
    assert_eq!(registry.len(), 51);
    assert!(std::ptr::eq(registry, all_checks()));

    let mut owned_pairs = BTreeSet::new();
    for check in registry {
        assert_eq!(check.languages(), &[Language::Java], "{}", check.name());

        let kinds = check.interested_kinds();
        assert!(
            !kinds.is_empty(),
            "{} has empty interested_kinds",
            check.name()
        );
        let mut seen_kinds = BTreeSet::new();
        for kind in kinds {
            assert!(
                seen_kinds.insert(*kind as u16),
                "{} lists duplicate SyntaxKind {:?}",
                check.name(),
                kind
            );
        }

        let codes = check.codes();
        assert!(!codes.is_empty(), "{} has empty codes", check.name());
        let mut seen_codes = BTreeSet::new();
        for code in codes {
            assert!(
                seen_codes.insert(code.code()),
                "{} lists duplicate DiagnosticKind {:?}",
                check.name(),
                code
            );
            assert!(
                owned_pairs.insert((check.name(), code.code())),
                "duplicate registry owner ({}, {:?})",
                check.name(),
                code
            );
        }
    }
}

#[test]
fn run_checks_returns_deterministic_sorted_output_and_respects_language() {
    let source = concat!(
        "class A { ",
        "/** old */ /** &! */ int x = 2147483648; ",
        "double d = 1e500; ",
        "abstract native void m() {} ",
        "}"
    );
    let first = run_all_at(source, TargetVersions::default());
    let second = run_all_at(source, TargetVersions::default());
    assert!(!first.is_empty());
    assert_eq!(first, second);

    for pair in first.windows(2) {
        let lhs = (pair[0].range.start(), pair[0].code());
        let rhs = (pair[1].range.start(), pair[1].code());
        assert!(
            lhs <= rhs,
            "unsorted diagnostics: {:?} > {:?}",
            pair[0],
            pair[1]
        );
    }

    // Java checks emit zero diagnostics when invoked for Kotlin.
    let root = parse_root(source);
    let kotlin_diags = run_checks(
        &root,
        &ParentMap::build(&root),
        FileId::new(0),
        Language::Kotlin,
        all_checks(),
        TargetVersions::default(),
    );
    assert!(kotlin_diags.is_empty(), "{kotlin_diags:?}");
}

#[test]
fn run_enabled_checks_skips_disabled_and_runs_enabled_checks() {
    use DiagnosticKind::{JFloatOverflow, JIntegerOverflow};
    let source = "class A { int x = 2147483648; double d = 1e500; }";

    let none = run_enabled_at(source, TargetVersions::default(), &|_| false);
    assert!(none.is_empty(), "{none:?}");

    let only_int = run_enabled_at(source, TargetVersions::default(), &|kind| {
        kind == JIntegerOverflow
    });
    assert_eq!(only_int.len(), 1, "{only_int:?}");
    assert_eq!(only_int[0].kind, JIntegerOverflow);

    let only_float = run_enabled_at(source, TargetVersions::default(), &|kind| {
        kind == JFloatOverflow
    });
    assert_eq!(only_float.len(), 1, "{only_float:?}");
    assert_eq!(only_float[0].kind, JFloatOverflow);

    let both = run_enabled_at(source, TargetVersions::default(), &|kind| {
        matches!(kind, JIntegerOverflow | JFloatOverflow)
    });
    assert_eq!(both.len(), 2, "{both:?}");
    assert_eq!(both[0].kind, JIntegerOverflow);
    assert_eq!(both[1].kind, JFloatOverflow);
}

#[test]
fn all_four_context_only_checks_are_no_ops_on_direct_visit() {
    use DiagnosticKind::{
        JBreakOutsideSwitchOrLoop, JDuplicateLabel, JInterfaceWithConstructor, JUndefinedLabel,
    };

    let cases = [
        (
            "ControlFlow",
            JBreakOutsideSwitchOrLoop,
            SyntaxKind::BREAK_STMT,
            "class A { void m() { break; } }",
        ),
        (
            "DuplicateLabel",
            JDuplicateLabel,
            SyntaxKind::LABELED_STMT,
            "class A { void m() { L: L: ; } }",
        ),
        (
            "JUndefinedLabel",
            JUndefinedLabel,
            SyntaxKind::BREAK_STMT,
            "class A { void m() { break missing; } }",
        ),
        (
            "JavaTypeMemberCheck",
            JInterfaceWithConstructor,
            SyntaxKind::CONSTRUCTOR_DECL,
            "interface A { A() {} }",
        ),
    ];

    for (name, code, kind, source) in cases {
        let root = parse_root(source);
        let matching: Vec<_> = root.descendants().filter(|n| n.kind() == kind).collect();
        assert!(
            !matching.is_empty(),
            "{name}: missing {kind:?} in `{source}`"
        );
        for node in &matching {
            let direct = direct_visit(node, &root, name, code);
            assert!(
                direct.is_empty(),
                "{name} emitted on direct visit without context: {direct:?}"
            );
        }

        let traversed = run_check(source, name, code, TargetVersions::default());
        assert_eq!(traversed.len(), 1, "{name}: {traversed:?}");
        assert_eq!(traversed[0].kind, code, "{name}");
    }
}

struct DefaultContextCase {
    name: &'static str,
    code: DiagnosticKind,
    kind: SyntaxKind,
    source: &'static str,
    expected_count: usize,
}

const DEFAULT_CONTEXT_CASES: &[DefaultContextCase] = {
    use DiagnosticKind::*;
    &[
        DefaultContextCase {
            name: "SwitchLabelStructure",
            code: EmptySwitchExpression,
            kind: SyntaxKind::SWITCH_BODY,
            source: "class A { int m(int x) { return switch (x) {}; } }",
            expected_count: 1,
        },
        DefaultContextCase {
            name: "MixedLambdaParameterTypes",
            code: JMixedLambdaParameterTypes,
            kind: SyntaxKind::LAMBDA_EXPR,
            source: "class A { Object f = (var a, String b) -> a; }",
            expected_count: 1,
        },
        DefaultContextCase {
            name: "Var",
            code: JVarWithoutInitializer,
            kind: SyntaxKind::LOCAL_VAR_DECL,
            source: "class A { void m() { var x; } }",
            expected_count: 1,
        },
        DefaultContextCase {
            name: "TypeDeclInStatementPosition",
            code: JStatementNotExpected,
            kind: SyntaxKind::CLASS_DECL,
            source: "class A { void m(boolean c) { if (c) class L {} } }",
            expected_count: 1,
        },
        DefaultContextCase {
            name: "JRestrictedNameBelowRelease",
            code: RestrictedTypeNameBelowRelease,
            kind: SyntaxKind::CLASS_DECL,
            source: "class var {}",
            expected_count: 0,
        },
        DefaultContextCase {
            name: "JRestrictedNameBelowRelease",
            code: FutureRestrictedTypeName,
            kind: SyntaxKind::CLASS_DECL,
            source: "class record {}",
            expected_count: 0,
        },
        DefaultContextCase {
            name: "JYieldTypeReference",
            code: RestrictedTypeReference,
            kind: SyntaxKind::CLASS_TYPE,
            source: "class A { yield y; }",
            expected_count: 0,
        },
        DefaultContextCase {
            name: "JUnderscoreIdentifierBelowRelease9",
            code: UnderscoreIdentifierBelowRelease9,
            kind: SyntaxKind::NAME,
            source: "class A { int _; }",
            expected_count: 0,
        },
        DefaultContextCase {
            name: "JFutureYieldStatement",
            code: FutureYieldStatement,
            kind: SyntaxKind::YIELD_STMT,
            source: "class A { void m() { yield(1); } }",
            expected_count: 0,
        },
        DefaultContextCase {
            name: "JTextBlockCheck",
            code: JTextBlockBelowMinVersion,
            kind: SyntaxKind::LITERAL_EXPR,
            source: "class A { String s = \"\"\"\nx\n\"\"\"; }",
            expected_count: 0,
        },
        DefaultContextCase {
            name: "JRecordVersionCheck",
            code: JRecordBelowMinVersion,
            kind: SyntaxKind::RECORD_DECL,
            source: "record A(int x) {}",
            expected_count: 0,
        },
        DefaultContextCase {
            name: "JSealedClassVersionCheck",
            code: JSealedClassBelowMinVersion,
            kind: SyntaxKind::MODIFIER_LIST,
            source: "sealed class A {}",
            expected_count: 0,
        },
        DefaultContextCase {
            name: "JSwitchExpressionVersionCheck",
            code: JSwitchExpressionBelowMinVersion,
            kind: SyntaxKind::SWITCH_EXPR,
            source: "class A { int m(int x) { return switch (x) { default -> 0; }; } }",
            expected_count: 0,
        },
        DefaultContextCase {
            name: "JPatternMatchingVersionCheck",
            code: JPrimitivePatternsUnsupported,
            kind: SyntaxKind::TYPE_PATTERN,
            source: "class A { boolean m(Object x) { return x instanceof int n; } }",
            expected_count: 1,
        },
        DefaultContextCase {
            name: "JModuleImportVersionCheck",
            code: JModuleImportsBelowMinVersion,
            kind: SyntaxKind::IMPORT_MODULE_DECL,
            source: "import module java.base; class A {}",
            expected_count: 0,
        },
        DefaultContextCase {
            name: "JCompactSourceFileVersionCheck",
            code: JCompactSourceFileBelowMinVersion,
            kind: SyntaxKind::CLASS_DECL,
            source: "void main() {}",
            expected_count: 0,
        },
        DefaultContextCase {
            name: "JStructureCheck",
            code: JRestrictedTypeNotAllowed,
            kind: SyntaxKind::CLASS_TYPE,
            source: "class A { record value; }",
            expected_count: 1,
        },
        DefaultContextCase {
            name: "JFeatureGateCheck",
            code: JFeatureBelowMinVersion,
            kind: SyntaxKind::METHOD_DECL,
            source: "interface A { private void m() {} }",
            expected_count: 0,
        },
        DefaultContextCase {
            name: "JUnderscoreCheck",
            code: JUnderscoreNotAllowed,
            kind: SyntaxKind::NAME,
            source: "class A { int _; }",
            expected_count: 1,
        },
    ]
};

#[test]
fn all_default_context_adapters_match_default_target_visit_with_context() {
    assert_eq!(DEFAULT_CONTEXT_CASES.len(), 19);
    for case in DEFAULT_CONTEXT_CASES {
        let check = find_check(case.name, case.code);
        let root = parse_root(case.source);
        let parents = ParentMap::build(&root);
        let node = root
            .descendants()
            .filter(|n| n.kind() == case.kind)
            .last()
            .unwrap_or_else(|| {
                panic!(
                    "{}: missing {:?} in `{}`",
                    case.name, case.kind, case.source
                )
            });

        let mut direct = Vec::new();
        check.visit(&node, &parents, FileId::new(0), Language::Java, &mut direct);

        let mut contextual = Vec::new();
        check.visit_with_context(
            &node,
            &parents,
            &SyntaxContext::new(TargetVersions::default()),
            FileId::new(0),
            Language::Java,
            &mut contextual,
        );

        assert_eq!(
            direct, contextual,
            "{} ({:?}) on `{}`",
            case.name, case.code, case.source
        );
        assert_eq!(
            direct.len(),
            case.expected_count,
            "{} ({:?}) on `{}`: {direct:?}",
            case.name,
            case.code,
            case.source
        );

        let full = run_on_root(&root, case.name, case.code, TargetVersions::default());
        assert_eq!(
            direct, full,
            "{} ({:?}) direct vs run_checks",
            case.name, case.code
        );
    }
}

#[test]
fn all_fifty_one_checks_emit_nothing_on_unrelated_node_kinds() {
    let source = "import java.util.List; class A { void m() { ; } }";
    let root = parse_root(source);
    let parents = ParentMap::build(&root);
    let import_node = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::IMPORT_DECL)
        .expect("import declaration");
    let empty_stmt = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::EMPTY_STMT)
        .expect("empty statement");

    let registry = all_checks();
    assert_eq!(registry.len(), 51);
    for check in registry {
        let probe = if !check.interested_kinds().contains(&SyntaxKind::IMPORT_DECL) {
            &import_node
        } else {
            &empty_stmt
        };
        assert!(
            !check.interested_kinds().contains(&probe.kind()),
            "{} unexpectedly lists {:?}",
            check.name(),
            probe.kind()
        );

        let mut direct = Vec::new();
        check.visit(probe, &parents, FileId::new(0), Language::Java, &mut direct);
        assert!(direct.is_empty(), "{} direct: {direct:?}", check.name());

        let mut default_ctx = Vec::new();
        check.visit_with_context(
            probe,
            &parents,
            &SyntaxContext::new(TargetVersions::default()),
            FileId::new(0),
            Language::Java,
            &mut default_ctx,
        );
        assert!(
            default_ctx.is_empty(),
            "{} default ctx: {default_ctx:?}",
            check.name()
        );

        let mut legacy_ctx = Vec::new();
        check.visit_with_context(
            probe,
            &parents,
            &SyntaxContext::new(at_release(8)),
            FileId::new(0),
            Language::Java,
            &mut legacy_ctx,
        );
        assert!(
            legacy_ctx.is_empty(),
            "{} release 8 ctx: {legacy_ctx:?}",
            check.name()
        );
    }
}
