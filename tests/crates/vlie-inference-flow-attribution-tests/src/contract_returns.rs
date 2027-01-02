// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::Expr;
use vlie_inference_context::context::CallContractNarrowings;
use vlie_inference_contract_attribution_kotlin::contracts::ContractSource;
use vlie_inference_flow_attribution::contract_returns::{
    apply_getter_contracts, apply_return_contracts,
};
use vlie_inference_flow_facts::{Narrowing, VariableImplications};
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::{InferenceWalk, TestDb};

use crate::fixture::{context, expr, local};

#[test]
fn unconditional_contract_maps_named_arguments_before_applying_facts() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        r#"
        import kotlin.contracts.*
        fun guard(a: String?, b: String?) {
            contract { returns() implies (a != null && b == null) }
        }
        fun f(x: String?, y: String?) = guard(b = x, a = y)
    "#,
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "guard"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 0,
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert!(
        ctx.refinements
            .facts()
            .any(|fact| fact == (local(&ctx, "x"), Narrowing::Null))
    );
    assert!(
        ctx.refinements
            .facts()
            .any(|fact| fact == (local(&ctx, "y"), Narrowing::NotNull))
    );
    assert!(!ctx.call_contract_narrowings.contains_key(&call));
}

#[test]
fn conditional_contracts_are_recorded_without_narrowing_before_result_is_known() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        r#"
        import kotlin.contracts.*
        fun guard(a: String?): Boolean? {
            contract {
                returns(true) implies (a != null)
                returns(false) implies (a == null)
                returns(null) implies (a == null)
                returnsNotNull() implies (a != null)
            }
            return null
        }
        fun f(x: String?) = guard(x)
    "#,
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "guard"),
    );
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 0,
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert!(!ctx.refinements.has_narrowing(&local(&ctx, "x")));
    let facts = ctx
        .call_contract_narrowings
        .get(&call)
        .expect("conditional facts");
    let x = local(&ctx, "x");
    assert_eq!(facts.on_true, [(x.clone(), Narrowing::NotNull)]);
    assert_eq!(facts.on_false, [(x.clone(), Narrowing::Null)]);
    assert_eq!(facts.on_null, [(x.clone(), Narrowing::Null)]);
    assert_eq!(facts.on_not_null, [(x, Narrowing::NotNull)]);
}

#[test]
fn unresolved_calls_and_calls_without_contracts_leave_facts_unchanged() {
    let (mut fixture, sf) =
        TestDb::single_kotlin("fun guard(a: String?) {}\nfun f(x: String?) = guard(x)");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let call = expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert!(ctx.call_contract_narrowings.is_empty());
    assert!(!ctx.refinements.has_narrowing(&local(&ctx, "x")));
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 0,
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert!(ctx.call_contract_narrowings.is_empty());
    assert!(!ctx.refinements.has_narrowing(&local(&ctx, "x")));
}

#[test]
fn invalid_argument_mapping_does_not_apply_selected_contract() {
    let (mut fixture, sf) = TestDb::single_kotlin(
        r#"import kotlin.contracts.*
        fun guard(a: String?) { contract { returns() implies (a != null) } }
        fun f(x: String?) = guard(unknown = x)"#,
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn { file: ctx.file, item_index: 0 },
    );
    let x = local(&ctx, "x");
    ctx.refinements.narrow_target(&x, Narrowing::Null);
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert_eq!(ctx.refinements.facts().collect::<Vec<_>>(), [(x, Narrowing::Null)]);
    assert!(!ctx.call_contract_narrowings.contains_key(&call));
}

#[test]
fn getter_contracts_cannot_refine_the_target_of_an_assignment() {
    let (mut fixture, sf) =
        TestDb::single_kotlin("class C(var p: String?)\nfun f(x: C) { x.p = null }");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let assignment = expr(&ctx, |e| matches!(e, Expr::Assign { .. }));
    let Expr::Assign { target, .. } = ctx.bwsm.body.exprs[assignment] else {
        panic!("assignment");
    };
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[target] else {
        panic!("field");
    };
    ctx.call_contract_narrowings.insert(
        target,
        CallContractNarrowings {
            on_true: vec![(local(&ctx, "x"), Narrowing::NotNull)],
            ..CallContractNarrowings::default()
        },
    );
    let source = ContractSource::TopLevel {
        file: ctx.file,
        item_index: 1,
    };
    apply_getter_contracts::<InferenceWalk>(&mut ctx, target, receiver, source);
    assert!(!ctx.call_contract_narrowings.contains_key(&target));
    assert!(!ctx.refinements.has_narrowing(&local(&ctx, "x")));
}

