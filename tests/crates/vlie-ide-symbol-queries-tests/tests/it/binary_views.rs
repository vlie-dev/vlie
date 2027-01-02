// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::PathBuf;

use rowan::TextSize;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_ide_symbol_queries::archive::{archive_hex, type_in_archive};
use vlie_ide_symbol_queries::navigation::{symbol_view, type_decl};
use vlie_ide_symbol_queries::references::find_references_in;
use vlie_ide_symbol_queries::symbol::SymbolId;
use vlie_ide_symbol_queries::symbol_at;
use vlie_salsa::{Compilation, CompilationId, FileCompilations, SourceFile, VlieDatabase};
use vlie_test_mocks::{MemoryBinaryArchiveReader, TestDb, abstract_class};

fn at(text: &str, name: &str) -> TextSize {
    TextSize::of(&text[..text.find(name).unwrap()])
}

fn use_archives(fixture: &mut TestDb, files: [SourceFile; 2]) {
    let mut reader = MemoryBinaryArchiveReader::default();
    let names = [PathBuf::from("first.jar"), PathBuf::from("second.jar")];
    let classes = [
        abstract_class(
            "lib/Api",
            "Api.java",
            &[("shared", "(I)V"), ("specific", "(I)V")],
        ),
        abstract_class(
            "lib/Api",
            "Api.java",
            &[("specific", "(J)V"), ("shared", "(I)V")],
        ),
    ];
    let archives = names
        .iter()
        .zip(classes.iter())
        .map(|(path, bytes)| reader.insert_zip(path.clone(), &[("lib/Api.class", bytes)]))
        .collect();
    reader.install(fixture.db_mut(), archives);
    let ids = ["a", "b"].map(|module| CompilationId {
        module: module.into(),
        name: "main".into(),
    });
    let db = fixture.db();
    let table = FileCompilations::new(
        db,
        BTreeMap::from([
            (files[0].file_id(db), ids[0].clone()),
            (files[1].file_id(db), ids[1].clone()),
        ]),
        BTreeMap::from([
            (
                ids[0].clone(),
                Compilation {
                    archives: Some(vec![names[0].clone()].into()),
                    ..Default::default()
                },
            ),
            (
                ids[1].clone(),
                Compilation {
                    archives: Some(vec![names[1].clone()].into()),
                    ..Default::default()
                },
            ),
        ]),
    );
    fixture.db_mut().set_file_compilations(table);
}

fn library_member<'db>(
    db: &'db VlieDatabase,
    view: ClassViewKey<'db>,
    owner: vlie_salsa::TypeId<'db>,
    name: &str,
) -> DefKind<'db> {
    let decl = type_decl(db, view, owner);
    let found = decl.members_by_name(db, &vlie_item_tree::Name::new(name));
    assert_eq!(found.len(), 1, "{name}");
    DefKind::Function(MemberId::new(
        owner,
        found.iter().next().unwrap().member_index,
    ))
}

#[test]
fn identical_jvm_methods_share_usage_key_across_archive_views_but_keep_location_ids() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (a, _) = fixture.add_java("package a; class A {}");
    let (b, _) = fixture.add_java("package b; class B {}");
    fixture.seal_workspace();
    use_archives(&mut fixture, [a, b]);
    let db = fixture.db();
    let owner = type_in_archive(db, 0, "lib", &["Api".into()]).unwrap();
    assert!(type_in_archive(db, 1, "lib", &["Api".into()]) == Some(owner));
    let first = ClassViewKey::of_archive(db, 0).unwrap();
    let second = ClassViewKey::of_archive(db, 1).unwrap();
    let first_shared = library_member(db, first, owner, "shared");
    let second_shared = library_member(db, second, owner, "shared");
    let first_id = SymbolId::of_in(db, first, &first_shared).unwrap();
    let second_id = SymbolId::of_in(db, second, &second_shared).unwrap();
    assert_eq!(first_id.archive, archive_hex(db, 0));
    assert_eq!(second_id.archive, archive_hex(db, 1));
    assert_ne!(first_id, second_id);
    assert_eq!(first_id.index_key(), "lib/Api#shared:(I)V");
    assert_eq!(first_id.index_key(), second_id.index_key());
    assert!(first_id.resolve(db) == Some(first_shared));
    assert!(second_id.resolve(db) == Some(second_shared));
    assert!(first_id.in_owner(db, second, owner) == Some(second_shared));
    assert!(second_id.in_owner(db, first, owner) == Some(first_shared));
    let exclusive = library_member(db, first, owner, "specific");
    let exclusive_id = SymbolId::of_in(db, first, &exclusive).unwrap();
    let other = library_member(db, second, owner, "specific");
    let other_id = SymbolId::of_in(db, second, &other).unwrap();
    assert_ne!(exclusive_id.index_key(), other_id.index_key());
    assert!(exclusive_id.in_owner(db, second, owner).is_none());
    assert!(other_id.in_owner(db, first, owner).is_none());
}

