// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{Expr, PropertyReceiver};
use vlie_inference_contract_attribution_kotlin::contracts::ContractSource;
use vlie_inference_flow_attribution::contract_returns::apply_return_contracts;
use vlie_inference_flow_attribution::refinements_conditions::extract_narrowings;
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{FqName, TypeId};
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::fixture::{context, expr, local};

#[test]
fn reified_contract_type_uses_explicit_or_solved_type_arguments_and_never_leaks_callee_parameter() {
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
fn member_contract_substitutes_class_arguments_and_rejects_unresolved_owner_parameter() {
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
        ctx.call_contract_narrowings.remove(&read);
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
    let member_index = ctx
        .type_decl(facade)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "check")
        .expect("extension")
        .member_index;
    ctx.call_contract_narrowings.remove(&call);
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::Extension {
            receiver: facade,
            member_index,
        },
    );
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &[], &[]);
    let conditional = ctx
        .call_contract_narrowings
        .get(&call)
        .expect("extension-path facts");
    assert_eq!(
        conditional.on_true,
        [
            (receiver.clone(), Narrowing::NotNull),
            (receiver, Narrowing::IsType(sub))
        ]
    );
}

#[test]
fn implicit_dispatch_receiver_contract_uses_selected_receiver_and_does_not_narrow_argument() {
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
fn member_contract_substitutes_outer_receiver_arguments_or_rejects_leaked_parameter() {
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
    let Expr::Call {
        args,
        receiver: Some(receiver),
        ..
    } = &ctx.bwsm.body.exprs[call]
    else {
        panic!("call");
    };
    let args = args.clone();
    let receiver = *receiver;
    let outer_ty = crate::fixture::named(&ctx, "", "Outer", Nullability::NotNull);
    let leaf_ty = crate::fixture::named(&ctx, "", "Leaf", Nullability::NotNull);
    let payload = crate::fixture::named(&ctx, "", "Payload", Nullability::NotNull);
    let TypeKind::Applied { base: outer, .. } = outer_ty.kind(db) else {
        panic!("outer");
    };
    let TypeKind::Applied { base: leaf, .. } = leaf_ty.kind(db) else {
        panic!("leaf");
    };
    let inner = TypeId::new(
        db,
        outer.origin(db),
        FqName::from_segments("", &["Outer", "Inner"]),
    );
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
    let member_index = ctx
        .type_decl(inner)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "check")
        .expect("member")
        .member_index;
    ctx.in_progress
        .call_resolutions
        .insert(call, Some((inner, member_index)));
    for (enclosing, resolves) in [(Some(applied(*outer)), true), (None, false)] {
        let ty = Type::new(
            db,
            TypeKind::Applied {
                base: inner,
                outer: enclosing,
                args: Box::new([]),
            },
            Nullability::NotNull,
        );
        crate::fixture::record(&mut ctx, receiver, ty);
        ctx.call_contract_narrowings.remove(&call);
        apply_return_contracts::<InferenceWalk>(&mut ctx, call, Some(receiver), &args, &[]);
        if resolves {
            assert_eq!(
                ctx.call_contract_narrowings
                    .get(&call)
                    .expect("substituted outer parameter")
                    .on_true,
                [(local(&ctx, "x"), Narrowing::IsType(applied(*leaf)))]
            );
        } else {
            assert!(!ctx.call_contract_narrowings.contains_key(&call));
        }
    }
}

