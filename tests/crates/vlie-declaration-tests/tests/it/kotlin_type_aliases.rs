// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_declaration_index::{ClassViewKey, TypeScope};
use vlie_declarations_kotlin::{
    ExpandedAliasType, ExpandedTypeArg, TypeAliasLoc, aliased_type, class_and_enclosing,
    declared_type_alias, expand_type_alias, expanded_alias_decl, package_type_alias,
    type_alias_decl, type_alias_in_declaration_scope, type_alias_in_scope, type_alias_named,
};
use vlie_item_tree::{Name, TypeRef, Visibility};
use vlie_salsa::{Db, FileId, TestDb};
use vlie_type_model::Nullability;

/// A database whose classpath is the Kotlin standard library, `None` when
/// none is installed.
fn with_stdlib(source: &str) -> Option<(TestDb, FileId)> {
    let Some(path) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return None;
    };
    let mut db = TestDb::new();
    let jars: Arc<[vlie_salsa::JarEntry]> =
        Arc::from([vlie_salsa::JarEntry::new(path, [0; 16])].as_slice());
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    let file = db.add_kotlin(source).1;
    db.seal_workspace();
    Some((db, file))
}

/// A library's alias reads from its file facade's metadata: its type
/// parameters, and the type it stands for with every name qualified.
#[test]
fn a_library_alias_reads_from_kotlin_metadata() {
    let Some((db, file)) = with_stdlib("package p\n") else {
        return;
    };
    let loc = package_type_alias(db.db(), file, "kotlin.collections", "ArrayList")
        .expect("`kotlin.collections.ArrayList` is a typealias of the stdlib");
    assert!(matches!(loc, TypeAliasLoc::Library { .. }));
    let decl = type_alias_decl(db.db(), file, loc).expect("the alias has a declaration");
    assert_eq!(&*decl.type_params, [Name::new("E")]);
    let TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = &decl.aliased
    else {
        panic!("a named type: {:?}", decl.aliased);
    };
    assert_eq!(qualifier.as_ref(), [Name::new("java"), Name::new("util")]);
    assert_eq!(name.as_str(), "ArrayList");
    assert_eq!(type_args.len(), 1);
    assert!(package_type_alias(db.db(), file, "kotlin.collections", "NoSuchAlias").is_none());
}

/// A simple name the default imports bring in, and a qualified one,
/// expand a library alias with the argument substituted and the
/// nullability kept.
#[test]
fn a_library_alias_expands_with_its_arguments() {
    let Some((db, file)) = with_stdlib("package p\n") else {
        return;
    };
    let use_site = |qualifier: &[&str], nullable: Nullability| TypeRef::Named {
        qualifier: qualifier.iter().map(|s| Name::new(*s)).collect(),
        name: Name::new("ArrayList"),
        type_args: Box::new([TypeRef::named(Vec::new(), Name::new("String"))]),
        qualifier_args: Box::default(),
        nullable,
    };
    for qualifier in [&[][..], &["kotlin", "collections"][..]] {
        let expanded =
            expand_type_alias(db.db(), file, &use_site(qualifier, Nullability::Nullable))
                .expect("a library alias expands");
        let TypeRef::Named {
            qualifier,
            name,
            type_args,
            nullable,
            ..
        } = &expanded
        else {
            panic!("a named type: {expanded:?}");
        };
        assert_eq!(qualifier.as_ref(), [Name::new("java"), Name::new("util")]);
        assert_eq!(name.as_str(), "ArrayList");
        assert!(
            matches!(&type_args[..], [TypeRef::Named { name, .. }] if name.as_str() == "String")
        );
        assert_eq!(*nullable, Nullability::Nullable);
    }
    // The resolved representation records `java.util.ArrayList<E>` directly.
    let loc = package_type_alias(db.db(), file, "kotlin.collections", "ArrayList")
        .expect("ArrayList alias");
    let resolved = expanded_alias_decl(db.db(), file, loc).expect("resolved library alias");
    assert_eq!(&*resolved.type_params, [Name::new("E")]);
    match resolved.body.as_ref() {
        ExpandedAliasType::Class {
            type_id,
            args,
            outer,
            nullable,
        } => {
            let fqn = type_id.fqn(db.db());
            assert_eq!(fqn.package.as_str(), "java.util");
            assert_eq!(fqn.class_path.as_ref(), ["ArrayList"]);
            assert!(outer.is_none());
            assert_eq!(*nullable, Nullability::NotNull);
            assert!(matches!(
                args.as_ref(),
                [ExpandedTypeArg::Invariant(arg)]
                    if matches!(arg.as_ref(), ExpandedAliasType::AliasParam { index: 0, name, .. } if name.as_str() == "E")
            ));
        }
        other => panic!("expected resolved Class, got {other:?}"),
    }
}