#[test]
fn reified_contract_type_uses_explicit_or_solved_type_arguments_and_never_leaks_callee_parameter() {
    use vlie_type_model::{Nullability, Type};

    let (mut fixture, sf) = TestDb::single_kotlin(
        r#"
        import kotlin.contracts.*
        class C
        inline fun <reified T> check(x: Any?): Boolean {
            contract { returns(true) implies (x is T) }
            return x is T
        }
        fun f(x: Any?) = check<C>(x)
    "#,
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 2);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "check"),
    );
    let Expr::Call {
        args, type_args, ..
    } = &ctx.bwsm.body.exprs[call]
    else {
        panic!("call");
    };
    let args = args.clone();
    let type_args = type_args.clone();
    let x = local(&ctx, "x");
    let ty = crate::fixture::named(&ctx, "", "C", Nullability::NotNull);
    let any = crate::fixture::named(&ctx, "kotlin", "Any", Nullability::Nullable);
    crate::fixture::record(&mut ctx, args[0], any);
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 1,
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert!(!ctx.call_contract_narrowings.contains_key(&call));
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &type_args);
    assert_eq!(
        ctx.call_contract_narrowings
            .get(&call)
            .expect("explicit argument")
            .on_true,
        [(x.clone(), Narrowing::IsType(ty))]
    );
    ctx.call_contract_narrowings.remove(&call);
    let owner = vlie_declaration_index::source_method_type_param_owner(
        db,
        ctx.file,
        &vlie_declaration_types::ItemLoc::top_level(1),
        0,
        "check",
    );
    ctx.in_progress
        .method_type_args
        .insert(call, (owner, vec![ty]));
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert_eq!(
        ctx.call_contract_narrowings
            .get(&call)
            .expect("solved argument")
            .on_true,
        [(x.clone(), Narrowing::IsType(ty))]
    );
    ctx.call_contract_narrowings.remove(&call);
    ctx.in_progress
        .method_type_args
        .insert(call, (owner, vec![Type::new_error(db)]));
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert!(!ctx.call_contract_narrowings.contains_key(&call));
}

#[test]
fn member_getter_contract_tracks_the_receiver_instead_of_the_read_value() {
    use vlie_type_model::{Nullability, TypeKind};

    let (mut fixture, sf) = TestDb::single_kotlin(
        r#"
        import kotlin.contracts.*
        open class Parent {
            val verified: Boolean
                get() {
                    contract { returns(true) implies (this@Parent is Child) }
                    return this is Child
                }
        }
        class Child: Parent()
        fun f(x: Parent) = x.verified
    "#,
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 2);
    let read = expr(
        &ctx,
        |e| matches!(e, Expr::FieldAccess { name, .. } if name == "verified"),
    );
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[read] else {
        panic!("property read");
    };
    let parent = crate::fixture::named(&ctx, "", "Parent", Nullability::NotNull);
    let child = crate::fixture::named(&ctx, "", "Child", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = parent.kind(db) else {
        panic!("class");
    };
    let owner = *owner;
    let member_index = ctx
        .type_decl(owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "verified")
        .expect("member")
        .member_index;
    crate::fixture::record(&mut ctx, receiver, parent);
    let source = ContractSource::Getter {
        owner,
        member_index,
        receiver: parent,
        dispatch: Some(parent),
    };
    apply_getter_contracts::<InferenceWalk>(&mut ctx, read, receiver, source);
    assert_eq!(
        ctx.call_contract_narrowings
            .get(&read)
            .expect("getter contract")
            .on_true,
        [(local(&ctx, "x"), Narrowing::IsType(child))]
    );
    assert!(!ctx.refinements.has_narrowing(&local(&ctx, "x")));
}

#[test]
fn contract_conclusions_keep_conjunctions_and_negated_disjunctions_with_argument_facts() {
    use vlie_inference_flow_attribution::refinements_conditions::extract_narrowings;

    let (mut fixture, sf) = TestDb::single_kotlin(
        r#"
        import kotlin.contracts.*
        fun guard(a: String?, b: String?, condition: Boolean): Boolean {
            contract {
                returns(true) implies (!(a == null || b == null) && condition)
                returns(false) implies (a == null || b == null)
            }
            return false
        }
        fun f(x: String?, y: String?, z: String?) = guard(x, y, z != null)
    "#,
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let call = ctx.bwsm.body.body_expr.unwrap();
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 0,
        },
    );
    InferenceWalk::with_narrowings_of(
        |ctx, condition| extract_narrowings::<InferenceWalk>(ctx, condition, |_| None),
        || apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]),
    );
    let facts = ctx
        .call_contract_narrowings
        .get(&call)
        .expect("conditional facts");
    assert_eq!(
        facts.on_true,
        [
            (local(&ctx, "x"), Narrowing::NotNull),
            (local(&ctx, "y"), Narrowing::NotNull),
            (local(&ctx, "z"), Narrowing::NotNull),
        ]
    );
    assert!(facts.on_false.is_empty());
    assert!(!ctx.refinements.has_narrowing(&local(&ctx, "z")));
}

