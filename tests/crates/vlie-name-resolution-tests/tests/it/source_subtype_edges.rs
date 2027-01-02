// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::Language;
use vlie_test_mocks::TestDb;

use std::sync::Arc;
use vlie_item_tree::persist::PerFileIndex;
use vlie_name_resolution::ConventionName;
use vlie_source_index::subtype_edges::{
    NameKey, SubtypeEdges, SubtypeEdgesIndex, conventions, file_links, file_type_edges,
    spelled_names,
};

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
        "+", "-", "*", "/", "%", "+=", "-=", "*=", "/=", "%=", "++", "--", "!", "..", "..<", "<",
        "in", "[", "(", "by",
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
    let written = vlie_item_tree::persist::persist(cold.db(), &store, &files, &indexes).unwrap();
    assert_eq!(written, 2);

    let (mut warm, files) = session();
    let loaded = vlie_item_tree::persist::load(warm.db_mut(), &store, &files, &indexes);
    assert_eq!(loaded, 2);
    let read = files
        .map(|file| vlie_item_tree::persist::stored::<SubtypeEdgesIndex>(warm.db(), file).unwrap());
    assert_eq!(read, expected);
}

/// REQ-8305: a warm start reads persisted subtype edges, declaration links,
/// and spelled names directly from the persisted reader without invoking
/// `diet_cst` or `full_cst`.
#[test]
fn warm_start_reads_persisted_edges_and_links_without_parsing() {
    use smol_str::SmolStr;
    use vlie_core::{ContentHash, FileId};
    use vlie_salsa::{Persisted, PersistedReader as _, SourceFile};
    use vlie_store::Table;
    use vlie_test_mocks::MemoryPersistedReader;

    let text = "package p\nclass A : B() { fun f() = 1 }\n";
    let mut cold = TestDb::new();
    let (cold_file, _) = cold.add_file_at("p/A.kt", text, Language::Kotlin);
    cold.seal_workspace();
    let live = SubtypeEdgesIndex::current(cold.db(), cold_file);
    // Add a sentinel spelled name not present in `text` to prove warm reads
    // came from `MemoryPersistedReader` rather than falling back to live parsing.
    let mut spelled_with_sentinel: Vec<NameKey> = live.spelled.to_vec();
    spelled_with_sentinel.push(NameKey::of("persistedOnlyEdgeSentinel"));
    spelled_with_sentinel.sort_unstable();
    let persisted = SubtypeEdges {
        types: live.types.iter().cloned().collect(),
        links: live.links.clone(),
        spelled: spelled_with_sentinel.into_boxed_slice(),
    };

    let hash = ContentHash::of(text);
    let reader = Arc::new(MemoryPersistedReader::new());
    let id = reader.identity("p/A.kt", None);
    let key = vlie_store::path_key(&id, hash.as_bytes()).to_vec();
    let encoded = rkyv::to_bytes::<rkyv::rancor::Error>(&persisted).unwrap();
    reader.insert(Table::SubtypeEdges.name(), key, encoded.to_vec());

    let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
    let warm = vlie_test_mocks::database_with_logs(Arc::clone(&logs));
    let warm_file = SourceFile::builder(
        FileId::new(10),
        vlie_salsa::SourceText::from(text),
        hash,
        Language::Kotlin,
        SmolStr::new("p/A.kt"),
    )
    .persisted(Some(Persisted {
        content_hash: hash,
        tables_mask: Table::SubtypeEdges.bit(),
        reader: Arc::clone(&reader) as Arc<dyn vlie_salsa::PersistedReader>,
    }))
    .new(&warm);

    let actual_edges = file_type_edges(&warm, warm_file);
    let actual_links = file_links(&warm, warm_file);
    let actual_spelled = spelled_names(&warm, warm_file);
    let ran = logs.lock().take().unwrap();
    assert_eq!(&*actual_edges, &*persisted.types);
    assert_eq!(&*actual_links, &persisted.links);
    assert!(has(&actual_spelled, "persistedOnlyEdgeSentinel"));
    assert!(
        !ran.iter()
            .any(|event| event.contains("diet_cst(") || event.contains("full_cst(")),
        "warm start must not parse: {ran:?}"
    );
}

