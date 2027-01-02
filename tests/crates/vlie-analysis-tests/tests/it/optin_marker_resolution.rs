// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_hir_kotlin::hir::optin::{LEVEL_READS, optin_level_is_error};
use vlie_diagnostics::DiagnosticKind;

#[test]
fn marker_level_is_shared_across_calls_and_follows_edits() {
    let mut db = vlie_test_mocks::TestDb::new();
    db.add_kotlin("package kotlin\nannotation class RequiresOptIn(val message: String = \"\", val level: Level = Level.ERROR) { enum class Level { WARNING, ERROR } }");
    let marker =
        "package api\n@RequiresOptIn(level = RequiresOptIn.Level.ERROR) annotation class Marker";
    let (source, _) = db.add_kotlin(marker);
    let (uses, _) = db.add_kotlin(
        "package api\n@Marker fun call() {}\nfun f() { call(); call() }\nfun g() { call() }\n@Marker fun accepted() { call(); call() }",
    );
    db.seal_workspace();
    let check = |db: &vlie_test_mocks::TestDb, expected| {
        LEVEL_READS.with(|count| count.set(0));
        let diagnostics = vlie_analysis_hir_context::run_hir_checks(
            db.db(),
            uses,
            vlie_analysis_hir_kotlin::hir::body_checks(),
            vlie_analysis_hir_kotlin::hir::file_checks(),
        );
        assert_eq!(
            diagnostics
                .iter()
                .filter(|d| d.kind == DiagnosticKind::KOptInUsageError)
                .count(),
            expected
        );
        assert_eq!(LEVEL_READS.with(std::cell::Cell::get), 1);
    };
    check(&db, 3);
    db.set_file_text(source, &marker.replace("ERROR", "WARNING"));
    check(&db, 0);
    db.set_file_text(source, marker);
    check(&db, 3);
}

#[test]
fn unresolved_enum_entry_does_not_establish_an_error_level() {
    let (mut db, _) = vlie_test_mocks::TestDb::single_kotlin(
        "enum class Other { WARNING }\n@RequiresOptIn(level = Other.ERROR) annotation class Marker",
    );
    db.seal_workspace();
    let db = db.db();
    let marker = vlie_declaration_index::resolve_type_id(db, "", "Marker").expect("source marker");
    let decl = vlie_declaration_index::type_decl(db, marker);
    let annotations = decl.annotations(db);
    assert_eq!(
        annotations[0].arguments[0]
            .enum_constant
            .as_ref()
            .map(|name| name.as_str()),
        Some("ERROR")
    );
    assert!(!optin_level_is_error(db, &decl, 0, &annotations[0], 1));
}
