// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which types of a long classpath reach a completion list (SPC-0300).

use std::sync::Arc;

use rustc_hash::FxHashSet;
use salsa::Setter;
use vlie_salsa::{CompletionStats, UsageCounts};
use vlie_test_mocks::TestDb;

use super::completion_public::{end_of, labels};
use smol_str::SmolStr;
use vlie_ide_completion::completion::{
    completion,
    library_types::Wanted,
    ranking::{GATHERED, name_score},
    types::types,
};
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_ide_tests::test_jar::classpath_of;
use vlie_salsa::SourceFile;

/// More types than the ranking gathers, then the `late` ones, which follow
/// them by name, so only a bonus of their own keeps one.
fn long_classpath(db: &mut TestDb, late: &[&str]) -> tempfile::TempDir {
    let mut entries: Vec<String> = (0..1_100).map(|n| format!("z/Zed{n:04}")).collect();
    entries.extend(late.iter().map(|name| format!("z/{name}")));
    let entries: Vec<&str> = entries.iter().map(String::as_str).collect();
    classpath_of(db, &entries)
}

fn add(db: &mut TestDb, kotlin: bool, text: &str) -> SourceFile {
    if kotlin {
        db.add_kotlin(text).0
    } else {
        db.add_java(text).0
    }
}

/// The names of the `Zed` types an item is made for, with `zed` typed and
/// `expected` expected.
fn made(db: &TestDb, file: SourceFile, kotlin: bool, expected: Option<&SymbolId>) -> Vec<SmolStr> {
    let wanted = Wanted {
        score: &|name| name_score(name, "zed", "zed"),
        expected,
        named: &FxHashSet::default(),
    };
    types(db.db(), file, kotlin, &wanted, |_| true)
        .into_iter()
        .map(|item| item.label)
        .filter(|label| label.starts_with("Zed"))
        .collect()
}

/// The `Zed` types in the list after `needle` in `text`, best first.
fn listed(db: &TestDb, file: SourceFile, text: &str, needle: &str) -> Vec<String> {
    labels(&completion(db.db(), file, end_of(text, needle)))
        .into_iter()
        .filter(|name| name.starts_with("Zed"))
        .map(str::to_owned)
        .collect()
}

fn overall(key: &str) -> Arc<UsageCounts> {
    let mut counts = UsageCounts::default();
    counts.overall.insert(key.into(), 40);
    Arc::new(counts)
}

/// REQ-1347: a long classpath gets an item only for the types the list
/// can keep: a name match alone keeps at most `GATHERED`, and the last
/// type by name still ranks by its import, its uses and its match, in
/// Java and Kotlin, with and without a typed prefix.
#[test]
fn a_long_classpath_makes_items_only_for_what_can_rank() {
    for kotlin in [false, true] {
        for prefix in ["", "zed"] {
            let mut db = TestDb::new();
            let text = if kotlin {
                format!("package q\nimport z.ZedzImported\nfun f() {{ val a = {prefix} }}")
            } else {
                format!(
                    "package q;\nimport z.ZedzImported;\n\
                     class A {{ void f() {{ int a = {prefix} ; }} }}"
                )
            };
            let file = add(&mut db, kotlin, &text);
            let _jar = long_classpath(&mut db, &["ZedUsed", "ZedzImported"]);
            let stats = CompletionStats::new(db.db(), overall("z/ZedUsed@library"));
            db.db_mut().set_completion_stats(stats);
            db.seal_workspace();

            // The best of the unused ones, the used one and the imported one.
            let made = made(&db, file, kotlin, None);
            assert_eq!(made.len(), GATHERED + 2, "{prefix:?} {kotlin}");

            let listed = listed(&db, file, &text, &format!("a = {prefix}"));
            let first = ["ZedzImported", "ZedUsed", "Zed0000", "Zed0001"];
            assert_eq!(listed[..first.len()], first, "{prefix:?} {kotlin}");
        }
    }
}