/// Covers `.kts` script facade omission, unknown language empty links,
/// same-name import alias deduplication, annotated supertypes, multi-level
/// nested binary names, `simple_name`, `NameKey::bits`, all `ImportItem`
/// variants, default package, and `is_implicit` positive and negative cases.
#[test]
fn subtype_edges_cover_scripts_imports_nested_aliases_and_implicit_paths() {
    use vlie_source_index::subtype_edges::{DeclarationLinks, is_implicit, simple_name};

    // 1. `simple_name` and `NameKey::bits`.
    assert_eq!(simple_name("p/q/Outer$Mid$Leaf"), "Leaf");
    assert_eq!(simple_name("Outer$Inner"), "Inner");
    assert_eq!(simple_name("Plain"), "Plain");
    assert_ne!(NameKey::of("Alpha").bits(), NameKey::of("Beta").bits());
    assert_eq!(NameKey::of("Alpha").bits(), NameKey::of("Alpha").bits());

    // 2. `.kts` scripts skip the Kotlin file facade name; `.kt` includes it;
    //    `Language::Unknown` yields empty `DeclarationLinks`.
    let script_edges = edges(
        "build.gradle.kts",
        "class ScriptHelper : Base()\nfun helper() = 1\n",
        Language::KotlinScript,
    );
    assert!(has(&script_edges.links.types, "ScriptHelper"));
    assert!(!has(&script_edges.links.types, "BuildGradleKts"));
    assert!(has(&script_edges.links.callables, "helper"));

    let unknown_edges = edges("notes.txt", "class Ignored {}", Language::Unknown);
    assert_eq!(unknown_edges.links, DeclarationLinks::default());

    // 3. Same-name import alias (`import p.Base as Base`) does not duplicate `"Base"`.
    //    Annotated supertype unwraps `@Ann Base`. Multi-level nested classes `A$B$C`.
    let kt_text = "\
import p.Base as Base
import q.Other as Alias
class A : @Ann Base(), Alias {
    class B {
        class C : Base()
    }
}
";
    let kt = edges("DefaultPkg.kt", kt_text, Language::Kotlin);
    assert_eq!(
        spelled(&kt),
        [
            "Class(\"A\") Base,Alias,Other",
            "Class(\"A$B\") ",
            "Class(\"A$B$C\") Base",
        ]
    );

    // 4. All `ImportItem` variants in `declaration_links`:
    //    - Named used vs unused
    //    - StaticNamed used vs unused
    //    - Star and StaticStar (always included)
    //    - Module import (ignored)
    //    - Convention import (`import ops.plus` always included even if only `+` appears)
    let java_imports = "\
package demo;
import module mod.only.Ignored;
import used.pkg.UsedType;
import unused.pkg.UnusedType;
import static stat.used.Holder.USED_CONST;
import static stat.unused.Holder.UNUSED_CONST;
import star.pkg.*;
import static stat.star.Cls.*;
class Demo {
    UsedType field = USED_CONST;
}
";
    let java_links = edges("demo/Demo.java", java_imports, Language::Java)
        .links
        .clone();
    for expected in ["used", "UsedType", "stat", "Holder", "star", "Cls"] {
        assert!(has(&java_links.uses, expected), "expected {expected}");
    }
    for omitted in ["unused", "UnusedType", "UNUSED_CONST", "Ignored", "only"] {
        assert!(!has(&java_links.uses, omitted), "unexpected {omitted}");
    }

    let kt_conv = "\
package demo
import ops.plus
class Box
";
    let kt_conv_links = edges("demo/Box.kt", kt_conv, Language::Kotlin)
        .links
        .clone();
    assert!(
        has(&kt_conv_links.uses, "ops"),
        "convention-named import must be retained in declaration uses"
    );

    // 5. `is_implicit` positive and negative cases (including Windows `\` and `kotlin.*`).
    let mut db = TestDb::new();
    let (kotlin_pkg_file, _) = db.add_file_at(
        "kotlin/Std.kt",
        "package kotlin.collections\nclass MyList\n",
        Language::Kotlin,
    );
    let (javanese_file, _) = db.add_file_at(
        "javanese/App.java",
        "package javanese; class App {}",
        Language::Java,
    );
    let (sub_java_file, _) = db.add_file_at(
        "p/java/Sub.java",
        "package p.java; class Sub {}",
        Language::Java,
    );
    let (mod_other_name, _) = db.add_file_at(
        "custom/Descriptor.java",
        "module custom.mod {}",
        Language::Java,
    );
    db.seal_workspace();

    let kotlin_tree = vlie_item_tree::queries::item_tree(db.db(), kotlin_pkg_file);
    let javanese_tree = vlie_item_tree::queries::item_tree(db.db(), javanese_file);
    let sub_java_tree = vlie_item_tree::queries::item_tree(db.db(), sub_java_file);
    let mod_tree = vlie_item_tree::queries::item_tree(db.db(), mod_other_name);

    assert!(is_implicit(kotlin_tree, "kotlin/Std.kt"));
    assert!(is_implicit(mod_tree, "custom/Descriptor.java"));
    assert!(is_implicit(javanese_tree, r"src\module-info.java"));
    assert!(is_implicit(javanese_tree, r"src\package-info.java"));
    assert!(!is_implicit(javanese_tree, "javanese/App.java"));
    assert!(!is_implicit(sub_java_tree, "p/java/Sub.java"));
}

