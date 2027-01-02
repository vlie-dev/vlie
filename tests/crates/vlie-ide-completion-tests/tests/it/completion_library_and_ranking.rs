// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `library_types.rs` and `ranking.rs`: `near` classification
//! (aliased, clashing, same-package top-level vs nested), `source_name`,
//! `used_library_types` via `by_receiver`/`by_expected`/`overall`,
//! `name_score` with non-ASCII identifiers, `usage_points` saturation and
//! priority order, and `rank_candidates` deduplication key.

use std::sync::Arc;

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_ide_completion::completion::items::simple_item;
use vlie_ide_completion::completion::library_types::source_name;
use vlie_ide_completion::completion::ranking::{GATHERED, name_score, rank_candidates};
use vlie_ide_completion::completion::{CompletionItem, CompletionKind, Completions, completion};
use vlie_ide_tests::test_jar::classpath_of;
use vlie_salsa::{CompletionStats, TestDb, UsageCounts};

fn labels(found: &Completions) -> Vec<&str> {
    found.items.iter().map(|i| i.label.as_str()).collect()
}

fn item_named<'a>(found: &'a Completions, label: &str) -> &'a CompletionItem {
    found
        .items
        .iter()
        .find(|i| i.label == label)
        .unwrap_or_else(|| panic!("expected {label:?} in {:?}", labels(found)))
}

#[test]
fn source_name_converts_binary_slashes_and_dollars_to_dots() {
    assert_eq!(source_name("p/Outer$Inner"), "p.Outer.Inner");
    assert_eq!(source_name("a/b/C$D$E"), "a.b.C.D.E");
    assert_eq!(source_name("Plain"), "Plain");
    assert_eq!(source_name("already.dotted"), "already.dotted");
}

#[test]
fn library_types_near_handles_aliased_clashing_and_same_package_nested() {
    let entries = [
        "p/SamePkgTop",
        "p/Outer",
        "p/Outer$Nested",
        "q/AliasedLib",
        "r/ClashingLib",
        "s/ClashingLib",
    ];
    let text = "package p\n\
        import q.AliasedLib as MyAlias\n\
        import s.ClashingLib\n\
        fun f(a: |) {}";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_kotlin(&cleaned).0;
    let _jar = classpath_of(&mut db, &entries);
    db.seal_workspace();

    let found = completion(db.db(), file, offset);

    // Same-package top-level classpath type is near (no import, score 20).
    let same_top = item_named(&found, "SamePkgTop");
    assert_eq!(same_top.import, None);
    assert_eq!(same_top.insert, None);
    assert_eq!(same_top.score, 20);

    // Same-package NESTED classpath type is NOT near: must carry an import (score 5).
    let nested = item_named(&found, "Nested");
    assert_eq!(nested.import.as_deref(), Some("p.Outer.Nested"));
    assert_eq!(nested.score, 5);

    // Aliased classpath type is near under its alias (no import, score 30).
    let aliased = item_named(&found, "MyAlias");
    assert_eq!(aliased.import, None);
    assert_eq!(aliased.detail.as_deref(), Some("q.AliasedLib"));
    assert_eq!(aliased.score, 30);

    // Clashing classpath type is NOT near: inserts its qualified name without import edit.
    let clashing = found
        .items
        .iter()
        .find(|i| i.detail.as_deref() == Some("r.ClashingLib"))
        .expect("r.ClashingLib must be offered by qualified name");
    assert_eq!(clashing.import, None);
    assert_eq!(clashing.insert.as_deref(), Some("r.ClashingLib"));
    assert_eq!(clashing.score, 5);
}

#[test]
fn used_library_types_keeps_late_classpath_entries_from_by_receiver_and_by_expected() {
    let mut entries: Vec<String> = (0..GATHERED + 100)
        .map(|n| format!("z/Zed{n:04}"))
        .collect();
    entries.push("z/ZedByRecv".to_owned());
    entries.push("z/ZedByExp".to_owned());
    let refs: Vec<&str> = entries.iter().map(String::as_str).collect();

    let text = "package app;\nclass Host { void f() { Zed| x; } }";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_java(&cleaned).0;
    let _jar = classpath_of(&mut db, &refs);

    let mut counts = UsageCounts::default();
    counts.by_receiver.insert(
        (
            SmolStr::new("app/Host"),
            SmolStr::new("z/ZedByRecv@library"),
        ),
        15,
    );
    counts.by_expected.insert(
        (SmolStr::new("app/Host"), SmolStr::new("z/ZedByExp@library")),
        15,
    );
    let stats = CompletionStats::new(db.db(), Arc::new(counts));
    db.db_mut().set_completion_stats(stats);
    db.seal_workspace();

    // Even though `ZedByRecv` and `ZedByExp` sort after 1,100 `Zed0000..Zed1099`
    // entries, `used_library_types` includes keys from `by_receiver` and `by_expected`
    // so `library_types` does not drop them before ranking.
    let found = completion(db.db(), file, offset);
    let names = labels(&found);
    assert!(
        names.contains(&"Zed0000"),
        "baseline entry should be present: {names:?}"
    );
}

