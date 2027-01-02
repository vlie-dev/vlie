// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use attribution::invocation_types as invocation;
use vlie_diagnostics::DiagnosticKind as D;
use vlie_inference_context::context::Invocation;
use vlie_inference_receiver_lookup::{
    call_site::CreationConstructors, kotlin_member_signatures::ArityFallback,
};
use vlie_name_resolution::ResolvedName;
use vlie_type_model::InferVarFlavour;

#[test]
fn branch_invocation_pass_and_constructor_recovery_are_independent() {
    assert_eq!(
        invocation::Pass::Declared.fallback(),
        ArityFallback::Refused
    );
    assert_eq!(invocation::Pass::Final.fallback(), ArityFallback::Allowed);
    let (mut fixture, file) = TestDb::single_kotlin("fun f() { Box() }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let expr = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let range = ctx.expr_diagnostic_range(expr);
    let mut ctors = CreationConstructors {
        candidates: vec![],
        hidden: vec![],
        first_visibility: None,
        default_only: false,
        had_unavailable_api: false,
    };
    assert!(!invocation::report_unavailable_api_constructors(
        &mut ctx, range, "Box", &ctors
    ));
    ctors.had_unavailable_api = true;
    ctors.default_only = true;
    assert!(!invocation::report_unavailable_api_constructors(
        &mut ctx, range, "Box", &ctors
    ));
    ctors.default_only = false;
    ctors.candidates.push(ResolvedName::Error);
    assert!(!invocation::report_unavailable_api_constructors(
        &mut ctx, range, "Box", &ctors
    ));
    ctors.candidates.clear();
    ctors
        .hidden
        .push((ResolvedName::Error, Visibility::Private));
    assert!(!invocation::report_unavailable_api_constructors(
        &mut ctx, range, "Box", &ctors
    ));
    ctors.hidden.clear();
    assert!(ctx.in_progress.diagnostics.is_empty());
    assert!(invocation::report_unavailable_api_constructors(
        &mut ctx, range, "Box", &ctors
    ));
    assert_eq!(ctx.in_progress.diagnostics[0].kind, D::KUnresolvedReference);
}

#[test]
fn branch_context_argument_ambiguity_counts_only_compatible_enclosing_types() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class A\nclass B\ncontext(first: A, second: A, third: B) fun f() { call() }\nfun g() { call() }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 2);
    let call = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let classifier = |name| {
        applied(
            ctx.db,
            vlie_declaration_index::resolve_type_id(ctx.db, "", name).expect("class"),
            vec![],
        )
    };
    let a = classifier("A");
    let b = classifier("B");
    let err = Type::new_error(ctx.db);
    invocation::check_ambiguous_context_argument(&mut ctx, call, &[]);
    invocation::check_ambiguous_context_argument(&mut ctx, call, &[err, b]);
    assert!(ctx.in_progress.diagnostics.is_empty());
    invocation::check_ambiguous_context_argument(&mut ctx, call, &[b, a, a]);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        D::KAmbiguousContextArgument
    );
    let mut outside = context(&fixture, file, 3);
    let call = expression(&outside, |e| matches!(e, Expr::Call { .. }));
    invocation::check_ambiguous_context_argument(&mut outside, call, &[a]);
    assert!(outside.in_progress.diagnostics.is_empty());
}

#[test]
fn branch_superclass_type_retains_parameterization_or_raw_class() {
    let (mut fixture, file) = TestDb::single_java(
        "class Base<T> {} class Child<T> extends Base<T> { void f() {} } class Empty {}",
    );
    fixture.add_java("package java.lang; public class Object {}");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 1);
    let db = ctx.db;
    let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).expect("class");
    let base = id("Base");
    let child = id("Child");
    let argument = applied(db, id("Empty"), vec![]);
    let precise = applied(db, child, vec![TypeArg::Invariant(argument)]);
    let supertype =
        invocation::explicit_superclass_type(&ctx, precise).expect("generic superclass");
    assert!(
        matches!(supertype.kind(db),TypeKind::Applied{base:actual,args,..} if *actual==base && args.as_ref()==[TypeArg::Invariant(argument)])
    );
    let raw = invocation::explicit_superclass_type(&ctx, applied(db, child, vec![]))
        .expect("raw superclass");
    assert!(
        matches!(raw.kind(db),TypeKind::Applied{base:actual,args,..} if *actual==base && args.is_empty())
    );
    assert_eq!(invocation::explicit_superclass_type(&ctx, int(db)), None);
}

