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
