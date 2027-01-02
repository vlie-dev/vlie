// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::{Diagnostic, DiagnosticKind};

use super::check_kotlin_with_version;
use vlie_core::{KotlinFeatures, KotlinVersion, TargetVersions};

fn codes(source: &str, version: KotlinVersion, args: &[&str]) -> Vec<(DiagnosticKind, String)> {
    let versions = TargetVersions {
        kotlin: version,
        kotlin_features: KotlinFeatures::from_compiler_args(args),
        ..TargetVersions::default()
    };
    check_kotlin_with_version(source, "KFeatureGateCheck", versions)
        .into_iter()
        .map(|d| (d.kind, source[d.range].trim().to_string()))
        .collect()
}

/// Every gate below its release, at its release, and with its opt-in.
#[test]
fn each_feature_needs_its_release_or_its_opt_in() {
    use DiagnosticKind as D;
    let v = KotlinVersion::new;
    let cases: &[(&str, D, &str, Option<KotlinVersion>, &str)] = &[
        (
            "val a = $$\"$$x\"",
            D::KMultiDollarInterpolationBelowMinVersion,
            "$$",
            Some(v(2, 2)),
            "-Xmulti-dollar-interpolation",
        ),
        (
            "class C { val a: Any\n  field = 1\n}",
            D::KExplicitBackingFieldBelowMinVersion,
            "field = 1",
            Some(v(2, 4)),
            "-Xexplicit-backing-fields",
        ),
        (
            "fun f() { typealias A = Int }",
            D::KLocalTypeAliasNotEnabled,
            "typealias A = Int",
            None,
            "-Xlocal-type-aliases",
        ),
        (
            "val a = [1, [2]]",
            D::KCollectionLiteralNotEnabled,
            "[1, [2]]",
            None,
            "-Xcollection-literals",
        ),
        (
            "import kotlin.contracts.*\nfun f() contract [returns()] {}",
            D::KContractSyntaxNotEnabled,
            "[returns()]",
            None,
            "-XXLanguage:+ContractSyntaxV2",
        ),
    ];
    for &(source, code, text, since, opt_in) in cases {
        let expected = vec![(code, text.to_string())];
        // The release before the one that turns the feature on.
        let before = match since {
            Some(since) => [v(2, 4), v(2, 3), v(2, 2), v(2, 1), v(2, 0)]
                .into_iter()
                .find(|version| *version < since)
                .expect("every release is after 2.0"),
            None => KotlinVersion::LATEST,
        };
        assert_eq!(codes(source, before, &[]), expected, "{source}");
        assert_eq!(codes(source, before, &[opt_in]), vec![], "{source}");
        if let Some(since) = since {
            assert_eq!(codes(source, since, &[]), vec![], "{source}");
        }
    }
}

#[test]
fn syntax_that_never_needed_a_feature_is_clean() {
    for source in [
        "typealias A = Int",
        "@A([1, 2]) val a = 1",
        "annotation class A(val a: IntArray = [1])",
        "fun f() contract [returns()] {}",
        "val a = \"$x\"",
    ] {
        assert_eq!(codes(source, KotlinVersion::MIN, &[]), vec![], "{source}");
    }
}
fn kotlin(major: u8, minor: u8) -> TargetVersions {
    TargetVersions {
        kotlin: KotlinVersion::new(major, minor),
        ..TargetVersions::default()
    }
}

fn multi_dollar(source: &str, version: TargetVersions) -> Vec<Diagnostic> {
    check_kotlin_with_version(source, "KFeatureGateCheck", version)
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
        vlie_core::KotlinFeatures::from_compiler_args(&["-Xmulti-dollar-interpolation"]);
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

#[test]
fn recovered_contract_clause_anchors_the_opening_bracket() {
    let source = "import kotlin.contracts.*\nfun f() contract [returns()";
    let diagnostics = check_kotlin_with_version(source, "KFeatureGateCheck", kotlin(2, 4));
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].kind,
        DiagnosticKind::KContractSyntaxNotEnabled
    );
    assert_eq!(&source[diagnostics[0].range], "[");

    let mut enabled = kotlin(2, 4);
    enabled.kotlin_features =
        KotlinFeatures::from_compiler_args(&["-XXLanguage:+ContractSyntaxV2"]);
    assert!(check_kotlin_with_version(source, "KFeatureGateCheck", enabled).is_empty());
    assert!(
        check_kotlin_with_version(
            "fun f() contract [returns()",
            "KFeatureGateCheck",
            kotlin(2, 4),
        )
        .is_empty()
    );
}

