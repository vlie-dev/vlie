// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::{Language, TestDb};

use std::sync::Arc;
use vlie_item_tree::persist::PerFileIndex;
use vlie_name_resolution::ConventionName;
use vlie_source_index::subtype_edges::{SubtypeEdges, SubtypeEdgesIndex, NameKey, file_type_edges, file_links, spelled_names, conventions};

fn edges(path: &str, text: &str, language: Language) -> Arc<SubtypeEdges> {
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at(path, text, language);
    db.seal_workspace();
    SubtypeEdgesIndex::current(db.db(), file)
}

fn spelled(edges: &SubtypeEdges) -> Vec<String> {
    edges
        .types
        .iter()
        .map(|e| format!("{:?} {}", e.subtype, e.supertypes.join(",")))
        .collect()
}

fn has(names: &[NameKey], name: &str) -> bool {
    names.binary_search(&NameKey::of(name)).is_ok()
}

#[test]
fn java_edges_name_each_type_and_its_spelled_supertypes() {
    let text = "package p.q;\nclass A extends b.Base<Arg> implements I, J {\n  \
                static class N extends A {}\n  \
                Object o() { return new Outer.Anon<Arg>() { }; }\n  \
                Object plain() { return new Plain(); }\n  \
                enum E { ONE { } }\n}\nclass None {}\n";
    let found = edges("p/q/A.java", text, Language::Java);
    assert_eq!(
        spelled(&found),
        [
            "Class(\"p/q/A\") Base,I,J",
            "Class(\"p/q/A$N\") A",
            "Class(\"p/q/A$E\") ",
            "Class(\"p/q/None\") ",
        ]
    );
}

#[test]
fn kotlin_edges_see_through_import_aliases_and_list_type_aliases() {
    let text = "package p\nimport q.Base as B\nclass A : B(), I { typealias In = N }\n\
                typealias T = A\nval o = object : B(), J { }\n";
    let found = edges("p/A.kt", text, Language::Kotlin);
    assert_eq!(
        spelled(&found),
        [
            "Class(\"p/A\") B,Base,I",
            "Alias(\"p/A$In\") N",
            "Alias(\"p/T\") A",
        ]
    );
}

/// The links hold what a declaration spells and no name only a body
/// uses, whether spelled there or imported for it.
#[test]
fn links_leave_out_what_only_a_body_uses() {
    let text = "package p;\nimport a.Sig;\nimport b.Body;\nimport c.Outer.Nested;\n\
                class A { class In {} Sig f(Nested n) { return new Body().g(); } }\n";
    let links = edges("p/A.java", text, Language::Java).links.clone();
    for used in ["Sig", "Nested", "Outer"] {
        assert!(has(&links.uses, used), "{used}");
    }
    for unused in ["Body", "g", "f", "A"] {
        assert!(!has(&links.uses, unused), "{unused}");
    }
    for declared in ["A", "In"] {
        assert!(has(&links.types, declared), "{declared}");
    }
    assert!(!links.implicit);
}

/// REQ-1831: the links come from the diet tree, and hold no name of a
/// body nested in an initializer or an accessor, as the declaration hash
/// holds none.
#[test]
fn links_leave_out_a_body_nested_in_an_initializer() {
    let text = "package p\nimport a.Body\n\
                val l: L = object : M { override fun on() { work(Body()) } }\n\
                val n: Int\n    get() { fun local() { hidden() }\n return shown() }\n";
    let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let (file, _) = db.add_file_at("p/l.kt", text, Language::Kotlin);
    db.seal_workspace();
    let links = file_links(db.db(), file);
    let ran = logs.lock().take().unwrap();
    assert!(!ran.iter().any(|event| event.contains("full_cst(")));
    for used in ["L", "M", "shown"] {
        assert!(has(&links.uses, used), "{used}");
    }
    for unused in ["Body", "work", "hidden"] {
        assert!(!has(&links.uses, unused), "{unused}");
    }
    db.set_file_text(file, &text.replace("work(", "other("));
    assert_eq!(file_links(db.db(), file), links);
}

/// A file refers to the functions its operators call, and one that uses
/// no such operator doesn't.
#[test]
fn kotlin_links_hold_the_facade_and_conventions() {
    let text = "package p\noperator fun A.component1() = 1\nval size = 1\n";
    let links = edges("p/util.kt", text, Language::Kotlin).links.clone();
    assert!(has(&links.types, "UtilKt"));
    for declared in ["component1", "component", "size"] {
        assert!(has(&links.callables, declared), "{declared}");
    }
    let text = "package p\nval sum = a + b\nval c by d\nfun f() { val (x, y) = z; m[1]++ }\n";
    let found = edges("p/sum.kt", text, Language::Kotlin);
    for called in ["plus", "getValue"] {
        assert!(has(&found.links.uses, called), "{called}");
    }
    for called in ["component", "get", "set", "inc"] {
        assert!(has(&found.spelled, called), "{called}");
    }
    for absent in ["minus", "iterator"] {
        assert!(!has(&found.spelled, absent), "{absent}");
    }
    assert!(!has(&found.links.uses, "inc"), "only a body calls it");
}