#[test]
fn member_contract_substitutes_class_arguments_and_rejects_unresolved_owner_parameter() {
    use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

    let (mut fixture, sf) = TestDb::single_kotlin(
        r#"
        import kotlin.contracts.*
        class Payload
        open class Box<T> {
            fun isLeaf(): Boolean {
                contract {
                    returns(true) implies (this@Box is Leaf<T>)
                    returns(false) implies (this@Box !is Leaf<T>)
                }
                return this is Leaf<*>
            }
        }
        class Leaf<T>: Box<T>()
        class PayloadBox: Box<Payload>()
        fun f(b: Box<Payload>) = b.isLeaf()
    "#,
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 4);
    let read = ctx.bwsm.body.body_expr.unwrap();
    let Expr::Call {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[read]
    else {
        panic!("call");
    };
    let box_ty = crate::fixture::named(&ctx, "", "Box", Nullability::NotNull);
    let leaf_ty = crate::fixture::named(&ctx, "", "Leaf", Nullability::NotNull);
    let payload = crate::fixture::named(&ctx, "", "Payload", Nullability::NotNull);
    let inherited = crate::fixture::named(&ctx, "", "PayloadBox", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = box_ty.kind(db) else {
        panic!("class");
    };
    let TypeKind::Applied { base: leaf, .. } = leaf_ty.kind(db) else {
        panic!("class");
    };
    let owner = *owner;
    let applied = |base| {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                outer: None,
                args: Box::new([TypeArg::Invariant(payload)]),
            },
            Nullability::NotNull,
        )
    };
    let member = ctx
        .type_decl(owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "isLeaf")
        .expect("method")
        .member_index;
    ctx.in_progress
        .call_resolutions
        .insert(read, Some((owner, member)));
    ctx.in_progress.path_resolutions.insert(
        read,
        ResolvedName::Member {
            owner,
            member_index: member,
        },
    );
    let effects = vlie_inference_contract_attribution_kotlin::contracts::contract_effects(
        &ctx,
        &ContractSource::Member {
            owner,
            member_index: member,
        },
    );
    assert_eq!(effects.len(), 2, "{effects:?}");
    crate::fixture::record(&mut ctx, receiver, Type::new_error(db));
    apply_return_contracts::<InferenceWalk>(&mut ctx, read, Some(receiver), &[], &[]);
    assert!(!ctx.call_contract_narrowings.contains_key(&read));
    for receiver_type in [applied(owner), inherited] {
        crate::fixture::record(&mut ctx, receiver, receiver_type);
        apply_return_contracts::<InferenceWalk>(&mut ctx, read, Some(receiver), &[], &[]);
        let facts = ctx.call_contract_narrowings.get(&read).unwrap_or_else(|| {
            panic!(
                "missing substituted contract for {:?}; effects: {effects:?}",
                receiver_type.kind(db)
            )
        });
        assert_eq!(
            facts.on_true,
            [(local(&ctx, "b"), Narrowing::IsType(applied(*leaf)))]
        );
        assert_eq!(
            facts.on_false,
            [(local(&ctx, "b"), Narrowing::IsNotType(applied(*leaf)))]
        );
    }
}

