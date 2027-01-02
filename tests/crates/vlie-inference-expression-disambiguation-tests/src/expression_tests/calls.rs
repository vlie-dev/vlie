// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, LiteralKind, MemberId};
use vlie_inference_candidate_preparation::bare_call_receiver_selection::Callees;
use vlie_inference_context::state::CallCandidates;
use vlie_inference_expression_disambiguation::{
    bare_call_priority, callable_values, callback_candidate_filtering, extension_conventions,
    extension_overload_candidates, function_value_applicability, member_extension_candidates,
    qualified_call_candidates,
};
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, IntegerConstant, Nullability, PrimitiveType, Type, TypeKind};

use super::{context, expression, function, nominal};

#[test]
fn callable_value_accepts_function_but_not_nullable_function() {
    let (mut db, file) = TestDb::single_kotlin("fun use() { missing() }");
    db.seal_workspace();
    let ctx = context(&db, file, 0);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let fun = function(&ctx, None, &[], ctx.unit_type(), false);
    assert!(callable_values::can_call(&ctx, at, fun));
    let nullable = fun.with_top_nullability(ctx.db, Nullability::Nullable);
    assert!(!callable_values::can_call(&ctx, at, nullable));
    assert!(!callable_values::can_call(
        &ctx,
        at,
        ctx.value_type(PrimitiveType::Boolean)
    ));
}

#[test]
fn invoke_candidates_depend_on_arity() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass Callable { operator fun invoke(a:A): A = a }\nfun use(a:A) { a; missing(a) }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 2);
    let call = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call")
    };
    let callable = nominal(&ctx, "Callable");
    let a = nominal(&ctx, "A");
    assert!(callable_values::can_call(&ctx, call, callable));
    let found = bare_call_priority::invoke_candidates(&ctx, call, callable, args);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].params, vec![a]);
    assert_eq!(found[0].result.probe(), a);
    assert!(bare_call_priority::invoke_candidates(&ctx, call, callable, &[]).is_empty());
    assert!(bare_call_priority::invoke_candidates(&ctx, call, a, args).is_empty());
}

#[test]
fn bare_priority_retains_plain_candidates_without_implicit_receiver() {
    let (mut db, file) =
        TestDb::single_kotlin("class A\nfun call(a:A):A=a\nfun use(a:A) { call(a) }");
    db.seal_workspace();
    let ctx = context(&db, file, 2);
    let call = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let declaration = ResolvedName::TopLevelFn {
        file: file.file_id(ctx.db),
        item_index: 1,
    };
    let reached = Reached::declared(declaration);
    let chosen = bare_call_priority::choose_by_priority(
        &ctx,
        call,
        "call",
        Callees {
            names: smallvec::smallvec![reached.clone()],
            extended: None,
            applicable: true,
        },
        &|_| true,
    );
    assert_eq!(chosen.names.as_slice(), &[reached]);
    assert_eq!(chosen.extended, None);
    assert!(chosen.applicable);
}

#[test]
fn function_value_predicate_gets_explicit_types_then_recorded_fallback() {
    let (mut db, file) = TestDb::single_kotlin("fun use() { call(1, 2); true }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let two = expression(
        &ctx,
        |e| matches!(e, Expr::Literal(l) if l.kind == LiteralKind::Int(2)),
    );
    ctx.in_progress.record_expr(two, InferTy::IntLiteral);
    let bool_ty = ctx.value_type(PrimitiveType::Boolean);
    let fits = function_value_applicability::holds_so_far(&ctx, at, &[Some(bool_ty)], |call| {
        assert_eq!(call.expr_id, at);
        assert_eq!(call.method_name, "call");
        assert_eq!(call.args.len(), 2);
        assert_eq!(call.arg_tys[0], InferTy::Resolved(bool_ty));
        let InferTy::Resolved(second) = call.arg_tys[1] else {
            panic!("expected literal type")
        };
        assert_eq!(
            second.kind(ctx.db),
            &TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(2),
                unsigned: false
            })
        );
        true
    });
    assert!(fits);
    assert!(!function_value_applicability::holds_so_far(
        &ctx,
        at,
        &[],
        |_| false
    ));
    assert!(!function_value_applicability::holds_so_far(
        &ctx,
        two,
        &[],
        |_| panic!("not a call")
    ));
}

