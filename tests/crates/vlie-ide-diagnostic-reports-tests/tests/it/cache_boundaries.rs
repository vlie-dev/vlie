// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::time::Duration;

use rowan::TextRange;
use salsa::Setter as _;
use vlie_analysis::UnitReport;
use vlie_core::{ContentHash, FileId};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_ide_diagnostic_reports::{DiagnosticCache, Invalidation, file_cross_file_surface};
use vlie_salsa::{AvailabilityLevel, SourceFile, SourceText};
use vlie_test_mocks::TestDb;

const LEVEL: AvailabilityLevel = AvailabilityLevel::FullSemantic;

fn report(unit: SourceFile) -> UnitReport {
    UnitReport {
        unit,
        diagnostics: Arc::from([]),
        elapsed: Duration::ZERO,
        partial: false,
        capped: false,
    }
}

#[test]
fn cached_report_restores_owned_diagnostics_and_cap() {
    let (mut db, file) = TestDb::single_java("class A {}");
    db.seal_workspace();
    let id = file.file_id(db.db());
    let mut report = report(file);
    report.diagnostics = Arc::from([Diagnostic::new(
        DiagnosticKind::UnusedImport,
        TextRange::up_to(1.into()),
    )]);
    report.elapsed = Duration::from_secs(1);
    report.capped = true;
    let mut cache = DiagnosticCache::new();
    let (prepared_id, prepared) = DiagnosticCache::prepare_report(db.db(), &report);
    assert_eq!(prepared_id, id);
    assert!(cache.insert_prepared_if_generation(cache.generation(), id, prepared, LEVEL));
    let stored = cache.get(id, LEVEL).unwrap();
    assert_eq!(stored.diagnostics, report.diagnostics);
    assert!(stored.capped);
    assert_eq!(
        cache.surface_of(id),
        Some(&file_cross_file_surface(db.db(), file))
    );
    let restored = stored.to_unit_report(file);
    assert!(restored.unit == file);
    assert_eq!(restored.diagnostics, report.diagnostics);
    assert_eq!(restored.elapsed, Duration::ZERO);
    assert!(restored.capped);
    assert!(!restored.partial);
}

#[test]
fn generation_changes_only_on_removal_and_explicit_invalidation() {
    let (mut db, file) = TestDb::single_java("class A {}");
    db.seal_workspace();
    let id = file.file_id(db.db());
    let unknown = FileId::new(100);
    let mut cache = DiagnosticCache::new();
    let generation = cache.generation();
    assert!(cache.insert_report(db.db(), &report(file), LEVEL));
    assert_eq!(cache.generation(), generation);
    assert!(!cache.remove(unknown));
    cache.retain(|_| true);
    cache.clear_if_availability_changed(LEVEL);
    assert_eq!(cache.generation(), generation);
    assert!(cache.remove(id));
    assert_eq!(cache.generation(), generation + 1);
    assert!(cache.surface_of(id).is_none());
    assert!(cache.is_empty());
    cache.clear();
    assert_eq!(cache.generation(), generation + 2);
    assert_eq!(cache.availability(), Some(LEVEL));
}

#[test]
fn availability_change_discards_old_entries_and_invalidates_prepared_reports() {
    let mut db = TestDb::new();
    let (a, a_id) = db.add_java("class A {}");
    let (b, b_id) = db.add_java("class B {}");
    db.seal_workspace();
    let mut cache = DiagnosticCache::new();
    assert_eq!(cache.availability(), None);
    cache.clear_if_availability_changed(LEVEL);
    assert_eq!(cache.generation(), 0);
    assert!(cache.insert_report(db.db(), &report(a), LEVEL));
    assert_eq!(cache.availability(), Some(LEVEL));
    let lexical = AvailabilityLevel::Lexical;
    assert!(cache.get(a_id, lexical).is_none());
    let (id, prepared) = DiagnosticCache::prepare_report(db.db(), &report(b));
    let generation = cache.generation();
    cache.clear_if_availability_changed(lexical);
    assert!(cache.is_empty());
    assert_eq!(cache.availability(), Some(lexical));
    assert!(!cache.insert_prepared_if_generation(generation, id, prepared, LEVEL));
    assert!(cache.insert_report(db.db(), &report(b), lexical));
    assert!(cache.get(b_id, lexical).is_some());
    assert!(cache.insert_report(db.db(), &report(a), LEVEL));
    assert!(cache.get(b_id, lexical).is_none());
    assert!(cache.get(a_id, LEVEL).is_some());
}

#[test]
fn retain_and_batch_invalidation_preserve_unaffected_entries() {
    let mut db = TestDb::new();
    let (a, a_id) = db.add_java("class A {}");
    let (b, b_id) = db.add_java("class B {}");
    let (c, c_id) = db.add_java("class C {}");
    db.seal_workspace();
    let mut cache = DiagnosticCache::new();
    for file in [a, b, c] {
        assert!(cache.insert_report(db.db(), &report(file), LEVEL));
    }
    cache.retain(|id| id != b_id);
    assert_eq!(cache.generation(), 1);
    assert!(cache.get(b_id, LEVEL).is_none());
    assert!(cache.get(c_id, LEVEL).is_some());
    assert_eq!(
        cache.invalidate_after_batch(&[a_id, b_id, a_id], false),
        Invalidation::Files(vec![a_id, b_id])
    );
    assert_eq!(cache.generation(), 2);
    assert!(cache.get(a_id, LEVEL).is_none());
    assert!(cache.get(c_id, LEVEL).is_some());
    assert_eq!(cache.invalidate_after_batch(&[], true), Invalidation::All);
    assert_eq!(cache.generation(), 3);
    assert!(cache.is_empty());
}

