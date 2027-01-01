// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for library Kotlin metadata typealias lowering and bounds.

use smol_str::SmolStr;
use vlie_binary_declarations::kotlin_model::{
    KotlinAnnotation, KotlinAnnotationValue, KotlinClassifier, KotlinType, KotlinTypeParameter,
    KotlinTypeProjection, KotlinVariance,
};
use vlie_salsa::TestDb;

use vlie_declaration_index::ClassViewKey;
use vlie_declarations_kotlin::type_aliases::{lower_kotlin_type, AliasError, ExpandedAliasType, ExpandedTypeArg, MAX_ALIAS_EXPANSION_NODES};
use vlie_item_tree::{Name, TypeRef};
use vlie_type_model::Nullability;

/// Library metadata `KotlinType::outer` lowers into `ExpandedAliasType::Class::outer`
/// while preserving type arguments and parameter bindings across metadata versions.
#[test]
fn library_metadata_inner_class_alias_preserves_outer_type() {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin("package lib\nclass Outer<T> { inner class Inner<U> }\n");
    db.seal_workspace();

    let outer_id = vlie_declaration_index::resolve_type_id_from(db.db(), file, "lib", "Outer")
        .expect("lib.Outer");
    let view = ClassViewKey::of_file(db.db(), file);
    let inner_id =
        vlie_declaration_index::declared_nested_type_id_in(db.db(), view, outer_id, "Inner")
            .expect("Inner");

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

    let lowered = lower_kotlin_type(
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

    let ctx_id =
        vlie_declaration_index::resolve_type_id_from(db.db(), file, "lib", "Ctx").expect("Ctx");
    let recv_id =
        vlie_declaration_index::resolve_type_id_from(db.db(), file, "lib", "Recv").expect("Recv");
    let arg_id =
        vlie_declaration_index::resolve_type_id_from(db.db(), file, "lib", "Arg").expect("Arg");
    let ret_id =
        vlie_declaration_index::resolve_type_id_from(db.db(), file, "lib", "Ret").expect("Ret");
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
    let lowered_fn = lower_kotlin_type(db.db(), view, file, ctx_id, &[], &fn_kt);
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
        lower_kotlin_type(db.db(), view, file, ctx_id, &[], &missing_alias);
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
        lower_kotlin_type(db.db(), view, file, ctx_id, &[], &oversized_kt);
    assert_eq!(
        lowered_oversized.error_kind(),
        Some(AliasError::LimitExceeded)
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
    let foo_bar = vlie_declaration_index::resolve_type_id_from(db.db(), file, "p", "Foo$Bar")
        .expect("p.Foo$Bar");
    let outer_1 = vlie_declaration_index::resolve_type_id_from(db.db(), file, "p", "Outer$1")
        .expect("p.Outer$1");
    let inner_2 =
        vlie_declaration_index::declared_nested_type_id_in(db.db(), view, outer_1, "Inner$2")
            .expect("Inner$2");

    // 1. Target top-level class with literal `$`: `p/Foo$Bar`.
    let mut top_kt = KotlinType::class("p.Foo$Bar");
    top_kt.raw_class_id = Some(Box::new(SmolStr::new_static("p/Foo$Bar")));
    let lowered_top =
        lower_kotlin_type(db.db(), view, file, outer_1, &[], &top_kt);
    assert!(matches!(
        lowered_top.as_ref(),
        ExpandedAliasType::Class { type_id, .. } if *type_id == foo_bar
    ));

    // 2. Target nested class with literal `$` in both segments: `p/Outer$1.Inner$2`.
    let mut nested_kt = KotlinType::class("p.Outer$1$Inner$2");
    nested_kt.raw_class_id = Some(Box::new(SmolStr::new_static("p/Outer$1.Inner$2")));
    let lowered_nested =
        lower_kotlin_type(db.db(), view, file, outer_1, &[], &nested_kt);
    assert!(matches!(
        lowered_nested.as_ref(),
        ExpandedAliasType::Class { type_id, .. } if *type_id == inner_2
    ));

    // 3. Unresolved class with literal `$` preserves exact segments in fallback FQN.
    let mut unresolved_kt = KotlinType::class("p.Missing$1$Sub$2");
    unresolved_kt.raw_class_id = Some(Box::new(SmolStr::new_static("p/Missing$1.Sub$2")));
    let lowered_unresolved =
        lower_kotlin_type(db.db(), view, file, outer_1, &[], &unresolved_kt);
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
        lower_kotlin_type(db.db(), view, file, outer_1, &[], &top_alias_kt);
    assert!(matches!(
        lowered_top_alias.as_ref(),
        ExpandedAliasType::Class { type_id, .. } if *type_id == inner_2
    ));

    // 5. Chaining to nested member typealias with literal `$`: `p/Outer$1.Alias$2`.
    top_alias_kt.classifier = KotlinClassifier::TypeAlias(SmolStr::new_static("p.Outer$1$Alias$2"));
    top_alias_kt.raw_class_id = Some(Box::new(SmolStr::new_static("p/Outer$1.Alias$2")));
    let lowered_nested_alias =
        lower_kotlin_type(db.db(), view, file, outer_1, &[], &top_alias_kt);
    assert!(matches!(
        lowered_nested_alias.as_ref(),
        ExpandedAliasType::Class { type_id, .. } if *type_id == foo_bar
    ));
}