/// Changing the class type parameter that hides a file alias changes
/// declaration-level expansion through that same scope.
#[test]
fn declaration_alias_expansion_tracks_type_parameter_shadowing() {
    let mut fixture = TestDb::new();
    let (source, file) = fixture.add_kotlin("typealias R = String\nclass C<R>");
    fixture.seal_workspace();
    let expands = |db: &dyn Db| {
        let class = vlie_declaration_index::resolve_type_id_from(db, file, "", "C").unwrap();
        let ty = TypeRef::named(Vec::new(), Name::new("R"));
        vlie_declaration_index::decl_provider::expand_alias_in(
            db,
            TypeScope::in_classes(db, file, &[class]),
            &ty,
        )
        .is_some()
    };
    assert!(!expands(fixture.db()));
    fixture.set_file_text(source, "typealias R = String\nclass C<T>");
    assert!(expands(fixture.db()));
}

#[test]
fn nested_alias_rhs_uses_file_alias_across_enclosing_parameter() {
    let mut fixture = TestDb::new();
    let (source, file) = fixture.add_kotlin(
        "typealias R = String\nclass C<R> { typealias Local = R\n typealias Own<R> = List<R> }",
    );
    fixture.seal_workspace();
    let expanded = |db: &dyn Db, name: &str| {
        let class = vlie_declaration_index::resolve_type_id_from(db, file, "", "C").unwrap();
        let view = ClassViewKey::of_file(db, file);
        let loc = declared_type_alias(db, view, class, name).unwrap();
        aliased_type(db, file, loc).unwrap()
    };
    let assert_named = |ty: &TypeRef, expected: &str| {
        assert!(
            matches!(ty, TypeRef::Named { name, .. } if name.as_str() == expected),
            "{ty:?}"
        );
    };
    assert_named(&expanded(fixture.db(), "Local"), "String");
    let own = expanded(fixture.db(), "Own");
    let TypeRef::Named { type_args, .. } = own else {
        panic!("a list type")
    };
    assert_named(&type_args[0], "R");
    fixture.set_file_text(
        source,
        "typealias R = Int\nclass C<R> { typealias Local = R\n typealias Own<R> = List<R> }",
    );
    assert_named(&expanded(fixture.db(), "Local"), "Int");
}

#[test]
fn class_alias_scope_respects_nested_capture_boundaries() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_kotlin(
        "typealias R = String\nclass C<R> {
 class Nested { inner class Deep }
 inner class Captured { inner class Deep }
 interface Contract
 object Single
 companion object
 class RClass
 typealias Member = String
 }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let class = vlie_declaration_index::resolve_type_id_from(db, file, "", "C").unwrap();
    let view = ClassViewKey::of_file(db, file);
    let named = TypeRef::named([], Name::new("R"));
    let member = TypeRef::named([], Name::new("Member"));
    for (path, visible) in [
        (&["Nested"][..], true),
        (&["Nested", "Deep"][..], true),
        (&["Captured"][..], false),
        (&["Captured", "Deep"][..], false),
        (&["Contract"][..], true),
        (&["Single"][..], true),
        (&["Companion"][..], true),
    ] {
        let owner = path.iter().fold(class, |owner, name| {
            vlie_declaration_index::declared_nested_type_id_in(db, view, owner, name).unwrap()
        });
        let enclosing = class_and_enclosing(db, owner);
        assert_eq!(
            type_alias_in_scope(db, file, &enclosing, &named).is_some(),
            visible,
            "{path:?}"
        );
        assert!(
            type_alias_in_scope(db, file, &enclosing, &member).is_some(),
            "{path:?}"
        );
    }
}

