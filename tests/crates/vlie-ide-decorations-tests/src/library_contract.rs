// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::{path::Path, sync::Arc};

use rowan::{TextRange, TextSize};
use salsa::Setter;
use vlie_ide_decorations::{
    inlay_hints::{HintKind, HintKinds, inlay_hints, resolve_hint},
    lenses::{LensKind, lens_targets_shared, library_code_lenses},
};
use vlie_ide_symbol_queries::Destination;
use vlie_salsa::{Language, LibrarySources, TestDb};
use vlie_test_mocks::{MemoryBinaryArchiveReader, MemoryLibrarySourceReader, abstract_class};

#[test]
fn attached_library_source_updates_parameter_hints_docs_and_lens_targets() {
    let attachment = Path::new("virtual/box-sources.jar");
    let class = abstract_class("p/Box", "Box.java", &[("put", "(I)V"), ("unused", "()V")]);
    let mut binary = MemoryBinaryArchiveReader::default();
    let jar = binary
        .insert_zip("virtual/box.jar".into(), &[("p/Box.class", &class)])
        .with_sources(Some(attachment.into()));
    let mut db = TestDb::new();
    let java = "import p.Box; class User { void f(Box box) { box.put(42); } }";
    let kotlin = "fun f(box: p.Box) { box.put(42) }";
    let files = [
        (db.add_java(java).0, java, Language::Java),
        (db.add_kotlin(kotlin).0, kotlin, Language::Kotlin),
    ];
    db.seal_workspace();
    binary.install(db.db_mut(), vec![jar]);
    let kinds = HintKinds {
        types: false,
        parameter_names: true,
        lambda_receivers: false,
        lambda_returns: false,
    };
    for source_view in [
        None,
        Some(("before", "Original docs.")),
        Some(("after", "Edited docs.")),
        None,
    ] {
        let reader = MemoryLibrarySourceReader::new();
        if let Some((parameter, docs)) = source_view {
            reader.insert_entry(
                attachment,
                "p/Box.java",
                format!("package p; public abstract class Box {{ /** {docs} */ public abstract void put(int {parameter}); public abstract void unused(); }}"),
            );
        }
        let classpath = db.db().classpath().unwrap();
        classpath
            .set_library_sources(db.db_mut())
            .to(Some(LibrarySources::new(Arc::new(reader))));
        for (file, source, language) in files {
            let hints = inlay_hints(db.db(), file, TextRange::up_to(TextSize::of(source)), kinds);
            let Some((parameter, docs)) = source_view else {
                assert!(hints.is_empty(), "{hints:?}");
                continue;
            };
            assert_eq!(hints.len(), 1);
            let hint = &hints[0];
            assert_eq!(hint.kind, HintKind::Parameter);
            assert_eq!(hint.label(), format!("{parameter}:"));
            assert_eq!(&source[usize::from(hint.offset)..][..2], "42");
            let parts = hint
                .parts
                .iter()
                .map(|part| part.names.clone())
                .collect::<Vec<_>>();
            let resolved = resolve_hint(db.db(), &parts, language);
            let tooltip = resolved.tooltip.as_deref().unwrap();
            assert!(
                tooltip.contains(docs) && tooltip.contains(parameter),
                "{tooltip}"
            );
            if parameter == "after" {
                assert!(!tooltip.contains("Original docs."), "{tooltip}");
            }
            let [Some(Destination::Library(location))] = resolved.destinations.as_slice() else {
                panic!("expected library destination: {resolved:?}")
            };
            assert!(location.document.from_source);
            assert_eq!(&location.document.text[location.focus_range], "put");
            assert!(location.document.text[location.full_range].contains(parameter));
            let lenses = library_code_lenses(db.db(), &location.document);
            assert!(lenses.iter().all(|lens| lens.kind == LensKind::References));
            let put = lenses
                .iter()
                .find(|lens| &location.document.text[lens.range] == "put")
                .unwrap();
            assert_eq!(Some(&put.symbol), location.symbol.as_ref());
            let targets = lens_targets_shared(db.db(), &put.symbol, put.kind);
            assert_eq!(targets.len(), 2);
            for (file, range) in targets.iter() {
                let (_, source, _) = files
                    .iter()
                    .find(|(source_file, _, _)| source_file.file_id(db.db()) == *file)
                    .unwrap();
                assert_eq!(&source[*range], "put");
            }
            assert!(Arc::ptr_eq(
                &targets,
                &lens_targets_shared(db.db(), &put.symbol, put.kind)
            ));
            let unused = lenses
                .iter()
                .find(|lens| &location.document.text[lens.range] == "unused")
                .unwrap();
            assert!(lens_targets_shared(db.db(), &unused.symbol, unused.kind).is_empty());

            let mut unknown = location.document.as_ref().clone();
            unknown.archive = "00".repeat(32);
            assert!(library_code_lenses(db.db(), &unknown).is_empty());
        }
    }
}

