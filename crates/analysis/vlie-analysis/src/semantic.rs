// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic analysis entry point wiring Java and Kotlin semantic checks into
//! the memoized [`semantic_diagnostics`] Salsa query.

use std::sync::Arc;

use vlie_core::Language;
use vlie_diagnostics::Diagnostic;
use vlie_salsa::{Db, SourceFile};

pub use vlie_analysis_jpms::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The built-in semantic checks for `language`: each language keeps its own
/// rules and registry, so no check runs on, or tests for, another language.
pub fn builtin_semantic_checks(language: Language) -> &'static [Box<dyn SemanticCheck>] {
    match language {
        Language::Java => vlie_analysis_java_meta::checks(),
        Language::Kotlin | Language::KotlinScript => vlie_analysis_kotlin::semantic::checks(),
        _ => &[],
    }
}

/// Semantic-analysis diagnostics for a file (the `semantic analysis` emission
/// backend).
///
/// Instantiates every applicable [`builtin_semantic_checks`] visitor, then runs
/// them all over **one** shared pre-order walk of the CST before flushing every
/// visitor's [`finish`](SemanticVisitor::finish).
#[salsa::tracked(lru = 128, returns(clone))]
pub fn semantic_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    let checks = builtin_semantic_checks(file.language(db));
    vlie_analysis_jpms::semantic::run_semantic_checks(db, file, checks)
}

/// Set this module's memo capacity.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    semantic_diagnostics::set_lru_capacity(db, cap);
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
