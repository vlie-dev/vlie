// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod recovery;

use crate::fixture::{applied, context, flexible, kotlin, nominal};
use vlie_hir_queries::Expr;
use vlie_inference_constraints::BoundKind;
use vlie_inference_receiver_lookup::call_site::*;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

#[test]
fn structural_matching_chooses_flexible_bound_by_direction() {
    let (fixture, _) = kotlin("fun f() {}");
    let db = fixture.db();
    let lower = applied(db, nominal(db, "p", "Lower"), &[]);
    let upper = lower.or_null(db);
    let ty = flexible(db, flexible(db, lower, upper), upper);
    assert_eq!(unwrap_structural(db, ty, BoundKind::Lower), lower);
    assert_eq!(unwrap_structural(db, ty, BoundKind::Equal), lower);
    assert_eq!(unwrap_structural(db, ty, BoundKind::Upper), upper);
    for bound in [BoundKind::Lower, BoundKind::Upper, BoundKind::Equal] {
        assert_eq!(reverse_bound(reverse_bound(bound)), bound);
    }
    assert_eq!(reverse_bound(BoundKind::Lower), BoundKind::Upper);
    assert_eq!(reverse_bound(BoundKind::Equal), BoundKind::Equal);
}

#[test]
fn type_argument_inner_accepts_all_projections_but_star() {
    let (fixture, _) = kotlin("fun f() {}");
    let ty = Type::new_unit(fixture.db());
    for arg in [
        TypeArg::Invariant(ty),
        TypeArg::Covariant(ty),
        TypeArg::Contravariant(ty),
    ] {
        assert_eq!(type_arg_inner(&arg), Some(ty));
    }
    assert_eq!(type_arg_inner(&TypeArg::Star), None);
}

#[test]
fn extension_identity_canonicalizes_to_its_member() {
    let (fixture, _) = kotlin("fun f() {}");
    let db = fixture.db();
    let owner = nominal(db, "p", "Owner");
    let extension = ResolvedName::Extension {
        receiver: owner,
        member_index: 3,
    };
    let member = ResolvedName::Member {
        owner,
        member_index: 3,
    };
    assert_eq!(declaration(&extension), member);
    assert_eq!(declaration(&member), member);
    assert_eq!(declaration(&ResolvedName::Error), ResolvedName::Error);
}

#[test]
fn capture_class_extraction_deduplicates_intersection_members_in_order() {
    let (fixture, file) = kotlin("fun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let a = applied(db, nominal(db, "p", "A"), &[]);
    let b = applied(db, nominal(db, "p", "B"), &[]);
    let intersection = Type::new(
        db,
        TypeKind::Intersection(Box::new([a, b, a, Type::new_error(db)])),
        Nullability::NotNull,
    );
    assert_eq!(captured_bound_classes(&ctx, intersection), vec![a, b]);
}

#[test]
fn written_argument_names_belong_only_to_call_nodes() {
    let (fixture, file) = kotlin("fun f() { g(1, count = 2) }");
    let ctx = context(fixture.db(), file, 0, 0);
    let call = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Call { .. }))
        .unwrap()
        .0;
    let literal = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Literal(_)))
        .unwrap()
        .0;
    let names = call_arg_names(&ctx, call);
    assert_eq!(names.len(), 2);
    assert_eq!(names[0], None);
    assert_eq!(names[1].as_deref(), Some("count"));
    assert!(call_arg_names(&ctx, literal).is_empty());
}

#[test]
fn written_and_synthetic_convention_calls_are_distinguished_by_source() {
    use vlie_name_resolution::ConventionName;
    let (fixture, file) = kotlin("fun f(xs: Iterable<Int>) { for (x in xs) {} ; xs.iterator() }");
    let ctx = context(fixture.db(), file, 0, 0);
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Call {
                method_name, args, ..
            } if method_name.as_str() == "iterator" => Some((id, args)),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 2);
    let synthetic: Vec<_> = calls
        .iter()
        .filter(|(id, args)| is_synthetic_iterator_call(&ctx, *id, "iterator", args))
        .collect();
    assert_eq!(synthetic.len(), 1);
    let id = synthetic[0].0;
    assert!(!is_synthetic_iterator_step_call(
        &ctx,
        id,
        "iterator",
        &[],
        ConventionName::Next
    ));
    assert!(!is_synthetic_iterator_call(&ctx, id, "iterator", &[id]));
    assert!(!is_synthetic_iterator_call(&ctx, id, "next", &[]));
    let written = calls.iter().find(|(other, _)| *other != id).unwrap().0;
    assert!(is_written_receiver_call(&ctx, written));
    assert!(!is_written_receiver_call(&ctx, id));
}