#[test]
fn extension_convention_requires_operator_and_no_value_parameters() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\noperator fun A.unaryPlus(): A = this\nfun A.other(): A = this\noperator fun A.plus(b:B):A=this\nfun use(a:A) { a.unaryPlus() }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 5);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    assert!(extension_conventions::extension_takes(
        &ctx,
        at,
        a,
        "unaryPlus"
    ));
    assert!(!extension_conventions::extension_takes(
        &ctx,
        at,
        b,
        "unaryPlus"
    ));
    assert!(!extension_conventions::extension_takes(
        &ctx, at, a, "other"
    ));
    assert!(!extension_conventions::extension_takes(&ctx, at, a, "plus"));
    assert!(!extension_conventions::extension_takes(
        &ctx, at, a, "missing"
    ));
    assert!(callable_values::extension_function_takes(
        &ctx, at, "other", a
    ));
    assert!(!callable_values::extension_function_takes(
        &ctx, at, "other", b
    ));
}

#[test]
fn extension_lookup_preserves_receiver_applicability_and_predicate() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nfun A.pick():A=this\nfun B.pick():B=this\nfun use(a:A) { a.pick() }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 4);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    let a_found = qualified_call_candidates::extensions_in_scope(&ctx, at, "pick", a);
    let b_found = qualified_call_candidates::extensions_in_scope(&ctx, at, "pick", b);
    assert_eq!(a_found.len(), 1);
    assert_eq!(b_found.len(), 1);
    assert_ne!(a_found[0].name, b_found[0].name);
    assert!(
        qualified_call_candidates::extensions_in_scope_matching(&ctx, at, "pick", a, &|_| false)
            .is_empty()
    );
    assert!(qualified_call_candidates::extensions_in_scope(&ctx, at, "unknown", a).is_empty());
    let facade = vlie_declaration_index::source_facade(ctx.db, file).expect("source facade");
    let a_id = MemberId::new(facade, 2);
    let b_id = MemberId::new(facade, 3);
    let overloads = extension_overload_candidates::extension_overloads(
        ctx.db,
        ctx.func,
        at,
        "pick",
        a,
        vec![b_id, a_id],
    );
    assert_eq!(overloads.len(), 1);
    assert_eq!(overloads[0].member, a_id);
    assert!(overloads[0].receiver_type_args.is_empty());
}

#[test]
fn member_extensions_use_lexical_extension_receiver() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass Scope { fun A.pick(): A = this }\nfun Scope.use(a:A) { a.pick() }\nfun outside(a:A) { a.pick() }",
    );
    db.seal_workspace();
    let inner = context(&db, file, 2);
    let at = expression(&inner, |e| matches!(e, Expr::Call { .. }));
    let reached = member_extension_candidates::member_extensions(&inner, at, "pick", &|_| true);
    assert_eq!(reached.len(), 1);
    assert!(
        member_extension_candidates::member_extensions(&inner, at, "pick", &|_| false).is_empty()
    );
    let outside = context(&db, file, 3);
    let at = expression(&outside, |e| matches!(e, Expr::Call { .. }));
    assert!(
        member_extension_candidates::member_extensions(&outside, at, "pick", &|_| true).is_empty()
    );
}

#[test]
fn known_arguments_filter_candidates_but_no_match_preserves_diagnostics_candidates() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nclass C\nclass Receiver { fun pick(a:A): A = a; fun pick(b:B): B = b }\nfun use(r:Receiver, a:A){ r.pick(a) }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 4);
    let call = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call")
    };
    let a = nominal(&ctx, "A");
    let c = nominal(&ctx, "C");
    let receiver = nominal(&ctx, "Receiver");
    let CallCandidates::Functions(candidates) =
        callback_candidate_filtering::receiver_call_candidates(
            &ctx,
            call,
            receiver,
            "pick",
            args,
            &[None],
        )
    else {
        panic!("member candidates")
    };
    assert_eq!(candidates.len(), 2);
    let fitting = callback_candidate_filtering::narrow_by_known_args(
        &ctx,
        args,
        &[Some(a)],
        candidates.clone(),
    );
    assert_eq!(fitting.len(), 1);
    assert_eq!(fitting[0].params, vec![a]);
    let no_match = callback_candidate_filtering::narrow_by_known_args(
        &ctx,
        args,
        &[Some(c)],
        candidates.clone(),
    );
    assert_eq!(
        no_match
            .iter()
            .map(|candidate| candidate.name.clone())
            .collect::<Vec<_>>(),
        candidates
            .iter()
            .map(|candidate| candidate.name.clone())
            .collect::<Vec<_>>()
    );
    let unknown =
        callback_candidate_filtering::narrow_by_known_args(&ctx, args, &[None], candidates);
    assert_eq!(unknown.len(), 2);
    let CallCandidates::Functions(funcs) = callback_candidate_filtering::receiver_call_candidates(
        &ctx,
        call,
        receiver,
        "pick",
        args,
        &[Some(a)],
    ) else {
        panic!("member candidates")
    };
    assert!(!funcs.is_empty());
    assert!(funcs.iter().any(|c| c.params == vec![a]));
}

