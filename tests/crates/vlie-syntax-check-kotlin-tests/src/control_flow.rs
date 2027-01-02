// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::check_kotlin as check;

use vlie_diagnostics::DiagnosticKind;

#[test]
fn multiple_labels_detected() {
    let d = check(
        "fun f() { a@ b@ for (i in xs) {} }",
        "KMultipleLabelsForbidden",
    );
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].kind, DiagnosticKind::KMultipleLabelsForbidden);
}

#[test]
fn single_label_ok() {
    assert!(
        check(
            "fun f() { a@ for (i in xs) {} }",
            "KMultipleLabelsForbidden"
        )
        .is_empty()
    );
}

#[test]
fn return_in_expression_body_detected() {
    let d = super::check_kotlin_with_version(
        "fun f(): Int = return 5",
        "KReturnInFunctionWithExpressionBody",
        vlie_core::TargetVersions {
            kotlin: vlie_core::KotlinVersion::V2_2,
            ..Default::default()
        },
    );
    assert_eq!(d.len(), 1);
    assert_eq!(
        d[0].kind,
        DiagnosticKind::KReturnInFunctionWithExpressionBody
    );
}

#[test]
fn expression_body_returns_follow_explicit_type_feature() {
    use super::check_kotlin_with_version;
    use vlie_core::{KotlinFeatures, KotlinVersion, TargetVersions};

    let source = r#"
fun testExprBodyReturn(x: Any): Boolean =
    when (x) {
        is String -> {
            val y: String = x.takeIf { it.isNotEmpty() } ?: return false
            y.isNotEmpty()
        }
        else -> true
    }

fun directBranch(flag: Boolean): Int = if (flag) return 5 else 0
fun implicitType(flag: Boolean) = if (flag) return 10 else 0
"#;
    let versions = TargetVersions {
        kotlin: KotlinVersion::V2_4,
        kotlin_features: KotlinFeatures::from_compiler_args(&[
            "-XXLanguage:+AllowReturnInExpressionBodyWithExplicitType",
        ]),
        ..TargetVersions::default()
    };
    let diagnostics =
        check_kotlin_with_version(source, "KReturnInFunctionWithExpressionBody", versions);
    let reported: Vec<_> = diagnostics
        .iter()
        .map(|d| (d.kind, source[d.range].trim()))
        .collect();
    assert_eq!(
        reported,
        [(
            DiagnosticKind::KReturnInFunctionWithExpressionBody,
            "return 10"
        )]
    );
}

#[test]
fn expression_body_return_feature_default_and_opt_in() {
    use super::check_kotlin_with_version;
    use vlie_core::{KotlinFeatures, KotlinVersion, TargetVersions};

    let source = "fun f(): Int = return 42\n\
                  fun String.g(flag: Boolean) = if (flag) return 1 else 2";
    for versions in [
        TargetVersions {
            kotlin: KotlinVersion::V2_3,
            ..Default::default()
        },
        TargetVersions {
            kotlin: KotlinVersion::V2_2,
            kotlin_features: KotlinFeatures::from_compiler_args(&[
                "-XXLanguage:+AllowReturnInExpressionBodyWithExplicitType",
            ]),
            ..Default::default()
        },
    ] {
        let diagnostics =
            check_kotlin_with_version(source, "KReturnInFunctionWithExpressionBody", versions);
        let reported: Vec<_> = diagnostics
            .iter()
            .map(|d| (d.kind, source[d.range].trim()))
            .collect();
        assert_eq!(
            reported,
            [(
                DiagnosticKind::KReturnInFunctionWithExpressionBody,
                "return 1"
            )]
        );
    }
}

#[test]
fn block_body_return_ok() {
    assert!(
        check(
            "fun f(): Int { return 5 }",
            "KReturnInFunctionWithExpressionBody"
        )
        .is_empty()
    );
}

#[test]
fn return_inside_lambda_in_expression_body_ok() {
    // The return targets the lambda frame, not the expression-body function.
    assert!(
        check(
            "fun f() = listOf(1).map { return@map it }",
            "KReturnInFunctionWithExpressionBody"
        )
        .is_empty()
    );
}

#[test]
fn return_inside_object_literal_property_getter_ok() {
    assert!(
        check(
            "fun f() = object { val x: Int get() { return 5 } }",
            "KReturnInFunctionWithExpressionBody"
        )
        .is_empty()
    );
}

#[test]
fn nested_return_in_expression_body_detected() {
    let d = super::check_kotlin_with_version(
        "fun f(c: Boolean): Int = if (c) return 1 else 2",
        "KReturnInFunctionWithExpressionBody",
        vlie_core::TargetVersions {
            kotlin: vlie_core::KotlinVersion::V2_3,
            kotlin_features: vlie_core::KotlinFeatures::from_compiler_args(&[
                "-XXLanguage:-AllowReturnInExpressionBodyWithExplicitType",
            ]),
            ..Default::default()
        },
    );
    assert_eq!(d.len(), 1);
}