#[test]
fn trailing_lambda_targets_last_parameter_not_next_positional_slot() {
    use vlie_item_tree::LastArgument;
    let (fixture, file) = kotlin("fun f() { consume(1) { 2 }; consume(1, { 2 }) }");
    let ctx = context(fixture.db(), file, 0, 0);
    let modes: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Call { method_name, .. } if method_name.as_str() == "consume" => {
                Some(last_argument_of(&ctx, id))
            }
            _ => None,
        })
        .collect();
    assert_eq!(modes.len(), 2);
    assert!(modes.contains(&LastArgument::ToLastParameter));
    assert!(modes.contains(&LastArgument::InOrder));
}

#[test]
fn instantiated_parameters_substitute_only_the_target_method_owner() {
    use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
    let (fixture, file) = kotlin("fun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let owner = nominal(db, "p", "Method");
    let other = nominal(db, "p", "Other");
    let formal = placeholder(db, owner, 0);
    let unrelated = placeholder(db, other, 0);
    let solved = ctx.unit_type();
    let params = vec![formal, unrelated];
    let instantiation = (owner, vec![solved]);
    assert_eq!(
        instantiated_parameters(&ctx, Some(owner), params.clone(), Some(&instantiation)),
        vec![solved, unrelated]
    );
    assert_eq!(
        instantiated_parameters(&ctx, Some(other), params.clone(), Some(&instantiation)),
        params
    );
    assert_eq!(
        instantiated_parameters(&ctx, None, params.clone(), None),
        params
    );
}

#[test]
fn kotlin_invoke_candidate_retains_receiver_and_records_effective_argument_types() {
    let (fixture, file) = kotlin("fun f() { value(1, 2, 3) }");
    let db = fixture.db();
    let mut ctx = context(db, file, 0, 0);
    let (call, args) = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call { args, .. } if args.len() == 3 => Some((id, args.to_vec())),
            _ => None,
        })
        .expect("argument call");
    let receiver = applied(db, nominal(db, "p", "Callable"), &[]);
    let first = ctx.value_type(vlie_type_model::PrimitiveType::Int);
    let elem = ctx.value_type(vlie_type_model::PrimitiveType::Long);
    let result = ctx.unit_type();
    let params = vec![first, elem];
    let mut candidate = function_invoke_candidate(&ctx, receiver, params.clone(), result);
    assert_eq!(candidate.method_name.as_str(), "invoke");
    assert_eq!(candidate.called_on, Some(receiver));
    assert_eq!(candidate.result.probe(), result);
    assert!(candidate.accessible);
    assert_eq!(candidate_vararg_element(&ctx, &candidate), None);
    candidate.varargs = true;
    assert_eq!(candidate_vararg_element(&ctx, &candidate), Some(elem));
    record_kotlin_argument_facts(&mut ctx, call, &candidate, &args, &params, Some(elem));
    assert_eq!(
        ctx.call_arg_targets.get(&call).unwrap(),
        &vec![(args[0], first), (args[1], elem), (args[2], elem)]
    );
}

#[test]
fn declared_extension_receiver_uses_source_imports_and_written_receiver() {
    let (fixture, file) = kotlin("package p\nclass R\nfun R.ext() {}\nfun plain() {}");
    let db = fixture.db();
    let ctx = context(db, file, 2, 0);
    let extension = ResolvedName::TopLevelFn {
        file,
        item_index: 1,
    };
    let (ty, imports) =
        declared_extension_receiver(&ctx, &extension).expect("written extension receiver");
    assert!(matches!(ty, vlie_item_tree::TypeRef::Named { name, .. } if name.as_str() == "R"));
    assert!(imports.is_some());
    assert!(
        declared_extension_receiver(
            &ctx,
            &ResolvedName::TopLevelFn {
                file,
                item_index: 2
            }
        )
        .is_none()
    );
    assert!(declared_extension_receiver(&ctx, &ResolvedName::Error).is_none());
    assert_eq!(from_package(&ctx), "p");
}

#[test]
fn member_convention_search_uses_declared_and_inherited_classes() {
    use vlie_name_resolution::ConventionName;
    let (fixture, file) = kotlin(
        "open class A { operator fun invoke() {} ; val f = 1 }\nclass B: A()\nclass C\nenum class E { One }\nfun test() {}",
    );
    let db = fixture.db();
    let ctx = context(db, file, 4, 0);
    let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).unwrap();
    assert!(declares_method_named(&ctx, id("A"), "invoke"));
    assert!(!declares_method_named(&ctx, id("A"), "f"));
    assert!(!declares_method_named(&ctx, id("B"), "invoke"));
    assert!(type_closure_declares_convention(
        &ctx,
        applied(db, id("B"), &[]),
        ConventionName::Invoke
    ));
    assert!(!type_closure_declares_convention(
        &ctx,
        applied(db, id("C"), &[]),
        ConventionName::Invoke
    ));
    assert!(is_enum(&ctx, applied(db, id("E"), &[])));
    assert!(!is_enum(&ctx, applied(db, id("C"), &[])));
    assert!(!is_anonymous_class(&ctx, applied(db, id("C"), &[])));
    assert!(!is_enum(&ctx, Type::new_error(db)));
    assert!(!is_anonymous_class(&ctx, Type::new_error(db)));
}