#[test]
fn accessor_contracts_require_contracts_import_and_feature() {
    let property = concat!(
        "var value: Int\n    get() contract [returns()] = 1\n",
        "    set(v) contract [returns()] {}"
    );
    for import in [
        "import kotlin.contracts.*",
        "import kotlin.contracts.returns",
    ] {
        let source = format!("{import}\n{property}");
        let expected = vec![
            (
                DiagnosticKind::KContractSyntaxNotEnabled,
                "[returns()]".into()
            );
            2
        ];
        assert_eq!(
            codes(&source, KotlinVersion::V2_4, &[]),
            expected,
            "{source}"
        );
        assert!(
            codes(
                &source,
                KotlinVersion::V2_4,
                &["-XXLanguage:+ContractSyntaxV2"]
            )
            .is_empty(),
            "{source}"
        );
    }
    for import in [
        "import kotlin.collections.*",
        "import example.contracts.*",
        "import kotlin.*",
    ] {
        let source = format!("{import}\n{property}");
        assert!(
            codes(&source, KotlinVersion::V2_4, &[]).is_empty(),
            "{source}"
        );
    }
}

#[test]
fn local_type_aliases_cover_every_local_scope_and_exclude_file_and_class_bodies() {
    use DiagnosticKind as D;

    for source in [
        "fun f() { typealias Local = Int }",
        "val l = run { typealias Local = Int }",
        "class C { init { typealias Local = Int } }",
        "class C { constructor() { typealias Local = Int } }",
        "val p: Int get() { typealias Local = Int; return 1 }",
        "var p: Int = 0\nset(v) { typealias Local = Int }",
    ] {
        assert_eq!(
            codes(source, KotlinVersion::LATEST, &[]),
            vec![(D::KLocalTypeAliasNotEnabled, "typealias Local = Int".into())],
            "{source}"
        );
        for flag in ["-Xlocal-type-aliases", "-XXLanguage:+LocalTypeAliases"] {
            assert!(
                codes(source, KotlinVersion::LATEST, &[flag]).is_empty(),
                "{source} {flag}"
            );
        }
    }

    // Top-level and class/interface/object-body typealiases are not local typealiases.
    for source in [
        "typealias Top = Int",
        "class C { typealias Nested = Int }",
        "interface I { typealias Nested = Int }",
        "object O { typealias Nested = Int }",
    ] {
        assert!(
            codes(source, KotlinVersion::MIN, &[]).is_empty(),
            "{source}"
        );
    }
}

#[test]
fn collection_literals_allow_file_annotations_and_annotation_defaults_but_flag_bodies() {
    use DiagnosticKind as D;

    // Allowed annotation contexts: regular annotation, file annotation, annotation class default.
    for source in [
        "@file:Suppress(\"A\")\n@A([1, 2]) class C",
        "@file:A([1, 2])\nclass C",
        "annotation class A(val xs: IntArray = [1, 2], val ys: Array<String> = [\"a\"])",
        "@A(xs = [1, [2]]) fun f() {}",
    ] {
        assert!(
            codes(source, KotlinVersion::LATEST, &[]).is_empty(),
            "{source}"
        );
    }

    // Disallowed non-annotation contexts report only the outermost collection literal.
    for (source, expected) in [
        ("val xs = [1, 2, 3]", "[1, 2, 3]"),
        ("fun f() { val xs = [[1], [2, [3]]] }", "[[1], [2, [3]]]"),
        ("class C { val xs = [1, 2] }", "[1, 2]"),
        ("fun f() = [\"a\", \"b\"]", "[\"a\", \"b\"]"),
    ] {
        assert_eq!(
            codes(source, KotlinVersion::LATEST, &[]),
            vec![(D::KCollectionLiteralNotEnabled, expected.into())],
            "{source}"
        );
        for flag in ["-Xcollection-literals", "-XXLanguage:+CollectionLiterals"] {
            assert!(
                codes(source, KotlinVersion::LATEST, &[flag]).is_empty(),
                "{source} {flag}"
            );
        }
    }
}

#[test]
fn explicit_backing_field_gate_checks_versions_and_language_switches() {
    use DiagnosticKind as D;

    let source =
        "class C {\n    val items: List<String>\n        field = mutableListOf<String>()\n}";
    for version in [
        KotlinVersion::V2_0,
        KotlinVersion::V2_1,
        KotlinVersion::V2_2,
        KotlinVersion::V2_3,
    ] {
        assert_eq!(
            codes(source, version, &[]),
            vec![(
                D::KExplicitBackingFieldBelowMinVersion,
                "field = mutableListOf<String>()".into()
            )],
            "{version:?}"
        );
        for flag in [
            "-Xexplicit-backing-fields",
            "-XXLanguage:+ExplicitBackingFields",
        ] {
            assert!(
                codes(source, version, &[flag]).is_empty(),
                "{version:?} {flag}"
            );
        }
    }
    assert!(codes(source, KotlinVersion::V2_4, &[]).is_empty());
    assert!(codes(source, KotlinVersion::V2_5, &[]).is_empty());
    assert_eq!(
        codes(
            source,
            KotlinVersion::V2_4,
            &["-XXLanguage:-ExplicitBackingFields"]
        )
        .len(),
        1
    );
}

