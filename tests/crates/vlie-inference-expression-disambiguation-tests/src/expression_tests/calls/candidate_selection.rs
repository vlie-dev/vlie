// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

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
fn package_qualified_lookup_rejects_extensions_private_functions_and_shadowed_packages() {
    use vlie_inference_expression_disambiguation::path_and_field_attribution;
    use vlie_test_mocks::InferenceWalk;

    let mut db = TestDb::new();
    let (declarations, _) = db.add_kotlin("package p\nclass A\nfun make(): A = A()\nfun A.ext(): A = this\nprivate fun hidden(): A = A()\nval thing: A = A()");
    let (file, _) = db.add_kotlin(
        "fun use(){ p.make(); p.A(); p.thing }\nfun shadow(p: Any) { p.make(); p.A(); p.thing }",
    );
    db.seal_workspace();
    let plain = context(&db, file, 0);
    let shadowed = context(&db, file, 1);
    let declared_a =
        vlie_declaration_index::resolve_type_id(plain.db, "p", "A").expect("class in package");
    for (ctx, visible) in [(&plain, true), (&shadowed, false)] {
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
        let property = path_and_field_attribution::package_qualified_property::<InferenceWalk>(
            ctx,
            field,
            receiver,
            "thing",
            vlie_declaration_index::KotlinApiUseSite::Read,
        );
        assert_eq!(property.is_some(), visible);
    }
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

#[test]
fn coverage_bare_call_maps_parameter_order_and_lowers_nominal_invoke() {
    use vlie_hir_queries::Pat;
    use vlie_test_mocks::InferenceWalk;

    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nclass Callable { operator fun invoke(a:A): B = B() }\nfun pair(a:A, b:B): B=b\nfun use(value:Callable, a:A, b:B){ pair(b=b, a=a); value(a) }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 4);
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    let callable = nominal(&ctx, "Callable");
    let Pat::Bind { binding, .. } = ctx.bwsm.body.pats[ctx.bwsm.body.params[0]] else {
        panic!("parameter binding")
    };
    let value = Reached::declared(ResolvedName::Local(binding));
    ctx.binding_types
        .insert(binding, InferTy::Resolved(callable));
    for (name, declared, expected_params) in [
        (
            "pair",
            Reached::declared(ResolvedName::TopLevelFn {
                file: file.file_id(ctx.db),
                item_index: 3,
            }),
            vec![b, a],
        ),
        ("value", value.clone(), vec![a]),
    ] {
        let at = expression(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == name),
        );
        let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
            panic!("call")
        };
        let candidates = bare_call_priority::mapped_candidates_by_shape::<InferenceWalk>(
            &ctx, at, args, &declared,
        );
        assert_eq!(candidates.len(), 1, "{name}");
        assert_eq!(candidates[0].params, expected_params);
        assert_eq!(candidates[0].result.probe(), b);
        if name == "value" {
            assert_eq!(candidates[0].method_name, "invoke");
        }
        assert!(
            bare_call_priority::mapped_candidates_by_shape::<InferenceWalk>(
                &ctx,
                at,
                &[],
                &declared
            )
            .is_empty()
        );
    }
}

#[test]
fn coverage_bare_priority_prefers_nearer_extensions_and_uses_low_priority_recovery() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class A
fun selected(): A = A()
fun A.selected(): A = this
@kotlin.internal.LowPriorityInOverloadResolution
fun A.low(): A = this
fun A.use() { selected(); low() }
"#,
    );
    db.seal_workspace();
    let ctx = context(&db, file, 4);
    let a = nominal(&ctx, "A");
    let f = |item_index| {
        Reached::declared(ResolvedName::TopLevelFn {
            file: file.file_id(ctx.db),
            item_index,
        })
    };
    for (name, extension) in [("selected", f(2)), ("low", f(3))] {
        let at = expression(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == name),
        );
        let found = || Callees {
            names: smallvec::smallvec![f(1)],
            extended: None,
            applicable: false,
        };
        let chosen = bare_call_priority::choose_by_priority(&ctx, at, name, found(), &|reached| {
            reached.name == extension.name
        });
        assert_eq!(chosen.names.as_slice(), &[extension]);
        assert_eq!(chosen.extended, Some(a));
        assert!(chosen.applicable);
        let rejected = bare_call_priority::choose_by_priority(&ctx, at, name, found(), &|_| false);
        assert_eq!(rejected.names.as_slice(), &[f(1)]);
        assert_eq!(rejected.extended, None);
        assert!(!rejected.applicable);
    }
}