/// Some token leads to every convention function.
#[test]
fn every_convention_has_a_token() {
    let tokens = [
        "+", "-", "*", "/", "%", "+=", "-=", "*=", "/=", "%=", "++", "--", "!", "..", "..<",
        "<", "in", "[", "(", "by",
    ];
    for convention in ConventionName::ALL {
        assert!(
            tokens.iter().any(|t| conventions(t).contains(convention)),
            "{convention:?}"
        );
    }
}

#[test]
fn declarations_reached_without_a_name_are_implicit() {
    for (path, text) in [
        ("p/package-info.java", "@Marked package p;"),
        ("module-info.java", "module m {}"),
        (
            "java/lang/String.java",
            "package java.lang; class String {}",
        ),
    ] {
        assert!(edges(path, text, Language::Java).links.implicit, "{path}");
    }
}

/// REQ-1007: indexing a closed file runs no full parse, though its bodies
/// hold anonymous classes.
#[test]
fn the_index_runs_no_full_parse() {
    for (path, text, language) in [
        (
            "p/A.java",
            "package p; class A { Object o() { return new B() {}; } }",
            Language::Java,
        ),
        (
            "p/K.kt",
            "package p\nclass K : B() { fun o() = object : B() {} }",
            Language::Kotlin,
        ),
    ] {
        let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
        let mut db = TestDb::with_logs(Arc::clone(&logs));
        let (file, _) = db.add_file_at(path, text, language);
        db.seal_workspace();
        let found = SubtypeEdgesIndex::current(db.db(), file);
        assert!(has(&found.spelled, "B"), "{path}");
        let ran = logs.lock().take().unwrap();
        assert!(ran.iter().any(|event| event.contains("diet_cst(")));
        assert!(
            !ran.iter().any(|event| event.contains("full_cst(")),
            "{path}: {ran:?}"
        );
    }
}

/// The stored links and edges are the ones the live tree gives.
#[test]
fn stored_edges_equal_the_live_ones() {
    let text = "package p\nclass A : B() { fun f() = object : C() {} ; class None { typealias In = A } }\n\
                typealias T = A\n";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("p/A.kt", text, Language::Kotlin);
    db.seal_workspace();
    let live = (
        file_type_edges(db.db(), file),
        file_links(db.db(), file),
        spelled_names(db.db(), file),
    );
    let dir = tempfile::tempdir().unwrap();
    let store = vlie_item_tree::persist::CheckoutStore::new(
        vlie_store::Store::shared(dir.path()).unwrap(),
        dir.path(),
    );
    let indexes = [vlie_item_tree::persist::erased::<SubtypeEdgesIndex>()];
    vlie_item_tree::persist::persist(db.db(), &store, &[file], &indexes).unwrap();
    assert_eq!(
        vlie_item_tree::persist::load(db.db_mut(), &store, &[file], &indexes),
        1
    );
    let stored = (
        file_type_edges(db.db(), file),
        file_links(db.db(), file),
        spelled_names(db.db(), file),
    );
    assert_eq!(stored, live);
}

/// REQ-8304: the edges of a Kotlin file name its facade, so two files
/// with one text store a value each, and each reads its own.
#[test]
fn files_with_one_text_store_the_edges_of_their_own_facade() {
    let text = "package p\nfun f() = 1\nclass A : B()\n";
    let session = || {
        let mut db = TestDb::new();
        let files = ["p/First.kt", "p/Second.kt"]
            .map(|path| db.add_file_at(path, text, Language::Kotlin).0);
        db.seal_workspace();
        (db, files)
    };
    let dir = tempfile::tempdir().unwrap();
    let store = vlie_item_tree::persist::CheckoutStore::new(
        vlie_store::Store::shared(dir.path()).unwrap(),
        dir.path(),
    );
    let indexes = [vlie_item_tree::persist::erased::<SubtypeEdgesIndex>()];
    let (cold, files) = session();
    let expected = files.map(|file| SubtypeEdgesIndex::current(cold.db(), file));
    assert_ne!(expected[0], expected[1]);
    let written =
        vlie_item_tree::persist::persist(cold.db(), &store, &files, &indexes).unwrap();
    assert_eq!(written, 2);

    let (mut warm, files) = session();
    let loaded = vlie_item_tree::persist::load(warm.db_mut(), &store, &files, &indexes);
    assert_eq!(loaded, 2);
    let read = files.map(|file| {
        vlie_item_tree::persist::stored::<SubtypeEdgesIndex>(warm.db(), file).unwrap()
    });
    assert_eq!(read, expected);
}
