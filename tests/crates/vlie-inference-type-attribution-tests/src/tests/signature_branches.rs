// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use attribution::function_value_shapes as callable;
use attribution::java_accessor_type_checks as accessors;
use attribution::java_postponed_arguments as postponed;
use vlie_inference_context::state::OwnTypeParams;
use vlie_name_resolution::ResolvedName;

#[test]
fn branch_function_value_implicit_extension_receiver_must_match() {
    let (mut fixture, file) =
        TestDb::single_kotlin("class Box { fun use() { call(1) } }\nclass Other");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let box_ty = applied(
        ctx.db,
        vlie_declaration_index::resolve_type_id(ctx.db, "", "Box").expect("Box"),
        vec![],
    );
    let other = applied(
        ctx.db,
        vlie_declaration_index::resolve_type_id(ctx.db, "", "Other").expect("Other"),
        vec![],
    );
    let param = int(ctx.db);
    let unit = Type::new_unit(ctx.db);
    let ext = function(ctx.db, Some(box_ty), &[param], unit);
    let wrong = function(ctx.db, Some(other), &[param], unit);
    assert_eq!(
        callable::function_value_params(&ctx, at, ext, 1),
        Some((vec![param], unit))
    );
    assert_eq!(callable::function_value_params(&ctx, at, wrong, 1), None);
    assert_eq!(
        callable::function_value_params(&ctx, at, wrong, 2),
        Some((vec![other, param], unit))
    );
    let nullable = ext.with_top_nullability(ctx.db, Nullability::Nullable);
    let flexible = Type::new(
        ctx.db,
        TypeKind::Flexible {
            lower: ext,
            upper: nullable,
        },
        Nullability::Unknown,
    );
    assert_eq!(callable::extension_function_of(&ctx, flexible), ext);
    assert!(callable::is_receiver_function(&ctx, flexible));
    let intersection = Type::new(
        ctx.db,
        TypeKind::Intersection(Box::new([function(ctx.db, None, &[param], unit), other])),
        Nullability::NotNull,
    );
    assert_eq!(
        callable::extension_function_of(&ctx, intersection),
        intersection
    );
}

#[test]
fn branch_explicit_witness_bounds_check_each_instantiated_bound_and_tolerate_error() {
    let (mut fixture, file) = TestDb::single_java(
        "interface Face {} class Base {} class Good extends Base implements Face {} class Half extends Base {} class Bound<A,B> {} class Main { void f() {} }",
    );
    fixture.add_java("package java.lang; public class Object {}");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 5);
    let db = ctx.db;
    let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).expect("class");
    let ty = |name| applied(db, id(name), vec![]);
    let owner = id("Bound");
    let a = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::Unknown,
    );
    let own = OwnTypeParams {
        owner,
        names: Box::new(["A".into(), "B".into()]),
        bounds: vec![vec![ty("Base"), ty("Face")], vec![a]],
        rigid_params: None,
    };
    assert!(postponed::explicit_type_args_within_bounds(
        &ctx,
        &own,
        &[ty("Good"), ty("Good")]
    ));
    assert!(!postponed::explicit_type_args_within_bounds(
        &ctx,
        &own,
        &[ty("Half"), ty("Half")]
    ));
    assert!(!postponed::explicit_type_args_within_bounds(
        &ctx,
        &own,
        &[ty("Good"), ty("Base")]
    ));
    assert!(postponed::explicit_type_args_within_bounds(
        &ctx,
        &own,
        &[ty("Half"), Type::new_error(db)]
    ));
    let unknown_bound = OwnTypeParams {
        bounds: vec![vec![Type::new_error(db)], vec![]],
        ..own
    };
    assert!(postponed::explicit_type_args_within_bounds(
        &ctx,
        &unknown_bound,
        &[ty("Base"), ty("Half")]
    ));
    let unbounded = OwnTypeParams {
        bounds: vec![vec![], vec![]],
        ..unknown_bound
    };
    assert!(postponed::explicit_type_args_within_bounds(
        &ctx,
        &unbounded,
        &[ty("Base"), ty("Half")]
    ));
}

#[test]
fn branch_postponed_variables_select_sam_input_and_result_separately() {
    let (mut fixture, file) = TestDb::single_java(
        "interface Action<A,B> { B act(A input); } class Owner<X,Y> { void f(){} }",
    );
    fixture.add_java("package java.lang; public class Object {}");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 1);
    let db = ctx.db;
    let action = vlie_declaration_index::resolve_type_id(db, "", "Action").expect("Action");
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Owner").expect("Owner");
    let var = |index| {
        Type::new(
            db,
            TypeKind::TypeParam { owner, index },
            Nullability::Unknown,
        )
    };
    let formal = applied(
        db,
        action,
        vec![TypeArg::Invariant(var(0)), TypeArg::Invariant(var(1))],
    );
    assert_eq!(postponed::variables_in(&ctx, owner, 2, formal, true), [0]);
    assert_eq!(postponed::variables_in(&ctx, owner, 2, formal, false), [1]);
    let owner_formal = applied(
        db,
        owner,
        vec![TypeArg::Invariant(var(0)), TypeArg::Invariant(var(1))],
    );
    assert!(postponed::variables_in(&ctx, owner, 2, owner_formal, true).is_empty());
}

