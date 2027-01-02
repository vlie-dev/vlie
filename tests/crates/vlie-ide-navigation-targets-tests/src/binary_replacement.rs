// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_ide_navigation_targets::{Destination, hierarchy_calls, navigation_ext, target};
use vlie_ide_symbol_queries::SymbolKind;
use vlie_ide_symbol_search::workspace_symbols::LibrarySymbol;
use vlie_salsa::TestDb;
use vlie_test_mocks::{MemoryBinaryArchiveReader, abstract_class, class_file};

#[test]
fn replacing_a_binary_archive_at_the_same_path_refreshes_targets_and_hierarchy_items() {
    let source = "import p.Box; class User { void f(Box box) { box.put(1); } }";
    let mut db = TestDb::new();
    let file = db.add_java(source).0;
    db.seal_workspace();
    crate::library_fixture::without_sources(&mut db);
    let path = "virtual/box.jar";
    let old = abstract_class("p/Box", "Box.java", &[("put", "(I)V"), ("put", "(J)V")]);
    let retired = class_file("p/Retired", 52);
    let mut reader = MemoryBinaryArchiveReader::default();
    let entry = reader.insert_zip(
        path.into(),
        &[("p/Box.class", &old), ("p/Retired.class", &retired)],
    );
    reader.install(db.db_mut(), vec![entry.clone()]);
    let symbol = LibrarySymbol {
        name: "put".into(),
        fqn: "p.Box.put".into(),
        container: "p.Box".into(),
        kind: SymbolKind::Method,
    };
    let at = TextSize::of(&source[..source.find("put(1)").unwrap()]);
    let (old_id, old_location) = {
        assert_eq!(target::indexed_declarations(db.db(), &symbol).len(), 2);
        let int = target::resolve_target(db.db(), "p.Box#put(int)").unwrap();
        let item = navigation_ext::callable_item(db.db(), &int).unwrap();
        let Destination::Library(location) = item.target else {
            panic!("expected library item")
        };
        assert_eq!(
            navigation_ext::definition(db.db(), file, at),
            [Destination::Library(location.clone())]
        );
        assert_eq!(hierarchy_calls::incoming_calls(db.db(), &int).len(), 1);
        assert!(target::top_level_class(db.db(), "p.Retired").is_some());
        (item.symbol.unwrap(), location)
    };
    let replacement = abstract_class("p/Box", "Box.java", &[("put", "(J)V"), ("added", "()V")]);
    let extra = class_file("p/Added", 52);
    let mut reader = MemoryBinaryArchiveReader::default();
    let replacement = reader.insert_zip(
        path.into(),
        &[("p/Box.class", &replacement), ("p/Added.class", &extra)],
    );
    assert_ne!(replacement.hash, entry.hash);
    reader.install(db.db_mut(), vec![replacement.clone()]);
    assert!(matches!(
        target::resolve_target(db.db(), "p.Box#put(int)"),
        Err(target::TargetError::NotFound)
    ));
    assert!(old_id.resolve(db.db()).is_none());
    assert!(
        navigation_ext::library_moniker(
            db.db(),
            &old_location.document,
            old_location.focus_range.start()
        )
        .is_none()
    );
    assert!(target::top_level_class(db.db(), "p.Retired").is_none());
    assert_eq!(
        target::top_level_class(db.db(), "p.Added").as_deref(),
        Some("p.Added")
    );
    let found = target::indexed_declarations(db.db(), &symbol);
    assert_eq!(found.len(), 1);
    let long = target::resolve_target(db.db(), "p.Box#put(long)").unwrap();
    assert!(found[0] == long);
    let item = navigation_ext::callable_item(db.db(), &long).unwrap();
    let Destination::Library(location) = item.target else {
        panic!("expected replacement library item")
    };
    assert_ne!(location.document.archive, old_location.document.archive);
    assert_eq!(
        navigation_ext::definition(db.db(), file, at),
        [Destination::Library(location.clone())]
    );
    assert_eq!(
        navigation_ext::declaration(db.db(), file, at),
        [Destination::Library(location)]
    );
    assert_eq!(hierarchy_calls::incoming_calls(db.db(), &long).len(), 1);
    assert!(target::resolve_target(db.db(), "p.Box#added").is_ok());
    // An entry whose archive is unreadable no longer contributes any target.
    MemoryBinaryArchiveReader::default().install(db.db_mut(), vec![replacement]);
    assert!(target::indexed_declarations(db.db(), &symbol).is_empty());
    assert!(target::top_level_class(db.db(), "p.Box").is_none());
    assert!(navigation_ext::definition(db.db(), file, at).is_empty());
}