#[test]
fn class_header_alias_scope_respects_capture_boundaries() {
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_kotlin(
        "typealias R = String\nclass Outer<R> {\n class Nested\n inner class Captured\n class Own<R>\n }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let outer = vlie_declaration_index::resolve_type_id_from(db, file, "", "Outer").unwrap();
    let view = ClassViewKey::of_file(db, file);
    let enclosing = [outer];
    let named = TypeRef::named([], Name::new("R"));
    let alias = type_alias_named(db, file, &named).unwrap();
    for (name, own_parameters, expected) in [
        ("Nested", &[][..], Some(alias)),
        ("Captured", &[][..], None),
        ("Own", &["R"][..], None),
    ] {
        let owner =
            vlie_declaration_index::declared_nested_type_id_in(db, view, outer, name).unwrap();
        let scope = TypeScope::for_header(db, file, owner, &enclosing, own_parameters);
        assert_eq!(
            type_alias_in_declaration_scope(db, scope, &named),
            expected,
            "{name}"
        );
        assert_eq!(
            vlie_declaration_index::decl_provider::expand_alias_in(db, scope, &named).is_some(),
            expected.is_some(),
            "{name}"
        );
    }
}

#[test]
fn library_alias_declarations_preserve_metadata_visibility() {
    let mut fixture = TestDb::new();
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
        "../../../tests/crates/vlie-binary-library-tests/tests/fixtures/kotlin-callables.jar",
    );
    let pool = vlie_salsa::ClasspathInput::new(
        fixture.db(),
        Arc::from([vlie_salsa::JarEntry::new(path, [0; 16])]),
    );
    fixture.db_mut().set_classpath(pool);
    let (_, file) = fixture.add_kotlin("package use_site");
    fixture.seal_workspace();
    let db = fixture.db();
    let public = package_type_alias(db, file, "lib.calls", "Names").unwrap();
    assert_eq!(
        type_alias_decl(db, file, public).unwrap().visibility,
        Visibility::Public
    );
    assert!(package_type_alias(db, file, "lib.calls", "HiddenNames").is_none());
    let package = vlie_salsa::Name::new(db, SmolStr::new("lib.calls"));
    let view = ClassViewKey::of_file(db, file);
    let hidden = vlie_declaration_index::decl_queries::classpath_facades(db, package, view)
        .find_map(|facade| {
            let declaration = vlie_declaration_index::type_decl_in(db, view, facade);
            let index = declaration
                .kotlin_type_aliases()
                .iter()
                .position(|alias| alias.name == "HiddenNames")?;
            Some(TypeAliasLoc::Library {
                facade,
                index: u32::try_from(index).expect("alias index"),
            })
        })
        .expect("internal alias is recorded in metadata");
    assert_eq!(
        type_alias_decl(db, file, hidden).unwrap().visibility,
        Visibility::Internal
    );
}

#[test]
fn a_nullable_use_site_replaces_definitely_non_null_alias_parameter() {
    let parameter = Arc::new(ExpandedAliasType::AliasParam {
        index: 0,
        name: Name::new("T"),
        nullable: Nullability::Unknown,
    });
    let definitely = Arc::new(ExpandedAliasType::DefinitelyNonNull(parameter));
    assert!(Arc::ptr_eq(
        &definitely.or_nullable(Nullability::NotNull),
        &definitely
    ));
    assert!(Arc::ptr_eq(
        &definitely.or_nullable(Nullability::Unknown),
        &definitely
    ));
    assert!(
        matches!(definitely.or_nullable(Nullability::Nullable).as_ref(),
        ExpandedAliasType::AliasParam { index: 0, name, nullable: Nullability::Nullable } if name.as_str() == "T")
    );
}
