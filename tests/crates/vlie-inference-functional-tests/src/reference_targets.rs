// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{applied, class, context, function};
use vlie_inference_functional::reference_targets::*;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

#[test]
fn concrete_and_unsolved_recurse_through_applied_and_array_types() {
    let (mut fixture, file) = TestDb::single_java("class A<T> { void f() {} } class B<U> {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let a = class(ctx.db, "A");
    let b = class(ctx.db, "B");
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let rigid = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner: a, index: 0 },
        Nullability::Unknown,
    );
    let open = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner: b, index: 0 },
        Nullability::Unknown,
    );
    for (ty, expected) in [
        (int, true),
        (rigid, true),
        (open, false),
        (Type::new_error(ctx.db), false),
    ] {
        let ty = applied(
            ctx.db,
            a,
            vec![TypeArg::Invariant(Type::new(
                ctx.db,
                TypeKind::Array(ty),
                Nullability::NotNull,
            ))],
        );
        assert_eq!(concrete(&ctx, ty), expected);
        assert_eq!(type_is_unsolved(&ctx, ty), !expected);
    }
}

#[test]
fn candidate_parameters_match_own_variables_only_by_position() {
    let (mut fixture, _) = TestDb::single_java("class A<T> { void f() {} } class B<U> {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let a = class(db, "A");
    let b = class(db, "B");
    let param = |owner, index| {
        Type::new(
            db,
            TypeKind::TypeParam { owner, index },
            Nullability::NotNull,
        )
    };
    assert!(same_candidate_param(db, None, None, None, None));
    assert!(!same_candidate_param(
        db,
        Some(param(a, 0)),
        Some(a),
        None,
        Some(b)
    ));
    assert!(same_candidate_param(
        db,
        Some(param(a, 0)),
        Some(a),
        Some(param(b, 0)),
        Some(b)
    ));
    assert!(!same_candidate_param(
        db,
        Some(param(a, 0)),
        Some(a),
        Some(param(b, 1)),
        Some(b)
    ));
    assert!(!same_candidate_param(
        db,
        Some(param(a, 0)),
        None,
        Some(param(b, 0)),
        None
    ));
}

#[test]
fn sam_refinement_changes_only_open_covariant_result_slot() {
    let (mut fixture, file) =
        TestDb::single_java("class A {} class B {} interface Fn<P,R> {} class C { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 3, 0);
    let a = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let b = applied(ctx.db, class(ctx.db, "B"), vec![]);
    let iface = class(ctx.db, "Fn");
    let error = Type::new_error(ctx.db);
    let target = applied(
        ctx.db,
        iface,
        vec![TypeArg::Invariant(a), TypeArg::Covariant(error)],
    );
    assert_eq!(
        refine_sam_return_type_arg(&ctx, target, error, &InferTy::Resolved(b)),
        applied(
            ctx.db,
            iface,
            vec![TypeArg::Invariant(a), TypeArg::Invariant(b)]
        )
    );
    let fixed = applied(
        ctx.db,
        iface,
        vec![TypeArg::Invariant(a), TypeArg::Invariant(b)],
    );
    let invariant_target = applied(
        ctx.db,
        iface,
        vec![TypeArg::Invariant(a), TypeArg::Invariant(error)],
    );
    assert_eq!(
        refine_sam_return_type_arg(&ctx, invariant_target, error, &InferTy::Resolved(b)),
        fixed
    );
    assert_eq!(
        refine_sam_return_type_arg(&ctx, fixed, b, &InferTy::Resolved(a)),
        fixed
    );
    let contra = applied(
        ctx.db,
        iface,
        vec![TypeArg::Invariant(a), TypeArg::Contravariant(error)],
    );
    assert_eq!(
        refine_sam_return_type_arg(&ctx, contra, error, &InferTy::Resolved(b)),
        contra
    );
    for value in [
        Type::new_never(ctx.db, Nullability::Nullable),
        function(ctx.db, None, &[], b, Nullability::NotNull),
    ] {
        assert_eq!(
            refine_sam_return_type_arg(&ctx, target, error, &InferTy::Resolved(value)),
            target
        );
    }
}

#[test]
fn method_reference_search_keeps_inherited_public_overloads_but_not_private_members() {
    let (mut fixture, file) = TestDb::single_java(
        "class A { int m(int x) { return x; } private int hidden() { return 1; } } class B extends A { int m(long x) { return 2; } } class C { void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let a = class(ctx.db, "A");
    let b = class(ctx.db, "B");
    let found = reference_members(&ctx, applied(ctx.db, b, vec![]), "m")
        .expect("class qualifier")
        .candidates;
    assert_eq!(found.len(), 2);
    for expected in [a, b] {
        assert!(
            found.iter().any(
                |name| matches!(name, ResolvedName::Member { owner, .. } if *owner == expected)
            )
        );
    }
    assert!(
        reference_members(&ctx, applied(ctx.db, b, vec![]), "hidden")
            .expect("class qualifier")
            .candidates
            .is_empty()
    );
    assert_eq!(
        reference_members(&ctx, applied(ctx.db, a, vec![]), "hidden")
            .expect("class qualifier")
            .candidates
            .len(),
        1
    );
    assert!(
        reference_members(&ctx, applied(ctx.db, b, vec![]), "absent")
            .expect("class qualifier")
            .candidates
            .is_empty()
    );
    let primitive = Type::new_primitive(ctx.db, PrimitiveType::Int);
    assert!(reference_members(&ctx, primitive, "m").is_none());
    assert!(proper_may_be_subclass_of(
        &ctx,
        applied(ctx.db, b, vec![]),
        a
    ));
    assert!(!proper_may_be_subclass_of(
        &ctx,
        applied(ctx.db, a, vec![]),
        b
    ));
}

#[test]
fn block_lambda_returns_agree_ignore_null_and_reject_void() {
    use vlie_hir_queries::{Expr, LiteralKind};
    let (mut fixture, file) = TestDb::single_java(
        "class A {} class C { void f() { g(x -> { if (x) return null; return new A(); }); g(x -> { return; }); } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 1, 0);
    let value = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let never = Type::new_never(ctx.db, Nullability::Nullable);
    let mut bodies = Vec::new();
    let mut recorded = Vec::new();
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        match expr {
            Expr::Lambda { body, .. } => bodies.push(*body),
            Expr::Literal(lit) if matches!(lit.kind, LiteralKind::Null) => {
                recorded.push((id, InferTy::Resolved(never)));
            }
            Expr::New { .. } => recorded.push((id, InferTy::Resolved(value))),
            _ => {}
        }
    }
    for (id, ty) in recorded {
        ctx.in_progress.record_expr(id, ty);
    }
    let results: Vec<_> = bodies
        .into_iter()
        .map(|body| lambda_block_return_value_type(&mut ctx, body))
        .collect();
    assert_eq!(results.len(), 2);
    assert!(results.contains(&Some(InferTy::Resolved(value))));
    assert!(results.contains(&None));
}

#[test]
fn member_signatures_find_declared_and_inherited_methods_and_own_constructors() {
    let (mut fixture, file) = TestDb::single_java(
        "class A { A(int n) {} A() {} static long stat(int n) { return n; } int inst() { return 1; } } class B extends A {} class C { void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let a = class(ctx.db, "A");
    let b = class(ctx.db, "B");
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let long = Type::new_primitive(ctx.db, PrimitiveType::Long);
    let inherited = member_signature(&ctx, b, "stat").expect("inherited stat");
    assert_eq!(inherited.owner, a);
    assert_eq!(inherited.params, vec![int]);
    assert_eq!(inherited.result.probe(), long);
    assert!(inherited.is_static);
    let own = member_signature(&ctx, a, "inst").expect("instance method");
    assert_eq!(own.owner, a);
    assert!(!own.is_static);
    assert!(own.params.is_empty());
    assert_eq!(own.result.probe(), int);
    let constructor = member_signature(&ctx, a, "new").expect("A constructor");
    assert_eq!(constructor.owner, a);
    assert_eq!(constructor.params, vec![int]);
    assert_eq!(constructor.member_index, Some(0));
    let default = member_signature(&ctx, b, "new").expect("B default constructor");
    assert_eq!(default.owner, b);
    assert!(default.params.is_empty());
    assert_eq!(default.member_index, None);
    assert!(member_signature(&ctx, b, "absent").is_none());
}

#[test]
fn intersection_reference_search_combines_only_contributing_bounds() {
    let (mut fixture, file) = TestDb::single_java(
        "interface Root { void m(); } interface Left extends Root {} interface Right extends Root { void n(); } interface Other { void m(int n); } class C { void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 4, 0);
    let left = applied(ctx.db, class(ctx.db, "Left"), vec![]);
    let right = applied(ctx.db, class(ctx.db, "Right"), vec![]);
    let other = applied(ctx.db, class(ctx.db, "Other"), vec![]);
    let conjunction = Type::new(
        ctx.db,
        TypeKind::Intersection(Box::new([left, right, other])),
        Nullability::NotNull,
    );
    let found = reference_members(&ctx, conjunction, "m").expect("intersection members");
    assert_eq!(found.candidates.len(), 2);
    let TypeKind::Intersection(parts) = found.qualifier.kind(ctx.db) else {
        panic!("two contributing bounds");
    };
    assert_eq!(parts.len(), 2);
    assert!(parts.contains(&other));
    assert_ne!(parts.contains(&left), parts.contains(&right));
    let single = reference_members(&ctx, conjunction, "n").expect("one contributing bound");
    assert_eq!(single.qualifier, right);
    assert_eq!(single.candidates.len(), 1);
    let absent = reference_members(&ctx, conjunction, "absent")
        .expect("valid qualifier even without candidates");
    assert!(absent.candidates.is_empty());
}

#[test]
fn rigid_type_parameters_use_declared_bounds_for_reference_receivers() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (file,_)=fixture.add_java("class Base {} class Child extends Base {} class Other {} class C<T extends Child,U> { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 3, 0);
    let owner = class(ctx.db, "C");
    let param = |index| {
        Type::new(
            ctx.db,
            TypeKind::TypeParam { owner, index },
            Nullability::Unknown,
        )
    };
    assert!(proper_may_be_subclass_of(
        &ctx,
        param(0),
        class(ctx.db, "Base")
    ));
    assert!(!proper_may_be_subclass_of(
        &ctx,
        param(0),
        class(ctx.db, "Other")
    ));
    assert!(!proper_may_be_subclass_of(
        &ctx,
        param(1),
        class(ctx.db, "Base")
    ));
    let object =
        vlie_declaration_index::resolve_type_id(ctx.db, "java.lang", "Object").expect("Object");
    assert!(proper_may_be_subclass_of(&ctx, param(1), object));
}

#[test]
fn open_compound_input_requires_one_agreed_lower_or_equal_bound_from_outer_builder() {
    use vlie_hir_queries::Expr;
    use vlie_inference_constraints::{Bound, BoundSource};
    use vlie_type_model::InferVarFlavour;
    let (mut fixture, file) = TestDb::single_kotlin("class Box<T>\nfun f() { outer { g() } }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let find_call = |name: &str| {
        ctx.bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| match e {
                Expr::Call { method_name, .. } if method_name == name => Some(id),
                _ => None,
            })
            .expect("call")
    };
    let outer = find_call("outer");
    let call = find_call("g");
    let root = ctx.pcla.variable(call, 0);
    let builder = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: ctx.pcla.variable(outer, 0),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let own = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: ctx.pcla.variable(call, 1),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let ordinary = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: ctx.pcla.variable(outer, 1),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    let box_id = class(ctx.db, "Box");
    let shape = |t| applied(ctx.db, box_id, vec![TypeArg::Invariant(t)]);
    let lower = |t| (root, Bound::lower(t, BoundSource::Argument(0)));
    let upper = |t| (root, Bound::upper(t, BoundSource::DeclaredBound));
    assert_eq!(open_compound_input(&ctx, call, &[], root), None);
    assert_eq!(
        open_compound_input(&ctx, call, &[upper(shape(builder))], root),
        None
    );
    assert_eq!(
        open_compound_input(&ctx, call, &[lower(builder)], root),
        None
    );
    assert_eq!(
        open_compound_input(&ctx, call, &[lower(shape(ordinary))], root),
        None
    );
    assert_eq!(
        open_compound_input(&ctx, call, &[lower(shape(own))], root),
        None
    );
    assert_eq!(
        open_compound_input(&ctx, call, &[lower(shape(builder))], root),
        Some(shape(builder))
    );
    assert_eq!(
        open_compound_input(
            &ctx,
            call,
            &[lower(shape(builder)), upper(shape(ordinary))],
            root
        ),
        Some(shape(builder))
    );
    assert_eq!(
        open_compound_input(
            &ctx,
            call,
            &[lower(shape(builder)), lower(shape(ordinary))],
            root
        ),
        None
    );
}

#[test]
fn object_getclass_reference_result_uses_site_erasure_only_for_java() {
    use vlie_salsa::WellKnownType;
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package java.lang; public class Class<T> {}");
    let (file, _) = fixture.add_java("class A<T> {} class C { void f() {} }");
    let (ktfile, _) = fixture.add_kotlin("fun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let kt = context(fixture.db(), ktfile, 0, 0);
    let object =
        vlie_declaration_index::resolve_type_id(ctx.db, "java.lang", "Object").expect("Object");
    let cls = vlie_declaration_index::resolve_type_id(ctx.db, "java.lang", "Class").expect("Class");
    let declared = applied(ctx.db, cls, vec![TypeArg::Star]);
    let site = class(ctx.db, "A");
    let adjusted = method_ref_declared_result(&ctx, site, object, "getClass", declared);
    let TypeKind::Applied { base, args, .. } = adjusted.kind(ctx.db) else {
        panic!("Class result");
    };
    assert!(base.is(ctx.db, WellKnownType::JavaLangClass));
    assert!(
        matches!(args.as_ref(),[TypeArg::Covariant(t)] if matches!(t.kind(ctx.db),TypeKind::Applied {base,args,..} if *base==site&&args.is_empty()))
    );
    assert_eq!(
        method_ref_declared_result(&ctx, site, object, "other", declared),
        declared
    );
    assert_eq!(
        method_ref_declared_result(&ctx, site, site, "getClass", declared),
        declared
    );
    assert_eq!(
        method_ref_declared_result(&kt, site, object, "getClass", declared),
        declared
    );
}

#[test]
fn block_lambda_lub_and_literal_result_resolve_without_target() {
    use vlie_hir_queries::Expr;
    let (mut fixture, file) = TestDb::single_java(
        "class A {} class B extends A {} class C { void f() { g(x -> { if (x) return new A(); return new B(); }); g(x -> { return 1; }); g(x -> { if (x) return; return 2; }); } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 2, 0);
    let a = applied(ctx.db, class(ctx.db, "A"), vec![]);
    let b = applied(ctx.db, class(ctx.db, "B"), vec![]);
    let mut bodies = Vec::new();
    let mut literals = Vec::new();
    let mut creations = Vec::new();
    for (id, e) in ctx.bwsm.body.exprs.iter() {
        match e {
            Expr::Lambda { body, .. } => bodies.push(*body),
            Expr::New { .. } => creations.push(id),
            Expr::Literal(_) => literals.push(id),
            _ => {}
        }
    }
    assert_eq!(bodies.len(), 3);
    assert_eq!(creations.len(), 2);
    assert_eq!(literals.len(), 2);
    ctx.in_progress
        .record_expr(creations[0], InferTy::Resolved(a));
    ctx.in_progress
        .record_expr(creations[1], InferTy::Resolved(b));
    for expr in literals {
        ctx.in_progress.record_expr(expr, InferTy::IntLiteral);
    }
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let result = lambda_block_return_value_type(&mut ctx, bodies[0]).expect("least upper bound");
    assert!(
        matches!(result,InferTy::Resolved(ty) if ty.with_nullability_stripped(ctx.db)==a.with_nullability_stripped(ctx.db))
    );
    assert_eq!(
        lambda_block_return_value_type(&mut ctx, bodies[1]),
        Some(InferTy::Resolved(int))
    );
    assert_eq!(
        lambda_block_return_value_type(&mut ctx, bodies[2]),
        None,
        "mixed bare and value returns cannot supply a value result"
    );
}

#[test]
fn block_lambda_divergence_and_java_only_guard() {
    use vlie_hir_queries::Expr;
    let mut fixture = TestDb::new();
    let (file,_)=fixture.add_java("class C { void f() { g(x -> {}); g(x -> { throw new RuntimeException(); }); g(x -> x); } }");
    let (ktfile, _) = fixture.add_kotlin("fun f() { g { 1 } }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 0, 0);
    let bodies: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Lambda { body, .. } => Some(*body),
            _ => None,
        })
        .collect();
    assert_eq!(bodies.len(), 3);
    assert_eq!(lambda_block_return_value_type(&mut ctx, bodies[0]), None);
    assert!(
        matches!(lambda_block_return_value_type(&mut ctx,bodies[1]),Some(InferTy::Resolved(t)) if matches!(t.kind(ctx.db),TypeKind::Never))
    );
    assert_eq!(lambda_block_return_value_type(&mut ctx, bodies[2]), None);
    let mut kt = context(fixture.db(), ktfile, 0, 0);
    let body = kt
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(_, e)| match e {
            Expr::Lambda { body, .. } => Some(*body),
            _ => None,
        })
        .unwrap();
    assert_eq!(lambda_block_return_value_type(&mut kt, body), None);
}

#[test]
fn reference_candidates_suppress_overridden_instance_member_keep_overload() {
    let (mut fixture, file) = TestDb::single_java(
        "interface I { int read(int x); } class A implements I { public int read(int x) { return x; } int read(long x) { return 2; } } class B extends A { public int read(int x) { return 3; } void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 1);
    let a = class(ctx.db, "A");
    let b = class(ctx.db, "B");
    let found = reference_members(&ctx, applied(ctx.db, b, vec![]), "read").expect("member class");
    assert_eq!(found.candidates.len(), 2);
    assert!(found.candidates.contains(&ResolvedName::Member {
        owner: a,
        member_index: 1
    }));
    assert!(found.candidates.contains(&ResolvedName::Member {
        owner: b,
        member_index: 0
    }));
}

#[test]
fn reference_bound_search_uses_type_parameter_and_capture_upper() {
    use vlie_type_model::{CaptureBounds, CaptureSite};
    let (mut fixture, file) = TestDb::single_java(
        "interface A { int m(); } interface B { int n(); } class Box<T extends A & B> { void f() {} } class C {}",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let a = class(ctx.db, "A");
    let b = class(ctx.db, "B");
    let owner = class(ctx.db, "Box");
    let param = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::Unknown,
    );
    let found = reference_members(&ctx, param, "n").expect("bound method search");
    assert_eq!(found.tid, b);
    assert_eq!(
        found.candidates,
        vec![ResolvedName::Member {
            owner: b,
            member_index: 0
        }]
    );
    let upper = Type::new(
        ctx.db,
        TypeKind::Intersection(Box::new([
            applied(ctx.db, a, vec![]),
            applied(ctx.db, b, vec![]),
        ])),
        Nullability::NotNull,
    );
    let captured = Type::capture_group(
        ctx.db,
        owner,
        CaptureSite::Receiver,
        &[CaptureBounds {
            index: 0,
            upper,
            lower: None,
        }],
        Nullability::Unknown,
    )[0];
    assert!(proper_may_be_subclass_of(&ctx, captured, a));
    assert!(proper_may_be_subclass_of(&ctx, captured, b));
    assert!(!proper_may_be_subclass_of(
        &ctx,
        captured,
        class(ctx.db, "C")
    ));
    assert!(
        reference_members(&ctx, captured, "m")
            .unwrap()
            .candidates
            .contains(&ResolvedName::Member {
                owner: a,
                member_index: 0
            })
    );
}

#[test]
fn candidate_parameter_comparison_handles_nested_receiver_function_shape() {
    let (mut fixture, _) =
        TestDb::single_kotlin("class A<T>\nclass B<U>\nclass Pair<L,R>\nfun f() {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let a = class(db, "A");
    let b = class(db, "B");
    let pair = class(db, "Pair");
    let primitive = Type::new_primitive(db, PrimitiveType::Int);
    let p = |owner, index| {
        Type::new(
            db,
            TypeKind::TypeParam { owner, index },
            Nullability::NotNull,
        )
    };
    let left = p(a, 0);
    let right = p(b, 0);
    let nominal = |ty| applied(db, pair, vec![TypeArg::Invariant(ty), TypeArg::Star]);
    let array = |ty| Type::new(db, TypeKind::Array(nominal(ty)), Nullability::NotNull);
    let shape = |receiver, params, ret, suspend| {
        Type::new(
            db,
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            },
            Nullability::NotNull,
        )
    };
    let left_function = shape(Some(left), Box::new([array(left)]), p(a, 1), false);
    let right_function = shape(Some(right), Box::new([array(right)]), p(b, 2), false);
    assert!(same_candidate_param(
        db,
        Some(left_function),
        Some(a),
        Some(right_function),
        Some(b)
    ));
    assert!(!same_candidate_param(
        db,
        Some(left_function),
        Some(a),
        Some(right_function),
        None
    ));
    let different_receiver = shape(None, Box::new([array(right)]), p(b, 2), false);
    assert!(!same_candidate_param(
        db,
        Some(left_function),
        Some(a),
        Some(different_receiver),
        Some(b)
    ));
    let suspended = shape(Some(right), Box::new([array(right)]), p(b, 2), true);
    assert!(!same_candidate_param(
        db,
        Some(left_function),
        Some(a),
        Some(suspended),
        Some(b)
    ));
    let different_result = shape(Some(right), Box::new([array(right)]), primitive, false);
    assert!(!same_candidate_param(
        db,
        Some(left_function),
        Some(a),
        Some(different_result),
        Some(b)
    ));
    let different_parameter = shape(Some(right), Box::new([array(p(b, 1))]), p(b, 2), false);
    assert!(!same_candidate_param(
        db,
        Some(left_function),
        Some(a),
        Some(different_parameter),
        Some(b)
    ));
}

#[test]
fn sam_refinement_boxes_java_result_preserving_outer_and_nullability() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Integer {}");
    let (file, _) =
        fixture.add_java("interface Fn<R> {} class Outer {} class C<T> { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let iface = class(ctx.db, "Fn");
    let outer = applied(ctx.db, class(ctx.db, "Outer"), vec![]);
    let error = Type::new_error(ctx.db);
    let expected = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: iface,
            args: Box::new([TypeArg::Invariant(error)]),
            outer: Some(outer),
        },
        Nullability::Unknown,
    );
    let primitive = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let refined = refine_sam_return_type_arg(&ctx, expected, error, &InferTy::Resolved(primitive));
    let TypeKind::Applied {
        base,
        args,
        outer: enclosing,
    } = refined.kind(ctx.db)
    else {
        panic!("SAM shape");
    };
    assert_eq!(*base, iface);
    assert_eq!(*enclosing, Some(outer));
    assert_eq!(refined.nullability(ctx.db), Nullability::Unknown);
    let integer = vlie_declaration_index::resolve_type_id(ctx.db, "java.lang", "Integer").unwrap();
    assert!(
        matches!(args.as_ref(),[TypeArg::Invariant(t)] if matches!(t.kind(ctx.db),TypeKind::Applied{base,..} if *base==integer))
    );
    assert_eq!(
        refine_sam_return_type_arg(&ctx, expected, error, &InferTy::IntLiteral),
        expected
    );
    assert_eq!(
        refine_sam_return_type_arg(&ctx, primitive, error, &InferTy::Resolved(primitive)),
        primitive
    );
    let rigid = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: class(ctx.db, "C"),
            index: 0,
        },
        Nullability::Unknown,
    );
    let target = applied(ctx.db, iface, vec![TypeArg::Invariant(rigid)]);
    assert_eq!(
        refine_sam_return_type_arg(&ctx, target, rigid, &InferTy::Resolved(primitive)),
        target
    );
    let target = applied(ctx.db, iface, vec![TypeArg::Star]);
    assert_eq!(
        refine_sam_return_type_arg(&ctx, target, error, &InferTy::Resolved(primitive)),
        target
    );
}

#[test]
fn sam_refinement_fills_postponed_compound_slot_for_kotlin() {
    use vlie_type_model::{InferVarFlavour, InferVarId};
    let (mut fixture, file) = TestDb::single_kotlin(
        "fun interface Fn<T> { fun run(): T }\nclass Box<T>\nclass Value\nfun f() {}",
    );
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 3, 0);
    let fn_id = class(ctx.db, "Fn");
    let box_id = class(ctx.db, "Box");
    let v = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: InferVarId::new(1),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let open = applied(ctx.db, box_id, vec![TypeArg::Invariant(v)]);
    let concrete_result = applied(
        ctx.db,
        box_id,
        vec![TypeArg::Invariant(applied(
            ctx.db,
            class(ctx.db, "Value"),
            vec![],
        ))],
    );
    let target = applied(ctx.db, fn_id, vec![TypeArg::Covariant(open)]);
    assert!(type_is_unsolved(&ctx, target));
    assert!(!concrete(&ctx, target));
    assert_eq!(
        refine_sam_return_type_arg(&ctx, target, open, &InferTy::Resolved(concrete_result)),
        applied(ctx.db, fn_id, vec![TypeArg::Invariant(concrete_result)])
    );
    let foreign = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: fn_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let target = applied(ctx.db, fn_id, vec![TypeArg::Invariant(foreign)]);
    let primitive = Type::new_primitive(ctx.db, PrimitiveType::Int);
    assert_eq!(
        refine_sam_return_type_arg(&ctx, target, foreign, &InferTy::Resolved(primitive)),
        applied(ctx.db, fn_id, vec![TypeArg::Invariant(primitive)])
    );
}
