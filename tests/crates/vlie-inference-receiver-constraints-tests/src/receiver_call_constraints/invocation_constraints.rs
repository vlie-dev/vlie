// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn retyped_poly_argument_records_the_proper_value_type() {
    use vlie_hir_queries::Expr;
    use vlie_inference_receiver_constraints::receiver_call_constraints::record_retyped_poly_arg;
    use vlie_type_model::{InferTy, PrimitiveType};
    let (mut fixture, source) = TestDb::single_java("class A { void use() { call(1); } }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Literal(_)).then_some(id))
        .unwrap();
    let ty = Type::new_primitive(ctx.db, PrimitiveType::Int);
    record_retyped_poly_arg(&mut ctx, id, ty);
    assert_eq!(ctx.recorded_ty(id), InferTy::Resolved(ty));
    let (mut fixture, source) = TestDb::single_kotlin("fun use() = call(1)");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Literal(_)).then_some(id))
        .unwrap();
    let ty = ctx.value_type(PrimitiveType::Int);
    record_retyped_poly_arg(&mut ctx, id, ty);
    assert_eq!(ctx.recorded_ty(id), InferTy::Resolved(ty));
}

#[test]
fn dispatch_receiver_is_recorded_for_instance_member_and_not_missing_member() {
    use vlie_hir_queries::Expr;
    use vlie_inference_receiver_constraints::receiver_call_constraints::record_dispatch_receiver;
    use vlie_name_resolution::ResolvedName;
    let (mut fixture, source) =
        TestDb::single_kotlin("class A { fun target() {} }\nfun use(a: A) { a.target() }");
    fixture.seal_workspace();
    let db = fixture.db();
    let function = vlie_hir_queries::file_functions(db, source)
        .last()
        .copied()
        .unwrap();
    let mut ctx = vlie_inference_context::context::InferenceContext::new(
        db,
        function,
        vlie_hir_queries::function_body(db, function),
        vlie_name_resolution::file_import_map(db, source),
    );
    let call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call { method_name, .. } if method_name.as_str() == "target" => Some(id),
            _ => None,
        })
        .unwrap();
    let owner = vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "A").unwrap();
    let dispatch = Type::new(
        db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    record_dispatch_receiver(&mut ctx, call, &ResolvedName::Error, Some(dispatch));
    record_dispatch_receiver(
        &mut ctx,
        call,
        &ResolvedName::Member {
            owner,
            member_index: 99,
        },
        Some(dispatch),
    );
    assert!(ctx.in_progress.dispatch_receiver_types.is_empty());
    let member_index = ctx
        .type_decl(owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "target")
        .unwrap()
        .member_index;
    record_dispatch_receiver(
        &mut ctx,
        call,
        &ResolvedName::Member {
            owner,
            member_index,
        },
        Some(dispatch),
    );
    assert_eq!(
        ctx.in_progress.dispatch_receiver_types.get(&call),
        Some(&dispatch)
    );
}

#[test]
fn generic_call_arguments_still_infer_unless_joined_or_explicit() {
    use vlie_hir_queries::Expr;
    use vlie_inference_context::state::{Joined, JoinedKind};
    use vlie_inference_receiver_constraints::receiver_call_constraints::has_inferred_argument;
    let (mut fixture, source) = TestDb::single_kotlin(
        "class A { fun <T> produce(): T = TODO() }\nfun use(a: A) { consume(a.produce()); consume(a.produce<String>()) }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let function = vlie_hir_queries::file_functions(db, source)
        .last()
        .copied()
        .unwrap();
    let mut ctx = vlie_inference_context::context::InferenceContext::new(
        db,
        function,
        vlie_hir_queries::function_body(db, function),
        vlie_name_resolution::file_import_map(db, source),
    );
    let owner = vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", "A").unwrap();
    let member_index = ctx
        .type_decl(owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "produce")
        .unwrap()
        .member_index;
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Call {
                method_name, args, ..
            } if method_name.as_str() == "consume" => Some((id, args[0])),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 2);
    for (call, arg) in calls {
        assert!(!has_inferred_argument(&ctx, call, &[]));
        ctx.in_progress
            .call_resolutions
            .insert(arg, Some((owner, member_index)));
        let explicit =
            matches!(&ctx.bwsm.body.exprs[arg],Expr::Call{type_args,..} if !type_args.is_empty());
        assert_eq!(has_inferred_argument(&ctx, call, &[]), !explicit);
        let joined = Joined {
            pair: 0,
            kind: JoinedKind::Branches(Vec::new()),
        };
        assert!(!has_inferred_argument(&ctx, call, &[joined]));
    }
}

