// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_declarations::kotlin_model::{KotlinType, KotlinTypeProjection, KotlinVariance};
use vlie_declaration_types::kotlin_metadata_type_ref as declared;
use vlie_item_tree::item_tree::{Name, Nullability, TypeRef};

#[test]
fn lowered_suspend_metadata_recovers_result_and_omits_continuation() {
    let invariant = |ty| KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty,
    };
    let mut continuation = KotlinType::class("kotlin.coroutines.Continuation");
    continuation
        .arguments
        .push(invariant(KotlinType::class("kotlin.String")));
    let mut any = KotlinType::class("kotlin.Any");
    any.nullable = true;
    let mut function = KotlinType::class("kotlin.Function1");
    function.suspend = true;
    function.arguments = vec![invariant(continuation), invariant(any)];
    let TypeRef::Function {
        params,
        ret,
        suspend,
        ..
    } = declared(&function)
    else {
        panic!("function")
    };
    assert!(suspend);
    assert!(params.is_empty());
    assert_eq!(*ret, declared(&KotlinType::class("kotlin.String")));
}

#[test]
fn nested_metadata_retains_nullable_arguments() {
    let mut list = KotlinType::class("kotlin.collections.List");
    let mut value = KotlinType::class("kotlin.String");
    value.nullable = true;
    list.arguments.push(KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty: value,
    });
    let TypeRef::Named { type_args, .. } = declared(&list) else {
        panic!("list")
    };
    assert!(matches!(
        type_args[0],
        TypeRef::Named {
            nullable: Nullability::Nullable,
            ..
        }
    ));
}

/// A `suspend` function type that gives another one, as kotlinc writes
/// it, converts each level once: at two conversions a level, this depth
/// would never end.
#[test]
fn a_nested_suspend_type_is_converted_once_per_level() {
    const DEPTH: usize = 64;
    let argument = |ty| KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty,
    };
    let mut ty = KotlinType::class("kotlin.Int");
    for _ in 0..DEPTH {
        let mut continuation = KotlinType::class("kotlin.coroutines.Continuation");
        continuation.arguments = vec![argument(ty)];
        ty = KotlinType::class("kotlin.Function1");
        ty.suspend = true;
        ty.arguments = vec![
            argument(continuation),
            argument(KotlinType::class("kotlin.Any")),
        ];
    }
    let mut declared = declared(&ty);
    for _ in 0..DEPTH {
        let TypeRef::Function {
            params,
            ret,
            suspend: true,
            ..
        } = declared
        else {
            panic!("a suspend function type: {declared:?}");
        };
        assert!(params.is_empty());
        declared = *ret;
    }
    assert!(matches!(declared, TypeRef::Named { name, .. } if name.as_str() == "Int"));
}

#[test]
fn raw_class_id_preserves_literal_interior_dollar_and_outer_arguments() {
    let invariant = |ty| KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty,
    };

    // Top-level class with literal interior `$`: `p/Foo$Bar`.
    let mut top = KotlinType::class("p.Foo$Bar");
    top.raw_class_id = Some(Box::new("p/Foo$Bar".into()));
    match declared(&top) {
        TypeRef::Named {
            qualifier, name, ..
        } => {
            assert_eq!(
                qualifier.iter().map(Name::as_str).collect::<Vec<_>>(),
                ["p"]
            );
            assert_eq!(name.as_str(), "Foo$Bar");
        }
        other => panic!("expected Named, got {other:?}"),
    }

    // Nested class where both outer and inner contain literal `$`, with outer type args.
    let mut outer = KotlinType::class("p.Outer$1");
    outer.raw_class_id = Some(Box::new("p/Outer$1".into()));
    outer
        .arguments
        .push(invariant(KotlinType::class("kotlin.Int")));
    let mut inner = KotlinType::class("p.Outer$1$Inner$2");
    inner.raw_class_id = Some(Box::new("p/Outer$1.Inner$2".into()));
    inner
        .arguments
        .push(invariant(KotlinType::class("kotlin.String")));
    inner.outer = Some(Box::new(outer));
    match declared(&inner) {
        TypeRef::Named {
            qualifier,
            name,
            qualifier_args,
            type_args,
            ..
        } => {
            assert_eq!(
                qualifier.iter().map(Name::as_str).collect::<Vec<_>>(),
                ["p", "Outer$1"]
            );
            assert_eq!(name.as_str(), "Inner$2");
            assert_eq!(qualifier_args.len(), 2);
            assert!(qualifier_args[0].is_empty());
            assert_eq!(qualifier_args[1].len(), 1);
            assert!(matches!(
                &qualifier_args[1][0],
                TypeRef::Named { name, .. } if name.as_str() == "Int"
            ));
            assert_eq!(type_args.len(), 1);
            assert!(matches!(
                &type_args[0],
                TypeRef::Named { name, .. } if name.as_str() == "String"
            ));
        }
        other => panic!("expected Named, got {other:?}"),
    }
}

