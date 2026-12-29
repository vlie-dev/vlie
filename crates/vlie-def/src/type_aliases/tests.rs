// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for library Kotlin metadata typealias lowering and bounds.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_salsa::{FileId, TestDb};
use vlie_stubs::kotlin_model::{
    KotlinAnnotation, KotlinAnnotationValue, KotlinClassifier, KotlinType, KotlinTypeParameter,
    KotlinTypeProjection, KotlinVariance,
};

use super::*;
use crate::item_tree::Nullability;

/// A database whose classpath is the Kotlin standard library, `None` when
/// none is installed.
fn with_stdlib(source: &str) -> Option<(TestDb, FileId)> {
    let Some(path) = vlie_stubs::detect_kotlin_stdlib() else {
        vlie_common::testing::lacks("the Kotlin standard library jar", false);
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

    let outer_id = crate::resolve_type_id_from(db.db(), file, "lib", "Outer").expect("lib.Outer");
    let view = ClassViewKey::of_file(db.db(), file);
    let inner_id =
        crate::declared_nested_type_id_in(db.db(), view, outer_id, "Inner").expect("Inner");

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

    let ctx_id = crate::resolve_type_id_from(db.db(), file, "lib", "Ctx").expect("Ctx");
    let recv_id = crate::resolve_type_id_from(db.db(), file, "lib", "Recv").expect("Recv");
    let arg_id = crate::resolve_type_id_from(db.db(), file, "lib", "Arg").expect("Arg");
    let ret_id = crate::resolve_type_id_from(db.db(), file, "lib", "Ret").expect("Ret");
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
