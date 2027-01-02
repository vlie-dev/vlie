// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_salsa::{ClasspathInput, FqName, JarEntry, TestDb};

use vlie_declaration_index::ClassViewKey;
use vlie_extension_abi as api;
use vlie_extension_declarations::{class_declaration, declared_member_declaration};
use vlie_salsa::{DeclOrigin, TypeId};

#[test]
fn missing_non_facade_source_type_returns_none_for_member_declaration() {
    let mut db = TestDb::new();
    let (file, file_id) = db.add_kotlin("package p\nfun topLevel(): Int = 1\nclass Present");
    db.seal_workspace();
    let view = ClassViewKey::of_file(db.db(), file_id);
    let stale = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        FqName::from_segments("p", &["Deleted"]),
    );
    assert_eq!(declared_member_declaration(db.db(), view, stale, 0), None);

    let facade = vlie_declaration_index::source_facade(db.db(), file).expect("source facade");
    assert!(matches!(
        declared_member_declaration(db.db(), view, facade, 0),
        Some(api::Declaration::Function(f)) if f.name == "topLevel"
    ));
}

#[test]
fn kotlin_builtin_class_declaration_exposes_supertypes() {
    let db = TestDb::new();
    let int_tid = vlie_declaration_index::kotlin_builtin_type_id(db.db(), "Int").unwrap();
    let decl = class_declaration(db.db(), ClassViewKey::POOL, int_tid).unwrap();
    assert!(matches!(
        &decl.superclass,
        Some(api::Type::Class { name, .. }) if name == "kotlin.Number"
    ));
    assert!(
        decl.interfaces
            .iter()
            .any(|ty| matches!(ty, api::Type::Class { name, .. } if name == "kotlin.Comparable"))
    );

    let list_tid = vlie_declaration_index::kotlin_builtin_type_id(db.db(), "List").unwrap();
    let list_decl = class_declaration(db.db(), ClassViewKey::POOL, list_tid).unwrap();
    assert!(list_decl.superclass.is_none());
    assert!(list_decl.interfaces.iter().any(|ty| matches!(
        ty,
        api::Type::Class { name, .. } if name == "kotlin.collections.Collection"
    )));
}

#[test]
fn library_nested_classes_follow_view_and_exclude_anonymous() {
    use std::collections::BTreeMap;
    use std::io::Write;

    let fixture_jar = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/java-fixtures.jar");
    let mut reader = vlie_binary_archives::JarReader::from_path(&fixture_jar).unwrap();
    let box_bytes = reader.read_class_bytes("com/example/Box.class").unwrap();
    let lid_bytes = reader
        .read_class_bytes("com/example/Box$Lid.class")
        .unwrap();
    let seal_bytes = reader
        .read_class_bytes("com/example/Box$Seal.class")
        .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let make_jar = |file_name: &str, entries: &[(&str, &[u8])]| {
        let path = dir.path().join(file_name);
        let file = std::fs::File::create(&path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for (entry, bytes) in entries {
            writer.start_file(*entry, opts).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
        let hash = *vlie_runtime::hash_archive(&path).unwrap().as_bytes();
        JarEntry::new(path, hash)
    };
    let jar0 = make_jar(
        "a.jar",
        &[
            ("com/example/Box.class", &box_bytes),
            ("com/example/Box$Lid.class", &lid_bytes),
            ("com/example/Box$1.class", &lid_bytes),
        ],
    );
    let jar0_path = jar0.path.clone();
    // Give the second archive a genuine additional member class, including
    // its own binary and InnerClasses names. Both names have four bytes.
    let mut more_bytes = seal_bytes;
    let positions: Vec<_> = more_bytes
        .windows(4)
        .enumerate()
        .filter_map(|(i, bytes)| (bytes == b"Seal").then_some(i))
        .collect();
    for i in positions {
        more_bytes[i..i + 4].copy_from_slice(b"More");
    }
    let jar1 = make_jar("b.jar", &[("com/example/Box$More.class", &more_bytes)]);

    let mut db = TestDb::new();
    let (_, file_id) = db.add_java("package com.example; class Reader {}");
    let classpath = ClasspathInput::new(db.db(), Arc::from([jar0, jar1]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let comp_id = vlie_salsa::CompilationId {
        module: "m".into(),
        name: "main".into(),
    };
    let comp = vlie_salsa::Compilation {
        archives: Some(Arc::from([jar0_path])),
        ..Default::default()
    };
    let table = vlie_salsa::FileCompilations::new(
        db.db(),
        BTreeMap::from([(file_id, comp_id.clone())]),
        BTreeMap::from([(comp_id, comp)]),
    );
    db.db_mut().set_file_compilations(table);

    let outer = TypeId::new(
        db.db(),
        DeclOrigin::Bytecode,
        FqName::from_segments("com.example", &["Box"]),
    );
    let scoped_view = ClassViewKey::of_file(db.db(), file_id);
    let scoped_decl = class_declaration(db.db(), scoped_view, outer).unwrap();
    let scoped_names: Vec<&str> = scoped_decl.nested.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(scoped_names, ["Lid", "Seal"]);

    let pool_decl = class_declaration(db.db(), ClassViewKey::POOL, outer).unwrap();
    let pool_names: Vec<&str> = pool_decl.nested.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(pool_names, ["Lid", "More", "Seal"]);
    let slots: Vec<u32> = pool_decl.nested.iter().map(|n| n.slot).collect();
    assert_eq!(slots, [0, 1, 2]);
}