/// Exercises `MemoryPersistedReader` from `vlie-test-mocks` for in-memory
/// `SubtypeEdgesIndex` warm reads and corrupt-payload fallback, plus Java
/// records/interfaces/annotations and Kotlin delegated/object supertypes.
#[test]
fn memory_persisted_subtype_edges_and_rich_type_declarations() {
    use smol_str::SmolStr;
    use vlie_core::{ContentHash, FileId};
    use vlie_salsa::{Persisted, PersistedReader as _, SourceFile, VlieDatabase};
    use vlie_store::Table;
    use vlie_test_mocks::MemoryPersistedReader;

    let text = "package p\ninterface BaseI\nclass Impl(val b: BaseI) : BaseI by b\n\
                enum class Kind : BaseI { ONE }\nannotation class Mark\nobject Singleton : BaseI\n";
    let live = edges("p/Rich.kt", text, Language::Kotlin);
    assert_eq!(
        spelled(&live),
        [
            "Class(\"p/BaseI\") ",
            "Class(\"p/Impl\") BaseI",
            "Class(\"p/Kind\") BaseI",
            "Class(\"p/Mark\") ",
            "Class(\"p/Singleton\") BaseI",
        ]
    );

    // Java interface extends multiple interfaces, record implements interface, annotation type.
    let java_rich = "package j;\ninterface Sub extends Left, Right {}\n\
                     record Pair(int x) implements Comparable<Pair>, Serializable {}\n\
                     @interface Tag {}\n";
    let java_edges = edges("j/Sub.java", java_rich, Language::Java);
    assert_eq!(
        spelled(&java_edges),
        [
            "Class(\"j/Sub\") Left,Right",
            "Class(\"j/Pair\") Comparable,Serializable",
            "Class(\"j/Tag\") ",
        ]
    );

    // Warm read via `MemoryPersistedReader` with zero LMDB and zero parsing.
    let hash = ContentHash::of(text);
    let reader = Arc::new(MemoryPersistedReader::new());
    let id = reader.identity("p/Rich.kt", None);
    let key = vlie_store::path_key(&id, hash.as_bytes()).to_vec();
    let encoded = rkyv::to_bytes::<rkyv::rancor::Error>(&*live).unwrap();
    reader.insert(Table::SubtypeEdges.name(), key.clone(), encoded.to_vec());

    let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
    let db = vlie_test_mocks::database_with_logs(Arc::clone(&logs));
    let file = SourceFile::builder(
        FileId::new(30),
        vlie_salsa::SourceText::from(text),
        hash,
        Language::Kotlin,
        SmolStr::new("p/Rich.kt"),
    )
    .persisted(Some(Persisted {
        content_hash: hash,
        tables_mask: Table::SubtypeEdges.bit(),
        reader: Arc::clone(&reader) as Arc<dyn vlie_salsa::PersistedReader>,
    }))
    .new(&db);

    assert_eq!(&*file_type_edges(&db, file), &*live.types);
    assert_eq!(&*file_links(&db, file), &live.links);
    assert_eq!(spelled_names(&db, file), live.spelled);
    let ran = logs.lock().take().unwrap();
    assert!(
        !ran.iter()
            .any(|e| e.contains("diet_cst(") || e.contains("full_cst("))
    );
    assert!(!reader.is_corrupt());

    // Corrupt bytes trigger quarantine and live recomputation.
    let corrupt_reader = Arc::new(MemoryPersistedReader::new());
    corrupt_reader.insert(Table::SubtypeEdges.name(), key, vec![0xDE, 0xAD]);
    let db_bad = VlieDatabase::new();
    let file_bad = SourceFile::builder(
        FileId::new(31),
        vlie_salsa::SourceText::from(text),
        hash,
        Language::Kotlin,
        SmolStr::new("p/Rich.kt"),
    )
    .persisted(Some(Persisted {
        content_hash: hash,
        tables_mask: Table::SubtypeEdges.bit(),
        reader: Arc::clone(&corrupt_reader) as Arc<dyn vlie_salsa::PersistedReader>,
    }))
    .new(&db_bad);

    assert_eq!(&*file_type_edges(&db_bad, file_bad), &*live.types);
    assert!(corrupt_reader.is_corrupt());
}