#[test]
fn coverage_extension_overloads_resolve_receiver_arguments_and_original_order() {
    use vlie_type_model::TypeArg;

    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nclass Box<T>\nfun <T> Box<T>.pick():T = missing()\nfun <T,R> Box<T>.pick(r:R):R=r\nfun B.pick():B=this\nfun plain():B=B()\nfun use(a:Box<A>) { a.pick() }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 7);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let a = nominal(&ctx, "A");
    let receiver = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: super::class(&ctx, "Box"),
            outer: None,
            args: Box::new([TypeArg::Invariant(a)]),
        },
        Nullability::NotNull,
    );
    let facade = vlie_declaration_index::source_facade(ctx.db, file).expect("source facade");
    let member = |index| MemberId::new(facade, index);
    let top_level = vec![member(4), member(5), member(6), member(3)];
    let overloads = extension_overload_candidates::extension_overloads(
        ctx.db,
        ctx.func,
        at,
        "pick",
        receiver,
        top_level.clone(),
    );
    assert_eq!(overloads.len(), 2);
    assert_eq!(overloads[0].member, member(4));
    assert_eq!(overloads[0].receiver_type_args.as_ref(), &[Some(a), None]);
    assert_eq!(overloads[1].member, member(3));
    assert_eq!(overloads[1].receiver_type_args.as_ref(), &[Some(a)]);
    assert!(
        extension_overload_candidates::extension_overloads(
            ctx.db,
            ctx.func,
            at,
            "pick",
            receiver.or_null(ctx.db),
            top_level
        )
        .is_empty()
    );
}

#[test]
fn coverage_member_access_and_callback_priority_preserve_recovery_candidates() {
    use vlie_inference_receiver_lookup::callback_signatures::Priority;

    let (mut db, file) = TestDb::single_kotlin(
        r#"
class A
class B
class Receiver {
    @kotlin.internal.LowPriorityInOverloadResolution fun pick(value:A):A=value
    fun pick(value:B):B=value
    private fun hidden(value:A):A=value
    private fun rescued(value:A):A=value
}
fun Receiver.rescued(value:A):A=value
fun use(receiver:Receiver, a:A) { receiver.pick(a); receiver.hidden(a); receiver.rescued(a); callback { a } }
"#,
    );
    db.seal_workspace();
    let ctx = context(&db, file, 4);
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    let receiver = nominal(&ctx, "Receiver");
    for name in ["pick", "hidden", "rescued"] {
        let at = expression(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == name),
        );
        let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
            panic!("call")
        };
        let (accessible, inaccessible) =
            callback_candidate_filtering::members_by_access(&ctx, at, receiver, name, args);
        let result = callback_candidate_filtering::receiver_call_candidates(
            &ctx,
            at,
            receiver,
            name,
            args,
            &[Some(a)],
        );
        if name == "pick" {
            assert_eq!(accessible.len(), 2);
            assert!(inaccessible.is_empty());
            for (known, expected) in [
                (Some(a), Priority::Low),
                (Some(b), Priority::Ordinary),
                (None, Priority::Ordinary),
            ] {
                assert_eq!(
                    callback_candidate_filtering::shape_priority(&ctx, &accessible, args, &[known]),
                    Some(expected)
                );
            }
            assert_eq!(
                callback_candidate_filtering::shape_priority(
                    &ctx,
                    &accessible,
                    args,
                    &[Some(receiver)]
                ),
                None
            );
            let fitting = callback_candidate_filtering::filter_signature_candidates(
                &ctx,
                args,
                &[Some(a)],
                accessible.clone(),
            );
            assert_eq!(fitting.len(), 1);
            assert_eq!(fitting[0].params, vec![a]);
            let lambda = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
            // Signature filtering owns callback shape; the caller maps arity.
            assert!(
                callback_candidate_filtering::filter_signature_candidates(
                    &ctx,
                    &[lambda],
                    &[None],
                    accessible
                )
                .is_empty()
            );
            assert!(
                matches!(result, CallCandidates::Functions(candidates) if candidates.len() == 2)
            );
        } else {
            assert!(accessible.is_empty());
            assert_eq!(inaccessible.len(), 1);
            assert!(!inaccessible[0].accessible);
            if name == "hidden" {
                assert!(
                    matches!(result, CallCandidates::Inaccessible(candidates) if candidates.len() == 1)
                );
            } else {
                assert!(
                    matches!(result, CallCandidates::Functions(candidates) if candidates.is_empty())
                );
            }
        }
    }
}

