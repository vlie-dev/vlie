// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis::builtin_semantic_checks;
use vlie_core::Language;

/// Every built-in semantic check reports a code, so configuration can
/// turn it off (REQ-3915).
#[test]
fn every_semantic_check_reports_a_code() {
    for language in [Language::Java, Language::Kotlin] {
        for check in builtin_semantic_checks(language) {
            assert!(
                !check.codes().is_empty(),
                "{} reports no code",
                check.name()
            );
        }
    }
}