#[test]
fn callback_return_positions_ignore_inputs_and_non_lambdas() {
    let (mut db, file) = TestDb::single_kotlin("fun use() { f({ 1 }, { 2 }, ::f) }");
    db.seal_workspace();
    let ctx = context(&db, file, 0);
    let call = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "f"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call")
    };
    let owner = TypeId::new(
        ctx.db,
        DeclOrigin::Error,
        FqName::from_segments("", &["owner"]),
    );
    let t = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let unit = ctx.unit_type();
    let output = function(&ctx, None, &[], t, false);
    let input = function(&ctx, None, &[t], unit, false);
    assert_eq!(
        qualified_call_candidates::callback_return_type(&ctx, output),
        Some(t)
    );
    assert_eq!(
        qualified_call_candidates::callback_return_type(&ctx, unit),
        None
    );
    assert_eq!(
        qualified_call_candidates::return_position_lambda_args_for(
            &ctx,
            0,
            owner,
            &[output, input, output],
            args
        ),
        vec![args[0]]
    );
    assert!(
        qualified_call_candidates::return_position_lambda_args_for(
            &ctx,
            1,
            owner,
            &[output, input, output],
            args
        )
        .is_empty()
    );
}

#[test]
fn package_qualified_lookup_rejects_extensions_private_functions_and_shadowed_packages() {
    use vlie_inference_expression_disambiguation::path_and_field_attribution;
    use vlie_test_mocks::InferenceWalk;

    let mut db = TestDb::new();
    let (declarations, _) = db.add_kotlin("package p\nclass A\nfun make(): A = A()\nfun A.ext(): A = this\nprivate fun hidden(): A = A()\nval thing: A = A()");
    let (file, _) = db.add_kotlin(
        "fun use(){ p.make(); p.A(); p.thing }\nfun shadow(p: Any) { p.make(); p.A(); p.thing }",
    );
    db.seal_workspace();
    let mut plain = context(&db, file, 0);
    let mut shadowed = context(&db, file, 1);
    let declared_a =
        vlie_declaration_index::resolve_type_id(plain.db, "p", "A").expect("class in package");
    for (ctx, visible) in [(&mut plain, true), (&mut shadowed, false)] {
        let call = expression(
            ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == "make"),
        );
        let Expr::Call {
            receiver: Some(receiver),
            ..
        } = ctx.bwsm.body.exprs[call]
        else {
            panic!("qualified call")
        };
        let functions = qualified_call_candidates::package_qualified_functions::<InferenceWalk>(
            ctx, call, receiver, "make",
        );
        let expected = ResolvedName::TopLevelFn {
            file: declarations.file_id(ctx.db),
            item_index: 1,
        };
        if visible {
            assert_eq!(functions.as_slice(), &[expected]);
        } else {
            assert!(functions.is_empty());
        }
        assert!(
            qualified_call_candidates::package_qualified_functions::<InferenceWalk>(
                ctx, call, receiver, "ext"
            )
            .is_empty()
        );
        assert!(
            qualified_call_candidates::package_qualified_functions::<InferenceWalk>(
                ctx, call, receiver, "hidden"
            )
            .is_empty()
        );
        assert_eq!(
            qualified_call_candidates::package_qualified_class::<InferenceWalk>(
                ctx, call, receiver, "A"
            ),
            visible.then_some(declared_a)
        );
        let field = expression(
            ctx,
            |e| matches!(e, Expr::FieldAccess { name, .. } if name == "thing"),
        );
        let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[field] else {
            panic!("qualified property")
        };
        // The property reader consumes the namespace fact from attribution,
        // never the spelling of a path that a value might shadow.
        assert!(
            path_and_field_attribution::package_qualified_property(
                ctx,
                receiver,
                "thing",
                vlie_declaration_index::KotlinApiUseSite::Read,
            )
            .is_none()
        );
        path_and_field_attribution::infer_path::<InferenceWalk>(ctx, receiver, &["p".into()]);
        assert_eq!(
            matches!(
                ctx.in_progress.path_resolutions.get(receiver),
                Some(ResolvedName::Package(package))
                    if package.segments().iter().map(|name| name.as_str()).eq(["p"])
            ),
            visible
        );
        let property = path_and_field_attribution::package_qualified_property(
            ctx,
            receiver,
            "thing",
            vlie_declaration_index::KotlinApiUseSite::Read,
        );
        assert_eq!(property.is_some(), visible);
    }
}