#[test]
fn implicit_extension_receiver_contract_proves_null_and_type_outcomes_for_its_place() {
    use vlie_hir_queries::PropertyReceiver;
    use vlie_inference_flow_attribution::refinements_conditions::extract_narrowings;
    use vlie_inference_flow_facts::NarrowTarget;
    use vlie_type_model::Nullability;

    let source = r#"
        import kotlin.contracts.*
        open class Base
        class Sub: Base()
        fun Base?.check(): Boolean {
            contract {
                returns(true) implies (this@check != null && this@check is Sub)
                returns(false) implies (this@check == null && this@check !is Sub)
            }
            return this is Sub
        }
        fun Base?.consume(other: Base?): Boolean {
            val self = this
            return check()
        }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 3);
    let call = expr(
        &ctx,
        |e| matches!(e, Expr::Call { receiver: None, method_name, .. } if method_name == "check"),
    );
    let receiver = NarrowTarget::Receiver(PropertyReceiver::Extension(ctx.func));
    let copied = local(&ctx, "self");
    let other = local(&ctx, "other");
    let sub = crate::fixture::named(&ctx, "", "Sub", Nullability::NotNull);
    ctx.refinements.alias(&copied, &receiver);
    assert_eq!(ctx.refinements.representative(&copied), receiver);
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::TopLevelFn {
            file: ctx.file,
            item_index: 2,
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &[], &[]);
    let conditional = ctx
        .call_contract_narrowings
        .get(&call)
        .expect("implicit receiver facts");
    assert_eq!(
        conditional.on_true,
        [
            (receiver.clone(), Narrowing::NotNull),
            (receiver.clone(), Narrowing::IsType(sub))
        ]
    );
    assert_eq!(
        conditional.on_false,
        [
            (receiver.clone(), Narrowing::Null),
            (receiver.clone(), Narrowing::IsNotType(sub))
        ]
    );
    let (positive, negative) = extract_narrowings::<InferenceWalk>(&ctx, call, |_| None);
    assert_eq!(positive, conditional.on_true);
    assert_eq!(negative, conditional.on_false);
    assert!(!ctx.refinements.has_narrowing(&receiver));
    assert!(!ctx.refinements.has_narrowing(&other));
    let facade = vlie_declaration_index::source_facade(db, sf).expect("facade");
    let member_index = ctx.type_decl(facade).members(db).iter().find(|m| m.name.as_str() == "check").expect("extension").member_index;
    ctx.call_contract_narrowings.remove(&call);
    ctx.in_progress.path_resolutions.insert(call, ResolvedName::Extension { receiver: facade, member_index });
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &[], &[]);
    let conditional = ctx.call_contract_narrowings.get(&call).expect("extension-path facts");
    assert_eq!(conditional.on_true, [(receiver.clone(), Narrowing::NotNull), (receiver, Narrowing::IsType(sub))]);
}