#[test]
fn coverage_classifier_extension_invoke_and_inapplicable_constructor_recovery() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class A
class B
object Provider
operator fun Provider.invoke(a:A):B=B()
class Maker(a:A)
fun use(a:A,b:B) { Provider(a); Maker(b) }
"#,
    );
    db.seal_workspace();
    let ctx = context(&db, file, 5);
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    for (name, known) in [("Provider", a), ("Maker", b)] {
        let at = expression(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == name),
        );
        let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
            panic!("call")
        };
        let class = super::class(&ctx, name);
        let result = callback_candidate_filtering::classifier_call_candidates(
            &ctx,
            at,
            Some(class),
            Vec::new(),
            args,
            &[Some(known)],
        );
        match (name, result) {
            ("Provider", CallCandidates::Extensions(candidates)) => {
                assert_eq!(candidates.len(), 1);
                assert_eq!(
                    candidates[0].name,
                    ResolvedName::TopLevelFn {
                        file: file.file_id(ctx.db),
                        item_index: 3
                    }
                );
                assert_eq!(candidates[0].params, vec![a]);
                assert_eq!(candidates[0].result.probe(), b);
            }
            ("Maker", CallCandidates::Functions(candidates)) => {
                assert_eq!(candidates.len(), 1);
                assert_eq!(candidates[0].params, vec![a]);
                assert!(candidates[0].accessible);
            }
            _ => panic!("unexpected call selection: {name}"),
        }
    }
}

#[test]
fn coverage_package_lookup_requires_package_segments_and_class_qualification() {
    use vlie_test_mocks::InferenceWalk;

    let (mut db, file) = TestDb::single_kotlin(
        "class Outer { class Nested; inner class Inner }\nfun use(value:Outer) { Outer.Nested(); Outer.Inner(); value.Nested(); (value).missing() }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 1);
    let outer = nominal(&ctx, "Outer");
    let outer_id = super::class(&ctx, "Outer");
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Call {
                receiver: Some(receiver),
                method_name,
                ..
            } => Some((id, *receiver, method_name.clone())),
            _ => None,
        })
        .collect();
    let mut nested = None;
    for (id, receiver, name) in calls {
        if matches!(ctx.bwsm.body.exprs[receiver], Expr::Path(ref path) if path.segments.last().is_some_and(|s| s == "Outer"))
        {
            ctx.in_progress.record_type_name(receiver, outer_id);
        }
        let ty = InferTy::Resolved(outer);
        let selected = qualified_call_candidates::qualified_constructed_class::<InferenceWalk>(
            &ctx, id, &ty, &name,
        );
        if name == "Nested" && ctx.in_progress.is_type_name(receiver) {
            let selected = selected.expect("nested classifier");
            assert_eq!(
                selected.fqn(ctx.db).class_path.last().map(|s| s.as_str()),
                Some("Nested")
            );
            nested = Some(selected);
        } else {
            assert_eq!(selected, None);
        }
        assert_eq!(
            qualified_call_candidates::qualified_constructed_class::<InferenceWalk>(
                &ctx,
                id,
                &InferTy::IntLiteral,
                &name
            ),
            None
        );
    }
    assert!(nested.is_some());
    let value = expression(&ctx, |e| matches!(e, Expr::Path(_)));
    assert_eq!(
        qualified_call_candidates::qualified_constructed_class::<InferenceWalk>(
            &ctx,
            value,
            &InferTy::Resolved(outer),
            "Nested"
        ),
        None
    );
}