#[test]
fn branch_accessor_same_type_uses_declared_outer_shape_argument_structure_and_depth() {
    let (mut fixture, file) =
        TestDb::single_kotlin("class Outer<T> { inner class Nested<U> }\nclass Other\nfun f(){}");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 2);
    let db = ctx.db;
    let outer = vlie_declaration_index::resolve_type_id(db, "", "Outer").expect("Outer");
    let nested = vlie_declaration_index::declared_nested_type_id_in(db, ctx.view, outer, "Nested")
        .expect("Nested");
    let int = int(db);
    let other = Type::new_primitive(db, P::Long);
    let first = applied(db, outer, vec![TypeArg::Invariant(int)]);
    let second = applied(db, outer, vec![TypeArg::Invariant(other)]);
    let inner = |outer| {
        Type::new(
            db,
            TypeKind::Applied {
                base: nested,
                args: Box::new([TypeArg::Star]),
                outer,
            },
            Nullability::NotNull,
        )
    };
    let compare = |a, b| accessors::same_type_bounded(&ctx, a, b, 0);
    assert!(!compare(inner(Some(first)), inner(Some(second))));
    assert!(compare(inner(Some(first)), inner(None)));
    let contra = |ty| applied(db, outer, vec![TypeArg::Contravariant(ty)]);
    assert!(!compare(contra(int), contra(other)));
    let nullable = first.with_top_nullability(db, Nullability::Nullable);
    let unknown = first.with_top_nullability(db, Nullability::Unknown);
    assert!(compare(contra(unknown), contra(nullable)));
    assert!(!compare(applied(db, outer, vec![]), first));
    assert!(!accessors::same_type_bounded(
        &ctx,
        nullable,
        unknown,
        usize::MAX
    ));
    assert!(accessors::same_type_bounded(&ctx, first, first, usize::MAX));
}

#[test]
fn branch_java_parameter_overrides_respect_primitive_vs_boxed_declarations() {
    let mut fixture = TestDb::new();
    fixture.add_java("class Owner { void primitive(int x) {} void boxed(Integer x) {} }");
    fixture.add_java("package java.lang; public class Integer {}");
    let (file, _) = fixture.add_kotlin("fun f() {}");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let db = ctx.db;
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Owner").expect("Owner");
    let decl = ctx.type_decl(owner);
    let method = |name| {
        let index = decl
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == name)
            .expect("method")
            .member_index;
        ResolvedName::Member {
            owner,
            member_index: index,
        }
    };
    let primitive = method("primitive");
    let boxed = method("boxed");
    let int = int(db);
    let integer = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "java.lang", "Integer").expect("Integer"),
        vec![],
    );
    let unknown = integer.with_top_nullability(db, Nullability::Unknown);
    let flexible = Type::new(
        db,
        TypeKind::Flexible {
            lower: integer,
            upper: integer.with_top_nullability(db, Nullability::Nullable),
        },
        Nullability::Unknown,
    );
    use attribution::kotlin_parameter_comparison::is_same_parameter as same;
    assert!(!same(&ctx, 0, (&primitive, int), (&boxed, unknown)));
    assert!(same(&ctx, 0, (&boxed, integer), (&boxed, flexible)));
    assert!(same(&ctx, 1, (&primitive, int), (&boxed, unknown)));
    assert!(same(
        &ctx,
        0,
        (&primitive, int),
        (&ResolvedName::Error, unknown)
    ));
    assert!(!same(
        &ctx,
        0,
        (&primitive, int),
        (&boxed, Type::new_primitive(db, P::Long))
    ));
}

#[test]
fn branch_discarded_lambda_values_include_unit_sam_and_skip_non_callable_values() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "fun interface Action { fun run() }\nfun interface Value { fun get(): Int }\nclass Plain\nfun f() { consume({1},{2},{3},{4}) }",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 3);
    let db = ctx.db;
    let lambdas: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| matches!(e, Expr::Lambda { .. }).then_some(id))
        .collect();
    assert_eq!(lambdas.len(), 4);
    let make = |name| {
        applied(
            db,
            vlie_declaration_index::resolve_type_id(db, "", name).expect("classifier"),
            vec![],
        )
    };
    let mut expr_types = vec![None; ctx.bwsm.body.exprs.len()];
    for (lambda, name) in lambdas.iter().zip(["Action", "Value", "Plain"]) {
        expr_types[lambda.into_raw().into_u32() as usize] = Some(make(name));
    }
    assert_eq!(
        attribution::lambda_values::discarded_lambda_values(&ctx, &expr_types),
        [lambdas[0]]
    );
}

#[test]
fn branch_property_typing_body_uses_member_address_for_initializer_and_accessors() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Owner { var first=1\n get()=field\n set(value){field=value}\n var second\n get()=2\n set(value){}\n val declared: Int get()=3 }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let loc = ItemLoc::top_level(0);
    let ctx = context(&fixture, file, 0);
    let Item::Class(class) = &ctx.declarations(file).items[0] else {
        panic!("class")
    };
    use attribution::property_typing_body::{declared_typing_body, is_getter};
    for (index, member) in class.members.iter().enumerate() {
        let vlie_item_tree::MemberItem::Property(property) = member else {
            continue;
        };
        let index = index as u32;
        let expected = match property.name.as_str() {
            "first" => Some(FunctionLoc::of_member(
                db,
                file.file_id(db),
                loc.clone(),
                index,
            )),
            "second" => Some(FunctionLoc::accessor(
                db,
                file.file_id(db),
                loc.clone(),
                index,
                false,
            )),
            "declared" => None,
            _ => panic!("unexpected property"),
        };
        assert_eq!(
            declared_typing_body(&ctx, file, &loc, index, property),
            expected
        );
        let make = |setter| {
            let f = FunctionLoc::accessor(db, file.file_id(db), loc.clone(), index, setter);
            InferenceContext::new(
                db,
                f,
                vlie_hir_queries::function_body(db, f),
                vlie_name_resolution::file_import_map(db, file),
            )
        };
        assert!(is_getter(&make(false)));
        if property.name.as_str() != "declared" {
            assert!(!is_getter(&make(true)));
        }
    }
}