#[test]
fn expected_context_records_bounds_and_consuming_use_with_deferred_check() {
    use vlie_hir_queries::Expr;
    use vlie_inference_context::context::DeferredAssignabilityKind;
    use vlie_inference_receiver_constraints::receiver_call_constraints::record_postponed_from_expected;
    let (mut fixture, source) = TestDb::single_kotlin("class Value\nfun use() = call(1)");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let (call, arg) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call {
                method_name, args, ..
            } if method_name.as_str() == "call" => Some((id, args[0])),
            _ => None,
        })
        .unwrap();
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
    let id = ctx.pcla.variable(call, 0);
    let variable = Type::new(
        db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    record_postponed_from_expected(&mut ctx, arg, Type::new_error(db), variable, None);
    assert!(ctx.pcla.bounds(id).next().is_none());
    assert!(!ctx.postponed_consumed_args.contains(&arg));
    record_postponed_from_expected(
        &mut ctx,
        arg,
        variable,
        value,
        Some(DeferredAssignabilityKind::Assignment),
    );
    assert_eq!(
        ctx.pcla
            .bounds(id)
            .map(|bound| (bound.kind, bound.ty))
            .collect::<Vec<_>>(),
        [(BoundKind::Upper, value)]
    );
    assert!(ctx.postponed_consumed_args.contains(&arg));
    assert_eq!(ctx.postponed_assignability[&id][0].expr, arg);
    record_postponed_from_expected(&mut ctx, arg, value, variable, None);
    assert!(
        ctx.pcla
            .bounds(id)
            .any(|bound| bound.kind == BoundKind::Lower && bound.ty == value)
    );
    assert_eq!(ctx.postponed_assignability[&id].len(), 1);
}

#[test]
fn postponed_uses_only_include_unresolved_unconsumed_call_arguments() {
    use vlie_hir_queries::Expr;
    use vlie_inference_receiver_constraints::receiver_call_constraints::postponed_uses;
    use vlie_type_model::InferTy;
    let (mut fixture, source) =
        TestDb::single_kotlin("class Value\nfun use() = builder { missing(x); known(x) }");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let (builder, lambda) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call {
                method_name, args, ..
            } if method_name.as_str() == "builder" => Some((id, args[0])),
            _ => None,
        })
        .unwrap();
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Call {
                method_name, args, ..
            } if matches!(method_name.as_str(), "missing" | "known") => {
                Some((id, args[0], method_name.as_str() == "known"))
            }
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 2);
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
    let id = ctx.pcla.variable(builder, 0);
    let variable = Type::new(
        db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let mut unresolved_arg = None;
    for (call, arg, known) in calls {
        ctx.in_progress
            .record_expr(arg, InferTy::Resolved(variable));
        if known {
            ctx.in_progress.record_expr(call, InferTy::Resolved(value));
        } else {
            unresolved_arg = Some(arg);
        }
    }
    let unresolved = unresolved_arg.unwrap();
    assert_eq!(postponed_uses(&ctx, id, &[lambda]), [unresolved]);
    assert!(postponed_uses(&ctx, id, &[builder]).is_empty());
    ctx.postponed_consumed_args.insert(unresolved);
    assert!(postponed_uses(&ctx, id, &[lambda]).is_empty());
}