#[test]
fn implicit_dispatch_receiver_contract_uses_selected_receiver_and_does_not_narrow_argument() {
    use vlie_hir_queries::PropertyReceiver;
    use vlie_inference_flow_facts::NarrowTarget;
    use vlie_type_model::{Nullability, TypeKind};

    let source = r#"
        import kotlin.contracts.*
        open class Base {
            fun check(): Boolean {
                contract {
                    returns(true) implies (this@Base is Sub)
                    returns(false) implies (this@Base !is Sub)
                }
                return this is Sub
            }
            fun consume(other: Base): Boolean = check()
        }
        class Sub: Base()
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let func = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|func| {
            func.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "consume")
        })
        .expect("member function");
    let mut ctx = vlie_test_mocks::inference::context_for_function(db, sf, func);
    let call = ctx.bwsm.body.body_expr.expect("receiverless call");
    let base = crate::fixture::named(&ctx, "", "Base", Nullability::NotNull);
    let sub = crate::fixture::named(&ctx, "", "Sub", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = base.kind(db) else {
        panic!("dispatch owner");
    };
    let member_index = ctx
        .type_decl(*owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "check")
        .expect("selected member")
        .member_index;
    let receiver = NarrowTarget::Receiver(PropertyReceiver::Dispatch(*owner));
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::Member {
            owner: *owner,
            member_index,
        },
    );
    ctx.in_progress
        .call_resolutions
        .insert(call, Some((*owner, member_index)));
    // A selected bare member has its actual dispatch type recorded by
    // normal attribution, which must match a real receiver in the tower.
    ctx.in_progress.dispatch_receiver_types.insert(call, base);
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &[], &[]);
    let facts = ctx
        .call_contract_narrowings
        .get(&call)
        .expect("dispatch receiver facts");
    assert_eq!(facts.on_true, [(receiver.clone(), Narrowing::IsType(sub))]);
    assert_eq!(
        facts.on_false,
        [(receiver.clone(), Narrowing::IsNotType(sub))]
    );
    assert!(!ctx.refinements.has_narrowing(&receiver));
    assert!(!ctx.refinements.has_narrowing(&local(&ctx, "other")));
}

#[test]
fn generic_extension_getter_substitutes_receiver_arguments_and_clears_failed_reapplication() {
    use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

    let source = r#"
        import kotlin.contracts.*
        class Payload
        open class Box<T>
        class Leaf<T>: Box<T>()
        val <T> Box<T>.isLeaf: Boolean
            get() {
                contract { returns(true) implies (this@isLeaf is Leaf<T>) }
                return this is Leaf<*>
            }
        fun f(b: Box<Payload>) = b.isLeaf
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 4);
    let read = ctx.bwsm.body.body_expr.expect("extension getter");
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[read] else {
        panic!("getter");
    };
    let box_ty = crate::fixture::named(&ctx, "", "Box", Nullability::NotNull);
    let leaf_ty = crate::fixture::named(&ctx, "", "Leaf", Nullability::NotNull);
    let payload = crate::fixture::named(&ctx, "", "Payload", Nullability::NotNull);
    let TypeKind::Applied { base: box_id, .. } = box_ty.kind(db) else {
        panic!("Box");
    };
    let TypeKind::Applied { base: leaf_id, .. } = leaf_ty.kind(db) else {
        panic!("Leaf");
    };
    let applied = |base| {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                outer: None,
                args: Box::new([TypeArg::Invariant(payload)]),
            },
            Nullability::NotNull,
        )
    };
    let receiver_type = applied(*box_id);
    let owner = vlie_declaration_index::source_facade(db, sf).expect("property facade");
    let member_index = ctx
        .type_decl(owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "isLeaf")
        .expect("extension property")
        .member_index;
    ctx.in_progress.path_resolutions.insert(
        read,
        ResolvedName::Member {
            owner,
            member_index,
        },
    );
    crate::fixture::record(&mut ctx, receiver, receiver_type);
    let selected = ContractSource::Getter {
        owner,
        member_index,
        receiver: receiver_type,
        dispatch: None,
    };
    apply_getter_contracts::<InferenceWalk>(&mut ctx, read, receiver, selected);
    let facts = ctx
        .call_contract_narrowings
        .get(&read)
        .expect("generic getter contract");
    assert_eq!(
        facts.on_true,
        [(local(&ctx, "b"), Narrowing::IsType(applied(*leaf_id)))]
    );
    assert!(facts.on_false.is_empty());
    assert!(!ctx.refinements.has_narrowing(&local(&ctx, "b")));

    let rejected = ContractSource::Getter {
        owner,
        member_index,
        receiver: payload,
        dispatch: None,
    };
    crate::fixture::record(&mut ctx, receiver, payload);
    apply_getter_contracts::<InferenceWalk>(&mut ctx, read, receiver, rejected);
    assert!(!ctx.call_contract_narrowings.contains_key(&read));
}

