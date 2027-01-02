// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The registry of the Kotlin body-level and file-level checks.

use std::collections::BTreeSet;

use vlie_analysis_hir_kotlin::hir::{body_checks, file_checks};
use vlie_diagnostics::DiagnosticKind;

/// Each check is registered once, under the code its rule is specified by.
#[test]
fn every_check_is_registered_once_with_its_code() {
    let bodies: Vec<_> = body_checks()
        .iter()
        .map(|c| (c.name(), c.codes()))
        .collect();
    assert_eq!(
        bodies,
        [
            (
                "KotlinOptInUsageCheck",
                &[DiagnosticKind::KOptInUsageError][..]
            ),
            (
                "kotlin-division-by-zero",
                &[DiagnosticKind::KDivisionByZero]
            ),
            ("kotlin-empty-range", &[DiagnosticKind::KEmptyRange]),
            (
                "kotlin-trim-margin-blank-prefix",
                &[DiagnosticKind::KTrimMarginBlankPrefix]
            ),
        ]
    );
    let files: Vec<_> = file_checks()
        .iter()
        .map(|c| (c.name(), c.codes()))
        .collect();
    assert_eq!(
        files,
        [
            (
                "KotlinInapplicableOperatorModifier",
                &[DiagnosticKind::KInapplicableOperatorModifier][..]
            ),
            (
                "KotlinInaccessibleOuterClassReceiver",
                &[DiagnosticKind::KInaccessibleOuterClassReceiver]
            ),
            (
                "KotlinExpressionExpectedPackageCheck",
                &[DiagnosticKind::KExpressionExpectedPackageFound]
            ),
            (
                "KotlinUnresolvedTestedType",
                &[DiagnosticKind::KUnresolvedTypeRef]
            ),
            ("KotlinUnusedImports", &[DiagnosticKind::KUnusedImport]),
        ]
    );
    let names: BTreeSet<_> = bodies.iter().chain(&files).map(|(name, _)| name).collect();
    assert_eq!(names.len(), bodies.len() + files.len());
}