#[test]
fn callback_extension_candidates_filter_shape_and_known_arguments() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nclass C\nfun A.pick(a:A, f: (A)->A): A = a\nfun A.pick(b:B, f: (B)->B): B = b\nfun A.pick(a:A): A = a\nfun use(a:A) { a.pick(a) { it } }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 6);
    let call = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "pick"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call")
    };
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    let c = nominal(&ctx, "C");
    let candidates = callback_candidate_filtering::extension_callback_candidates(
        &ctx,
        call,
        a,
        "pick",
        args,
        &[None, None],
    );
    assert_eq!(candidates.len(), 2);
    for known in [a, b] {
        let fitting = callback_candidate_filtering::extension_callback_candidates(
            &ctx,
            call,
            a,
            "pick",
            args,
            &[Some(known), None],
        );
        assert_eq!(fitting.len(), 1);
        assert_eq!(fitting[0].params.first(), Some(&known));
    }
    let recovery = callback_candidate_filtering::extension_callback_candidates(
        &ctx,
        call,
        a,
        "pick",
        args,
        &[Some(c), None],
    );
    assert_eq!(recovery.len(), 2);
    assert!(
        callback_candidate_filtering::extension_callback_candidates(
            &ctx,
            call,
            c,
            "pick",
            args,
            &[Some(a), None]
        )
        .is_empty()
    );
}

#[test]
fn partial_instantiation_fixes_plain_input_and_defers_callback_result_until_target_available() {
    use vlie_inference_constraints::CompletionMode;
    use vlie_inference_overload_applicability::call_constraints::Problem;
    use vlie_inference_receiver_lookup::callback_signatures::Callback;

    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass Unit");
    let (file, _) = db.add_kotlin(
        r#"
class Input
class Output
fun <T,R> relay(value:T, block:(T)->R): R = block(value)
fun use(value:Input) { relay(value) { x -> x } }
"#,
    );
    db.seal_workspace();
    let ctx = context(&db, file, 3);
    let at = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "relay"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
        panic!("call")
    };
    let lambda = args[1];
    let input = nominal(&ctx, "Input");
    let owner = vlie_declaration_index::source_method_type_param_owner(
        ctx.db,
        file.file_id(ctx.db),
        &vlie_declaration_types::ItemLoc::top_level(2),
        0,
        "relay",
    );
    let placeholder = |index| {
        Type::new(
            ctx.db,
            TypeKind::TypeParam { owner, index },
            Nullability::NotNull,
        )
    };
    let t = placeholder(0);
    let r = placeholder(1);
    let callback = Callback {
        arg: lambda,
        param: function(&ctx, None, &[t], r, false),
        has_inputs: true,
    };
    let unit = ctx.unit_type();
    let nullable_unit = unit.with_top_nullability(ctx.db, Nullability::Nullable);
    for (return_target, expected) in [
        (None, None),
        (Some(unit), Some(unit)),
        (Some(nullable_unit), Some(nullable_unit)),
    ] {
        let problem = Problem {
            call: Some(at),
            owner,
            declared_bounds: vec![vec![], vec![]],
            pairs: vec![(t, input)],
            return_target: return_target.map(|ty| (r, ty)),
            recorded: vec![],
            exact: vec![],
            mode: CompletionMode::Applicability,
            exceptions: Default::default(),
        };
        let result = callback_candidate_filtering::partial_instantiation(
            &ctx,
            &problem,
            r,
            &[callback],
            &[],
        );
        assert_eq!(
            result.types,
            vec![Some(input), expected],
            "{return_target:?}"
        );
        assert!(result.input_fixations.is_empty());
        assert!(result.input_aliases.is_empty());
    }
    let problem = Problem {
        call: Some(at),
        owner,
        declared_bounds: vec![vec![], vec![unit]],
        pairs: vec![(t, input)],
        return_target: None,
        recorded: vec![],
        exact: vec![],
        mode: CompletionMode::Applicability,
        exceptions: Default::default(),
    };
    let result =
        callback_candidate_filtering::partial_instantiation(&ctx, &problem, r, &[callback], &[]);
    assert_eq!(result.types, vec![Some(input), Some(unit)]);
}

