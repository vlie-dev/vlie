// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{KotlinCompilerVersion, KotlinVersion, TargetVersions};
use vlie_diagnostics::DiagnosticKind;

use super::{ExpectedDiagnostic, check_kotlin_with_version};

#[test]
fn inline_value_conflicts_where_the_compiler_says_so() {
    let versions = [
        (
            KotlinVersion::V2_1,
            KotlinCompilerVersion::new(2, 1, 10),
            false,
        ),
        (
            KotlinVersion::V2_1,
            KotlinCompilerVersion::new(2, 1, 20),
            true,
        ),
        (
            KotlinVersion::V2_4,
            KotlinCompilerVersion::new(2, 5, 0),
            true,
        ),
        (
            KotlinVersion::V2_5,
            KotlinCompilerVersion::new(2, 5, 0),
            false,
        ),
    ];
    for (kotlin, compiler, conflict) in versions {
        let target = TargetVersions {
            kotlin,
            kotlin_compiler: Some(compiler),
            ..Default::default()
        };
        for (first, second) in [("inline", "value"), ("value", "inline")] {
            let source = format!("{first} {second} class C(val x: Int)");
            let diagnostics = check_kotlin_with_version(&source, "KModifierList", target);
            let actual: Vec<_> = diagnostics
                .iter()
                .map(|d| {
                    (
                        d.kind,
                        usize::from(d.range.start()),
                        usize::from(d.range.end()),
                    )
                })
                .collect();
            let expected: &[ExpectedDiagnostic] = if conflict {
                &[
                    (DiagnosticKind::KConflictingModifiers, 0, first.len()),
                    (
                        DiagnosticKind::KConflictingModifiers,
                        first.len() + 1,
                        first.len() + 1 + second.len(),
                    ),
                ]
            } else {
                &[]
            };
            assert_eq!(actual, expected, "{source}, {kotlin:?}, {compiler:?}");
        }
    }
}

#[test]
fn inline_value_conflict_respects_default_compiler_and_extra_modifiers() {
    // With `kotlin_compiler: None`, `kotlinc_has` uses the latest pinned compiler
    // behavior (>= 2.1.20), so < 2.5 conflicts and 2.5 does not.
    for (kotlin, conflict) in [
        (KotlinVersion::V2_0, true),
        (KotlinVersion::V2_2, true),
        (KotlinVersion::V2_4, true),
        (KotlinVersion::V2_5, false),
    ] {
        let target = TargetVersions {
            kotlin,
            ..Default::default()
        };
        let source = "public inline value class C(val x: Int)";
        let diagnostics = check_kotlin_with_version(source, "KModifierList", target);
        let actual: Vec<_> = diagnostics
            .iter()
            .map(|d| (d.kind, source[d.range].trim()))
            .collect();
        let expected: &[(DiagnosticKind, &str)] = if conflict {
            &[
                (DiagnosticKind::KConflictingModifiers, "inline"),
                (DiagnosticKind::KConflictingModifiers, "value"),
            ]
        } else {
            &[]
        };
        assert_eq!(actual, expected, "{kotlin:?}");
    }
}

#[test]
fn inline_value_conflict_applies_in_kotlin_scripts() {
    let target = TargetVersions {
        kotlin: KotlinVersion::V2_4,
        ..Default::default()
    };
    let source = "inline value class C(val x: Int)";
    let diagnostics = super::check_kotlin_script_with_version(source, "KModifierList", target);
    let actual: Vec<_> = diagnostics
        .iter()
        .map(|d| (d.kind, source[d.range].trim()))
        .collect();
    assert_eq!(
        actual,
        [
            (DiagnosticKind::KConflictingModifiers, "inline"),
            (DiagnosticKind::KConflictingModifiers, "value"),
        ]
    );
}