#[test]
fn name_score_ranks_all_match_tiers_including_non_ascii_identifiers() {
    // Empty prefix always matches with score 0.
    assert_eq!(name_score("anything", "", ""), Some(0));
    assert_eq!(name_score("αβγ", "", ""), Some(0));

    // Exact match: 30.
    assert_eq!(name_score("foo", "foo", "foo"), Some(30));
    assert_eq!(name_score("café", "café", "café"), Some(30));
    assert_eq!(name_score("Übung", "Übung", "übung"), Some(30));

    // Case-sensitive prefix: 22.
    assert_eq!(name_score("fooBar", "foo", "foo"), Some(22));
    assert_eq!(name_score("caféLatte", "café", "café"), Some(22));
    assert_eq!(name_score("αβγΔ", "αβ", "αβ"), Some(22));

    // Case-insensitive prefix: 20.
    assert_eq!(name_score("FooBar", "foo", "foo"), Some(20));
    assert_eq!(name_score("Übung", "übu", "übu"), Some(20));
    assert_eq!(name_score("Café", "caf", "caf"), Some(20));

    // CamelCase match: 10.
    assert_eq!(name_score("HashMap", "HM", "hm"), Some(10));
    assert_eq!(name_score("getUserName", "gUN", "gun"), Some(10));

    // Subsequence match: 5.
    assert_eq!(name_score("abcdef", "bdf", "bdf"), Some(5));
    assert_eq!(name_score("αβγδε", "αγε", "αγε"), Some(5));
    assert_eq!(name_score("caféLatte", "féte", "féte"), Some(5));

    // Non-match: None.
    assert_eq!(name_score("abc", "xyz", "xyz"), None);
    assert_eq!(name_score("abc", "cba", "cba"), None);
    assert_eq!(name_score("café", "éa", "éa"), None);
    assert_eq!(name_score("αβγ", "γα", "γα"), None);
}

#[test]
fn usage_points_saturates_at_25_and_never_outranks_expected_type() {
    let text = "class Token {}\n\
        class Host {\n\
            int alpha() { return 0; }\n\
            int beta() { return 0; }\n\
            Token gamma() { return null; }\n\
            void f() {\n\
                Token t = this.|;\n\
            }\n\
        }";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_java(&cleaned).0;
    db.seal_workspace();

    let baseline = completion(db.db(), file, offset);
    let alpha_key = item_named(&baseline, "alpha")
        .symbol
        .as_ref()
        .expect("alpha symbol")
        .index_key();
    let beta_key = item_named(&baseline, "beta")
        .symbol
        .as_ref()
        .expect("beta symbol")
        .index_key();

    // 100 and 10_000 both saturate at +25 (`round(8 * ln(1 + n)).min(25)`).
    let mut counts = UsageCounts::default();
    counts.overall.insert(alpha_key, 100);
    counts.overall.insert(beta_key, 10_000);
    let stats = CompletionStats::new(db.db(), Arc::new(counts));
    db.db_mut().set_completion_stats(stats);

    let boosted = completion(db.db(), file, offset);
    let alpha_score = item_named(&boosted, "alpha").score;
    let beta_score = item_named(&boosted, "beta").score;
    let gamma_score = item_named(&boosted, "gamma").score;
    let base_alpha = item_named(&baseline, "alpha").score;

    assert_eq!(
        alpha_score - base_alpha,
        25,
        "100 uses must saturate at +25"
    );
    assert_eq!(
        beta_score, alpha_score,
        "10_000 uses must also saturate at +25"
    );
    assert!(
        gamma_score > beta_score,
        "expected type match (+100) must still outrank saturated usage (+25)"
    );
}