#[test]
fn replacing_a_binary_archive_refreshes_hints_and_invalidates_old_library_lenses() {
    let source = "import p.Box; class A { void f(Box box) { box.put(1); } }";
    let mut db = TestDb::new();
    let file = db.add_java(source).0;
    db.seal_workspace();
    let attachment = Path::new("virtual/box-sources.jar");
    let path = "virtual/box.jar";
    let install = |db: &mut TestDb, descriptor: &str| {
        let bytes = abstract_class("p/Box", "Box.java", &[("put", descriptor)]);
        let mut reader = MemoryBinaryArchiveReader::default();
        let entry = reader
            .insert_zip(path.into(), &[("p/Box.class", &bytes)])
            .with_sources(Some(attachment.into()));
        reader.install(db.db_mut(), vec![entry]);
    };
    install(&mut db, "(I)V");
    let reader = MemoryLibrarySourceReader::new();
    reader.insert_entry(attachment, "p/Box.java", "package p; public abstract class Box { public abstract void put(int narrow); public abstract void put(long wide); }");
    let classpath = db.db().classpath().unwrap();
    classpath
        .set_library_sources(db.db_mut())
        .to(Some(LibrarySources::new(Arc::new(reader))));
    let read = |db: &TestDb, expected: &str| {
        let hints = inlay_hints(
            db.db(),
            file,
            TextRange::up_to(TextSize::of(source)),
            HintKinds::default(),
        );
        assert_eq!(hints.len(), 1, "{hints:?}");
        assert_eq!(hints[0].label(), expected);
        let parts = hints[0]
            .parts
            .iter()
            .map(|part| part.names.clone())
            .collect::<Vec<_>>();
        let resolved = resolve_hint(db.db(), &parts, Language::Java);
        let [Some(Destination::Library(location))] = resolved.destinations.as_slice() else {
            panic!("{resolved:?}")
        };
        let lenses = library_code_lenses(db.db(), &location.document);
        let lens = lenses
            .into_iter()
            .find(|lens| &location.document.text[lens.range] == "put")
            .unwrap();
        assert_eq!(
            lens_targets_shared(db.db(), &lens.symbol, lens.kind).len(),
            1
        );
        (lens.symbol, location.document.clone())
    };
    let (old, document) = read(&db, "narrow:");
    install(&mut db, "(J)V");
    let (new, updated) = read(&db, "wide:");
    assert_ne!(old, new);
    assert_ne!(document.archive, updated.archive);
    assert!(library_code_lenses(db.db(), &document).is_empty());
    assert!(lens_targets_shared(db.db(), &old, LensKind::References).is_empty());
    assert!(resolve_hint(db.db(), &[Some(old)], Language::Java).destinations[0].is_none());
}

#[test]
fn binary_method_parameter_names_keep_missing_slots_in_java_and_kotlin() {
    let class = vlie_test_mocks::class_with_named_static_method(
        "p/Client",
        "send",
        "(IZI)V",
        &[Some("timeout"), None, Some("count")],
    );
    let mut reader = MemoryBinaryArchiveReader::default();
    let jar = reader.insert_zip("virtual/client.jar".into(), &[("p/Client.class", &class)]);
    let mut db = TestDb::new();
    let files = [
        (
            db.add_java("import p.Client; class A { void f() { Client.send(10, true, 3); } }")
                .0,
            Language::Java,
        ),
        (
            db.add_kotlin("import p.Client\nfun f() { Client.send(10, true, 3) }")
                .0,
            Language::Kotlin,
        ),
    ];
    db.seal_workspace();
    reader.install(db.db_mut(), vec![jar]);
    for (file, language) in files {
        let text = file.content(db.db());
        let hints = inlay_hints(
            db.db(),
            file,
            TextRange::up_to(TextSize::of(&**text)),
            HintKinds::default(),
        );
        let found = hints
            .iter()
            .map(|hint| (hint.label(), usize::from(hint.offset)))
            .collect::<Vec<_>>();
        assert_eq!(
            found,
            [
                ("timeout:".to_owned(), text.find("10").unwrap()),
                ("count:".to_owned(), text.rfind("3").unwrap())
            ],
            "{language:?}"
        );
        assert!(
            hints
                .iter()
                .all(|hint| hint.kind == HintKind::Parameter && hint.parts[0].names.is_some())
        );
    }
}
