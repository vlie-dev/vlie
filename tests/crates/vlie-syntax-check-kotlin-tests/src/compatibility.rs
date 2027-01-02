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