#[test]
fn member_contract_keeps_rigid_enclosing_class_parameter_in_lexical_body() {
    let source = r#"
        import kotlin.contracts.*
        open class Value<T>
        class Leaf<T>: Value<T>()
        class Owner<T> {
            fun check(x: Value<T>): Boolean {
                contract {
                    returns(true) implies (x is Leaf<T>)
                    returns(false) implies (x !is Leaf<T>)
                }
                return x is Leaf<T>
            }
            fun consume(x: Value<T>): Boolean = check(x)
        }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let function = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|func| {
            func.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "consume")
        })
        .expect("member body");
    let mut ctx = vlie_test_mocks::inference::context_for_function(db, sf, function);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call {
        args,
        receiver: None,
        ..
    } = &ctx.bwsm.body.exprs[call]
    else {
        panic!("implicit receiver call");
    };
    let args = args.clone();
    let owner_type = crate::fixture::named(&ctx, "", "Owner", Nullability::NotNull);
    let leaf_type = crate::fixture::named(&ctx, "", "Leaf", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = owner_type.kind(db) else {
        panic!("owner class");
    };
    let TypeKind::Applied { base: leaf, .. } = leaf_type.kind(db) else {
        panic!("leaf class");
    };
    let t = Type::new(
        db,
        TypeKind::TypeParam {
            owner: *owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let expected = Type::new(
        db,
        TypeKind::Applied {
            base: *leaf,
            outer: None,
            args: Box::new([TypeArg::Invariant(t)]),
        },
        Nullability::NotNull,
    );
    let member_index = ctx
        .type_decl(*owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "check")
        .expect("check method")
        .member_index;
    ctx.in_progress
        .call_resolutions
        .insert(call, Some((*owner, member_index)));
    let x = local(&ctx, "x");

    // Without a recorded dispatch receiver, this@Owner supplies the
    // identity parameter; a raw owner still keeps the same rigid variable.
    for dispatch in [None, Some(owner_type), Some(Type::new_error(db))] {
        ctx.call_contract_narrowings.remove(&call);
        if let Some(dispatch) = dispatch {
            ctx.in_progress
                .dispatch_receiver_types
                .insert(call, dispatch);
        } else {
            ctx.in_progress.dispatch_receiver_types.remove(&call);
        }
        apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
        let facts = ctx
            .call_contract_narrowings
            .get(&call)
            .unwrap_or_else(|| panic!("missing rigid parameter for dispatch {dispatch:?}"));
        assert_eq!(
            facts.on_true,
            [(x.clone(), Narrowing::IsType(expected))],
            "{dispatch:?}"
        );
        assert_eq!(
            facts.on_false,
            [(x.clone(), Narrowing::IsNotType(expected))],
            "{dispatch:?}"
        );
        assert!(facts.on_null.is_empty(), "{dispatch:?}");
        assert!(facts.on_not_null.is_empty(), "{dispatch:?}");
        assert!(ctx.refinements.facts().next().is_none(), "{dispatch:?}");
    }
}

#[test]
fn receiverless_inherited_contract_uses_lexical_extension_receiver_type() {
    let source = r#"
        import kotlin.contracts.*
        class Payload
        open class Value<T>
        class Leaf<T>: Value<T>()
        open class Owner<T> {
            fun check(x: Value<T>): Boolean {
                contract { returns(true) implies (x is Leaf<T>) }
                return x is Leaf<T>
            }
        }
        class Concrete: Owner<Payload>()
        fun Concrete.consume(x: Value<Payload>) = check(x)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 5);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call {
        args,
        receiver: None,
        ..
    } = &ctx.bwsm.body.exprs[call]
    else {
        panic!("receiverless call");
    };
    let args = args.clone();
    let owner_type = crate::fixture::named(&ctx, "", "Owner", Nullability::NotNull);
    let leaf_type = crate::fixture::named(&ctx, "", "Leaf", Nullability::NotNull);
    let concrete = crate::fixture::named(&ctx, "", "Concrete", Nullability::NotNull);
    let payload = crate::fixture::named(&ctx, "", "Payload", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = owner_type.kind(db) else {
        panic!("owner class");
    };
    let TypeKind::Applied { base: leaf, .. } = leaf_type.kind(db) else {
        panic!("leaf class");
    };
    let expected = Type::new(
        db,
        TypeKind::Applied {
            base: *leaf,
            outer: None,
            args: Box::new([TypeArg::Invariant(payload)]),
        },
        Nullability::NotNull,
    );
    let member_index = ctx
        .type_decl(*owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "check")
        .expect("inherited method")
        .member_index;
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::Member {
            owner: *owner,
            member_index,
        },
    );
    let x = local(&ctx, "x");
    // The fallback and the recorded subtype must each recover the
    // inherited Owner<Payload> arguments, independently of previous facts.
    for dispatch in [None, Some(concrete)] {
        ctx.call_contract_narrowings.remove(&call);
        if let Some(dispatch) = dispatch {
            ctx.in_progress
                .dispatch_receiver_types
                .insert(call, dispatch);
        }
        apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
        let facts = ctx
            .call_contract_narrowings
            .get(&call)
            .unwrap_or_else(|| panic!("missing inherited contract for dispatch {dispatch:?}"));
        assert_eq!(
            facts.on_true,
            [(x.clone(), Narrowing::IsType(expected))],
            "{dispatch:?}"
        );
        assert!(facts.on_false.is_empty(), "{dispatch:?}");
        assert!(ctx.refinements.facts().next().is_none(), "{dispatch:?}");
    }
}

#[test]
fn member_extension_call_substitutes_class_parameter_from_selected_dispatch_receiver() {
    let source = r#"
        import kotlin.contracts.*
        class Payload
        open class Value<T>
        class Leaf<T>: Value<T>()
        open class Owner<T> {
            fun Value<T>.verified(): Boolean {
                contract { returns(true) implies (this@verified is Leaf<T>) }
                return this is Leaf<T>
            }
        }
        class Concrete: Owner<Payload>() {
            fun f(x: Value<Payload>) = x.verified()
        }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    let function = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|func| {
            func.function_item(db, tree)
                .is_some_and(|item| item.name.as_str() == "f")
        })
        .expect("member body");
    let mut ctx = vlie_test_mocks::inference::context_for_function(db, sf, function);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[call]
    else {
        panic!("member extension call");
    };
    let owner_type = crate::fixture::named(&ctx, "", "Owner", Nullability::NotNull);
    let value_type = crate::fixture::named(&ctx, "", "Value", Nullability::NotNull);
    let leaf_type = crate::fixture::named(&ctx, "", "Leaf", Nullability::NotNull);
    let dispatch = crate::fixture::named(&ctx, "", "Concrete", Nullability::NotNull);
    let payload = crate::fixture::named(&ctx, "", "Payload", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = owner_type.kind(db) else {
        panic!("owner");
    };
    let TypeKind::Applied { base: value, .. } = value_type.kind(db) else {
        panic!("value");
    };
    let TypeKind::Applied { base: leaf, .. } = leaf_type.kind(db) else {
        panic!("leaf");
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
    crate::fixture::record(&mut ctx, receiver, applied(*value));
    let member_index = ctx
        .type_decl(*owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "verified")
        .expect("extension function")
        .member_index;
    ctx.in_progress.path_resolutions.insert(
        call,
        ResolvedName::Extension {
            receiver: *owner,
            member_index,
        },
    );
    ctx.in_progress
        .call_resolutions
        .insert(call, Some((*owner, member_index)));
    for selected_dispatch in [Some(dispatch), None] {
        ctx.call_contract_narrowings.remove(&call);
        if let Some(dispatch) = selected_dispatch {
            ctx.in_progress
                .dispatch_receiver_types
                .insert(call, dispatch);
        } else {
            ctx.in_progress.dispatch_receiver_types.remove(&call);
        }
        apply_return_contracts::<InferenceWalk>(&mut ctx, call, Some(receiver), &[], &[]);
        let facts = ctx
            .call_contract_narrowings
            .get(&call)
            .unwrap_or_else(|| panic!("member extension contract for {selected_dispatch:?}"));
        assert_eq!(
            facts.on_true,
            [(local(&ctx, "x"), Narrowing::IsType(applied(*leaf)))],
            "{selected_dispatch:?}"
        );
        assert!(ctx.refinements.facts().next().is_none());
    }
}

#[test]
fn residual_unavailable_implicit_receiver_cannot_supply_type_contract_facts() {
    let source = r#"
        import kotlin.contracts.*
        open class Base
        class Sub: Base()
        fun Base?.check(x: Any?): Boolean {
            contract { returns(true) implies (this@check is Sub && x is Sub) }
            return false
        }
        fun f(x: Any?) = check(x)
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), sf, 3);
    let call = ctx.bwsm.body.body_expr.expect("call");
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call");
    };
    let args = args.clone();
    ctx.in_progress.path_resolutions.insert(call, ResolvedName::TopLevelFn { file: ctx.file, item_index: 2 });
    apply_return_contracts::<InferenceWalk>(&mut ctx, call, None, &args, &[]);
    let sub = crate::fixture::named(&ctx, "", "Sub", Nullability::NotNull);
    let facts = ctx.call_contract_narrowings.get(&call).expect("argument fact");
    assert_eq!(facts.on_true, [(local(&ctx, "x"), Narrowing::IsType(sub))]);
    assert!(facts.on_false.is_empty());
    assert!(ctx.refinements.facts().next().is_none());
}