#[test]
fn extension_receiver_matches_generic_base_and_supertypes() {
    let (fixture, file) = kotlin("open class A<T>\nclass B: A<Int>()\nclass C\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 3, 0);
    let id = |name| vlie_declaration_index::resolve_type_id(db, "", name).unwrap();
    let formal = applied(db, id("A"), &[TypeArg::Invariant(Type::new_error(db))]);
    assert!(extension_receiver_matches(
        &ctx,
        applied(db, id("A"), &[TypeArg::Star]),
        formal
    ));
    assert!(extension_receiver_matches(
        &ctx,
        applied(db, id("B"), &[]),
        formal
    ));
    assert!(!extension_receiver_matches(
        &ctx,
        applied(db, id("C"), &[]),
        formal
    ));
    assert!(extension_receiver_matches(
        &ctx,
        applied(db, id("C"), &[]),
        Type::new_error(db)
    ));
}

#[test]
fn displayable_errors_erase_nominal_arguments_but_not_unresolved_kind() {
    use vlie_type_model::{InferVarFlavour, InferVarId};
    let (fixture, file) = kotlin("class Box<T>\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let box_id = vlie_declaration_index::resolve_type_id(db, "", "Box").unwrap();
    let value = ctx.unit_type();
    let known = applied(db, box_id, &[TypeArg::Invariant(value)]);
    let erroneous = applied(db, box_id, &[TypeArg::Invariant(Type::new_error(db))]);
    assert_eq!(displayable_type_or_erased(&ctx, known), Some(known));
    let erased = displayable_type_or_erased(&ctx, erroneous).expect("base is printable");
    assert!(matches!(erased.kind(db), TypeKind::Applied { base, .. } if *base == box_id));
    assert!(!erased.has_error(db));
    assert_eq!(displayable_type_or_erased(&ctx, Type::new_error(db)), None);
    let variable = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(0),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    assert_eq!(displayable_type_or_erased(&ctx, variable), None);
}

#[test]
fn subtree_walk_visits_nested_operand_ids_once() {
    use crate::fixture::exprs;
    let (fixture, file) = kotlin("fun f() = g(h(1), 2)");
    let ctx = context(fixture.db(), file, 0, 0);
    let root = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call { method_name, .. } if method_name.as_str() == "g" => Some(id),
            _ => None,
        })
        .unwrap();
    let all = exprs_in_subtree(&ctx.bwsm.body, root);
    assert_eq!(all[0], root);
    let leaves = exprs(&ctx, |e| matches!(e, Expr::Literal(_)));
    assert!(leaves.iter().all(|id| all.contains(id)));
    assert_eq!(
        all.len(),
        all.iter().collect::<rustc_hash::FxHashSet<_>>().len()
    );
}

#[test]
fn source_operator_syntax_and_synthesized_destructuring_are_distinct() {
    let (fixture, file) =
        kotlin("fun f(p: P) { val (a, b) = p; p.component1(); p[1, 2]; p combine 2 }");
    let ctx = context(fixture.db(), file, 0, 0);
    let mut synthetic = 0;
    let mut index = 0;
    let mut infix = 0;
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        if let Expr::Call {
            method_name, args, ..
        } = expr
        {
            if is_synthetic_componentn_call(&ctx, id, method_name, args) {
                synthetic += 1;
                assert!(!is_synthetic_componentn_call(&ctx, id, "component", args));
                assert!(!is_synthetic_componentn_call(&ctx, id, "componentX", args));
                assert!(!is_synthetic_componentn_call(&ctx, id, method_name, &[id]));
            }
            index += usize::from(is_index_call(&ctx, id));
            infix += usize::from(is_infix_call_expr(&ctx, id));
        }
    }
    assert_eq!((synthetic, index, infix), (2, 1, 1));
}

