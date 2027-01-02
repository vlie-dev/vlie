// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public Kotlin builtin identities and variance.

use std::sync::Arc;
use vlie_declaration_index::{is_kotlin_builtin, kotlin_builtin_type_id};
use vlie_declaration_types::SupertypeTypeArg;
use vlie_item_tree::item_tree::Variance;
use vlie_salsa::{DeclOrigin, FqName, TestDb};

#[test]
fn a_mutable_collection_is_invariant_and_a_read_only_one_covariant() {
    let db = TestDb::new();
    let db = db.db();
    let variance = |name| {
        let id = kotlin_builtin_type_id(db, name).expect("a builtin resolves");
        vlie_declaration_index::type_decl(db, id).type_params(db)[0].variance
    };
    assert_eq!(variance("List"), Variance::Covariant);
    assert_eq!(variance("MutableList"), Variance::Invariant);
    assert_eq!(variance("Comparable"), Variance::Contravariant);
    assert_eq!(variance("Sequence"), Variance::Covariant);
}

#[test]
fn a_function_class_takes_its_parameters_and_gives_its_result() {
    let db = TestDb::new();
    let db = db.db();
    let id = kotlin_builtin_type_id(db, "Function2").expect("a builtin resolves");
    let decl = vlie_declaration_index::type_decl(db, id);
    let variances: Vec<_> = decl.type_params(db).iter().map(|p| p.variance).collect();
    assert_eq!(
        variances,
        [
            Variance::Contravariant,
            Variance::Contravariant,
            Variance::Covariant
        ]
    );
    let function = decl.binary_supertypes(db).unwrap().interfaces[0];
    assert_eq!(
        *decl.supertype_type_args(db, function),
        [SupertypeTypeArg::OwnTypeParam(2)]
    );
    assert!(kotlin_builtin_type_id(db, "Function99").is_none());
}

#[test]
fn a_class_of_another_package_with_a_builtin_name_is_no_builtin() {
    assert!(!is_kotlin_builtin(&FqName::from_segments(
        "java.util",
        &["List"]
    )));
    assert!(!is_kotlin_builtin(&FqName::from_segments(
        "kotlin",
        &["List"]
    )));
    assert!(is_kotlin_builtin(&FqName::from_segments(
        "kotlin.collections",
        &["List"]
    )));
}

#[test]
fn stdlib_less_list_standin_has_collections_fqn() {
    let db = TestDb::new();
    let db = db.db();
    let id = kotlin_builtin_type_id(db, "List").expect("List resolves as stand-in");
    assert_eq!(id.origin(db), DeclOrigin::Error);
    let expected = FqName::from_segments("kotlin.collections", &["List"]);
    assert_eq!(id.fqn(db), expected);
    let declaration = vlie_declaration_index::type_decl(db, id);
    assert_eq!(declaration.fqn(db), expected);
    assert!(declaration.members(db).is_empty());
}

#[test]
fn sequence_resolves_to_stdlib_declaration() {
    let Some(jar_path) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return;
    };
    let mut db = TestDb::new();
    let entry = vlie_salsa::JarEntry::new(jar_path, [0u8; 16]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([entry]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let db = db.db();
    let id = kotlin_builtin_type_id(db, "Sequence").expect("Sequence resolves");
    assert_eq!(id.origin(db), DeclOrigin::Bytecode);
    assert_eq!(
        id.fqn(db),
        FqName::from_segments("kotlin.sequences", &["Sequence"])
    );
    assert!(
        !vlie_declaration_index::type_decl(db, id)
            .members(db)
            .is_empty(),
        "stdlib Sequence should expose its members"
    );
}
