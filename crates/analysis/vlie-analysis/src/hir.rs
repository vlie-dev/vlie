// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR analysis entry point wiring Java and Kotlin HIR checks into the
//! memoized [`hir_diagnostics`] Salsa query.

use std::sync::Arc;

use vlie_core::Language;
use vlie_diagnostics::Diagnostic;
use vlie_salsa::{Db, SourceFile};

pub use vlie_analysis_hir_java::{HirCheck, HirContext, HirFileCheck, HirVisitor};

/// The built-in HIR checks that apply to `language`.
pub fn builtin_hir_checks(language: Language) -> &'static [&'static dyn HirCheck] {
    match language {
        Language::Java => vlie_analysis_hir_java::java_body_checks(),
        Language::Kotlin | Language::KotlinScript => vlie_analysis_kotlin::hir::body_checks(),
        _ => &[],
    }
}

/// The built-in file-level HIR checks that apply to `language`.
pub fn builtin_hir_file_checks(language: Language) -> &'static [&'static dyn HirFileCheck] {
    match language {
        Language::Java => vlie_analysis_hir_java::java_file_checks(),
        Language::Kotlin | Language::KotlinScript => vlie_analysis_kotlin::hir::file_checks(),
        _ => &[],
    }
}

/// HIR analysis diagnostics for a whole file.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn hir_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    let language = file.language(db);
    vlie_analysis_hir_java::run_hir_checks(
        db,
        file,
        builtin_hir_checks(language),
        builtin_hir_file_checks(language),
    )
}

/// Set this module's memo capacity.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    hir_diagnostics::set_lru_capacity(db, cap);
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    /// Every built-in HIR check reports a code, so configuration can turn
    /// it off (REQ-3915).
    #[test]
    fn every_hir_check_reports_a_code() {
        for language in [Language::Java, Language::Kotlin] {
            for check in builtin_hir_file_checks(language) {
                assert!(
                    !check.codes().is_empty(),
                    "{} reports no code",
                    check.name()
                );
            }
            for check in builtin_hir_checks(language) {
                assert!(
                    !check.codes().is_empty(),
                    "{} reports no code",
                    check.name()
                );
            }
        }
    }

    /// A check of implicit receivers reads the inference result its pass holds
    /// and infers no body again.
    #[test]
    fn a_check_of_implicit_receivers_infers_no_body_again() {
        let member = "class C(val size: Int) { fun f(): Int { return size } }";
        let outer = "class Outer(val size: Int) { class In { fun f(): Int { return size } } }";
        for (source, reported) in [
            (member, None),
            (outer, Some(DiagnosticKind::KInaccessibleOuterClassReceiver)),
        ] {
            let logs = Arc::new(parking_lot::Mutex::new(None));
            let mut db = TestDb::with_logs(logs.clone());
            let (file, _) = db.add_file_at("C.kt", source, Language::Kotlin);
            db.seal_workspace();
            *logs.lock() = Some(Vec::new());
            let found = hir_diagnostics(db.db(), file);
            assert!(found.iter().map(|d| d.kind).eq(reported), "{found:?}");
            let entries = logs.lock().take().expect("the log is on");
            let runs = |query: &str| {
                let is_run = |line: &&String| line.contains("WillExecute") && line.contains(query);
                entries.iter().filter(is_run).count()
            };
            assert!(runs("inference_acyclic(") > 0, "{source}");
            assert_eq!(runs("inference_cyclic("), 0, "{source}");
        }
    }
}