#[test]
fn local_property_returns_follow_compatibility_phases() {
    use super::check_kotlin_with_version;
    use vlie_core::{KotlinFeatures, KotlinVersion, TargetVersions};

    let source = r#"
fun explicit(flag: Boolean): Int = when (flag) {
    true -> { val y = if (flag) return 11 else 0; y }
    false -> 0
}
fun implicit(flag: Boolean) = when (flag) {
    true -> { val y = if (flag) return 22 else 0; y }
    false -> 0
}
fun explicitSubject(): Int = when (val y = return 33) { else -> 0 }
fun implicitSubject() = when (val y = return 44) { else -> 0 }
"#;
    let late_errors: &[&str] = &["return 22", "return 44"];
    let cases: &[(KotlinVersion, &[&str], &[&str])] = &[
        (KotlinVersion::V2_2, &[], &[]),
        (KotlinVersion::V2_3, &[], &[]),
        (KotlinVersion::V2_4, &[], &[]),
        (KotlinVersion::V2_5, &[], late_errors),
        (
            KotlinVersion::V2_5,
            &["-XXLanguage:-AllowReturnInExpressionBodyWithExplicitType"],
            &[],
        ),
        (
            KotlinVersion::V2_5,
            &["-XXLanguage:-ForbidReturnInExpressionBodyWithoutExplicitTypeEdgeCases"],
            &[],
        ),
        (
            KotlinVersion::V2_4,
            &["-XXLanguage:+ForbidReturnInExpressionBodyWithoutExplicitTypeEdgeCases"],
            late_errors,
        ),
    ];
    for (version, args, expected) in cases {
        let versions = TargetVersions {
            kotlin: *version,
            kotlin_features: KotlinFeatures::from_compiler_args(args),
            ..Default::default()
        };
        let diagnostics =
            check_kotlin_with_version(source, "KReturnInFunctionWithExpressionBody", versions);
        let reported: Vec<_> = diagnostics.iter().map(|d| source[d.range].trim()).collect();
        assert_eq!(reported.as_slice(), *expected, "{version:?} {args:?}");
    }
}

#[test]
fn expression_body_return_walk_handles_long_left_associative_chain() {
    let source = format!("fun f() = (return 1){}", " + 0".repeat(4096));
    let diagnostics = check(&source, "KReturnInFunctionWithExpressionBody");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        diagnostics[0].kind,
        DiagnosticKind::KReturnInFunctionWithExpressionBody
    );
}

#[test]
fn expression_body_returns_in_accessors_and_anonymous_functions() {
    for (source, expected_before, expected_after) in [
        ("val x: Int get() = return 1", &["return 1"][..], &[][..]),
        (
            "val x get() = return 1",
            &["return 1"][..],
            &["return 1"][..],
        ),
        ("var x = 0\nset(v) = return", &["return"][..], &[][..]),
        ("val f = fun(): Int = return 1", &["return 1"][..], &[][..]),
        (
            "val f = fun() = return 1",
            &["return 1"][..],
            &["return 1"][..],
        ),
        ("val x: Int get() { return 1 }", &[][..], &[][..]),
    ] {
        for (kotlin, expected) in [
            (vlie_core::KotlinVersion::V2_2, expected_before),
            (vlie_core::KotlinVersion::V2_4, expected_after),
        ] {
            let diagnostics = super::check_kotlin_with_version(
                source,
                DiagnosticKind::KReturnInFunctionWithExpressionBody,
                vlie_core::TargetVersions {
                    kotlin,
                    ..Default::default()
                },
            );
            let actual: Vec<_> = diagnostics.iter().map(|d| source[d.range].trim()).collect();
            assert_eq!(actual, expected, "{source}: {kotlin:?}");
        }
    }
}

#[test]
fn labeled_returns_match_the_expression_body_function_frame() {
    for (source, expected) in [
        ("fun f() = return@f 1", &["return@f 1"][..]),
        ("fun f() = return@other 1", &[][..]),
        (
            "val f = label@ fun() = return@label 1",
            &["return@label 1"][..],
        ),
        ("val f = label@ fun() = return@other 1", &[][..]),
        ("fun f() = { return@f 1 }", &[][..]),
    ] {
        super::assert_ranges(
            source,
            DiagnosticKind::KReturnInFunctionWithExpressionBody,
            expected,
        );
    }
}

#[test]
fn nested_return_frames_restore_the_outer_function_or_initializer() {
    let source = concat!(
        "class C { init { ",
        "fun local() { return }; return; ",
        "val x = object { fun member() { return }; init { return } }; ",
        "return } } ",
        "fun outer() { class Local { init { return } }; return }"
    );
    let diagnostics = super::check_kotlin(source, DiagnosticKind::KReturnOutsideFunction);
    let returns: Vec<_> = source.match_indices("return").map(|(offset, _)| offset).collect();
    let expected = [returns[1], returns[3], returns[4], returns[5]].map(|offset| offset - 1);
    let actual: Vec<_> = diagnostics.iter().map(|d| {
        let start = usize::from(d.range.start());
        assert_eq!(usize::from(d.range.end()), start + " return".len());
        start
    }).collect();
    assert_eq!(actual, expected);
}