#[test]
fn cross_file_surface_tracks_signatures_and_kotlin_contract_effects() {
    for (language, original, body, signature) in [
        (
            vlie_core::Language::Java,
            "class A { int f() { return 1; } }",
            "class A { int f() { return 2; } }",
            "class A { long f() { return 2; } }",
        ),
        (
            vlie_core::Language::Kotlin,
            "fun f(): Int { return 1 }",
            "fun f(): Int { return 2 }",
            "fun f(): Long { return 2 }",
        ),
        (
            vlie_core::Language::Kotlin,
            "import kotlin.contracts.*\nfun f(x: Any?) { contract { returns() implies (x != null) }; println(x) }",
            "import kotlin.contracts.*\nfun f(x: Any?) { contract { returns() implies (x != null) }; println(1) }",
            "import kotlin.contracts.*\nfun f(x: Any?) { contract { returns() implies (x == null) }; println(1) }",
        ),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_lang(original, language);
        db.seal_workspace();
        let before = file_cross_file_surface(db.db(), file);
        let edit = |db: &mut TestDb, text: &str| {
            file.set_text(db.db_mut())
                .to(SourceText::Loaded(Arc::from(text)));
            file.set_content_hash(db.db_mut()).to(ContentHash::of(text));
        };
        edit(&mut db, body);
        assert_eq!(file_cross_file_surface(db.db(), file), before);
        edit(&mut db, signature);
        assert_ne!(file_cross_file_surface(db.db(), file), before);
    }
}

#[test]
fn a_direct_level_change_rejects_an_old_generations_prepared_report() {
    let mut db = TestDb::at_availability(AvailabilityLevel::Lexical);
    let (a, a_id) = db.add_java("class A {}");
    let (b, b_id) = db.add_java("class B {}");
    db.seal_workspace();
    let mut cache = DiagnosticCache::new();
    assert!(cache.insert_report(db.db(), &report(a), AvailabilityLevel::Lexical));
    let generation = cache.generation();
    let (prepared_id, prepared) = DiagnosticCache::prepare_report(db.db(), &report(a));
    db.db_mut().set_availability(LEVEL);
    assert!(cache.insert_report(db.db(), &report(b), LEVEL));
    assert_ne!(cache.generation(), generation);
    assert!(!cache.insert_prepared_if_generation(
        generation,
        prepared_id,
        prepared,
        AvailabilityLevel::Lexical
    ));
    assert!(cache.get(a_id, AvailabilityLevel::Lexical).is_none());
    assert!(cache.get(b_id, LEVEL).is_some());
    assert_eq!(cache.availability(), Some(LEVEL));
}

#[test]
fn observing_a_new_level_while_empty_invalidates_prepared_reports() {
    for clear_before_prepare in [false, true] {
        let mut db = TestDb::at_availability(AvailabilityLevel::Lexical);
        let (a, a_id) = db.add_java("class A {}");
        let (b, b_id) = db.add_java("class B {}");
        db.seal_workspace();
        let mut cache = DiagnosticCache::new();
        cache.clear_if_availability_changed(AvailabilityLevel::Lexical);
        if clear_before_prepare {
            cache.clear();
        }
        let generation = cache.generation();
        let (_, prepared) = DiagnosticCache::prepare_report(db.db(), &report(a));
        assert!(cache.is_empty());
        assert_eq!(cache.availability(), Some(AvailabilityLevel::Lexical));
        db.db_mut().set_availability(LEVEL);
        cache.clear_if_availability_changed(LEVEL);
        assert!(cache.is_empty());
        assert_ne!(cache.generation(), generation);
        let current = cache.generation();
        assert!(cache.insert_report(db.db(), &report(b), LEVEL));
        assert_eq!(cache.generation(), current);
        assert!(!cache.insert_prepared_if_generation(
            generation,
            a_id,
            prepared,
            AvailabilityLevel::Lexical
        ));
        assert!(cache.get(b_id, LEVEL).is_some());
        assert!(cache.get(a_id, AvailabilityLevel::Lexical).is_none());
    }
}

#[test]
fn first_availability_observation_rejects_an_earlier_level_at_the_same_generation() {
    let mut db = TestDb::at_availability(AvailabilityLevel::Lexical);
    let (a, a_id) = db.add_java("class A {}");
    let (b, b_id) = db.add_java("class B {}");
    db.seal_workspace();
    let mut cache = DiagnosticCache::new();
    let generation = cache.generation();
    let (_, prepared) = DiagnosticCache::prepare_report(db.db(), &report(a));
    db.db_mut().set_availability(LEVEL);
    cache.clear_if_availability_changed(LEVEL);
    assert!(cache.insert_report(db.db(), &report(b), LEVEL));
    assert_eq!(cache.generation(), generation);
    assert!(!cache.insert_prepared_if_generation(
        generation,
        a_id,
        prepared,
        AvailabilityLevel::Lexical
    ));
    assert_eq!(cache.availability(), Some(LEVEL));
    assert!(cache.get(b_id, LEVEL).is_some());
}
