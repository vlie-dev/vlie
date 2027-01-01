// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::TestDb;

use vlie_declaration_index::ClassViewKey;
use vlie_ide_symbol_queries::symbol::*;

/// A Kotlin built-in that maps to a nested JDK class, such as
/// `kotlin.collections.Map.Entry` to `java.util.Map$Entry`, gets the
/// nested class's id, found by its binary name in the classpath index.
/// Skipped on a machine without a JDK.
#[test]
fn a_builtin_mapped_to_a_nested_jdk_class_gets_its_id() {
    let Some(image) = vlie_binary_archives::detect_jdk()
        .path()
        .map(|p| p.to_path_buf())
    else {
        return;
    };
    let Some(ct_sym) = vlie_library_index::jdk_release_view(&image, 17) else {
        return;
    };
    let (mut db, _) = TestDb::single_java("class A {}");
    let entry = vlie_salsa::JarEntry::at_release(ct_sym, [7u8; 16], 17);
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(vec![entry]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let id = SymbolId::of_classpath_name_in(
        db.db(),
        ClassViewKey::POOL,
        "kotlin.collections.Map.Entry",
    )
    .expect("the nested JDK class is on the classpath");
    assert_eq!(id.key, "java/util/Map$Entry");
    assert_eq!(
        class_index_name("java.util.Map.Entry"),
        "java.util.Map$Entry"
    );
}

/// Metadata-only overloads with equal erasures retain separate slots.
#[test]
fn klib_overloads_only_use_archive_slots_when_erasure_collides() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("metadata.klib");
    std::fs::write(
        &path,
        include_bytes!("../fixtures/library-copies/metadata.klib"),
    )
    .unwrap();
    let index = vlie_binary_archives::JarClassIndex::build_from_path(&path, None).unwrap();
    let stub = index
        .iter()
        .filter_map(|(name, _)| index.builtin_stub(name))
        .find(|stub| stub.members.iter().any(|member| member.name == "choose"))
        .unwrap();
    let owner = stub.fqn.replace('.', "/");
    let choices: Vec<_> = stub
        .members
        .iter()
        .enumerate()
        .filter(|(_, member)| member.name == "choose")
        .collect();
    let [(first, left), (second, right)] = choices.as_slice() else {
        panic!("expected both compiler-accepted overloads");
    };
    assert!(left.jvm_descriptor.is_empty() && right.jvm_descriptor.is_empty());
    assert_ne!(left.signature.param_types, right.signature.param_types);
    let id = |stub: &vlie_binary_declarations::ClassStub, slot, archive: &str| {
        let (key, usage) = library_key::keys(stub, &owner, slot).unwrap();
        SymbolId {
            key,
            usage,
            archive: Some(archive.into()),
        }
    };
    let first = *first as u32;
    let second = *second as u32;
    assert_ne!(
        id(stub, first, "first").index_key(),
        id(stub, second, "first").index_key()
    );
    assert_ne!(
        id(stub, first, "first").index_key(),
        id(stub, first, "second").index_key()
    );
    let mut unique = stub.clone();
    unique.members = vec![(*left).clone()];
    assert_eq!(
        id(&unique, 0, "first").index_key(),
        id(&unique, 0, "second").index_key()
    );
}

#[test]
fn library_usage_keys_distinguish_jvm_and_metadata_overloads() {
    let member = |name: &str, descriptor: &str| vlie_binary_declarations::MemberStub {
        name: name.into(),
        jvm_descriptor: descriptor.into(),
        ..Default::default()
    };
    let choose = |arg: &str| vlie_binary_declarations::MemberStub {
        signature: vlie_binary_declarations::MemberSignature {
            param_types: vec![vlie_binary_declarations::TypeRef::generic(
                "kotlin.collections.List",
                vec![vlie_binary_declarations::TypeArg::Type(
                    vlie_binary_declarations::TypeRef::Single(arg.into()),
                )],
            )],
            return_type: Some(vlie_binary_declarations::TypeRef::Single(
                "kotlin.Int".into(),
            )),
            ..Default::default()
        },
        ..member("choose", "")
    };
    let stub = vlie_binary_declarations::ClassStub {
        fqn: "p.OverloadsKt".into(),
        members: vec![
            member("hit-pBEZErg", "(I)I"),
            member("hit-gwq2Ob4", "(I)I"),
            choose("kotlin.Int"),
            choose("kotlin.String"),
            member("unique", ""),
        ],
        ..Default::default()
    };
    let id = |index, archive: &str| {
        let (key, usage) = library_key::keys(&stub, "p/OverloadsKt", index).unwrap();
        SymbolId {
            key,
            usage,
            archive: Some(archive.into()),
        }
    };
    assert_eq!(id(0, "0a1b").index_key(), "p/OverloadsKt#hit-pBEZErg:(I)I");
    assert_ne!(id(0, "0a1b").index_key(), id(1, "0a1b").index_key());
    assert_eq!(id(0, "0a1b").index_key(), id(0, "0b1c").index_key());
    assert_ne!(id(2, "0a1b").index_key(), id(3, "0a1b").index_key());
    assert_ne!(id(2, "0a1b").index_key(), id(2, "0b1c").index_key());
    assert_eq!(id(4, "0a1b").index_key(), id(4, "0b1c").index_key());
}