#[test]
fn builder_bounds_commit_compatible_arguments_and_reject_contradictory_recovery() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_inference_constraints::{Bound, BoundKind, BoundSource};
    use vlie_type_model::{InferVarFlavour, TypeArg};

    let (mut db, file) = TestDb::single_kotlin(
        r#"
class Good
class Wrong
class Box<T> { fun add(value:T) {} }
fun use(box:Box<Good>, good:Good, wrong:Wrong) {
    owner()
    box.add(good)
    box.add(wrong)
}
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let owner_call = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "owner"),
    );
    let variable = ctx.pcla.variable(owner_call, 0);
    let placeholder = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: variable,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let box_id = super::class(&ctx, "Box");
    let box_ty = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: box_id,
            outer: None,
            args: Box::new([TypeArg::Invariant(placeholder)]),
        },
        Nullability::NotNull,
    );
    let good = nominal(&ctx, "Good");
    let wrong = nominal(&ctx, "Wrong");
    assert!(ctx.pcla.record(
        ctx.db,
        variable,
        Bound::upper(good, BoundSource::ExpectedType),
        owner_call
    ));
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Call {
                method_name,
                receiver: Some(receiver),
                args,
                ..
            } if method_name == "add" => Some((id, *receiver, args.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 2);
    for ((at, receiver, args), arg_ty) in calls.into_iter().zip([good, wrong]) {
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(box_ty));
        ctx.in_progress
            .record_expr(args[0], InferTy::Resolved(arg_ty));
        let CallCandidates::Functions(candidates) =
            callback_candidate_filtering::receiver_call_candidates(
                &ctx,
                at,
                box_ty,
                "add",
                &args,
                &[None],
            )
        else {
            panic!("member candidate")
        };
        let [candidate] = candidates.as_slice() else {
            panic!("one declared member")
        };
        assert_eq!(candidate.params, vec![placeholder]);
        let before: Vec<_> = ctx.pcla.bounds(variable).collect();
        qualified_call_candidates::record_builder_bounds(
            &mut ctx,
            at,
            candidate,
            &[InferTy::Resolved(arg_ty)],
            &args,
        );
        let after: Vec<_> = ctx.pcla.bounds(variable).collect();
        if arg_ty == good {
            assert!(
                after
                    .iter()
                    .any(|bound| bound.kind == BoundKind::Lower && bound.ty == good)
            );
            assert!(ctx.in_progress.diagnostics.is_empty());
        } else {
            assert_eq!(
                after, before,
                "contradictory candidate contributes no bounds"
            );
            assert!(ctx.in_progress.reported_calls.contains(&at));
            assert_eq!(
                ctx.in_progress
                    .diagnostics
                    .last()
                    .expect("failed candidate")
                    .kind,
                DiagnosticKind::KInapplicableCandidate
            );
            let count = ctx.in_progress.diagnostics.len();
            qualified_call_candidates::record_builder_bounds(
                &mut ctx,
                at,
                candidate,
                &[InferTy::Resolved(arg_ty)],
                &args,
            );
            assert_eq!(
                ctx.in_progress.diagnostics.len(),
                count,
                "recovery diagnosed once"
            );
        }
    }
}

