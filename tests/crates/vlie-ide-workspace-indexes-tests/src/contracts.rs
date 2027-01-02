// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::MemoBudget;
use vlie_ide_workspace_indexes::{content_indexes, set_memo_capacity, workspace_indexes};
use vlie_salsa::TestDb;
use vlie_store::Table;

#[test]
fn roster_has_each_content_index_once_and_usage_only_in_the_workspace() {
    let content = content_indexes();
    let tables = content.map(|index| index.table());
    assert_eq!(
        tables,
        [
            Table::ItemTree,
            Table::TypeIndex,
            Table::WordIndex,
            Table::Trigrams,
            Table::Symbols,
            Table::DeclarationHash,
            Table::SubtypeEdges,
        ]
    );
    assert!(content.iter().all(|index| index.content_only()));

    let workspace = workspace_indexes();
    assert_eq!(
        workspace[..7]
            .iter()
            .map(|index| index.table())
            .collect::<Vec<_>>(),
        tables
    );
    assert_eq!(workspace[7].table(), Table::Usage);
    assert!(!workspace[7].content_only());
    assert!(workspace[7].retire().is_some());
    assert!(content.iter().all(|index| index.retire().is_none()));
    assert_eq!(
        workspace.map(|index| index.version()),
        workspace_indexes().map(|index| index.version())
    );
}

#[test]
fn memo_budget_can_be_flushed_and_restored_without_changing_index_values() {
    let mut db = TestDb::new();
    let java = db.add_java("class A { int work() { return 1; } }").0;
    let kotlin = db.add_kotlin("class B { fun work() = 2 }").0;
    db.seal_workspace();
    let encode = |db: &TestDb| {
        content_indexes()
            .iter()
            .map(|index| {
                [
                    index.encode(db.db(), java).unwrap(),
                    index.encode(db.db(), kotlin).unwrap(),
                ]
            })
            .collect::<Vec<_>>()
    };
    let expected = encode(&db);
    for budget in [
        MemoBudget::Pool {
            threads: 1,
            scale: 1,
        },
        MemoBudget::Pool {
            threads: 16,
            scale: 2,
        },
        MemoBudget::Flush,
        MemoBudget::Restore {
            threads: 1,
            scale: 1,
        },
    ] {
        set_memo_capacity(db.db_mut(), budget);
        assert_eq!(encode(&db), expected);
    }
}

#[test]
fn memo_flush_evicts_file_usages_and_confirmed_references() {
    use parking_lot::Mutex;
    use rowan::TextSize;
    use std::sync::Arc;
    use vlie_core::Language;
    use vlie_ide_symbol_queries::{references::find_references, symbol_at, usages::file_usages};
    let library_text =
        "package p;\npublic class Lib { public static int twice(int v) { return v; } }";
    let user_text = "package q;\nclass User { int f() { return p.Lib.twice(p.Lib.twice(1)); } }";
    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let library = db.add_file_at("p/Lib.java", library_text, Language::Java).0;
    let user1 = db.add_file_at("q/User1.java", user_text, Language::Java).0;
    let user2 = db
        .add_file_at(
            "q/User2.java",
            &user_text.replace("User", "User2"),
            Language::Java,
        )
        .0;
    let other = db
        .add_file_at(
            "r/Other.java",
            "package r; class Other { int x() { return 1; } }",
            Language::Java,
        )
        .0;
    db.seal_workspace();
    let refs = |db: &TestDb| {
        let at = TextSize::of(&library_text[..library_text.find("twice").unwrap()]);
        let symbol = symbol_at(db.db(), library, at).unwrap();
        find_references(db.db(), &symbol, false)
    };
    let _ = file_usages(db.db(), user1);
    let _ = file_usages(db.db(), user2);
    let expected = refs(&db);
    assert_eq!(expected.len(), 4);
    set_memo_capacity(db.db_mut(), MemoBudget::Flush);
    // An unrelated body edit begins a revision without changing declaration hashes.
    db.set_file_text(other, "package r; class Other { int x() { return 2; } }");
    *logs.lock() = Some(Vec::new());
    let _ = file_usages(db.db(), user1);
    assert_eq!(refs(&db), expected);
    let ran = logs.lock().take().unwrap();
    for query in ["file_usages(", "confirmed_references("] {
        assert!(
            ran.iter().any(|entry| entry.contains(query)),
            "{query}: {ran:?}"
        );
    }

    set_memo_capacity(
        db.db_mut(),
        MemoBudget::Restore {
            threads: 2,
            scale: 1,
        },
    );
    let _ = file_usages(db.db(), user1);
    let _ = file_usages(db.db(), user2);
    assert_eq!(refs(&db), expected);
    db.set_file_text(other, "package r; class Other { int x() { return 3; } }");
    *logs.lock() = Some(Vec::new());
    let _ = file_usages(db.db(), user1);
    let _ = file_usages(db.db(), user2);
    assert_eq!(refs(&db), expected);
    let ran = logs.lock().take().unwrap();
    assert!(
        !ran.iter().any(|entry| entry.contains("file_usages(")),
        "{ran:?}"
    );
}

