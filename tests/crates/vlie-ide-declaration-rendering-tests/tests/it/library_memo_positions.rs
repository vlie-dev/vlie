// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use super::mocked_library_queries::binary_db;
use smol_str::SmolStr;
use vlie_ide_declaration_rendering::library::{
    declaration_symbols, library_document, library_symbol_at, source_parameter_names,
};
use vlie_test_mocks::{MemoryBinaryArchiveReader, abstract_class};

/// The declarations of a facade's document are its top-level functions and
/// properties, in the order the text declares them, as a class's are.
#[test]
fn declaration_symbols_follow_the_text() {
    let mut reader = MemoryBinaryArchiveReader::default();
    let jar = reader.insert_archive(
        "virtual/kotlin-callables.jar".into(),
        include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/kotlin-callables.jar"),
    );
    let db = binary_db(reader, vec![jar]);
    for (class, name) in [
        ("lib.calls.CallablesKt", "shout"),
        ("lib.calls.Box", "item"),
    ] {
        let document = library_document(db.db(), 0, class).unwrap();
        let declared = declaration_symbols(db.db(), &document);
        assert!(declared.is_sorted_by_key(|(_, range)| range.start()));
        assert!(
            declared
                .iter()
                .any(|(_, range)| &document.text[*range] == name),
            "{class}: {}",
            document.text
        );
        for (symbol, range) in declared {
            let found = library_symbol_at(db.db(), &document, range.start());
            assert!(found.is_some_and(|(there, _)| there == symbol), "{class}");
        }
    }
}

/// The idle flush of the memo budget evicts the parameter names read from
/// source archives.
#[test]
fn a_memo_flush_evicts_source_parameter_names() {
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let boxes = ["p/Box", "p/Case"].map(|name| {
        let class = abstract_class(name, "Any.java", &[("put", "(I)V")]);
        (format!("{name}.class"), class)
    });
    let entries: Vec<(&str, &[u8])> = boxes
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let mut reader = MemoryBinaryArchiveReader::default();
    let entry = reader.insert_zip("virtual/boxes.jar".into(), &entries);
    let mut db = vlie_salsa::TestDb::with_logs(logs.clone());
    let edited = db.add_java("class User {}").0;
    db.seal_workspace();
    reader.install(db.db_mut(), vec![entry]);
    super::mocked_library_queries::install_sources(
        &mut db,
        &[],
        std::path::Path::new("virtual/empty-sources.jar"),
    );
    let mut read_again = |flush: bool| {
        if flush {
            vlie_ide_declaration_rendering::set_memo_capacity(
                db.db_mut(),
                vlie_core::MemoBudget::Flush,
            );
        }
        let read = |db: &vlie_salsa::TestDb, class: &str| {
            source_parameter_names(db.db(), 0, &SmolStr::new(class)).unwrap()
        };
        read(&db, "p/Box.class");
        read(&db, "p/Case.class");
        // Salsa evicts when a revision starts.
        db.set_file_text(
            edited,
            if flush {
                "class User { }"
            } else {
                "class User {  }"
            },
        );
        *logs.lock() = Some(Vec::new());
        read(&db, "p/Box.class");
        let queries = logs.lock().take().unwrap().join("\n");
        queries.contains("source_parameters(")
    };
    assert!(!read_again(false));
    assert!(read_again(true));
}

#[test]
fn rendering_memo_budget_flushes_and_restores_source_documentation() {
    use vlie_core::MemoBudget;
    use vlie_ide_declaration_rendering::hover::doc_comment;
    use vlie_item_tree::FileAstId;
    use vlie_salsa::TestDb;

    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let first = db.add_java("/** First. */ class First {}").0;
    let second = db.add_kotlin("/** Second. */ class Second").0;
    let edited = db.add_java("class Other {}").0;
    db.seal_workspace();
    let read = |db: &TestDb, file, expected: &str| {
        assert_eq!(
            doc_comment(db.db(), file, FileAstId(0)).as_deref(),
            Some(expected)
        );
    };
    for (budget, content, reexecutes) in [
        (
            MemoBudget::Restore {
                threads: 1,
                scale: 1,
            },
            "class Other { }",
            false,
        ),
        (MemoBudget::Flush, "class Other {  }", true),
        (
            MemoBudget::Restore {
                threads: 1,
                scale: 1,
            },
            "class Other {   }",
            false,
        ),
    ] {
        vlie_ide_declaration_rendering::set_memo_capacity(db.db_mut(), budget);
        read(&db, first, "First.");
        read(&db, second, "Second.");
        db.set_file_text(edited, content);
        *logs.lock() = Some(Vec::new());
        read(&db, first, "First.");
        let executed = logs
            .lock()
            .take()
            .unwrap()
            .iter()
            .any(|event| event.contains("doc_comment("));
        assert_eq!(executed, reexecutes, "{budget:?}");
    }
}

