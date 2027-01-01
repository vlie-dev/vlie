// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use salsa::Setter as _;
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{AvailabilityLevel, SourceFile, SourcePaths, TestDb};

use std::sync::Arc;
use vlie_ide_diagnostic_reports::{DiagnosticCache, Invalidation, file_cross_file_surface};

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
fn source_path_miss_invalidates_second_file_in_both_directions() {
    let (mut db, files) = test_db_with_files(&[
        (
            "src/First.java",
            "class First { void f() { p.A a = null; } }",
            Language::Java,
        ),
        (
            "src/Second.java",
            "class Second { void g() { p.A a = null; } }",
            Language::Java,
        ),
        (
            "src/Other.java",
            "class Other { void h() {} }",
            Language::Java,
        ),
        (
            "sp/p/A.java",
            "package q; public class A {}",
            Language::Java,
        ),
    ]);
    let [first, second, other, sp] = [files[0], files[1], files[2], files[3]];
    let sp_id = sp.file_id(db.db());
    let first_id = first.file_id(db.db());
    let second_id = second.file_id(db.db());
    let other_id = other.file_id(db.db());
    let paths = SourcePaths::new(
        db.db(),
        Default::default(),
        Some(vec!["sp".into()]),
        [sp_id].into_iter().collect(),
    );
    db.db_mut().set_source_paths(paths);

    let mut cache = DiagnosticCache::new();
    let reports = vlie_analysis::diagnostics_for(
        db.db(),
        &[first, second, other],
        &vlie_analysis::Schedule::Given,
        vlie_analysis::Jobs::Serial,
    )
    .unwrap();
    // First reports J06010; Second had J06010 deduplicated out of its final
    // diagnostics, yet still records the miss.
    assert!(
        reports[0]
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::SourceFileWithoutClass)
    );
    assert!(
        reports[1]
            .diagnostics
            .iter()
            .all(|d| d.kind != DiagnosticKind::SourceFileWithoutClass)
    );
    for report in &reports {
        cache.insert_report(db.db(), report, AvailabilityLevel::FullSemantic);
    }
    assert!(
        vlie_analysis::has_source_path_miss(db.db(), second)
    );
    assert!(
        !vlie_analysis::has_source_path_miss(db.db(), other)
    );

    // Direction 1: body edit removes First's reference to p.A.
    let before = cache.surface_of(first_id).unwrap().clone();
    let edited_first: Arc<str> = Arc::from("class First { void f() { int x = 1; } }");
    first
        .set_text(db.db_mut())
        .to(vlie_salsa::SourceText::Loaded(edited_first.clone()));
    first
        .set_content_hash(db.db_mut())
        .to(vlie_core::ContentHash::of(&edited_first));
    let after = file_cross_file_surface(db.db(), first);
    assert_eq!(before, after);
    let inv = cache.invalidate_after_batch(&[first_id], false);
    let Invalidation::Files(invalidated) = inv else {
        panic!("expected per-file invalidation, got {inv:?}");
    };
    assert!(invalidated.contains(&first_id));
    assert!(invalidated.contains(&second_id));
    assert!(!invalidated.contains(&other_id));

    // Re-analyze First and Second: now Second reports J06010.
    let refreshed = vlie_analysis::diagnostics_for(
        db.db(),
        &[first, second],
        &vlie_analysis::Schedule::Given,
        vlie_analysis::Jobs::Serial,
    )
    .unwrap();
    assert!(
        refreshed[0]
            .diagnostics
            .iter()
            .all(|d| d.kind != DiagnosticKind::SourceFileWithoutClass)
    );
    assert!(
        refreshed[1]
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::SourceFileWithoutClass)
    );
    for report in &refreshed {
        cache.insert_report(db.db(), report, AvailabilityLevel::FullSemantic);
    }

    // Direction 2: body edit re-introduces p.A in First -> Second is invalidated
    // again and drops J06010.
    let restored_first: Arc<str> = Arc::from("class First { void f() { p.A a = null; } }");
    first
        .set_text(db.db_mut())
        .to(vlie_salsa::SourceText::Loaded(restored_first.clone()));
    first
        .set_content_hash(db.db_mut())
        .to(vlie_core::ContentHash::of(&restored_first));
    let inv = cache.invalidate_after_batch(&[first_id], false);
    let Invalidation::Files(invalidated) = inv else {
        panic!("expected per-file invalidation, got {inv:?}");
    };
    assert!(invalidated.contains(&second_id));
    let refreshed_again = vlie_analysis::diagnostics_for(
        db.db(),
        &[first, second],
        &vlie_analysis::Schedule::Given,
        vlie_analysis::Jobs::Serial,
    )
    .unwrap();
    assert!(
        refreshed_again[0]
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::SourceFileWithoutClass)
    );
    assert!(
        refreshed_again[1]
            .diagnostics
            .iter()
            .all(|d| d.kind != DiagnosticKind::SourceFileWithoutClass)
    );
}
