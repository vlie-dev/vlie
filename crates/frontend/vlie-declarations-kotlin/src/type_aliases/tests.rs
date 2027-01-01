// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for library Kotlin metadata typealias lowering and bounds.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_salsa::{FileId, TestDb};
use vlie_binary_declarations::kotlin_model::{
    KotlinAnnotation, KotlinAnnotationValue, KotlinClassifier, KotlinType, KotlinTypeParameter,
    KotlinTypeProjection, KotlinVariance,
};

use super::*;
use vlie_item_tree::item_tree::Nullability;

/// A database whose classpath is the Kotlin standard library, `None` when
/// none is installed.
fn with_stdlib(source: &str) -> Option<(TestDb, FileId)> {
    let Some(path) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_fixtures::testing::lacks("the Kotlin standard library jar", false);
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

/// Library metadata `KotlinType::outer` lowers into `ExpandedAliasType::Class::outer`
/// while preserving type arguments and parameter bindings across metadata versions.
#[test]
fn library_metadata_inner_class_alias_preserves_outer_type() {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin("package lib\nclass Outer<T> { inner class Inner<U> }\n");
    db.seal_workspace();

    let outer_id = vlie_declaration_index::resolve_type_id_from(db.db(), file, "lib", "Outer").expect("lib.Outer");
    let view = ClassViewKey::of_file(db.db(), file);
    let inner_id =
        vlie_declaration_index::declared_nested_type_id_in(db.db(), view, outer_id, "Inner").expect("Inner");

    let param_x = KotlinType {
        classifier: KotlinClassifier::TypeParameter {
            id: 0,
            name: SmolStr::new_static("X"),
        },
        ..KotlinType::class("")
    };
    let outer_kt = KotlinType {
        classifier: KotlinClassifier::Class(SmolStr::new_static("lib.Outer")),
        arguments: vec![KotlinTypeProjection::Type {
            variance: KotlinVariance::Invariant,
            ty: param_x,
        }],
        ..KotlinType::class("lib.Outer")
    };
    let inner_kt = KotlinType {
        classifier: KotlinClassifier::Class(SmolStr::new_static("lib.Outer$Inner")),
        arguments: vec![KotlinTypeProjection::Type {
            variance: KotlinVariance::Invariant,
            ty: KotlinType::class("kotlin.Int"),
        }],
        nullable: true,
        outer: Some(Box::new(outer_kt)),
        ..KotlinType::class("lib.Outer$Inner")
    };
    let alias_params = [KotlinTypeParameter {
        id: 0,
        name: SmolStr::new_static("X"),
        variance: KotlinVariance::Invariant,
        reified: false,
        upper_bounds: Vec::new(),
        annotations: Vec::new(),
    }];

    let lowered = library::lower_kotlin_type_for_test(
        db.db(),
        view,
        file,
        outer_id,
        &alias_params,
        &inner_kt,
    );
    match lowered.as_ref() {
        ExpandedAliasType::Class {
            type_id,
            args,
            outer,
            nullable,
        } => {
            assert_eq!(*type_id, inner_id);
            assert_eq!(*nullable, Nullability::Nullable);
            assert_eq!(args.len(), 1);
            let Some(outer_node) = outer else {
                panic!("expected outer type on inner class");
            };
            match outer_node.as_ref() {
                ExpandedAliasType::Class {
                    type_id: o_id,
                    args: o_args,
                    ..
                } => {
                    assert_eq!(*o_id, outer_id);
                    assert!(matches!(
                        o_args.as_ref(),
                        [ExpandedTypeArg::Invariant(p)]
                            if matches!(p.as_ref(), ExpandedAliasType::AliasParam { index: 0, name, .. } if name.as_str() == "X")
                    ));
                }
                other => panic!("expected outer Class, got {other:?}"),
            }
        }
        other => panic!("expected inner Class, got {other:?}"),
    }

    // Projecting back to `TypeRef` preserves `qualifier_args` for `Outer<X>`.
    let projected = lowered.to_type_ref(db.db());
    let TypeRef::Named {
        qualifier,
        name,
        qualifier_args,
        nullable,
        ..
    } = projected
    else {
        panic!("expected Named projection, got {projected:?}");
    };
    assert_eq!(qualifier.as_ref(), [Name::new("lib"), Name::new("Outer")]);
    assert_eq!(name.as_str(), "Inner");
    assert_eq!(nullable, Nullability::Nullable);
    assert_eq!(qualifier_args.len(), 2);
    assert!(qualifier_args[0].is_empty());
    assert!(matches!(
        qualifier_args[1].as_ref(),
        [TypeRef::Named { name, .. }] if name.as_str() == "X"
    ));
}

/// Library metadata lowering decodes `ContextFunctionTypeParams` alongside
/// `ExtensionFunctionType` and `suspend`, rejects absent metadata aliases as
/// `AliasError::Unresolved`, and short-circuits budget exhaustion to the root.
#[test]
fn library_metadata_context_params_absent_alias_and_budget_propagation() {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin("package lib\nclass Ctx\nclass Recv\nclass Arg\nclass Ret\n");
    db.seal_workspace();

    let ctx_id = vlie_declaration_index::resolve_type_id_from(db.db(), file, "lib", "Ctx").expect("Ctx");
    let recv_id = vlie_declaration_index::resolve_type_id_from(db.db(), file, "lib", "Recv").expect("Recv");
    let arg_id = vlie_declaration_index::resolve_type_id_from(db.db(), file, "lib", "Arg").expect("Arg");
    let ret_id = vlie_declaration_index::resolve_type_id_from(db.db(), file, "lib", "Ret").expect("Ret");
    let view = ClassViewKey::of_file(db.db(), file);

    // 1. `suspend context(Ctx) Recv.(Arg) -> Ret?`
    let proj = |name: &'static str| KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty: KotlinType::class(name),
    };
    let fn_kt = KotlinType {
        classifier: KotlinClassifier::Class(SmolStr::new_static(
            "kotlin.coroutines.SuspendFunction3",
        )),
        arguments: vec![
            proj("lib.Ctx"),
            proj("lib.Recv"),
            proj("lib.Arg"),
            proj("lib.Ret"),
        ],
        nullable: true,
        suspend: true,
        annotations: vec![
            KotlinAnnotation {
                class: SmolStr::new_static("kotlin.ContextFunctionTypeParams"),
                arguments: vec![(SmolStr::new_static("count"), KotlinAnnotationValue::Int(1))],
            },
            KotlinAnnotation {
                class: SmolStr::new_static("kotlin.ExtensionFunctionType"),
                arguments: Vec::new(),
            },
        ],
        ..KotlinType::class("kotlin.coroutines.SuspendFunction3")
    };
    let lowered_fn = library::lower_kotlin_type_for_test(db.db(), view, file, ctx_id, &[], &fn_kt);
    match lowered_fn.as_ref() {
        ExpandedAliasType::Function(func) => {
            assert!(func.suspend);
            assert_eq!(func.nullable, Nullability::Nullable);
            assert_eq!(func.context.len(), 1);
            assert!(
                matches!(func.context[0].as_ref(), ExpandedAliasType::Class { type_id, .. } if *type_id == ctx_id)
            );
            assert!(
                matches!(func.receiver.as_deref(), Some(ExpandedAliasType::Class { type_id, .. }) if *type_id == recv_id)
            );
            assert_eq!(func.params.len(), 1);
            assert!(
                matches!(func.params[0].as_ref(), ExpandedAliasType::Class { type_id, .. } if *type_id == arg_id)
            );
            assert!(
                matches!(func.ret.as_ref(), ExpandedAliasType::Class { type_id, .. } if *type_id == ret_id)
            );
        }
        other => panic!("expected Function, got {other:?}"),
    }

    // 2. Absent `KotlinClassifier::TypeAlias` yields `AliasError::Unresolved`,
    //    never a fabricated `Class` identity.
    let missing_alias = KotlinType {
        classifier: KotlinClassifier::TypeAlias(SmolStr::new_static("missing.NoSuchAlias")),
        ..KotlinType::class("")
    };
    let lowered_missing =
        library::lower_kotlin_type_for_test(db.db(), view, file, ctx_id, &[], &missing_alias);
    assert_eq!(lowered_missing.error_kind(), Some(AliasError::Unresolved));

    // 3. Budget exhaustion inside a deeply nested metadata `KotlinType`
    //    propagates `AliasError::LimitExceeded` immediately to the root rather
    //    than embedding it inside a `Class` node.
    let mut wide_args = Vec::with_capacity(MAX_ALIAS_EXPANSION_NODES + 5);
    for _ in 0..=MAX_ALIAS_EXPANSION_NODES {
        wide_args.push(proj("lib.Ctx"));
    }
    let oversized_kt = KotlinType {
        classifier: KotlinClassifier::Class(SmolStr::new_static("lib.Ret")),
        arguments: wide_args,
        ..KotlinType::class("lib.Ret")
    };
    let lowered_oversized =
        library::lower_kotlin_type_for_test(db.db(), view, file, ctx_id, &[], &oversized_kt);
    assert_eq!(
        lowered_oversized.error_kind(),
        Some(AliasError::LimitExceeded)
    );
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
        vlie_declaration_index::decl_provider::expand_alias_in(db, TypeScope::in_classes(db, file, &[class]), &ty)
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
        let owner = vlie_declaration_index::declared_nested_type_id_in(db, view, outer, name).unwrap();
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
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures/kotlin-callables.jar");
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
    let (_, facade, index) = classpath_type_aliases(db, package, view)
        .iter()
        .find(|(name, ..)| name.as_ref() == "HiddenNames")
        .expect("internal alias is recorded in metadata");
    let hidden = TypeAliasLoc::Library {
        facade: *facade,
        index: *index,
    };
    assert_eq!(
        type_alias_decl(db, file, hidden).unwrap().visibility,
        Visibility::Internal
    );
}

