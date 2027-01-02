// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn postponed_relations_reverse_function_parameters_and_keep_results() {
    let (mut fixture, source) = TestDb::single_kotlin("class A\nclass B\nfun use() = 0");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let nominal = |name| {
        Type::new(
            db,
            TypeKind::Applied {
                base: vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", name).unwrap(),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let a = nominal("A");
    let b = nominal("B");
    let variable = |id| {
        Type::new(
            db,
            TypeKind::InferVar {
                id: InferVarId::new(id),
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        )
    };
    let x = variable(0);
    let y = variable(1);
    let function = |p, r| {
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([p]),
                ret: r,
                suspend: false,
            },
            Nullability::NotNull,
        )
    };
    let mut out = Vec::new();
    extract_postponed_bindings(&ctx, function(x, y), function(a, b), &mut out);
    assert_eq!(
        out.iter()
            .map(|(id, b)| (*id, b.kind, b.ty))
            .collect::<Vec<_>>(),
        [
            (InferVarId::new(0), BoundKind::Upper, a),
            (InferVarId::new(1), BoundKind::Lower, b)
        ]
    );
    out.clear();
    extract_postponed_from_expected(
        &ctx,
        function(x, y),
        function(a, b),
        BoundKind::Upper,
        &mut out,
    );
    assert_eq!(
        out.iter()
            .map(|(id, b)| (*id, b.kind, b.ty))
            .collect::<Vec<_>>(),
        [
            (InferVarId::new(0), BoundKind::Lower, a),
            (InferVarId::new(1), BoundKind::Upper, b)
        ]
    );
    out.clear();
    extract_argument_relation(&ctx, x, x, BoundKind::Equal, &mut out);
    extract_postponed_from_expected(&ctx, x, x, BoundKind::Equal, &mut out);
    assert!(out.is_empty());
}

#[test]
fn postponed_constraints_follow_projected_supertype_arguments() {
    let (mut fixture, source) = TestDb::single_kotlin(
        "class A\nclass B\ninterface Pair<out X, out Y>\nclass Flip<X,Y> : Pair<Y,X>\nfun use() = 0",
    );
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let applied = |name, args| {
        Type::new(
            db,
            TypeKind::Applied {
                base: vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", name).unwrap(),
                args,
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let a = applied("A", Box::new([]));
    let b = applied("B", Box::new([]));
    let variable = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(7),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let pair = applied(
        "Pair",
        Box::new([TypeArg::Invariant(variable), TypeArg::Invariant(a)]),
    );
    let flip = applied(
        "Flip",
        Box::new([TypeArg::Invariant(a), TypeArg::Invariant(b)]),
    );
    let mut out = Vec::new();
    extract_postponed_bindings(&ctx, pair, flip, &mut out);
    assert_eq!(
        out.iter()
            .map(|(id, b)| (*id, b.kind, b.ty))
            .collect::<Vec<_>>(),
        [(InferVarId::new(7), BoundKind::Lower, b)]
    );
    out.clear();
    extract_postponed_from_expected(&ctx, flip, pair, BoundKind::Upper, &mut out);
    assert!(out.is_empty());
}

#[test]
fn receiver_constraint_occurrence_strips_nullable_bound_and_ignores_bottom_expected() {
    let (mut fixture, source) = TestDb::single_kotlin("class Value\nfun use() {} ");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let value = Type::new(
        db,
        TypeKind::Applied {
            base: vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "Value").unwrap(),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let id = InferVarId::new(1);
    let variable = Type::new(
        db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::Nullable,
    );
    let mut out = Vec::new();
    extract_postponed_bindings(&ctx, variable, value.or_null(db), &mut out);
    assert_eq!(
        out.iter()
            .map(|(id, b)| (*id, b.kind, b.ty))
            .collect::<Vec<_>>(),
        [(id, BoundKind::Lower, value)]
    );
    out.clear();
    extract_postponed_from_expected(
        &ctx,
        variable,
        value.or_null(db),
        BoundKind::Upper,
        &mut out,
    );
    assert_eq!(
        out.iter()
            .map(|(id, b)| (*id, b.kind, b.ty))
            .collect::<Vec<_>>(),
        [(id, BoundKind::Upper, value)]
    );
    out.clear();
    extract_postponed_from_expected(
        &ctx,
        variable,
        Type::new_never(db, Nullability::NotNull),
        BoundKind::Upper,
        &mut out,
    );
    extract_postponed_from_expected(
        &ctx,
        variable,
        Type::new_error(db),
        BoundKind::Upper,
        &mut out,
    );
    assert!(out.is_empty());
}

#[test]
fn flexible_postponed_constraints_respect_both_bound_directions() {
    let (mut fixture, source) = TestDb::single_kotlin("class Value\nfun use() {}");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let value = Type::new(
        db,
        TypeKind::Applied {
            base: vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "Value").unwrap(),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let variable = |index| {
        Type::new(
            db,
            TypeKind::InferVar {
                id: InferVarId::new(index),
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        )
    };
    let lower = variable(3);
    let upper = variable(4);
    let flexible = Type::new(
        db,
        TypeKind::Flexible { lower, upper },
        Nullability::Unknown,
    );
    let intersection = Type::new(
        db,
        TypeKind::Intersection(Box::new([lower, upper])),
        Nullability::NotNull,
    );
    for (relation, indices) in [
        (BoundKind::Lower, vec![4]),
        (BoundKind::Upper, vec![3]),
        (BoundKind::Equal, vec![3, 4]),
    ] {
        let expected = indices
            .into_iter()
            .map(|i| (InferVarId::new(i), relation, value))
            .collect::<Vec<_>>();
        let mut out = Vec::new();
        extract_argument_relation(&ctx, flexible, value, relation, &mut out);
        assert_eq!(
            out.iter()
                .map(|(id, b)| (*id, b.kind, b.ty))
                .collect::<Vec<_>>(),
            expected
        );
        out.clear();
        extract_postponed_from_expected(&ctx, flexible, value, relation, &mut out);
        assert_eq!(
            out.iter()
                .map(|(id, b)| (*id, b.kind, b.ty))
                .collect::<Vec<_>>(),
            expected
        );
        out.clear();
        extract_argument_relation(&ctx, intersection, value, relation, &mut out);
        assert_eq!(
            out.iter()
                .map(|(id, b)| (*id, b.kind, b.ty))
                .collect::<Vec<_>>(),
            [
                (InferVarId::new(3), relation, value),
                (InferVarId::new(4), relation, value)
            ]
        );
        out.clear();
        extract_postponed_from_expected(&ctx, intersection, value, relation, &mut out);
        assert_eq!(
            out.iter()
                .map(|(id, b)| (*id, b.kind, b.ty))
                .collect::<Vec<_>>(),
            [
                (InferVarId::new(3), relation, value),
                (InferVarId::new(4), relation, value)
            ]
        );
    }
    let identical = Type::new(
        db,
        TypeKind::Flexible {
            lower,
            upper: lower,
        },
        Nullability::Unknown,
    );
    let mut out = Vec::new();
    extract_argument_relation(&ctx, identical, value, BoundKind::Equal, &mut out);
    assert_eq!(out.len(), 1);
    out.clear();
    extract_postponed_from_expected(&ctx, identical, value, BoundKind::Equal, &mut out);
    assert_eq!(out.len(), 1);
}

#[test]
fn array_constraints_differ_from_function_receiver_variance() {
    let (mut fixture, source) = TestDb::single_kotlin("class Value\nfun use() {}");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let value = Type::new(
        db,
        TypeKind::Applied {
            base: vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "Value").unwrap(),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let id = InferVarId::new(5);
    let variable = Type::new(
        db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let array = |element| Type::new(db, TypeKind::Array(element), Nullability::NotNull);
    let function = |receiver, params, ret| {
        Type::new(
            db,
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend: false,
            },
            Nullability::NotNull,
        )
    };
    let mut out = Vec::new();
    extract_argument_relation(
        &ctx,
        array(variable),
        array(value),
        BoundKind::Lower,
        &mut out,
    );
    assert_eq!(
        out.iter()
            .map(|(id, b)| (*id, b.kind, b.ty))
            .collect::<Vec<_>>(),
        [(id, BoundKind::Lower, value)]
    );
    out.clear();
    extract_postponed_from_expected(
        &ctx,
        array(variable),
        array(value),
        BoundKind::Upper,
        &mut out,
    );
    assert_eq!(
        out.iter()
            .map(|(id, b)| (*id, b.kind, b.ty))
            .collect::<Vec<_>>(),
        [(id, BoundKind::Equal, value)]
    );
    out.clear();
    extract_argument_relation(&ctx, array(variable), value, BoundKind::Lower, &mut out);
    extract_postponed_from_expected(&ctx, array(variable), value, BoundKind::Upper, &mut out);
    assert!(out.is_empty());
    let extension = function(Some(variable), Vec::new().into_boxed_slice(), variable);
    let plain = function(None, vec![value].into_boxed_slice(), value);
    extract_argument_relation(&ctx, extension, plain, BoundKind::Lower, &mut out);
    assert_eq!(
        out.iter()
            .map(|(id, b)| (*id, b.kind, b.ty))
            .collect::<Vec<_>>(),
        [(id, BoundKind::Upper, value), (id, BoundKind::Lower, value)]
    );
    out.clear();
    extract_postponed_from_expected(&ctx, extension, plain, BoundKind::Upper, &mut out);
    assert_eq!(
        out.iter()
            .map(|(id, b)| (*id, b.kind, b.ty))
            .collect::<Vec<_>>(),
        [(id, BoundKind::Lower, value), (id, BoundKind::Upper, value)]
    );
    out.clear();
    let wrong = function(None, Vec::new().into_boxed_slice(), value);
    extract_argument_relation(&ctx, extension, wrong, BoundKind::Lower, &mut out);
    extract_postponed_from_expected(&ctx, extension, wrong, BoundKind::Upper, &mut out);
    assert!(out.is_empty());
}

#[test]
fn java_postponed_bound_boxes_primitive_values() {
    let (mut fixture, source) = TestDb::single_java("class A { void use() {} }");
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package java.lang; public class Integer extends Object {}");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let id = InferVarId::new(0);
    let variable = Type::new(
        db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let primitive = Type::new_primitive(db, vlie_type_model::PrimitiveType::Int);
    let mut out = Vec::new();
    extract_postponed_bindings(&ctx, variable, primitive, &mut out);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].0, id);
    assert_eq!(out[0].1.kind, BoundKind::Lower);
    assert!(
        matches!(out[0].1.ty.kind(db), TypeKind::Applied { base, .. }
        if *base == vlie_declaration_index::resolve_type_id_from(db, ctx.file, "java.lang", "Integer").unwrap())
    );
}

#[test]
fn captured_constraint_bounds_use_lower_and_upper_with_opposite_polarity() {
    use vlie_type_model::{CaptureBounds, CaptureSite};
    let (mut fixture, source) = TestDb::single_kotlin("class Value\nclass Holder<T>\nfun use() {}");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let owner = vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "Holder").unwrap();
    let value = Type::new(
        db,
        TypeKind::Applied {
            base: vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "Value").unwrap(),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let variable = |index| {
        Type::new(
            db,
            TypeKind::InferVar {
                id: InferVarId::new(index),
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        )
    };
    let bounds = [CaptureBounds {
        index: 0,
        upper: variable(1),
        lower: Some(variable(2)),
    }];
    let captured = Type::capture_group(
        db,
        owner,
        CaptureSite::Receiver,
        &bounds,
        Nullability::NotNull,
    )[0];
    for (relation, expected) in [
        (
            BoundKind::Lower,
            vec![(InferVarId::new(1), BoundKind::Lower, value)],
        ),
        (
            BoundKind::Upper,
            vec![(InferVarId::new(2), BoundKind::Upper, value)],
        ),
        (
            BoundKind::Equal,
            vec![
                (InferVarId::new(1), BoundKind::Lower, value),
                (InferVarId::new(2), BoundKind::Upper, value),
            ],
        ),
    ] {
        let mut out = Vec::new();
        extract_argument_relation(&ctx, captured, value, relation, &mut out);
        assert_eq!(
            out.iter()
                .map(|(id, b)| (*id, b.kind, b.ty))
                .collect::<Vec<_>>(),
            expected
        );
        out.clear();
        extract_postponed_from_expected(&ctx, captured, value, relation, &mut out);
        assert_eq!(
            out.iter()
                .map(|(id, b)| (*id, b.kind, b.ty))
                .collect::<Vec<_>>(),
            expected
        );
    }
    let one_sided = Type::capture_group(
        db,
        owner,
        CaptureSite::Receiver,
        &[CaptureBounds {
            index: 0,
            upper: variable(1),
            lower: None,
        }],
        Nullability::NotNull,
    )[0];
    let mut out = Vec::new();
    extract_argument_relation(&ctx, one_sided, value, BoundKind::Upper, &mut out);
    extract_postponed_from_expected(&ctx, one_sided, value, BoundKind::Upper, &mut out);
    assert!(out.is_empty());
}
