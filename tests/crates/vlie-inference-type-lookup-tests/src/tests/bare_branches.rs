// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use vlie_type_model::CaptureBounds;

#[test]
fn branch_bare_type_projects_through_shared_ancestor_and_preserves_known_variance() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "sealed interface Root<T>\nclass Left<T> : Root<T>\nclass Right<T> : Root<T>\nclass Fixed<T> : Root<Value>\nclass Value\nfun f() {} ",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 5);
    let db = ctx.db;
    let find = |name| vlie_declaration_index::resolve_type_id(db, "", name).expect("source type");
    let root = find("Root");
    let left = find("Left");
    let right = find("Right");
    let fixed = find("Fixed");
    let value = applied(db, find("Value"), vec![]);
    let written = applied(db, left, vec![]).with_top_nullability(db, Nullability::Nullable);
    for arg in [
        TypeArg::Invariant(value),
        TypeArg::Covariant(value),
        TypeArg::Contravariant(value),
        TypeArg::Star,
    ] {
        let expected =
            applied(db, left, vec![arg.clone()]).with_top_nullability(db, Nullability::Nullable);
        assert_eq!(
            bare_type::complete(
                &ctx,
                &InferTy::Resolved(applied(db, left, vec![arg.clone()])),
                written
            ),
            expected
        );
        assert_eq!(
            bare_type::complete(
                &ctx,
                &InferTy::Resolved(applied(db, root, vec![arg.clone()])),
                written
            ),
            expected
        );
    }
    let sibling = applied(db, right, vec![TypeArg::Invariant(value)]);
    assert_eq!(
        bare_type::complete(&ctx, &InferTy::Resolved(sibling), written),
        applied(db, left, vec![TypeArg::Invariant(value)])
            .with_top_nullability(db, Nullability::Nullable)
    );
    let fixed_written = applied(db, fixed, vec![]);
    assert_eq!(
        bare_type::complete(
            &ctx,
            &InferTy::Resolved(applied(db, root, vec![TypeArg::Invariant(value)])),
            fixed_written
        ),
        applied(db, fixed, vec![TypeArg::Star])
    );
    let primitive = Type::new_primitive(db, PrimitiveType::Int);
    assert_eq!(
        bare_type::complete(&ctx, &InferTy::Resolved(sibling), primitive),
        primitive
    );
}

#[test]
fn branch_bare_type_preserves_written_outer_type_and_existing_arguments() {
    let (mut fixture, file) =
        TestDb::single_kotlin("class Outer<T> { inner class Inner<U> } class Value\nfun f() {} ");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 2);
    let db = ctx.db;
    let outer = vlie_declaration_index::resolve_type_id(db, "", "Outer").expect("Outer");
    let inner = vlie_declaration_index::declared_nested_type_id_in(db, ctx.view, outer, "Inner")
        .expect("Inner");
    let value = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "", "Value").expect("Value"),
        vec![],
    );
    let enclosing = applied(db, outer, vec![TypeArg::Invariant(value)]);
    let bare = Type::new(
        db,
        TypeKind::Applied {
            base: inner,
            args: Box::new([]),
            outer: Some(enclosing),
        },
        Nullability::Nullable,
    );
    let typed = Type::new(
        db,
        TypeKind::Applied {
            base: inner,
            args: Box::new([TypeArg::Invariant(value)]),
            outer: Some(enclosing),
        },
        Nullability::NotNull,
    );
    let completed = bare_type::complete(&ctx, &InferTy::Resolved(typed), bare);
    assert!(
        matches!(completed.kind(db),TypeKind::Applied{base,args,outer:Some(actual)} if *base==inner && args.as_ref()==[TypeArg::Invariant(value)] && *actual==enclosing)
    );
    assert_eq!(completed.nullability(db), Nullability::Nullable);
    assert_eq!(
        bare_type::complete(&ctx, &InferTy::Resolved(Type::new_error(db)), typed),
        typed
    );
}

#[test]
fn branch_capture_callback_projection_preserves_sam_argument_slot_and_projects_nested_captures() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (file, _) = fixture.add_java("class Box<T> {} class Sam<T> {} class Value {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db));
    let find = |name| vlie_declaration_index::resolve_type_id(db, "", name).expect("type");
    let box_id = find("Box");
    let sam = find("Sam");
    let value = applied(db, find("Value"), vec![]);
    let top = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "java.lang", "Object").expect("Object"),
        vec![],
    );
    let bounded = Type::capture_group(
        db,
        box_id,
        CaptureSite::Receiver,
        &[CaptureBounds {
            index: 0,
            upper: value,
            lower: None,
        }],
        Nullability::Unknown,
    )[0];
    let lower = Type::capture_group(
        db,
        box_id,
        CaptureSite::Receiver,
        &[CaptureBounds {
            index: 0,
            upper: top,
            lower: Some(value),
        }],
        Nullability::Unknown,
    )[0];
    let star = Type::capture_group(
        db,
        box_id,
        CaptureSite::Receiver,
        &[CaptureBounds {
            index: 0,
            upper: top,
            lower: None,
        }],
        Nullability::Unknown,
    )[0];
    let expression = Type::capture_group(
        db,
        box_id,
        CaptureSite::Expression(0),
        &[CaptureBounds {
            index: 0,
            upper: value,
            lower: None,
        }],
        Nullability::Unknown,
    )[0];
    let boxed = |arg| applied(db, box_id, vec![arg]);
    let callback = |arg| applied(db, sam, vec![arg]);
    for (capture, expected) in [
        (bounded, TypeArg::Covariant(value)),
        (lower, TypeArg::Contravariant(value)),
        (star, TypeArg::Star),
        (expression, TypeArg::Invariant(expression)),
    ] {
        let nested = boxed(TypeArg::Invariant(capture));
        let input = callback(TypeArg::Invariant(nested));
        let output = boxed(expected.clone());
        assert_eq!(
            scope::project_callback_type(db, view, input),
            callback(TypeArg::Invariant(output))
        );
        if capture == expression {
            assert_eq!(scope::project_invocation_captures(db, view, input), input);
        } else {
            assert_eq!(
                scope::project_invocation_captures(db, view, input),
                callback(TypeArg::Covariant(output))
            );
        }
        assert_eq!(
            scope::project_callback_type(db, view, callback(TypeArg::Invariant(capture))),
            callback(expected)
        );
    }
    assert_eq!(scope::project_callback_type(db, view, value), value);
    assert_eq!(scope::project_invocation_captures(db, view, value), value);
    assert_eq!(
        scope::upward_projection(db, view, boxed(TypeArg::Contravariant(bounded))),
        boxed(TypeArg::Star)
    );
    assert_eq!(
        scope::upward_projection(db, view, boxed(TypeArg::Covariant(bounded))),
        boxed(TypeArg::Covariant(value))
    );
}