/// REQ-1347, REQ-3988: new counts on the same input reach the next list. A
/// type beyond the gathered ones enters with its first use, and one whose
/// last use is gone leaves.
#[test]
fn new_usage_counts_change_which_late_types_are_listed() {
    for kotlin in [false, true] {
        let text = if kotlin {
            "package q\nfun f() { val a = zed }"
        } else {
            "package q;\nclass A { void f() { int a = zed ; } }"
        };
        let mut db = TestDb::new();
        let file = add(&mut db, kotlin, text);
        let _jar = long_classpath(&mut db, &["ZedzFirst", "ZedzSecond"]);
        let stats = CompletionStats::new(db.db(), overall("z/ZedzFirst@library"));
        db.db_mut().set_completion_stats(stats);
        db.seal_workspace();

        for (used, unused) in [("ZedzFirst", "ZedzSecond"), ("ZedzSecond", "ZedzFirst")] {
            stats
                .set_counts(db.db_mut())
                .to(overall(&format!("z/{used}@library")));
            let made = made(&db, file, kotlin, None);
            assert_eq!(made.len(), GATHERED + 1, "{used} {kotlin}");
            assert!(made.iter().any(|name| name == used), "{used} {kotlin}");
            assert!(!made.iter().any(|name| name == unused), "{used} {kotlin}");
            let listed = listed(&db, file, text, "a = zed");
            assert_eq!(listed[..2], [used, "Zed0000"], "{kotlin}");
            assert!(!listed.iter().any(|name| name == unused), "{listed:?}");
        }
    }
}

/// REQ-1347: a type counted only under a receiver or an expected class
/// keeps its item however late its name comes, and the count of the class
/// expected at the cursor ranks it.
#[test]
fn a_late_type_with_contextual_uses_is_listed() {
    for kotlin in [false, true] {
        let text = if kotlin {
            "package q\nclass Box\nfun f() { val b: Box = zed }"
        } else {
            "package q;\nclass Box {}\nclass A { void f() { Box b = zed ; } }"
        };
        let mut db = TestDb::new();
        let file = add(&mut db, kotlin, text);
        let _jar = long_classpath(&mut db, &["ZedzExpected", "ZedzReceiver"]);
        let mut counts = UsageCounts::default();
        let key = |name: &str| ("q/Box".into(), format!("z/{name}@library").into());
        counts.by_expected.insert(key("ZedzExpected"), 40);
        counts.by_receiver.insert(key("ZedzReceiver"), 40);
        let stats = CompletionStats::new(db.db(), Arc::new(counts));
        db.db_mut().set_completion_stats(stats);
        db.seal_workspace();

        let made = made(&db, file, kotlin, None);
        assert_eq!(made.len(), GATHERED + 2, "{kotlin}");
        for name in ["ZedzExpected", "ZedzReceiver"] {
            assert!(made.iter().any(|made| made == name), "{name} {kotlin}");
        }
        let listed = listed(&db, file, text, "= zed");
        assert_eq!(listed[..2], ["ZedzExpected", "Zed0000"], "{kotlin}");
    }
}

/// REQ-1347: the type expected at the cursor keeps its item however late
/// its name comes, with no use counted, and leads the types after `new`.
#[test]
fn a_late_expected_type_is_listed() {
    let java = "package q;\nclass A { void f() { z.ZedzWanted a = new zed ; } }";
    for (kotlin, text) in [(false, java), (true, "package q\nfun f() {}")] {
        let mut db = TestDb::new();
        let file = add(&mut db, kotlin, text);
        let _jar = long_classpath(&mut db, &["ZedzOther", "ZedzWanted"]);
        db.seal_workspace();
        let expected = SymbolId::of_classpath_name_in(
            db.db(),
            vlie_declaration_index::ClassViewKey::POOL,
            "z.ZedzWanted",
        )
        .unwrap();

        assert_eq!(made(&db, file, kotlin, None).len(), GATHERED, "{kotlin}");
        let made = made(&db, file, kotlin, Some(&expected));
        assert_eq!(made.len(), GATHERED + 1, "{kotlin}");
        assert_eq!(made.last().unwrap(), "ZedzWanted", "{kotlin}");
        if !kotlin {
            // A type position in Kotlin expects no type.
            let listed = listed(&db, file, text, "new zed");
            assert_eq!(listed[..2], ["ZedzWanted", "Zed0000"]);
        }
    }
}