#[test]
fn library_references_and_implementations_select_the_copy_of_each_compilation() {
    let a = "package a; import lib.Api; class A extends Api { public void shared(int x) {} public void specific(int x) {} void use(Api value) { value.shared(1); value.specific(1); } }";
    let b = "package b; import lib.Api; class B extends Api { public void shared(int x) {} public void specific(long x) {} void use(Api value) { value.shared(1); value.specific(1L); } }";
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (file_a, id_a) = fixture.add_java(a);
    let (file_b, id_b) = fixture.add_java(b);
    fixture.seal_workspace();
    use_archives(&mut fixture, [file_a, file_b]);
    let db = fixture.db();
    let owner = type_in_archive(db, 0, "lib", &["Api".into()]).unwrap();
    let view = symbol_view(db, file_a);
    let shared = library_member(db, view, owner, "shared");
    let specific = library_member(db, view, owner, "specific");
    let refs = find_references_in(db, view, &shared, false);
    assert_eq!(
        refs.iter()
            .map(|reference| reference.file)
            .collect::<Vec<_>>(),
        [id_a, id_b]
    );
    let refs = find_references_in(db, view, &specific, false);
    assert_eq!(
        refs.iter()
            .map(|reference| reference.file)
            .collect::<Vec<_>>(),
        [id_a]
    );
    let targets = vlie_ide_symbol_queries::implementation::implementations(db, view, &shared);
    let mut found = targets
        .iter()
        .map(|target| (target.file, target.focus_range.start()))
        .collect::<Vec<_>>();
    found.sort_unstable();
    assert_eq!(found, [(id_a, at(a, "shared")), (id_b, at(b, "shared"))]);
    let targets = vlie_ide_symbol_queries::implementation::implementations(db, view, &specific);
    assert_eq!(
        targets
            .iter()
            .map(|target| (target.file, target.focus_range.start()))
            .collect::<Vec<_>>(),
        [(id_a, at(a, "specific"))]
    );
    let offset = at(a, "value.specific") + TextSize::of("value.");
    let symbol = symbol_at(db, file_a, offset).unwrap();
    assert!(
        SymbolId::of_in(db, view, &symbol).unwrap().index_key()
            == SymbolId::of_in(db, view, &specific).unwrap().index_key()
    );
}

#[test]
fn multi_release_method_ids_follow_the_selected_version_and_reject_stale_ids() {
    let mut base = abstract_class("lib/Api", "Api.java", &[("value", "()I")]);
    let mut modern = abstract_class("lib/Api", "Api.java", &[("extra", "()V"), ("value", "()J")]);
    base[6..8].copy_from_slice(&52u16.to_be_bytes());
    modern[6..8].copy_from_slice(&55u16.to_be_bytes());
    let mut fixture = TestDb::new();
    fixture.seal_workspace();
    let mut previous: Option<SymbolId> = None;
    for (release, descriptor) in [(8, "()I"), (11, "()J")] {
        let mut reader = MemoryBinaryArchiveReader::default();
        let mut jar = reader.insert_zip(
            "virtual/versions.jar".into(),
            &[
                (
                    "META-INF/MANIFEST.MF",
                    b"Manifest-Version: 1.0\nMulti-Release: true\n\n",
                ),
                ("lib/Api.class", &base),
                ("META-INF/versions/11/lib/Api.class", &modern),
            ],
        );
        jar.release = Some(release);
        reader.install(fixture.db_mut(), vec![jar]);
        let db = fixture.db();
        let view = ClassViewKey::of_archive(db, 0).unwrap();
        let owner = type_in_archive(db, 0, "lib", &["Api".into()]).unwrap();
        let symbol = library_member(db, view, owner, "value");
        let id = SymbolId::of_in(db, view, &symbol).unwrap();
        assert_eq!(id.index_key(), format!("lib/Api#value:{descriptor}"));
        assert!(id.resolve(db) == Some(symbol));
        if let Some(old) = previous {
            assert_ne!(old.archive, id.archive);
            assert!(old.resolve(db).is_none());
        }
        previous = Some(id);
    }
}

#[test]
fn binary_class_ids_restore_the_declared_segments_of_literal_dollar_names() {
    use vlie_test_mocks::{class_file, class_with_inner_classes};

    let mut fixture = TestDb::new();
    fixture.seal_workspace();
    let mut reader = MemoryBinaryArchiveReader::default();
    let owner = "p/lower$case";
    let nested = "p/lower$case$Nested$Name";
    let member = [(nested, Some(owner), Some("Nested$Name"))];
    let top = class_with_inner_classes(owner, &member, None);
    let child = class_with_inner_classes(nested, &member, None);
    let numeric = class_file("p/Cost$2", 52);
    let jar = reader.insert_zip(
        "virtual/ownership.jar".into(),
        &[
            ("p/lower$case.class", &top),
            ("p/lower$case$Nested$Name.class", &child),
            ("p/Cost$2.class", &numeric),
        ],
    );
    reader.install(fixture.db_mut(), vec![jar]);
    let db = fixture.db();
    let view = ClassViewKey::of_archive(db, 0).unwrap();
    for (spelling, class_path, key) in [
        ("p.lower$case", &["lower$case"][..], "p/lower$case"),
        (
            "p.lower$case.Nested$Name",
            &["lower$case", "Nested$Name"][..],
            "p/lower$case$Nested$Name",
        ),
        ("p.Cost$2", &["Cost$2"][..], "p/Cost$2"),
    ] {
        let segments = class_path
            .iter()
            .map(|name| (*name).into())
            .collect::<Vec<_>>();
        let owner = type_in_archive(db, 0, "p", &segments).unwrap();
        let symbol = DefKind::Type(owner);
        let id = SymbolId::of_in(db, view, &symbol).unwrap();
        assert_eq!(id.key, key);
        assert!(id.resolve(db) == Some(symbol), "{spelling}");
        assert_eq!(SymbolId::of_classpath_name_in(db, view, spelling), Some(id));
    }
    assert!(SymbolId::of_classpath_name_in(db, view, "p.lower.case").is_none());
    assert!(SymbolId::of_classpath_name_in(db, view, "p.lower$case.Nested.Name").is_none());
}