#[test]
fn literal_argument_approximation_uses_compatible_reference_input_types_only() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass Int\nclass Byte\nclass Short\nclass Long\nclass Float\nclass Double\nclass Boolean");
    let (file, _) = db.add_kotlin("fun ref(x:Int):Int = x\nfun use() { integers(1, ::ref, { x:Int -> x }); longs(1L, ::ref); floats(1f, ::ref); doubles(1.0, ::ref) }");
    db.seal_workspace();
    let ctx = context(&db, file, 1);
    let at = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "integers"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
        panic!("call")
    };
    let owner = TypeId::new(
        ctx.db,
        DeclOrigin::Error,
        FqName::from_segments("", &["candidate"]),
    );
    let parameter = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let independent = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 1 },
        Nullability::NotNull,
    );
    let unit = ctx.unit_type();
    let callback = function(&ctx, Some(parameter), &[], unit, false);
    for (literal, accepted_primitive, expect_conversion) in [
        (InferTy::IntLiteral, PrimitiveType::Byte, true),
        (InferTy::IntLiteral, PrimitiveType::Short, true),
        (InferTy::IntLiteral, PrimitiveType::Long, true),
        (InferTy::IntLiteral, PrimitiveType::Float, false),
        (InferTy::IntLiteral, PrimitiveType::Boolean, false),
        (InferTy::LongLiteral, PrimitiveType::Long, true),
        (InferTy::LongLiteral, PrimitiveType::Int, false),
        (InferTy::FloatLiteral, PrimitiveType::Float, true),
        (InferTy::FloatLiteral, PrimitiveType::Double, false),
        (InferTy::DoubleLiteral, PrimitiveType::Double, true),
        (InferTy::DoubleLiteral, PrimitiveType::Float, false),
    ] {
        let (call_name, primitive) = match literal {
            InferTy::IntLiteral => ("integers", PrimitiveType::Int),
            InferTy::LongLiteral => ("longs", PrimitiveType::Long),
            InferTy::FloatLiteral => ("floats", PrimitiveType::Float),
            InferTy::DoubleLiteral => ("doubles", PrimitiveType::Double),
            _ => unreachable!("numeric case"),
        };
        let call = expression(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == call_name),
        );
        let Expr::Call {
            args: literal_args, ..
        } = &ctx.bwsm.body.exprs[call]
        else {
            panic!("literal call")
        };
        let default = ctx.value_type(primitive);
        let accepted = ctx.value_type(accepted_primitive);
        let reference = function(&ctx, Some(accepted), &[], unit, false);
        let callback_ty = InferTy::Resolved(reference);
        let mut actual = [default, reference];
        qualified_call_candidates::type_literals_by_references(
            &ctx,
            &[parameter, callback],
            &literal_args[..2],
            &[literal, callback_ty],
            &mut actual,
        );
        assert_eq!(
            actual[0],
            if expect_conversion { accepted } else { default },
            "{accepted_primitive:?}"
        );
        assert_eq!(actual[1], reference);
    }
    let byte = ctx.value_type(PrimitiveType::Byte);
    let int = ctx.value_type(PrimitiveType::Int);
    let reference = function(&ctx, None, &[byte], unit, false);
    let unrelated = function(&ctx, None, &[independent], unit, false);
    let mut actual = [int, reference, reference];
    qualified_call_candidates::type_literals_by_references(
        &ctx,
        &[parameter, unrelated, callback],
        args,
        &[
            InferTy::IntLiteral,
            InferTy::Resolved(reference),
            InferTy::Resolved(reference),
        ],
        &mut actual,
    );
    assert_eq!(
        actual[0], int,
        "lambda arguments do not supply callable-reference evidence"
    );
}

