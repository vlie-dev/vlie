// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::views`: `view_labels` and `merge_views`.

use std::collections::BTreeMap;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_analysis_symbols::views::{merge_views, view_labels};
use vlie_core::FileId;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::{Compilation, CompilationId, FileCompilations, TestDb};

fn labels(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

fn comp_id(module: &str, name: &str) -> CompilationId {
    CompilationId {
        module: SmolStr::new(module),
        name: SmolStr::new(name),
    }
}

fn install_compilations(db: &mut TestDb, entries: &[(FileId, &str, &str)]) {
    let mut by_file = BTreeMap::new();
    let mut compilations = BTreeMap::new();
    for &(file_id, module, name) in entries {
        let id = comp_id(module, name);
        by_file.insert(file_id, id.clone());
        compilations.entry(id).or_insert_with(Compilation::default);
    }
    let fc = FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(fc);
}

// ---------------------------------------------------------------------------
// Migrated core invariants
// ---------------------------------------------------------------------------

#[test]
fn an_item_every_view_reports_appears_once_unlabelled() {
    let views = labels(&["main", "test"]);
    let merged = merge_views(
        &views,
        [(0, "shared"), (1, "shared")],
        |a, b| a == b,
        |_, _| {},
    );
    assert_eq!(merged, vec![("shared", Vec::<String>::new())]);
}

#[test]
fn an_item_some_views_report_carries_their_labels() {
    let views = labels(&["main", "test", "bench"]);
    let merged = merge_views(
        &views,
        [(2, "partial"), (0, "partial"), (1, "test-only")],
        |a, b| a == b,
        |_, _| {},
    );
    assert_eq!(
        merged,
        vec![
            ("partial", labels(&["bench", "main"])),
            ("test-only", labels(&["test"])),
        ]
    );
}

#[test]
fn a_single_view_keeps_every_item() {
    let views = labels(&["main"]);
    let merged = merge_views(
        &views,
        [(0, "first"), (0, "first"), (0, "second")],
        |a, b| a == b,
        |_, _| panic!("single-view merge must not combine items"),
    );
    assert_eq!(
        merged,
        vec![
            ("first", Vec::<String>::new()),
            ("first", Vec::<String>::new()),
            ("second", Vec::<String>::new()),
        ]
    );
}

#[test]
fn a_view_no_compilation_claims_has_an_empty_label() {
    let mut db = TestDb::new();
    let (_, claimed) = db.add_java("class Claimed {}");
    let (_, unclaimed) = db.add_java("class Unclaimed {}");
    db.seal_workspace();

    // Before FileCompilations is installed, every view is unclaimed.
    assert_eq!(
        view_labels(db.db(), &[claimed, unclaimed]),
        labels(&["", ""])
    );

    // Once only `claimed` belongs to a compilation, `unclaimed` still gets "".
    install_compilations(&mut db, &[(claimed, "app", "main")]);
    assert_eq!(
        view_labels(db.db(), &[claimed, unclaimed]),
        labels(&["main", ""])
    );
}

#[test]
fn duplicate_view_labels_still_unlabel_when_every_view_reports() {
    let views = labels(&["main", "main"]);
    let merged = merge_views(
        &views,
        [(0, "both"), (1, "both"), (0, "first-only")],
        |a, b| a == b,
        |_, _| {},
    );
    assert_eq!(
        merged,
        vec![
            ("both", Vec::<String>::new()),
            ("first-only", labels(&["main"])),
        ]
    );
}

// ---------------------------------------------------------------------------
// view_labels coverage
// ---------------------------------------------------------------------------

#[test]
fn view_labels_handles_empty_and_single_views() {
    let mut db = TestDb::new();
    let (_, f0) = db.add_java("class A {}");
    db.seal_workspace();

    assert!(view_labels(db.db(), &[]).is_empty());
    assert_eq!(view_labels(db.db(), &[f0]), labels(&[""]));

    install_compilations(&mut db, &[(f0, "core", "main")]);
    assert!(view_labels(db.db(), &[]).is_empty());
    assert_eq!(view_labels(db.db(), &[f0]), labels(&["main"]));
}

#[test]
fn view_labels_omits_module_prefix_when_all_claimed_views_share_one_module() {
    let mut db = TestDb::new();
    let (_, f_main) = db.add_java("class Shared {}");
    let (_, f_test) = db.add_java("class Shared {}");
    let (_, f_bench) = db.add_java("class Shared {}");
    let (_, f_loose) = db.add_java("class Shared {}");
    db.seal_workspace();

    install_compilations(
        &mut db,
        &[
            (f_main, "service", "main"),
            (f_test, "service", "test"),
            (f_bench, "service", "jmh"),
        ],
    );

    // Claimed views in one module keep bare compilation names, in caller order.
    assert_eq!(
        view_labels(db.db(), &[f_bench, f_main, f_test]),
        labels(&["jmh", "main", "test"])
    );

    // Mixing an unclaimed FileId does not count as a second module.
    assert_eq!(
        view_labels(db.db(), &[f_loose, f_main, f_test]),
        labels(&["", "main", "test"])
    );
}

#[test]
fn view_labels_qualifies_with_module_name_across_multiple_modules() {
    let mut db = TestDb::new();
    let (_, f_app_main) = db.add_java("class Shared {}");
    let (_, f_app_test) = db.add_java("class Shared {}");
    let (_, f_lib_main) = db.add_java("class Shared {}");
    let (_, f_unclaimed) = db.add_java("class Shared {}");
    db.seal_workspace();

    install_compilations(
        &mut db,
        &[
            (f_app_main, "app", "main"),
            (f_app_test, "app", "test"),
            (f_lib_main, "lib", "main"),
        ],
    );

    assert_eq!(
        view_labels(db.db(), &[f_app_main, f_lib_main]),
        labels(&["app:main", "lib:main"])
    );

    // Unclaimed view stays empty while claimed views stay qualified.
    assert_eq!(
        view_labels(db.db(), &[f_app_test, f_unclaimed, f_lib_main, f_app_main]),
        labels(&["app:test", "", "lib:main", "app:main"])
    );

    // Querying a subset belonging to only one module omits the module prefix.
    assert_eq!(
        view_labels(db.db(), &[f_app_main, f_app_test]),
        labels(&["main", "test"])
    );
}

#[test]
fn view_labels_reflects_updated_file_compilations() {
    let mut db = TestDb::new();
    let (_, f0) = db.add_java("class A {}");
    let (_, f1) = db.add_java("class A {}");
    db.seal_workspace();

    install_compilations(&mut db, &[(f0, "modA", "main"), (f1, "modA", "test")]);
    assert_eq!(view_labels(db.db(), &[f0, f1]), labels(&["main", "test"]));

    install_compilations(&mut db, &[(f0, "modA", "main"), (f1, "modB", "test")]);
    assert_eq!(
        view_labels(db.db(), &[f0, f1]),
        labels(&["modA:main", "modB:test"])
    );
}

// ---------------------------------------------------------------------------
// merge_views edge cases & semantics
// ---------------------------------------------------------------------------

#[test]
fn merge_views_with_zero_labels_passes_items_through_unlabelled() {
    let views: Vec<String> = Vec::new();
    let merged = merge_views(
        &views,
        [(0, "a"), (1, "a"), (2, "b")],
        |_, _| panic!("same must not run when labels.len() <= 1"),
        |_, _| panic!("combine must not run when labels.len() <= 1"),
    );
    assert_eq!(
        merged,
        vec![
            ("a", Vec::<String>::new()),
            ("a", Vec::<String>::new()),
            ("b", Vec::<String>::new()),
        ]
    );
}

#[test]
fn merge_views_with_empty_reports_returns_empty() {
    let views = labels(&["main", "test", "android"]);
    let merged = merge_views(
        &views,
        std::iter::empty::<(usize, &str)>(),
        |a, b| a == b,
        |_, _| {},
    );
    assert!(merged.is_empty());
}

#[test]
fn merge_views_same_view_duplicates_do_not_satisfy_all_views_threshold() {
    let views = labels(&["main", "test"]);
    let combine_calls = std::cell::Cell::new(0usize);
    let merged = merge_views(
        &views,
        [(0, "dup"), (0, "dup"), (0, "dup")],
        |a, b| a == b,
        |_, _| combine_calls.set(combine_calls.get() + 1),
    );

    // Three reports from view 0 alone count as 1 distinct view, not 2.
    assert_eq!(combine_calls.get(), 2);
    assert_eq!(merged, vec![("dup", labels(&["main"]))]);
}

#[test]
fn merge_views_invokes_combine_in_report_order_and_mutates_first_item() {
    #[derive(Debug, PartialEq, Eq)]
    struct Item {
        key: &'static str,
        sources: Vec<u32>,
    }

    let views = labels(&["jvm", "js", "native"]);
    let reports = [
        (
            2,
            Item {
                key: "k1",
                sources: vec![20],
            },
        ),
        (
            0,
            Item {
                key: "k2",
                sources: vec![1],
            },
        ),
        (
            0,
            Item {
                key: "k1",
                sources: vec![10],
            },
        ),
        (
            1,
            Item {
                key: "k1",
                sources: vec![30],
            },
        ),
        (
            2,
            Item {
                key: "k2",
                sources: vec![2],
            },
        ),
    ];

    let merged = merge_views(
        &views,
        reports,
        |a, b| a.key == b.key,
        |existing, incoming| existing.sources.extend(incoming.sources),
    );

    assert_eq!(
        merged,
        vec![
            (
                Item {
                    key: "k1",
                    sources: vec![20, 10, 30],
                },
                Vec::<String>::new(),
            ),
            (
                Item {
                    key: "k2",
                    sources: vec![1, 2],
                },
                labels(&["jvm", "native"]),
            ),
        ]
    );
}

#[test]
fn merge_views_sorts_and_deduplicates_labels_across_four_views() {
    let views = labels(&["zebra", "alpha", "alpha", "middle"]);
    let merged = merge_views(
        &views,
        [
            // Views 1 and 2 share label "alpha" (2 of 4 views -> deduped to ["alpha"]).
            (1, "alpha-pair"),
            (2, "alpha-pair"),
            // Views 0, 3, 2 report -> sorted & deduped ["alpha", "middle", "zebra"].
            (0, "three"),
            (3, "three"),
            (2, "three"),
            // All four distinct view indices -> unlabelled.
            (3, "all-four"),
            (1, "all-four"),
            (0, "all-four"),
            (2, "all-four"),
        ],
        |a, b| a == b,
        |_, _| {},
    );

    assert_eq!(
        merged,
        vec![
            ("alpha-pair", labels(&["alpha"])),
            ("three", labels(&["alpha", "middle", "zebra"])),
            ("all-four", Vec::<String>::new()),
        ]
    );
}

#[test]
fn merge_views_out_of_bounds_view_index_falls_back_to_empty_label() {
    let views = labels(&["main", "test"]);
    let merged = merge_views(&views, [(99, "orphan")], |a, b| a == b, |_, _| {});
    assert_eq!(merged, vec![("orphan", labels(&[""]))]);
}

#[test]
fn merge_views_preserves_first_report_order_across_interleaved_views() {
    let views = labels(&["c", "a", "b"]);
    let merged = merge_views(
        &views,
        [
            (2, "first"),
            (1, "second"),
            (0, "third"),
            (1, "first"),
            (0, "second"),
            (2, "second"),
        ],
        |a, b| a == b,
        |_, _| {},
    );

    assert_eq!(
        merged,
        vec![
            ("first", labels(&["a", "b"])),
            ("second", Vec::<String>::new()),
            ("third", labels(&["c"])),
        ]
    );
}

#[test]
fn view_labels_and_merge_views_integrate_with_diagnostics() {
    let mut db = TestDb::new();
    let (_, main_view) = db.add_java("class Shared { int x; }");
    let (_, test_view) = db.add_java("class Shared { int x; }");
    let (_, extra_view) = db.add_java("class Shared { int x; }");
    db.seal_workspace();

    install_compilations(
        &mut db,
        &[
            (main_view, "core", "main"),
            (test_view, "core", "test"),
            (extra_view, "api", "main"),
        ],
    );

    let view_names = view_labels(db.db(), &[main_view, test_view, extra_view]);
    assert_eq!(view_names, labels(&["core:main", "core:test", "api:main"]));

    let range_a = TextRange::new(TextSize::from(0), TextSize::from(5));
    let range_b = TextRange::new(TextSize::from(6), TextSize::from(12));

    let d0 = Diagnostic::new(DiagnosticKind::JExpectedSemicolon, range_a).with_related(
        main_view,
        range_a,
        "from core:main",
    );
    let d1 = Diagnostic::new(DiagnosticKind::JExpectedSemicolon, range_a).with_related(
        extra_view,
        range_a,
        "from api:main",
    );
    let d2 = Diagnostic::new(DiagnosticKind::JUnexpectedChar, range_b);
    let d3 = Diagnostic::new(DiagnosticKind::JUnexpectedChar, range_b);
    let d4 = Diagnostic::new(DiagnosticKind::JUnexpectedChar, range_b);

    let merged = merge_views(
        &view_names,
        [(0, d0), (2, d1), (0, d2), (1, d3), (2, d4)],
        |a, b| a.kind == b.kind && a.range == b.range,
        |existing, incoming| {
            for rel in incoming.related() {
                *existing = existing
                    .clone()
                    .with_related(rel.file, rel.range, rel.message.clone());
            }
        },
    );

    assert_eq!(merged.len(), 2);
    assert_eq!(merged[0].0.kind, DiagnosticKind::JExpectedSemicolon);
    assert_eq!(merged[0].0.related().len(), 2);
    assert_eq!(merged[0].1, labels(&["api:main", "core:main"]));

    assert_eq!(merged[1].0.kind, DiagnosticKind::JUnexpectedChar);
    assert!(merged[1].1.is_empty());
}