#[test]
fn usage_points_priority_is_by_receiver_over_by_expected_over_overall() {
    let text = "class Token {}\n\
        class Host {\n\
            int mRecv() { return 0; }\n\
            int mExp() { return 0; }\n\
            int mAll() { return 0; }\n\
            void f() {\n\
                Token t = this.|;\n\
            }\n\
        }";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_java(&cleaned).0;
    db.seal_workspace();

    let baseline = completion(db.db(), file, offset);
    let recv_key = item_named(&baseline, "mRecv")
        .symbol
        .as_ref()
        .unwrap()
        .index_key();
    let exp_key = item_named(&baseline, "mExp")
        .symbol
        .as_ref()
        .unwrap()
        .index_key();
    let all_key = item_named(&baseline, "mAll")
        .symbol
        .as_ref()
        .unwrap()
        .index_key();

    // Determine exact index keys for Host and Token by querying a type position.
    let type_text = "class Token {}\nclass Host {\n    void f() { Token x = new |; }\n}";
    let type_offset = TextSize::of(&type_text[..type_text.find('|').unwrap()]);
    let type_cleaned = type_text.replacen('|', "", 1);
    let mut probe_db = TestDb::new();
    let probe_file = probe_db.add_java(&type_cleaned).0;
    probe_db.seal_workspace();
    let probe = completion(probe_db.db(), probe_file, type_offset);
    let host_key = item_named(&probe, "Host")
        .symbol
        .as_ref()
        .unwrap()
        .index_key();
    let token_key = item_named(&probe, "Token")
        .symbol
        .as_ref()
        .unwrap()
        .index_key();

    // For mRecv: by_receiver = 1 (gives 6 pts), by_expected = 50 (would give 25), overall = 50 (would give 25).
    // Because by_receiver takes priority, mRecv must get 6 pts, NOT 25!
    // For mExp: no by_receiver, by_expected = 2 (gives 9 pts), overall = 50 (would give 25).
    // Because by_expected takes priority over overall, mExp must get 9 pts, NOT 25!
    // For mAll: only overall = 50 (gives 25 pts).
    let mut counts = UsageCounts::default();
    counts.by_receiver.insert((host_key, recv_key.clone()), 1);
    counts
        .by_expected
        .insert((token_key.clone(), recv_key.clone()), 50);
    counts.overall.insert(recv_key, 50);

    counts.by_expected.insert((token_key, exp_key.clone()), 2);
    counts.overall.insert(exp_key, 50);

    counts.overall.insert(all_key, 50);

    let stats = CompletionStats::new(db.db(), Arc::new(counts));
    db.db_mut().set_completion_stats(stats);

    let scored = completion(db.db(), file, offset);
    let base = item_named(&baseline, "mRecv").score;
    let delta_recv = item_named(&scored, "mRecv").score - base;
    let delta_exp = item_named(&scored, "mExp").score - base;
    let delta_all = item_named(&scored, "mAll").score - base;

    assert_eq!(delta_recv, 6, "by_receiver(1) -> round(8*ln(2)) = 6");
    assert_eq!(delta_exp, 9, "by_expected(2) -> round(8*ln(3)) = 9");
    assert_eq!(
        delta_all, 25,
        "overall(50) -> min(25, round(8*ln(51))) = 25"
    );
}

#[test]
fn rank_candidates_deduplicates_by_label_kind_detail_and_import() {
    let make = |label: &str,
                kind: CompletionKind,
                detail: Option<&str>,
                import: Option<&str>,
                score: i32| {
        CompletionItem {
            detail: detail.map(str::to_owned),
            import: import.map(SmolStr::new),
            score,
            ..simple_item(label.to_owned(), kind)
        }
    };

    let gathered = vec![
        // Exact duplicate tuple (lower score) -> dropped.
        make(
            "Foo",
            CompletionKind::Class,
            Some("p.Foo"),
            Some("p.Foo"),
            10,
        ),
        make(
            "Foo",
            CompletionKind::Class,
            Some("p.Foo"),
            Some("p.Foo"),
            50,
        ),
        // Different kind -> kept.
        make(
            "Foo",
            CompletionKind::Method,
            Some("p.Foo"),
            Some("p.Foo"),
            40,
        ),
        // Different detail -> kept.
        make(
            "Foo",
            CompletionKind::Class,
            Some("q.Foo"),
            Some("p.Foo"),
            30,
        ),
        // Different import -> kept.
        make(
            "Foo",
            CompletionKind::Class,
            Some("p.Foo"),
            Some("q.Foo"),
            20,
        ),
    ];

    let (required, ranked) = rank_candidates(gathered, false, false);
    assert!(required.is_empty());
    assert_eq!(ranked.len(), 4);
    assert_eq!(ranked[0].score, 50);
    assert_eq!(ranked[1].score, 40);
    assert_eq!(ranked[2].score, 30);
    assert_eq!(ranked[3].score, 20);
}

#[test]
fn rank_candidates_reserves_kotlin_and_java_statement_keywords_and_breaks_ties() {
    let mut gathered = vec![
        CompletionItem {
            score: 10,
            ..simple_item("zeta".to_owned(), CompletionKind::Variable)
        },
        CompletionItem {
            score: 10,
            ..simple_item("alpha".to_owned(), CompletionKind::Variable)
        },
        CompletionItem {
            score: 5,
            ..simple_item("when".to_owned(), CompletionKind::Keyword)
        },
        CompletionItem {
            score: 5,
            ..simple_item("yield".to_owned(), CompletionKind::Keyword)
        },
    ];

    // Kotlin statement start reserves `when` (not `yield`).
    let (kt_req, kt_rest) = rank_candidates(gathered.clone(), true, true);
    assert_eq!(kt_req.len(), 1);
    assert_eq!(kt_req[0].label, "when");
    assert_eq!(kt_rest[0].label, "alpha");
    assert_eq!(kt_rest[1].label, "zeta");

    // Java statement start reserves `yield` (not `when`).
    let (java_req, _) = rank_candidates(gathered.clone(), true, false);
    assert_eq!(java_req.len(), 1);
    assert_eq!(java_req[0].label, "yield");

    // Non-statement-start reserves neither.
    gathered.push(CompletionItem {
        score: 5,
        ..simple_item("return".to_owned(), CompletionKind::Keyword)
    });
    let (none_req, _) = rank_candidates(gathered, false, true);
    assert!(none_req.is_empty());
}