#[test]
fn coverage_java_member_scope_and_receiver_diagnosis_use_candidate_shape() {
    use vlie_diagnostics::DiagnosticKind;
    use vlie_inference_receiver_lookup::call_site::MemberScope;

    let (mut db, file) = TestDb::single_java(
        "class Owner { void instance(int a) {} static void shared(int a) {} } class Use { void f(Owner o) { o.instance(true); Owner.shared(1); o.missing(1); } }",
    );
    db.seal_workspace();
    let func = vlie_hir_queries::file_functions(db.db(), file).into_iter().find(|func| {
        vlie_hir_queries::function_body(db.db(), *func).body.exprs.iter().any(|(_, e)| matches!(e, Expr::Call { method_name, .. } if method_name == "missing"))
    }).expect("call body");
    let ctx = vlie_test_mocks::inference::context_for_function(db.db(), file, func);
    let mut diagnosed = vlie_test_mocks::inference::context_for_function(db.db(), file, func);
    let site = nominal(&ctx, "Owner");
    let owner = super::class(&ctx, "Owner");
    let int = ctx.value_type(PrimitiveType::Int);
    let boolean = ctx.value_type(PrimitiveType::Boolean);
    let unit = InferTy::Resolved(ctx.unit_type());
    assert!(!callable_values::can_call(
        &ctx,
        expression(&ctx, |e| matches!(e, Expr::Call { .. })),
        int
    ));
    for (name, known) in [("instance", boolean), ("shared", int), ("missing", int)] {
        let at = expression(
            &ctx,
            |e| matches!(e, Expr::Call { method_name, .. } if method_name == name),
        );
        let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[at] else {
            panic!("call")
        };
        assert_eq!(
            qualified_call_candidates::member_function_takes(
                &ctx,
                at,
                site,
                name,
                args,
                MemberScope::All
            ),
            name != "missing"
        );
        assert_eq!(
            qualified_call_candidates::member_function_takes(
                &ctx,
                at,
                site,
                name,
                args,
                MemberScope::Static
            ),
            name == "shared"
        );
        let before = diagnosed.in_progress.diagnostics.len();
        assert!(function_value_applicability::holds_so_far(
            &ctx,
            at,
            &[Some(known)],
            |call| {
                qualified_call_candidates::diagnose_receiver_call(
                    &mut diagnosed,
                    call,
                    owner,
                    site,
                    &unit,
                );
                true
            }
        ));
        if name == "instance" {
            assert_eq!(diagnosed.in_progress.diagnostics.len(), before + 1);
            assert_eq!(
                diagnosed.in_progress.diagnostics[before].kind,
                DiagnosticKind::ArgumentTypeMismatch
            );
        } else {
            assert_eq!(diagnosed.in_progress.diagnostics.len(), before);
        }
        assert!(!diagnosed.receiver_selections.contains_key(&at));
    }
}

#[test]
fn coverage_extension_overloads_missing_file_are_empty() {
    use vlie_hir_queries::FunctionLoc;
    use vlie_salsa::FileId;

    let (mut db, file) =
        TestDb::single_kotlin("class A\nfun A.pick():A=this\nfun use(a:A) { a.pick() }");
    db.seal_workspace();
    let ctx = context(&db, file, 2);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let receiver = nominal(&ctx, "A");
    let missing = FunctionLoc::of_member(
        ctx.db,
        FileId::MAX,
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let facade = vlie_declaration_index::source_facade(ctx.db, file).expect("source facade");
    assert!(
        extension_overload_candidates::extension_overloads(
            ctx.db,
            missing,
            at,
            "pick",
            receiver,
            vec![MemberId::new(facade, 1)]
        )
        .is_empty()
    );
}

#[test]
fn coverage_bare_call_prefers_member_extensions_of_implicit_receiver() {
    let (mut db, file) = TestDb::single_kotlin(
        "class Scope { fun Scope.pick():Scope=this }\nfun pick():Scope=Scope()\nfun Scope.pick():Scope=this\nfun Scope.use() { pick() }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 3);
    let at = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let scope = nominal(&ctx, "Scope");
    let owner = super::class(&ctx, "Scope");
    let plain = Reached::declared(ResolvedName::TopLevelFn {
        file: file.file_id(ctx.db),
        item_index: 1,
    });
    let top_extension = ResolvedName::TopLevelFn {
        file: file.file_id(ctx.db),
        item_index: 2,
    };
    let found = || Callees {
        names: smallvec::smallvec![plain.clone()],
        extended: None,
        applicable: false,
    };
    let member = bare_call_priority::choose_by_priority(&ctx, at, "pick", found(), &|_| true);
    assert_eq!(member.extended, Some(scope));
    assert!(
        matches!(member.names.as_slice(), [name] if matches!(name.name, ResolvedName::Member { owner: id, .. } | ResolvedName::Extension { receiver: id, .. } if id == owner))
    );
    let top = bare_call_priority::choose_by_priority(&ctx, at, "pick", found(), &|name| {
        name.name == top_extension
    });
    assert_eq!(top.extended, Some(scope));
    assert_eq!(top.names.as_slice(), &[Reached::declared(top_extension)]);
}