#[test]
fn workspace_memo_budget_dispatches_to_each_ide_owner() {
    use parking_lot::Mutex;
    use rowan::{TextRange, TextSize};
    use std::sync::Arc;
    use vlie_ide_declaration_rendering::hover::doc_comment;
    use vlie_ide_decorations::{
        inlay_hints::{HintKinds, inlay_hints},
        lenses::{LensKind, code_lenses, lens_targets_shared},
    };
    use vlie_ide_invalidation::declarations::declaration_hashes;
    use vlie_ide_symbol_queries::SearchScope;
    use vlie_ide_symbol_search::workspace_symbols::symbol_matches;
    use vlie_item_tree::FileAstId;

    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let texts = [
        "/** First. */ class Alpha { int value(int n) { return n; } int use() { return value(1); } }",
        "/** Second. */ class Beta { int value(int n) { return n; } int use() { return value(2); } }",
    ];
    let files = texts.map(|text| db.add_java(text).0);
    db.seal_workspace();
    // An unrelated source advances the revision without changing the workspace.
    let outside = db.add_java("class Outside { int n = 0; }").0;
    let inputs = files
        .iter()
        .zip(texts)
        .map(|(&file, text)| {
            let lens = code_lenses(db.db(), file)
                .into_iter()
                .find(|lens| lens.kind == LensKind::References && &text[lens.range] == "value")
                .unwrap();
            (file, text, lens)
        })
        .collect::<Vec<_>>();
    let read = |db: &TestDb, at: usize| {
        let (file, text, lens) = &inputs[at];
        let db = db.db();
        let _ = declaration_hashes(db, *file);
        assert!(doc_comment(db, *file, FileAstId(0)).is_some());
        assert!(
            !inlay_hints(
                db,
                *file,
                TextRange::up_to(TextSize::of(*text)),
                HintKinds::default()
            )
            .is_empty()
        );
        assert_eq!(lens_targets_shared(db, &lens.symbol, lens.kind).len(), 1);
        assert!(symbol_matches(db, ["Alpha", "Beta"][at], &SearchScope::Workspace).total > 0);
    };
    let queries = [
        "declaration_hashes(",
        "doc_comment(",
        "body_hints(",
        "reference_lens_targets(",
        "ranked_symbols(",
    ];
    for (revision, budget, evicted) in [
        (1, MemoBudget::Flush, true),
        (
            2,
            MemoBudget::Pool {
                threads: 2,
                scale: 2,
            },
            false,
        ),
        (3, MemoBudget::Flush, true),
        (
            4,
            MemoBudget::Restore {
                threads: 2,
                scale: 1,
            },
            false,
        ),
    ] {
        set_memo_capacity(db.db_mut(), budget);
        read(&db, 0);
        read(&db, 1);
        db.set_file_text(outside, &format!("class Outside {{ int n = {revision}; }}"));
        *logs.lock() = Some(Vec::new());
        read(&db, 0);
        let ran = logs.lock().take().unwrap();
        for query in queries {
            assert_eq!(
                ran.iter().any(|entry| entry.contains(query)),
                evicted,
                "{budget:?}: {query}: {ran:?}"
            );
        }
    }
}