#[test]
fn classifier_call_selects_constructor_sam_invoke_and_rejected_constructor_by_shape() {
    use vlie_inference_context::state::{Candidate, Site};
    use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;

    let (mut db, file) = TestDb::single_kotlin(
        r#"
class A
class B
class Maker(a:A)
fun interface Factory { fun make(a:A): B }
fun Factory(a:A): B = B()
class Provider private constructor(a:B) {
    companion object { operator fun invoke(a:A): B = B() }
}
class Private private constructor(a:A)
fun use(a:A) { Maker(a); Factory(a); Factory { B() }; Provider(a); Private(a) }
"#,
    );
    db.seal_workspace();
    let ctx = context(&db, file, 7);
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Call {
                receiver: None,
                method_name,
                args,
                ..
            } if ["Maker", "Factory", "Provider", "Private"].contains(&method_name.as_str()) => {
                Some((id, method_name.clone(), args.clone()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 5);
    for (at, name, args) in calls {
        let class = super::class(&ctx, name.as_str());
        let lambda = matches!(ctx.bwsm.body.exprs[args[0]], Expr::Lambda { .. });
        let known = if lambda { None } else { Some(a) };
        let functions = if name == "Factory" {
            let declaration = ResolvedName::TopLevelFn {
                file: file.file_id(ctx.db),
                item_index: 4,
            };
            vec![Candidate::of(&ctx, &declaration, Site::ImplicitSelf).expect("factory function")]
        } else {
            Vec::new()
        };
        let result = callback_candidate_filtering::classifier_call_candidates(
            &ctx,
            at,
            Some(class),
            functions,
            &args,
            &[known],
        );
        match (name.as_str(), lambda, result) {
            ("Factory", true, CallCandidates::SamConstructor(target)) => {
                assert_eq!(target, function(&ctx, None, &[a], b, false));
            }
            ("Factory", false, CallCandidates::Functions(candidates)) => {
                assert_eq!(candidates.len(), 1);
                assert_eq!(
                    candidates[0].name,
                    ResolvedName::TopLevelFn {
                        file: file.file_id(ctx.db),
                        item_index: 4
                    }
                );
                assert_eq!(candidates[0].params, vec![a]);
                assert_eq!(candidates[0].result.probe(), b);
            }
            ("Maker", false, CallCandidates::Functions(candidates)) => {
                assert_eq!(candidates.len(), 1);
                assert_eq!(candidates[0].params, vec![a]);
                assert!(candidates[0].accessible);
            }
            ("Provider", false, CallCandidates::Functions(candidates)) => {
                assert_eq!(candidates.len(), 1);
                assert_eq!(candidates[0].method_name, "invoke");
                assert_eq!(candidates[0].params, vec![a]);
                assert_eq!(candidates[0].result.probe(), b);
            }
            ("Private", false, CallCandidates::Functions(candidates)) => {
                assert_eq!(candidates.len(), 1);
                assert!(!candidates[0].accessible);
                assert_eq!(candidates[0].params, vec![a]);
            }
            (_, _, CallCandidates::Functions(candidates)) => panic!(
                "unexpected functions for {name} (lambda={lambda}): {:?}",
                candidates
                    .iter()
                    .map(|candidate| (&candidate.name, &candidate.params))
                    .collect::<Vec<_>>()
            ),
            (_, _, CallCandidates::Extensions(candidates)) => panic!(
                "unexpected extension selection for {name}: {}",
                candidates.len()
            ),
            (_, _, CallCandidates::Inaccessible(candidates)) => panic!(
                "unexpected inaccessible selection for {name}: {}",
                candidates.len()
            ),
            (_, _, CallCandidates::SamConstructor(target)) => {
                panic!("unexpected SAM selection for {name}: {target:?}")
            }
        }
    }
}

#[test]
fn callback_candidates_prefer_ordinary_extension_over_low_priority_member() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class A
class B
class Receiver {
    @kotlin.internal.LowPriorityInOverloadResolution
    fun choose(block: (A)->A): A = block(A())
    fun fixed(block: (A)->A): A = block(A())
}
fun Receiver.choose(block:(B)->B): B = block(B())
fun Receiver.fixed(block:(B)->B): B = block(B())
fun use(receiver:Receiver) {
    receiver.choose { it }
    receiver.fixed { it }
}
"#,
    );
    db.seal_workspace();
    let ctx = context(&db, file, 5);
    let receiver = nominal(&ctx, "Receiver");
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    for name in ["choose", "fixed"] {
        let at = expression(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == name),
        );
        let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
            panic!("call")
        };
        let result = callback_candidate_filtering::receiver_call_candidates(
            &ctx,
            at,
            receiver,
            name,
            args,
            &[None],
        );
        match (name, result) {
            ("choose", CallCandidates::Extensions(candidates)) => {
                assert_eq!(candidates.len(), 1);
                assert_eq!(
                    candidates[0].name,
                    ResolvedName::TopLevelFn {
                        file: file.file_id(ctx.db),
                        item_index: 3
                    }
                );
                assert_eq!(
                    candidates[0].params,
                    vec![function(&ctx, None, &[b], b, false)]
                );
            }
            ("fixed", CallCandidates::Functions(candidates)) => {
                assert_eq!(candidates.len(), 1);
                assert!(
                    matches!(candidates[0].name, ResolvedName::Member { owner, .. } if owner == super::class(&ctx, "Receiver"))
                );
                assert_eq!(
                    candidates[0].params,
                    vec![function(&ctx, None, &[a], a, false)]
                );
            }
            _ => panic!("unexpected priority for {name}"),
        }
    }
}
