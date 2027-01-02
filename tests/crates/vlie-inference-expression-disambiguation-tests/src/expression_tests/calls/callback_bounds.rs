// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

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
            assert_eq!(
                ctx.pcla.bounds(variable).collect::<Vec<_>>(),
                before,
                "repeated recovery contributes no rejected bounds"
            );
        }
    }
}

#[test]
fn coverage_partial_callback_input_preserves_open_enclosing_member_shape() {
    use vlie_inference_constraints::{CompletionMode, KotlinCompletionMode};
    use vlie_inference_overload_applicability::call_constraints::Problem;
    use vlie_inference_receiver_lookup::callback_signatures::Callback;
    use vlie_type_model::{InferVarFlavour, TypeArg};

    let (mut db, file) = TestDb::single_kotlin(
        "class Box<T>\nfun <T> relay(value:T, block:(T)->Unit) {}\nfun use() { outer { relay(value) { it } } }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 2);
    let outer = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "outer"),
    );
    let relay = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "relay"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[relay] else {
        panic!("call")
    };
    let lambda = args[1];
    let enclosing = ctx.pcla.variable(outer, 0);
    let open = Type::new(
        ctx.db,
        TypeKind::InferVar {
            id: enclosing,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let compound = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: super::class(&ctx, "Box"),
            outer: None,
            args: Box::new([TypeArg::Invariant(open)]),
        },
        Nullability::NotNull,
    );
    let owner = vlie_declaration_index::source_method_type_param_owner(
        ctx.db,
        file.file_id(ctx.db),
        &vlie_declaration_types::ItemLoc::top_level(1),
        0,
        "relay",
    );
    let t = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let unit = ctx.unit_type();
    let callback = Callback {
        arg: lambda,
        param: function(&ctx, None, &[t], unit, false),
        has_inputs: true,
    };
    for input in [open, compound] {
        let problem = Problem {
            call: Some(relay),
            owner,
            declared_bounds: vec![vec![]],
            pairs: vec![(t, input)],
            return_target: None,
            recorded: vec![],
            exact: vec![],
            mode: CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda),
            exceptions: Default::default(),
        };
        let solved = callback_candidate_filtering::partial_instantiation(
            &ctx,
            &problem,
            unit,
            &[callback],
            &[],
        );
        assert_eq!(solved.types, vec![Some(input)]);
        assert!(solved.input_fixations.is_empty());
        assert!(solved.input_aliases.is_empty());
    }
}

#[test]
fn coverage_builder_extension_receiver_contributes_explicit_equal_and_inferred_lower_bounds() {
    use vlie_inference_constraints::BoundKind;
    use vlie_inference_context::state::{Candidate, Site};
    use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
    use vlie_type_model::{InferVarFlavour, TypeArg};

    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass Box<T>\nfun <T> Box<T>.send() {}\nfun use(box:Box<A>) { outer(); box.send<A>(); box.send() }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let outer = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "outer"),
    );
    let a = nominal(&ctx, "A");
    let declaration = ResolvedName::TopLevelFn {
        file: file.file_id(ctx.db),
        item_index: 2,
    };
    let candidate =
        Candidate::of(&ctx, &declaration, Site::ImplicitSelf).expect("extension function");
    let own = candidate
        .type_params
        .as_ref()
        .expect("own type parameter")
        .owner;
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Call {
                method_name,
                type_args,
                ..
            } if method_name == "send" => Some((id, !type_args.is_empty())),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 2);
    for (index, (at, explicit)) in calls.into_iter().enumerate() {
        let variable = ctx
            .pcla
            .variable(outer, u16::try_from(index).expect("two variables"));
        let open = Type::new(
            ctx.db,
            TypeKind::InferVar {
                id: variable,
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        );
        let mut candidate = candidate.clone();
        candidate.called_on = Some(Type::new(
            ctx.db,
            TypeKind::Applied {
                base: super::class(&ctx, "Box"),
                outer: None,
                args: Box::new([TypeArg::Invariant(open)]),
            },
            Nullability::NotNull,
        ));
        ctx.in_progress.method_type_args.insert(at, (own, vec![a]));
        qualified_call_candidates::record_builder_bounds(&mut ctx, at, &candidate, &[], &[]);
        let expected = if explicit {
            BoundKind::Equal
        } else {
            BoundKind::Lower
        };
        let bounds: Vec<_> = ctx.pcla.bounds(variable).collect();
        assert!(
            bounds
                .iter()
                .any(|bound| bound.kind == expected && bound.ty == a),
            "{bounds:?}"
        );
    }
}