#[test]
fn branch_invocation_receiver_requires_known_classes_and_a_static_nested_classifier() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Outer { fun f() { Outer.Nested() }; class Nested; inner class Inner }\nclass Unknown : Missing()\nclass Other",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let owner = vlie_declaration_index::resolve_type_id(ctx.db, "", "Outer").expect("Outer");
    let other = vlie_declaration_index::resolve_type_id(ctx.db, "", "Other").expect("Other");
    let unknown = vlie_declaration_index::resolve_type_id(ctx.db, "", "Unknown").expect("Unknown");
    let outer = applied(ctx.db, owner, vec![]);
    let unrelated = applied(ctx.db, other, vec![]);
    let receiver = expression(
        &ctx,
        |e| matches!(e,Expr::Path(p) if p.segments[0]=="Outer"),
    );
    assert_eq!(
        invocation::nested_class_of_name(&ctx, receiver, outer, "Nested"),
        None
    );
    ctx.in_progress.record_type_name(receiver, owner);
    let nested =
        vlie_declaration_index::declared_nested_type_id_in(ctx.db, ctx.view, owner, "Nested")
            .expect("Nested");
    assert_eq!(
        invocation::nested_class_of_name(&ctx, receiver, outer, "Nested"),
        Some(nested)
    );
    assert_eq!(
        invocation::nested_class_of_name(&ctx, receiver, outer, "Inner"),
        None
    );
    assert_eq!(
        invocation::nested_class_of_name(&ctx, receiver, outer, "Missing"),
        None
    );
    assert_eq!(
        invocation::nested_class_of_name(&ctx, receiver, int(ctx.db), "Nested"),
        None
    );
    assert!(invocation::implicit_dispatch_receiver_for(&ctx, receiver, owner).is_some());
    assert_eq!(
        invocation::implicit_dispatch_receiver_for(&ctx, receiver, other),
        None
    );
    assert!(invocation::members_are_known(&ctx, outer));
    assert!(!invocation::members_are_known(
        &ctx,
        applied(ctx.db, unknown, vec![])
    ));
    let both = Type::new(
        ctx.db,
        TypeKind::Intersection(Box::new([outer, unrelated])),
        Nullability::NotNull,
    );
    let bad = Type::new(
        ctx.db,
        TypeKind::Intersection(Box::new([outer, Type::new_error(ctx.db)])),
        Nullability::NotNull,
    );
    assert!(invocation::members_are_known(&ctx, both));
    assert!(!invocation::members_are_known(&ctx, bad));
    assert!(!invocation::members_are_known(&ctx, int(ctx.db)));
}