#[test]
fn facade_contract_uses_default_parameter_mapping_and_boolean_argument_negation() {
    use vlie_inference_flow_attribution::refinements_conditions::extract_narrowings;

    let source = r#"
        import kotlin.contracts.*
        fun probe(condition: Boolean, spare: String? = null): Boolean {
            contract {
                returns(true) implies (condition && spare != null)
                returns(false) implies !condition
            }
            return condition
        }
        fun f(x: String?) = probe(x != null)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    let owner = vlie_declaration_index::source_facade(db, sf).expect("function facade");
    ctx.in_progress
        .call_resolutions
        .insert(call, Some((owner, 0)));
    InferenceWalk::with_narrowings_of(
        |ctx, condition| extract_narrowings::<InferenceWalk>(ctx, condition, |_| None),
        || apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]),
    );
    let facts = ctx
        .call_contract_narrowings
        .get(&call)
        .expect("mapped contract facts");
    assert_eq!(facts.on_true, [(local(&ctx, "x"), Narrowing::NotNull)]);
    assert_eq!(facts.on_false, [(local(&ctx, "x"), Narrowing::Null)]);
    assert!(!ctx.refinements.has_narrowing(&local(&ctx, "x")));
}

#[test]
fn null_return_contract_transfers_local_and_argument_null_implications() {
    let source = r#"
        import kotlin.contracts.*
        fun guard(a: String?): Boolean {
            contract { returns(true) implies (a == null) }
            return a == null
        }
        fun f(x: String?, y: String?, z: String?) = guard(x)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 1);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    let x = local(&ctx, "x");
    let y = local(&ctx, "y");
    let z = local(&ctx, "z");
    let binding = crate::fixture::binding(&ctx, "x");
    ctx.refinements.record_implications(binding, VariableImplications {
        on_null: vec![(y.clone(), Narrowing::Null)],
        ..Default::default()
    });
    ctx.call_contract_narrowings.insert(args[0], CallContractNarrowings {
        on_null: vec![(z.clone(), Narrowing::Null)],
        ..Default::default()
    });
    ctx.in_progress.path_resolutions.insert(call, ResolvedName::TopLevelFn {
        file: ctx.file, item_index: 0,
    });
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    let facts = ctx.call_contract_narrowings.get(&call).expect("conditional facts");
    assert_eq!(facts.on_true, [(y, Narrowing::Null), (x, Narrowing::Null), (z, Narrowing::Null)]);
    assert!(facts.on_false.is_empty());
}

#[test]
fn invocation_only_and_mixed_contracts_apply_only_return_effects() {
    for mixed in [false, true] {
        let extra = if mixed { "; returns() implies (x != null)" } else { "" };
        let source = format!(r#"
            import kotlin.contracts.*
            inline fun guard(x: String?, block: () -> Unit) {{
                contract {{ callsInPlace(block, InvocationKind.EXACTLY_ONCE){extra} }}
                block()
            }}
            fun f(a: String?) = guard(a) {{}}
        "#);
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let mut ctx = context(fixture.db(), sf, 1);
        let call = ctx.bwsm.body.body_expr.expect("call");
        let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else { panic!("call"); };
        let args = args.clone();
        ctx.in_progress.path_resolutions.insert(call, ResolvedName::TopLevelFn {
            file: ctx.file, item_index: 0,
        });
        let a = local(&ctx, "a");
        apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
        let expected = mixed.then_some((a, Narrowing::NotNull)).into_iter().collect::<Vec<_>>();
        assert_eq!(ctx.refinements.facts().collect::<Vec<_>>(), expected, "mixed={mixed}");
        assert!(ctx.call_contract_narrowings.is_empty(), "mixed={mixed}");
    }
}

#[test]
fn selected_member_path_maps_value_parameters_and_negated_conjunction_proves_nothing() {
    let source = r#"
        import kotlin.contracts.*
        class C {
            fun probe(a: String?, b: String?): Boolean {
                contract { returns(true) implies !(a != null && b != null)
                           returns(false) implies (a != null && b != null) }
                return true
            }
        }
        fun f(c: C, x: String?, y: String?) = c.probe(b = x, a = y)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, receiver, .. } = &ctx.bwsm.body.exprs[call] else { panic!("call"); };
    let args = args.clone();
    let receiver = *receiver;
    let ty = crate::fixture::named(&ctx, "", "C", vlie_type_model::Nullability::NotNull);
    let vlie_type_model::TypeKind::Applied { base: owner, .. } = ty.kind(db) else { panic!("class"); };
    let member_index = ctx.type_decl(*owner).members(db).iter().find(|m| m.name.as_str() == "probe").expect("member").member_index;
    ctx.in_progress.path_resolutions.insert(call, ResolvedName::Member { owner: *owner, member_index });
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, receiver, &args, &[]);
    let facts = ctx.call_contract_narrowings.get(&call).expect("contract");
    assert!(facts.on_true.is_empty());
    assert_eq!(facts.on_false, [(local(&ctx, "y"), Narrowing::NotNull), (local(&ctx, "x"), Narrowing::NotNull)]);
}