#[test]
fn library_metadata_raw_class_id_preserves_literal_dollars_for_classes_and_aliases() {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin(
        "package p\n\
         class `Foo$Bar`\n\
         class `Outer$1` {\n\
             class `Inner$2`\n\
             typealias `Alias$2` = `Foo$Bar`\n\
         }\n\
         typealias `Alias$1` = `Outer$1`.`Inner$2`\n",
    );
    db.seal_workspace();

    let view = ClassViewKey::of_file(db.db(), file);
    let foo_bar = vlie_declaration_index::resolve_type_id_from(db.db(), file, "p", "Foo$Bar").expect("p.Foo$Bar");
    let outer_1 = vlie_declaration_index::resolve_type_id_from(db.db(), file, "p", "Outer$1").expect("p.Outer$1");
    let inner_2 =
        vlie_declaration_index::declared_nested_type_id_in(db.db(), view, outer_1, "Inner$2").expect("Inner$2");

    // 1. Target top-level class with literal `$`: `p/Foo$Bar`.
    let mut top_kt = KotlinType::class("p.Foo$Bar");
    top_kt.raw_class_id = Some(Box::new(SmolStr::new_static("p/Foo$Bar")));
    let lowered_top =
        library::lower_kotlin_type_for_test(db.db(), view, file, outer_1, &[], &top_kt);
    assert!(matches!(
        lowered_top.as_ref(),
        ExpandedAliasType::Class { type_id, .. } if *type_id == foo_bar
    ));

    // 2. Target nested class with literal `$` in both segments: `p/Outer$1.Inner$2`.
    let mut nested_kt = KotlinType::class("p.Outer$1$Inner$2");
    nested_kt.raw_class_id = Some(Box::new(SmolStr::new_static("p/Outer$1.Inner$2")));
    let lowered_nested =
        library::lower_kotlin_type_for_test(db.db(), view, file, outer_1, &[], &nested_kt);
    assert!(matches!(
        lowered_nested.as_ref(),
        ExpandedAliasType::Class { type_id, .. } if *type_id == inner_2
    ));

    // 3. Unresolved class with literal `$` preserves exact segments in fallback FQN.
    let mut unresolved_kt = KotlinType::class("p.Missing$1$Sub$2");
    unresolved_kt.raw_class_id = Some(Box::new(SmolStr::new_static("p/Missing$1.Sub$2")));
    let lowered_unresolved =
        library::lower_kotlin_type_for_test(db.db(), view, file, outer_1, &[], &unresolved_kt);
    match lowered_unresolved.as_ref() {
        ExpandedAliasType::Class { type_id, .. } => {
            let fqn = type_id.fqn(db.db());
            assert_eq!(fqn.package.as_str(), "p");
            assert_eq!(fqn.class_path.as_ref(), ["Missing$1", "Sub$2"]);
        }
        other => panic!("expected unresolved Class fallback, got {other:?}"),
    }

    // 4. Chaining to package-level typealias with literal `$`: `p/Alias$1`.
    let mut top_alias_kt = KotlinType {
        classifier: KotlinClassifier::TypeAlias(SmolStr::new_static("p.Alias$1")),
        raw_class_id: Some(Box::new(SmolStr::new_static("p/Alias$1"))),
        ..KotlinType::class("")
    };
    let lowered_top_alias =
        library::lower_kotlin_type_for_test(db.db(), view, file, outer_1, &[], &top_alias_kt);
    assert!(matches!(
        lowered_top_alias.as_ref(),
        ExpandedAliasType::Class { type_id, .. } if *type_id == inner_2
    ));

    // 5. Chaining to nested member typealias with literal `$`: `p/Outer$1.Alias$2`.
    top_alias_kt.classifier = KotlinClassifier::TypeAlias(SmolStr::new_static("p.Outer$1$Alias$2"));
    top_alias_kt.raw_class_id = Some(Box::new(SmolStr::new_static("p/Outer$1.Alias$2")));
    let lowered_nested_alias =
        library::lower_kotlin_type_for_test(db.db(), view, file, outer_1, &[], &top_alias_kt);
    assert!(matches!(
        lowered_nested_alias.as_ref(),
        ExpandedAliasType::Class { type_id, .. } if *type_id == foo_bar
    ));
}