#[test]
fn contract_import_matching_handles_comments_and_backticks() {
    use DiagnosticKind as D;

    for import in [
        "import kotlin. /* comment */ contracts.*",
        "import `kotlin`.`contracts`.*",
        "import kotlin.contracts.returns as ret",
    ] {
        let source = format!("{import}\nfun f() contract [returns()] {{}}");
        assert_eq!(
            codes(&source, KotlinVersion::LATEST, &[]),
            vec![(D::KContractSyntaxNotEnabled, "[returns()]".into())],
            "{source}"
        );
    }

    // Multiple non-contract imports plus one contract import still activates the check.
    let multi =
        "import kotlin.collections.*\nimport kotlin.contracts.*\nfun f() contract [returns()] {}";
    assert_eq!(
        codes(multi, KotlinVersion::LATEST, &[]),
        vec![(D::KContractSyntaxNotEnabled, "[returns()]".into())]
    );
}

#[test]
fn feature_gates_apply_in_kotlin_scripts() {
    use DiagnosticKind as D;

    let v2_1 = kotlin(2, 1);
    let diags = super::check_kotlin_script_with_version(
        "val s = $$\"$$x\"\nval xs = [1, 2]\nfun f() { typealias T = Int }",
        "KFeatureGateCheck",
        v2_1,
    );
    let kinds: Vec<_> = diags.iter().map(|d| d.kind).collect();
    assert_eq!(
        kinds,
        [
            D::KMultiDollarInterpolationBelowMinVersion,
            D::KCollectionLiteralNotEnabled,
            D::KLocalTypeAliasNotEnabled,
        ]
    );
}

#[test]
fn feature_gate_edge_cases_cover_nested_templates_defaults_and_non_clause_contracts() {
    use DiagnosticKind as D;

    // Nested multi-dollar template inside ordinary string template reports the inner `$$`.
    assert_eq!(
        codes("val s = \"${$$\"a\"}\"", KotlinVersion::V2_1, &[]),
        vec![(D::KMultiDollarInterpolationBelowMinVersion, "$$".into())]
    );
    assert!(codes("val s = \"${$$\"a\"}\"", KotlinVersion::V2_2, &[]).is_empty());

    // Collection literal as default value of a regular class or function parameter IS gated,
    // unlike an annotation class parameter default.
    for source in [
        "class C(val xs: IntArray = [1, 2])",
        "fun f(xs: IntArray = [1, 2]) {}",
    ] {
        assert_eq!(
            codes(source, KotlinVersion::LATEST, &[]),
            vec![(D::KCollectionLiteralNotEnabled, "[1, 2]".into())],
            "{source}"
        );
    }

    // Multiple explicit backing fields in one class report each `field = ...`.
    let two_fields =
        "class C {\n    val a: Any\n        field = 1\n    val b: Any\n        field = 2\n}";
    assert_eq!(
        codes(two_fields, KotlinVersion::V2_3, &[]),
        vec![
            (D::KExplicitBackingFieldBelowMinVersion, "field = 1".into()),
            (D::KExplicitBackingFieldBelowMinVersion, "field = 2".into()),
        ]
    );

    // Local typealiases inside control-flow blocks (if, when, try, for).
    for source in [
        "fun f(c: Boolean) { if (c) { typealias T = Int } }",
        "fun f(x: Int) { when (x) { else -> { typealias T = Int } } }",
        "fun f() { try { typealias T = Int } finally {} }",
        "fun f() { for (i in xs) { typealias T = Int } }",
    ] {
        assert_eq!(
            codes(source, KotlinVersion::LATEST, &[]),
            vec![(D::KLocalTypeAliasNotEnabled, "typealias T = Int".into())],
            "{source}"
        );
    }

    // Calling `contract { ... }` in a body is not a `contract [...]` clause,
    // and recovered getter contract clause anchors `[`.
    assert!(
        codes(
            "import kotlin.contracts.*\nfun f() { contract { returns() } }",
            KotlinVersion::LATEST,
            &[],
        )
        .is_empty()
    );
    assert_eq!(
        codes(
            "import kotlin.contracts.*\nval x: Int get() contract [returns()",
            KotlinVersion::LATEST,
            &[],
        ),
        vec![(D::KContractSyntaxNotEnabled, "[".into())]
    );
}
