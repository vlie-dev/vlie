// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{applied, array, context, flexible, kotlin, nominal};
use vlie_inference_receiver_lookup::visible_type_closure::*;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

#[test]
fn child_traversal_includes_nominal_outer_arguments_and_function_components() {
    let (fixture, _) = kotlin("fun f() {}");
    let db = fixture.db();
    let outer = applied(db, nominal(db, "p", "Outer"), &[]);
    let a = Type::new_primitive(db, PrimitiveType::Int);
    let b = Type::new_unit(db);
    let c = applied(db, nominal(db, "p", "Result"), &[]).or_null(db);
    let nominal_ty = Type::new(
        db,
        TypeKind::Applied {
            base: nominal(db, "p", "Inner"),
            args: Box::new([TypeArg::Invariant(a), TypeArg::Covariant(b), TypeArg::Star]),
            outer: Some(outer),
        },
        Nullability::NotNull,
    );
    let func = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(a),
            params: Box::new([b]),
            ret: c,
            suspend: false,
        },
        Nullability::NotNull,
    );
    for (ty, children) in [
        (nominal_ty, vec![outer, a, b]),
        (func, vec![a, b, c]),
        (array(db, b), vec![b]),
        (flexible(db, a, c), vec![a, c]),
        (a, vec![]),
    ] {
        let mut stack = Vec::new();
        push_type_children(db, ty, true, &mut stack);
        assert_eq!(
            stack,
            children
                .into_iter()
                .map(|child| (child, false))
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn opaque_types_leave_member_closure_incomplete() {
    let (fixture, file) = kotlin("fun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    assert!(!member_closure_complete(&ctx, Type::new_error(db)));
    assert!(!member_closure_complete(
        &ctx,
        applied(db, nominal(db, "p", "Opaque"), &[])
    ));
    let ty = Type::new_primitive(db, PrimitiveType::Int);
    assert_eq!(consumer_visible_type(&ctx, file, ty), ty);
}

#[test]
fn complete_member_closure_recognizes_source_and_builtin_classes() {
    let (fixture, file) = kotlin("class Known\nclass Broken : Missing()\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 2, 0);
    let resolve = |name| {
        applied(
            db,
            vlie_declaration_index::resolve_type_id(db, "", name).unwrap(),
            &[],
        )
    };
    assert!(member_closure_complete(&ctx, resolve("Known")));
    assert!(!member_closure_complete(&ctx, resolve("Broken")));
    let function = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: Type::new_unit(db),
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert!(member_closure_complete(&ctx, function));
    assert!(member_closure_complete(
        &ctx,
        applied(db, nominal(db, "kotlin", "Int"), &[])
    ));
}

#[test]
fn capture_children_are_visited_only_when_requested() {
    use vlie_type_model::CaptureSite;
    let (fixture, _) = kotlin("fun f() {}");
    let db = fixture.db();
    let owner = nominal(db, "p", "Box");
    let upper = applied(db, nominal(db, "p", "Upper"), &[]);
    let lower = applied(db, nominal(db, "p", "Lower"), &[]);
    let captured = Type::new(
        db,
        TypeKind::Captured {
            owner,
            index: 0,
            upper,
            lower: Some(lower),
            site: CaptureSite::Receiver,
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    );
    let mut stack = vec![];
    push_type_children(db, captured, false, &mut stack);
    assert!(stack.is_empty());
    push_type_children(db, captured, true, &mut stack);
    assert!(stack.contains(&(upper, false)));
    assert!(stack.contains(&(lower, false)));
    assert_eq!(stack.len(), 2);
    stack.clear();
    let intersection = Type::new(
        db,
        TypeKind::Intersection(Box::new([upper, lower])),
        Nullability::NotNull,
    );
    push_type_children(db, intersection, false, &mut stack);
    assert_eq!(stack, vec![(upper, false), (lower, false)]);
}
