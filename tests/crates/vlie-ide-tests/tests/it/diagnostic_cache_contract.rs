// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::time::Duration;

use rowan::TextRange;
use salsa::Setter as _;
use vlie_analysis::UnitReport;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_ide_diagnostic_reports::{DiagnosticCache, Invalidation, file_cross_file_surface};
use vlie_salsa::{AvailabilityLevel, SourceFile};
use vlie_test_mocks::TestDb;

fn test_db_with_files(files: &[(&str, &str, Language)]) -> (TestDb, Vec<SourceFile>) {
    let mut db = TestDb::new();
    let mut sources = Vec::with_capacity(files.len());
    for (path, text, lang) in files {
        let (sf, _) = db.add_file_at(path, text, *lang);
        sources.push(sf);
    }
    db.seal_workspace();
    (db, sources)
}

#[test]
fn partial_report_is_not_cached_and_evicts_prior_entry() {
    let (db, files) = test_db_with_files(&[("A.java", "class A {}", Language::Java)]);
    let a = files[0];
    let id = a.file_id(db.db());
    let mut cache = DiagnosticCache::new();

    let clean = UnitReport {
        unit: a,
        diagnostics: Arc::from([]),
        elapsed: Duration::ZERO,
        partial: false,
        capped: false,
    };
    assert!(cache.insert_report(db.db(), &clean, AvailabilityLevel::FullSemantic));
    assert!(cache.get(id, AvailabilityLevel::FullSemantic).is_some());

    let partial = UnitReport {
        unit: a,
        diagnostics: vec![Diagnostic::new(
            DiagnosticKind::JInternalError,
            TextRange::up_to(1.into()),
        )]
        .into(),
        elapsed: Duration::ZERO,
        partial: true,
        capped: false,
    };
    assert!(!cache.insert_report(db.db(), &partial, AvailabilityLevel::FullSemantic));
    assert!(cache.get(id, AvailabilityLevel::FullSemantic).is_none());
}

#[test]
fn generation_guard_rejects_stale_insert() {
    let (db, files) = test_db_with_files(&[("A.java", "class A {}", Language::Java)]);
    let a = files[0];
    let id = a.file_id(db.db());
    let mut cache = DiagnosticCache::new();
    let initial_gen = cache.generation();
    let (prepared_id, prepared) = DiagnosticCache::prepare_report(
        db.db(),
        &UnitReport {
            unit: a,
            diagnostics: Arc::from([]),
            elapsed: Duration::ZERO,
            partial: false,
            capped: false,
        },
    );
    cache.bump_generation();
    assert!(!cache.insert_prepared_if_generation(
        initial_gen,
        prepared_id,
        prepared,
        AvailabilityLevel::FullSemantic,
    ));
    assert!(cache.get(id, AvailabilityLevel::FullSemantic).is_none());
}

#[test]
fn related_file_invalidated_on_target_body_edit() {
    let (db, files) = test_db_with_files(&[
        ("Base.java", "class Base { void f() {} }", Language::Java),
        ("Sub.java", "class Sub extends Base {}", Language::Java),
        ("Other.java", "class Other {}", Language::Java),
    ]);
    let [base, sub, other] = [files[0], files[1], files[2]];
    let mut cache = DiagnosticCache::new();
    for sf in [base, other] {
        let report = UnitReport {
            unit: sf,
            diagnostics: Arc::from([]),
            elapsed: Duration::ZERO,
            partial: false,
            capped: false,
        };
        cache.insert_report(db.db(), &report, AvailabilityLevel::FullSemantic);
    }
    let diag = Diagnostic::new(DiagnosticKind::UnusedImport, TextRange::up_to(5.into()))
        .with_related(
            base.file_id(db.db()),
            TextRange::up_to(5.into()),
            "overridden method",
        );
    let sub_report = UnitReport {
        unit: sub,
        diagnostics: vec![diag].into(),
        elapsed: Duration::ZERO,
        partial: false,
        capped: false,
    };
    cache.insert_report(db.db(), &sub_report, AvailabilityLevel::FullSemantic);

    let inv = cache.invalidate_after_batch(&[base.file_id(db.db())], false);
    let Invalidation::Files(invalidated) = inv else {
        panic!("expected per-file invalidation, got {inv:?}");
    };
    assert!(invalidated.contains(&base.file_id(db.db())));
    assert!(invalidated.contains(&sub.file_id(db.db())));
    assert!(!invalidated.contains(&other.file_id(db.db())));
    assert!(
        cache
            .get(other.file_id(db.db()), AvailabilityLevel::FullSemantic)
            .is_some()
    );
}

#[test]
fn kotlin_comment_mentioning_contract_does_not_lower_bodies() {
    let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
    let mut db = TestDb::with_logs(logs.clone());
    let (file, _) = db.add_file_at(
        "Service.kt",
        "package app\n// honors the service contract\nfun handle(contractId: Int): Int { return contractId + 1 }\n",
        Language::Kotlin,
    );
    db.seal_workspace();
    let _ = file_cross_file_surface(db.db(), file);
    let queries = logs.lock().take().unwrap().join("\n");
    assert!(
        !queries.contains("function_body(") && !queries.contains("full_cst("),
        "unrelated mention of 'contract' must not trigger full parse or body lowering: {queries}"
    );
}

#[test]
fn kotlin_anonymous_object_in_contract_file_keeps_surface_equal() {
    let (mut db, files) = test_db_with_files(&[(
        "Lib.kt",
        "package app\n\
         import kotlin.contracts.*\n\
         fun requireNonNull(x: Any?) {\n\
             contract { returns() implies (x != null) }\n\
             if (x == null) throw IllegalArgumentException()\n\
         }\n",
        Language::Kotlin,
    )]);
    let lib = files[0];
    let before = file_cross_file_surface(db.db(), lib);
    let with_anon: Arc<str> = Arc::from(
        "package app\n\
         import kotlin.contracts.*\n\
         fun requireNonNull(x: Any?) {\n\
             contract { returns() implies (x != null) }\n\
             val helper = object : Any() { fun inner(): Int = 1 }\n\
             if (x == null || helper.inner() == 0) throw IllegalArgumentException()\n\
         }\n",
    );
    lib.set_text(db.db_mut())
        .to(vlie_salsa::SourceText::Loaded(with_anon.clone()));
    lib.set_content_hash(db.db_mut())
        .to(vlie_core::ContentHash::of(&with_anon));
    let after = file_cross_file_surface(db.db(), lib);
    assert_eq!(
        before, after,
        "adding an anonymous object inside a block body must not alter CrossFileSurface"
    );
}