#[test]
fn builder_receiver_fit_checks_existing_bounds_without_committing_trial() {
    use vlie_hir_queries::Expr;
    use vlie_inference_constraints::{Bound, BoundSource};
    use vlie_inference_context::state::{Candidate, CandidateResult, TypeArgFit};
    use vlie_inference_receiver_constraints::receiver_call_constraints::builder_receiver_fits;
    use vlie_name_resolution::ResolvedName;
    let (mut fixture, source) =
        TestDb::single_kotlin("class A\nclass B\nclass Sink<T>\nfun use() = build()");
    fixture.seal_workspace();
    let mut ctx = crate::context(fixture.db(), source);
    let expr = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Call { .. }).then_some(id))
        .unwrap();
    let db = ctx.db;
    let class =
        |name| vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", name).unwrap();
    let nominal = |base, args| {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args,
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let a = nominal(class("A"), Box::new([]));
    let b = nominal(class("B"), Box::new([]));
    let sink = class("Sink");
    let parameterized = |arg| nominal(sink, Box::new([TypeArg::Invariant(arg)]));
    let id = ctx.pcla.variable(expr, 0);
    let open = Type::new(
        db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let candidate = Candidate {
        name: ResolvedName::Error,
        method_name: "ext".into(),
        type_params: None,
        params: Vec::new(),
        kotlin_mapping: None,
        result: CandidateResult::declared(Type::new_unit(db)),
        varargs: false,
        polymorphic_signature: false,
        throws: Vec::new(),
        thrown: Vec::new(),
        accessible: true,
        is_abstract: false,
        cls_subst: None,
        type_arg_fit: TypeArgFit::Fits,
        dispatch: None,
        called_on: None,
        extended: None,
    };
    assert!(
        ctx.pcla
            .record(db, id, Bound::lower(a, BoundSource::Receiver), expr)
    );
    assert!(builder_receiver_fits(
        &ctx,
        &candidate,
        parameterized(a),
        parameterized(open)
    ));
    assert!(!builder_receiver_fits(
        &ctx,
        &candidate,
        parameterized(b),
        parameterized(open)
    ));
    assert_eq!(
        ctx.pcla
            .bounds(id)
            .map(|bound| (bound.kind, bound.ty))
            .collect::<Vec<_>>(),
        [(BoundKind::Lower, a)]
    );
}

#[test]
fn extension_receiver_capture_is_stable_at_the_same_call_site() {
    use vlie_hir_queries::Expr;
    use vlie_inference_receiver_constraints::receiver_call_constraints::capture_extension_receiver;
    let (mut fixture, source) =
        TestDb::single_kotlin("class Value\nclass Box<T>\nfun use() = invoke()");
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Call { .. }).then_some(id))
        .unwrap();
    let db = ctx.db;
    let class =
        |name| vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", name).unwrap();
    let value = Type::new(
        db,
        TypeKind::Applied {
            base: class("Value"),
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let boxed = |arg| {
        Type::new(
            db,
            TypeKind::Applied {
                base: class("Box"),
                args: Box::new([arg]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let actual = boxed(TypeArg::Covariant(value));
    let formal = boxed(TypeArg::Invariant(value));
    assert_eq!(capture_extension_receiver(&ctx, id, actual, actual), actual);
    assert_eq!(capture_extension_receiver(&ctx, id, formal, formal), formal);
    let capture = capture_extension_receiver(&ctx, id, formal, actual);
    assert_eq!(
        capture_extension_receiver(&ctx, id, formal, actual),
        capture
    );
    let TypeKind::Applied { args, .. } = capture.kind(db) else {
        panic!("captured box")
    };
    let [TypeArg::Invariant(captured)] = args.as_ref() else {
        panic!("invariant capture")
    };
    assert!(matches!(captured.kind(db), TypeKind::Captured { .. }));
}