#[test]
fn documentation_memos_distinguish_empty_missing_and_outdated_declarations() {
    use vlie_ide_declaration_rendering::hover::doc_comment;
    use vlie_item_tree::FileAstId;
    use vlie_salsa::TestDb;

    let mut db = TestDb::new();
    let file = db
        .add_java("/** */ class Empty {} class Plain {} /** Last. */ class Last {}")
        .0;
    db.seal_workspace();
    assert_eq!(
        doc_comment(db.db(), file, FileAstId(0)).as_deref(),
        Some("")
    );
    assert!(doc_comment(db.db(), file, FileAstId(1)).is_none());
    assert_eq!(
        doc_comment(db.db(), file, FileAstId(2)).as_deref(),
        Some("Last.")
    );
    assert!(doc_comment(db.db(), file, FileAstId(u32::MAX)).is_none());
    db.set_file_text(file, "/** Replaced. */ class Empty {}");
    assert_eq!(
        doc_comment(db.db(), file, FileAstId(0)).as_deref(),
        Some("Replaced.")
    );
    assert!(doc_comment(db.db(), file, FileAstId(1)).is_none());
    assert!(doc_comment(db.db(), file, FileAstId(2)).is_none());
}

#[test]
fn cancelled_library_documentation_and_parameter_requests_leave_warm_memos_usable() {
    use vlie_declaration_index::ClassViewKey;
    use vlie_hir_queries::{DefKind, MemberId};
    use vlie_ide_declaration_rendering::library::{
        class_stub, library_documentation, type_in_archive,
    };
    use vlie_salsa::JarEntry;

    let mut reader = MemoryBinaryArchiveReader::default();
    let class = abstract_class("p/Api", "Api.java", &[("read", "(I)I")]);
    let jar: JarEntry = reader
        .insert_zip("virtual/api.jar".into(), &[("p/Api.class", &class)])
        .with_sources(Some("virtual/sources.jar".into()));
    let mut fixture = binary_db(reader, vec![jar]);
    super::mocked_library_queries::install_sources(
        &mut fixture,
        &[(
            "p/Api.java",
            "package p; public abstract class Api { /** Read. */ public abstract int read(int input); }",
        )],
        std::path::Path::new("virtual/sources.jar"),
    );
    let path = SmolStr::new("p/Api.class");
    let check = |db: &vlie_salsa::VlieDatabase, docs| {
        if docs {
            let owner = type_in_archive(db, 0, "p", &["Api".into()]).unwrap();
            let stub = class_stub(db, 0, &path).unwrap();
            let slot = stub
                .members
                .iter()
                .position(|member| member.name == "read")
                .unwrap();
            let symbol = DefKind::Function(MemberId::new(owner, slot as u32));
            assert_eq!(
                library_documentation(db, ClassViewKey::POOL, &symbol).as_deref(),
                Some("Read.")
            );
        } else {
            let names = source_parameter_names(db, 0, &path).unwrap();
            assert_eq!(names[0].as_deref().unwrap()[0], "input");
        }
    };
    for docs in [true, false] {
        check(fixture.db(), docs);
        let snapshot = fixture.db().clone();
        let cancel = vlie_salsa::CallCancellation::default();
        cancel.attach(&snapshot);
        cancel.cancel();
        assert!(
            vlie_salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| check(&snapshot, docs)))
                .is_err()
        );
        assert!(cancel.finish());
        check(fixture.db(), docs);
    }
}

#[test]
fn library_source_documentation_memo_recomputes_after_flush_and_stays_after_restore() {
    use vlie_core::MemoBudget;
    use vlie_declaration_index::ClassViewKey;
    use vlie_hir_queries::DefKind;
    use vlie_ide_declaration_rendering::library::{library_documentation, type_in_archive};
    use vlie_salsa::TestDb;

    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut fixture = TestDb::with_logs(logs.clone());
    let file = fixture.add_java("class User {}").0;
    fixture.seal_workspace();
    let mut reader = MemoryBinaryArchiveReader::default();
    let one = abstract_class("p/One", "One.java", &[]);
    let two = abstract_class("p/Two", "Two.java", &[]);
    let jar = reader
        .insert_zip(
            "virtual/dual.jar".into(),
            &[("p/One.class", &one), ("p/Two.class", &two)],
        )
        .with_sources(Some("virtual/dual-sources.jar".into()));
    reader.install(fixture.db_mut(), vec![jar]);
    super::mocked_library_queries::install_sources(
        &mut fixture,
        &[
            (
                "p/One.java",
                "package p; /** One. */ public abstract class One {}",
            ),
            (
                "p/Two.java",
                "package p; /** Two. */ public abstract class Two {}",
            ),
        ],
        std::path::Path::new("virtual/dual-sources.jar"),
    );
    let read = |fixture: &TestDb, name, expected| {
        let db = fixture.db();
        let symbol = DefKind::Type(type_in_archive(db, 0, "p", &[SmolStr::new(name)]).unwrap());
        assert_eq!(
            library_documentation(db, ClassViewKey::POOL, &symbol).as_deref(),
            Some(expected)
        );
    };
    for (budget, content, reexecutes) in [
        (
            MemoBudget::Restore {
                threads: 1,
                scale: 1,
            },
            "class User { }",
            false,
        ),
        (MemoBudget::Flush, "class User {  }", true),
        (
            MemoBudget::Restore {
                threads: 1,
                scale: 1,
            },
            "class User {   }",
            false,
        ),
    ] {
        vlie_ide_declaration_rendering::set_memo_capacity(fixture.db_mut(), budget);
        read(&fixture, "One", "One.");
        read(&fixture, "Two", "Two.");
        fixture.set_file_text(file, content);
        *logs.lock() = Some(Vec::new());
        read(&fixture, "One", "One.");
        let executed = logs
            .lock()
            .take()
            .unwrap()
            .iter()
            .any(|event| event.contains("source_docs("));
        assert_eq!(executed, reexecutes, "{budget:?}");
    }
}