#[test]
fn java_reference_conditional_requires_mixed_or_reference_operand_types() {
    use crate::fixture::{exprs, java};
    use vlie_type_model::PrimitiveType;
    let (fixture, file) = java("class X { int f(boolean b) { return b ? 1 : 2; } }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let id = exprs(&ctx, |e| matches!(e, Expr::If { .. }))[0];
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    let boolean = Type::new_primitive(db, PrimitiveType::Boolean);
    let object = applied(db, nominal(db, "java.lang", "Object"), &[]);
    assert!(!is_reference_conditional(&ctx, &[(id, int), (id, long)]));
    assert!(!is_reference_conditional(
        &ctx,
        &[(id, boolean), (id, boolean)]
    ));
    assert!(is_reference_conditional(&ctx, &[(id, boolean), (id, int)]));
    assert!(is_reference_conditional(
        &ctx,
        &[(id, object), (id, object)]
    ));
    assert!(is_reference_conditional(&ctx, &[(id, object), (id, int)]));
}

#[test]
fn local_function_lookup_distinguishes_declared_function_and_function_value() {
    let (fixture, file) =
        kotlin("fun f() { fun local() {} ; val value = { 1 }; local(); value() }");
    let ctx = context(fixture.db(), file, 0, 0);
    let mut found = 0;
    for (binding, _) in ctx.bwsm.body.bindings.iter() {
        let declared = is_local_function_declaration(&ctx, &ResolvedName::Local(binding));
        assert_eq!(local_function(&ctx.bwsm, binding).is_some(), declared);
        assert_eq!(
            is_local_function_declaration(
                &ctx,
                &ResolvedName::Captured {
                    owner: ctx.func,
                    binding
                }
            ),
            declared
        );
        found += usize::from(declared);
    }
    assert_eq!(found, 1);
    assert!(!is_local_function_declaration(&ctx, &ResolvedName::Error));
}

#[test]
fn package_segments_follow_dotted_paths_and_reject_nonpath_receivers() {
    use crate::fixture::java;
    let (fixture, file) = java("class X { void f() { p.q.R.g(); (1).toString(); } }");
    let ctx = context(fixture.db(), file, 0, 0);
    let calls = crate::fixture::exprs(&ctx, |e| matches!(e, Expr::Call { .. }));
    for id in calls {
        let Expr::Call {
            receiver: Some(receiver),
            method_name,
            ..
        } = &ctx.bwsm.body.exprs[id]
        else {
            continue;
        };
        if method_name.as_str() == "g" {
            assert_eq!(package_segments(&ctx, *receiver), Some(vec!["p", "q", "R"]));
        } else {
            assert_eq!(package_segments(&ctx, *receiver), None);
        }
    }
    assert_eq!(from_package(&ctx), "");
}

#[test]
fn overriders_precede_their_ancestor_without_moving_unrelated_methods() {
    let (fixture, file) = kotlin(
        "open class A { open fun f() {} }\nclass B: A() { override fun f() {} }\nclass Unrelated\nfun test() {}",
    );
    let db = fixture.db();
    let ctx = context(db, file, 3, 0);
    let ty = |name| {
        applied(
            db,
            vlie_declaration_index::resolve_type_id(db, "", name).unwrap(),
            &[],
        )
    };
    let a = ty("A");
    let b = ty("B");
    let unrelated = ty("Unrelated");
    assert_eq!(
        overriders_first(&ctx, &[a, b, unrelated], &|id| declares_method_named(
            &ctx, id, "f"
        )),
        vec![b, a, unrelated]
    );
    assert_eq!(
        overriders_first(&ctx, &[a, b, unrelated], &|_| false),
        vec![a, b, unrelated]
    );
    assert_eq!(overriders_first(&ctx, &[b, a], &|_| true), vec![b, a]);
}

#[test]
fn generic_class_identity_preserves_enclosing_type_and_nullability() {
    use vlie_inference_receiver_lookup::java_invocation_parts::placeholder;
    let (fixture, file) = kotlin("class Box<T, U>\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "Box").unwrap();
    let ty = applied(
        db,
        owner,
        &[TypeArg::Star, TypeArg::Covariant(ctx.unit_type())],
    )
    .or_null(db);
    let result = with_own_type_params(&ctx, ty);
    assert_eq!(
        result,
        applied(
            db,
            owner,
            &[
                TypeArg::Invariant(placeholder(db, owner, 0)),
                TypeArg::Invariant(placeholder(db, owner, 1))
            ]
        )
        .or_null(db)
    );
    assert_eq!(with_own_type_params(&ctx, ctx.unit_type()), ctx.unit_type());
}

#[test]
fn type_parameter_member_bounds_follow_written_bound_chain() {
    use crate::fixture::java;
    let (fixture, file) = java("interface I {} class C<A extends B, B extends I> { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let class = vlie_declaration_index::resolve_type_id(db, "", "C").unwrap();
    let i = vlie_declaration_index::resolve_type_id(db, "", "I").unwrap();
    assert!(
        type_param_member_bounds(&ctx, class, 0)
            .iter()
            .any(|ty| matches!(ty.kind(db), TypeKind::Applied { base, .. } if *base == i))
    );
    assert!(
        type_param_member_bounds(&ctx, class, 1)
            .iter()
            .any(|ty| matches!(ty.kind(db), TypeKind::Applied { base, .. } if *base == i))
    );
}