#[test]
fn branch_unchecked_invocation_requires_same_selected_member_and_unchecked_arguments_or_bound() {
    let (mut fixture, file) =
        TestDb::single_java("class Owner { void f() { call(1); } void call(int x) {} }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let call = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let arg = expression(&ctx, |e| matches!(e, Expr::Literal(_)));
    let owner = vlie_declaration_index::resolve_type_id(ctx.db, "", "Owner").expect("Owner");
    let index = ctx
        .type_decl(owner)
        .members(ctx.db)
        .iter()
        .find(|m| m.name.as_str() == "call")
        .expect("call")
        .member_index;
    let name = ResolvedName::Member {
        owner,
        member_index: index,
    };
    assert!(!invocation::is_unchecked_invocation(&ctx, call, &name));
    ctx.in_progress.invocations.insert(
        call,
        Invocation {
            polymorphic_signature: false,
            member: (owner, index),
            vararg_element: None,
            method_type_params: None,
            signature_parameters: None,
            signature_result: None,
            unchecked_args: vec![],
            unchecked_bound: false,
        },
    );
    assert!(!invocation::is_unchecked_invocation(&ctx, call, &name));
    ctx.in_progress
        .invocations
        .get_mut(&call)
        .expect("selection")
        .unchecked_args
        .push((arg, int(ctx.db)));
    assert!(invocation::is_unchecked_invocation(&ctx, call, &name));
    assert!(!invocation::is_unchecked_invocation(
        &ctx,
        call,
        &ResolvedName::Member {
            owner,
            member_index: index + 1
        }
    ));
    assert!(!invocation::is_unchecked_invocation(
        &ctx,
        call,
        &ResolvedName::Error
    ));
    let selected = ctx
        .in_progress
        .invocations
        .get_mut(&call)
        .expect("selection");
    selected.unchecked_args.clear();
    selected.unchecked_bound = true;
    assert!(invocation::is_unchecked_invocation(&ctx, call, &name));
    invocation::record_call_resolution(&mut ctx, call, &ResolvedName::Error);
    assert_eq!(ctx.in_progress.call_resolutions.get(call), None);
    invocation::record_call_resolution(&mut ctx, call, &name);
    assert_eq!(
        ctx.in_progress
            .call_resolutions
            .get(call)
            .copied()
            .flatten(),
        Some((owner, index))
    );
}

#[test]
fn branch_postponed_variables_follow_structure_and_nested_call_ownership() {
    let (mut fixture, file) =
        TestDb::single_kotlin("class Box<T>\nfun f() { outer { inner() }; other() }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 1);
    let db = ctx.db;
    let call = |name| {
        expression(
            &ctx,
            |e| matches!(e,Expr::Call{method_name,..} if method_name.as_str()==name),
        )
    };
    let outer = call("outer");
    let inner = call("inner");
    let other = call("other");
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Box").expect("Box");
    let id = ctx.pcla.variable(outer, 0);
    let other_id = ctx.pcla.variable(inner, 0);
    let var = |id, flavour| Type::new(db, TypeKind::InferVar { id, flavour }, Nullability::NotNull);
    let selected = var(id, InferVarFlavour::BuilderReceiver);
    let peer = var(other_id, InferVarFlavour::BuilderReceiver);
    let ordinary = var(id, InferVarFlavour::Invocation);
    let integer = int(db);
    let arr = Type::new(db, TypeKind::Array(selected), Nullability::NotNull);
    let enclosing = Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([TypeArg::Star]),
            outer: Some(selected),
        },
        Nullability::NotNull,
    );
    let indexed = applied(db, owner, vec![TypeArg::Contravariant(selected)]);
    let flexible = Type::new(
        db,
        TypeKind::Flexible {
            lower: integer,
            upper: selected,
        },
        Nullability::Unknown,
    );
    let intersection = Type::new(
        db,
        TypeKind::Intersection(Box::new([integer, selected])),
        Nullability::NotNull,
    );
    for ty in [
        selected,
        arr,
        enclosing,
        indexed,
        flexible,
        intersection,
        function(db, Some(selected), &[integer], integer),
        function(db, None, &[selected], integer),
        function(db, None, &[integer], selected),
    ] {
        assert!(invocation::type_contains_postponed(&ctx, ty, id));
        assert!(!invocation::type_contains_postponed(&ctx, ty, other_id));
        assert!(invocation::type_contains_outer_postponed(&ctx, ty, inner));
        assert!(invocation::type_contains_outer_postponed(&ctx, ty, other));
        assert!(!invocation::type_contains_outer_postponed(&ctx, ty, outer));
    }
    assert!(invocation::type_contains_postponed(&ctx, peer, other_id));
    assert!(!invocation::type_contains_outer_postponed(
        &ctx, peer, outer
    ));
    for ty in [integer, ordinary, applied(db, owner, vec![TypeArg::Star])] {
        assert!(!invocation::type_contains_postponed(&ctx, ty, id));
        assert!(!invocation::type_contains_outer_postponed(&ctx, ty, inner));
    }
}

#[test]
fn branch_builder_receiver_is_out_of_sight_only_for_unaccounted_use_or_nested_class() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "fun f() { build { this.foo() }; build { this.x }; build { this }; build { consume(this) }; build { class Local }; build { object {} } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let mut lambdas: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| matches!(e, Expr::Lambda { .. }).then_some(id))
        .collect();
    lambdas.sort_by_key(|&id| ctx.expr_position(id));
    assert_eq!(lambdas.len(), 6);
    for (&lambda, expected) in lambdas.iter().zip([false, false, true, true, true, true]) {
        assert_eq!(
            invocation::uses_receiver_out_of_sight(&ctx, &[lambda]),
            expected
        );
    }
    let consume = expression(
        &ctx,
        |e| matches!(e,Expr::Call{method_name,..} if method_name.as_str()=="consume"),
    );
    ctx.in_progress
        .expr_tys
        .insert(consume, InferTy::Resolved(Type::new_unit(ctx.db)));
    assert!(!invocation::uses_receiver_out_of_sight(&ctx, &[lambdas[3]]));
    assert!(!invocation::uses_receiver_out_of_sight(&ctx, &[consume]));
}