#[test]
fn coverage_more_partial_callback_uses_enclosing_grounded_and_upper_only_inputs() {
    use vlie_inference_constraints::{Bound, BoundSource, CompletionMode, KotlinCompletionMode};
    use vlie_inference_overload_applicability::call_constraints::Problem;
    use vlie_inference_receiver_lookup::callback_signatures::Callback;
    use vlie_type_model::InferVarFlavour;

    let (mut db, file) = TestDb::single_kotlin(
        "class A\nfun <T> relay(value:T, block:(T)->Unit) {}\nfun use() { outer { relay(value) { it } } }",
    );
    db.seal_workspace();
    for grounded in [true, false] {
        let mut ctx = context(&db, file, 2);
        let outer = expression(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == "outer"),
        );
        let relay = expression(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == "relay"),
        );
        let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[relay] else {
            panic!("call")
        };
        let lambda = args[1];
        let enclosing = ctx.pcla.variable(outer, 0);
        let open = Type::new(
            ctx.db,
            TypeKind::InferVar {
                id: enclosing,
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        );
        let a = nominal(&ctx, "A");
        let bound = if grounded {
            Bound::lower(a, BoundSource::Receiver)
        } else {
            Bound::upper(a, BoundSource::Receiver)
        };
        assert!(ctx.pcla.record(ctx.db, enclosing, bound, outer));
        assert_eq!(
            ctx.pcla.callback_input_type(ctx.db, enclosing),
            Some((a, grounded))
        );
        let owner = vlie_declaration_index::source_method_type_param_owner(
            ctx.db,
            file.file_id(ctx.db),
            &vlie_declaration_types::ItemLoc::top_level(1),
            0,
            "relay",
        );
        let t = Type::new(
            ctx.db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        );
        let unit = ctx.unit_type();
        let callback = Callback {
            arg: lambda,
            param: function(&ctx, None, &[t], unit, false),
            has_inputs: true,
        };
        let problem = Problem {
            call: Some(relay),
            owner,
            declared_bounds: vec![vec![]],
            pairs: vec![(t, open)],
            return_target: None,
            recorded: vec![],
            exact: vec![],
            mode: CompletionMode::Kotlin(KotlinCompletionMode::UntilFirstLambda),
            exceptions: Default::default(),
        };
        let solved = callback_candidate_filtering::partial_instantiation(
            &ctx,
            &problem,
            unit,
            &[callback],
            &[],
        );
        assert_eq!(solved.types, vec![Some(a)]);
        if grounded {
            assert_eq!(solved.input_fixations, vec![(lambda, enclosing, a)]);
            assert!(solved.input_aliases.is_empty());
        } else {
            assert!(solved.input_fixations.is_empty());
            assert_eq!(solved.input_aliases.len(), 1);
            let alias = solved.input_aliases[0];
            assert_eq!(alias.arg, lambda);
            assert_eq!(alias.index, 0);
            assert_eq!(alias.variable, enclosing);
            assert_eq!(alias.representative, a);
        }
        // A callback already attributed against its signature must not request
        // that the caller fix or alias its input again.
        let attributed_type = function(&ctx, None, &[a], unit, false);
        ctx.in_progress
            .record_expr(lambda, InferTy::Resolved(attributed_type));
        let attributed = callback_candidate_filtering::partial_instantiation(
            &ctx,
            &problem,
            unit,
            &[callback],
            &[],
        );
        assert_eq!(attributed.types, vec![Some(a)]);
        assert!(attributed.input_fixations.is_empty());
        assert!(attributed.input_aliases.is_empty());
    }
}

#[test]
fn coverage_more_mapped_java_callback_member_is_found_only_on_mutable_map() {
    use vlie_type_model::TypeArg;

    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.util.function; public interface Function<T,R> { R apply(T value); }");
    db.add_java("package java.util; public interface Map<K,V> { V computeIfAbsent(K key, java.util.function.Function<K,V> mapper); }");
    db.add_kotlin(
        "package kotlin.collections\ninterface Map<K,V>\ninterface MutableMap<K,V>: Map<K,V>",
    );
    let (file, _) = db.add_kotlin("class A\nclass B\nfun use(map:kotlin.collections.MutableMap<A,B>, a:A) { map.computeIfAbsent(a) { key -> B() } }");
    db.seal_workspace();
    let ctx = context(&db, file, 2);
    let at = expression(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "computeIfAbsent"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
        panic!("call")
    };
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    let java =
        vlie_declaration_index::resolve_type_id(ctx.db, "java.util", "Map").expect("Java map");
    for (name, mutable) in [("MutableMap", true), ("Map", false)] {
        let kotlin = vlie_declaration_index::resolve_type_id(ctx.db, "kotlin.collections", name)
            .expect("Kotlin map");
        let receiver = Type::new(
            ctx.db,
            TypeKind::Applied {
                base: kotlin,
                outer: None,
                args: Box::new([TypeArg::Invariant(a), TypeArg::Invariant(b)]),
            },
            Nullability::NotNull,
        );
        let CallCandidates::Functions(candidates) =
            callback_candidate_filtering::receiver_call_candidates(
                &ctx,
                at,
                receiver,
                "computeIfAbsent",
                args,
                &[None, None],
            )
        else {
            panic!("member candidates")
        };
        if mutable {
            let [candidate] = candidates.as_slice() else {
                panic!("one mapped Java member")
            };
            assert!(matches!(candidate.name, ResolvedName::Member { owner, .. } if owner == java));
            assert_eq!(candidate.method_name, "computeIfAbsent");
            assert_eq!(candidate.params.len(), 2);
            let returned =
                qualified_call_candidates::callback_return_type(&ctx, candidate.params[1])
                    .expect("Java SAM callback result");
            assert_eq!(
                returned
                    .with_top_nullability(ctx.db, Nullability::NotNull)
                    .kind(ctx.db),
                b.kind(ctx.db)
            );
            assert!(candidate.accessible);
        } else {
            assert!(candidates.is_empty());
        }
    }
}
