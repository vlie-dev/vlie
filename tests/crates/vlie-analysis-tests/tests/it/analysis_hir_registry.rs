// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_analysis::{builtin_hir_checks, builtin_hir_file_checks, hir_diagnostics};
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_test_mocks::TestDb;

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