#[test]
fn facade_contract_uses_named_parameter_after_vararg_and_resolves_type_conclusion() {
    let source = r#"
        import kotlin.contracts.*
        fun guard(vararg numbers: Int, x: Any?) {
            contract { returns() implies (x is String) }
        }
        fun f(a: Any?) = guard(1, 2, x = a)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 1);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else { panic!("call"); };
    let args = args.clone();
    let owner = vlie_declaration_index::source_facade(db, sf).expect("facade");
    ctx.in_progress.call_resolutions.insert(call, Some((owner, 0)));
    let string = crate::fixture::named(&ctx, "kotlin", "String", vlie_type_model::Nullability::NotNull);
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert_eq!(ctx.refinements.facts().collect::<Vec<_>>(), [(local(&ctx, "a"), Narrowing::IsType(string))]);
    assert!(ctx.call_contract_narrowings.is_empty());
}

#[test]
fn java_call_does_not_apply_selected_kotlin_return_contract() {
    let (mut fixture, sf) = TestDb::single_java("class J { void f(String x) { guard(x); } }");
    let (_, contract_file) = fixture.add_kotlin(r#"
        import kotlin.contracts.*
        fun guard(a: String?) { contract { returns() implies (a != null) } }
    "#);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 0);
    let call = expr(&ctx, |e| matches!(e, Expr::Call { method_name, .. } if method_name == "guard"));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else { panic!("call"); };
    let args = args.clone();
    ctx.in_progress.path_resolutions.insert(call, ResolvedName::TopLevelFn { file: contract_file, item_index: 0 });
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    assert!(ctx.refinements.facts().next().is_none());
    assert!(ctx.call_contract_narrowings.is_empty());
}

#[test]
fn getter_contract_preserves_modeled_builtin_and_rejects_missing_class() {
    use vlie_type_model::Nullability;

    for (name, resolves) in [("String", true), ("Missing", false)] {
        let source = format!(r#"
            import kotlin.contracts.*
            val Any?.verified: Boolean
                get() {{ contract {{ returns(true) implies (this@verified is {name}) }}
                         return false }}
            fun f(x: Any?) = x.verified
        "#);
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 1);
        let read = ctx.bwsm.body.body_expr.expect("getter");
        let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[read] else { panic!("property read"); };
        let receiver_type = crate::fixture::named(&ctx, "kotlin", "Any", Nullability::Nullable);
        let owner = vlie_declaration_index::source_facade(db, sf).expect("facade");
        let member_index = ctx.type_decl(owner).members(db).iter().find(|m| m.name.as_str() == "verified").expect("getter").member_index;
        crate::fixture::record(&mut ctx, receiver, receiver_type);
        apply_getter_contracts::<InferenceWalk>(&mut ctx, read, receiver, ContractSource::Getter {
            owner, member_index, receiver: receiver_type, dispatch: None,
        });
        if resolves {
            let string = crate::fixture::named(&ctx, "kotlin", "String", Nullability::NotNull);
            let facts = ctx.call_contract_narrowings.get(&read).expect("contract");
            assert_eq!(facts.on_true, [(local(&ctx, "x"), Narrowing::IsType(string))], "{name}");
        } else {
            assert!(!ctx.call_contract_narrowings.contains_key(&read), "{name}");
        }
    }
}

#[test]
fn generic_member_getter_substitutes_class_type_arguments() {
    use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

    let source = r#"
        import kotlin.contracts.*
        class Payload
        open class Box<T> {
            val isLeaf: Boolean get() {
                contract { returns(true) implies (this@Box is Leaf<T>) }
                return this is Leaf<*>
            }
        }
        class Leaf<T>: Box<T>()
        fun f(b: Box<Payload>) = b.isLeaf
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 3);
    let read = ctx.bwsm.body.body_expr.expect("getter");
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[read] else { panic!("getter"); };
    let box_ty = crate::fixture::named(&ctx, "", "Box", Nullability::NotNull);
    let leaf_ty = crate::fixture::named(&ctx, "", "Leaf", Nullability::NotNull);
    let payload = crate::fixture::named(&ctx, "", "Payload", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = box_ty.kind(db) else { panic!("Box"); };
    let TypeKind::Applied { base: leaf, .. } = leaf_ty.kind(db) else { panic!("Leaf"); };
    let applied = |base| Type::new(db, TypeKind::Applied { base, outer: None,
        args: Box::new([TypeArg::Invariant(payload)]) }, Nullability::NotNull);
    let receiver_type = applied(*owner);
    let member_index = ctx.type_decl(*owner).members(db).iter().find(|m| m.name.as_str() == "isLeaf").expect("member").member_index;
    crate::fixture::record(&mut ctx, receiver, receiver_type);
    apply_getter_contracts::<InferenceWalk>(&mut ctx, read, receiver, ContractSource::Getter {
        owner: *owner, member_index, receiver: receiver_type, dispatch: None,
    });
    assert_eq!(ctx.call_contract_narrowings.get(&read).expect("contract").on_true,
        [(local(&ctx, "b"), Narrowing::IsType(applied(*leaf)))]);
}

#[test]
fn member_contract_substitutes_outer_receiver_arguments_or_rejects_leaked_parameter() {
    use vlie_salsa::{FqName, TypeId};
    use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

    let source = r#"
        import kotlin.contracts.*
        class Payload
        class Leaf<T>
        class Outer<T> {
            inner class Inner {
                fun check(x: Any?): Boolean {
                    contract { returns(true) implies (x is Leaf<T>) }
                    return false
                }
            }
        }
        fun f(i: Outer<Payload>.Inner, x: Any?) = i.check(x)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 3);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, receiver: Some(receiver), .. } = &ctx.bwsm.body.exprs[call] else { panic!("call"); };
    let args = args.clone();
    let receiver = *receiver;
    let outer_ty = crate::fixture::named(&ctx, "", "Outer", Nullability::NotNull);
    let leaf_ty = crate::fixture::named(&ctx, "", "Leaf", Nullability::NotNull);
    let payload = crate::fixture::named(&ctx, "", "Payload", Nullability::NotNull);
    let TypeKind::Applied { base: outer, .. } = outer_ty.kind(db) else { panic!("outer"); };
    let TypeKind::Applied { base: leaf, .. } = leaf_ty.kind(db) else { panic!("leaf"); };
    let inner = TypeId::new(db, outer.origin(db), FqName::from_segments("", &["Outer", "Inner"]));
    let applied = |base| Type::new(db, TypeKind::Applied { base, outer: None,
        args: Box::new([TypeArg::Invariant(payload)]) }, Nullability::NotNull);
    let member_index = ctx.type_decl(inner).members(db).iter().find(|m| m.name.as_str() == "check").expect("member").member_index;
    ctx.in_progress.call_resolutions.insert(call, Some((inner, member_index)));
    for (enclosing, resolves) in [(Some(applied(*outer)), true), (None, false)] {
        let ty = Type::new(db, TypeKind::Applied { base: inner, outer: enclosing, args: Box::new([]) }, Nullability::NotNull);
        crate::fixture::record(&mut ctx, receiver, ty);
        ctx.call_contract_narrowings.remove(&call);
        apply_return_contracts::<InferenceWalk>(&mut ctx, call, Some(receiver), &args, &[]);
        if resolves {
            assert_eq!(ctx.call_contract_narrowings.get(&call).expect("substituted outer parameter").on_true,
                [(local(&ctx, "x"), Narrowing::IsType(applied(*leaf)))]);
        } else {
            assert!(!ctx.call_contract_narrowings.contains_key(&call));
        }
    }
}
