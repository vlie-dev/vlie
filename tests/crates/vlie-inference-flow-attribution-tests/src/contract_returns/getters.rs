// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::Expr;
use vlie_inference_context::context::CallContractNarrowings;
use vlie_inference_contract_attribution_kotlin::contracts::ContractSource;
use vlie_inference_flow_attribution::contract_returns::apply_getter_contracts;
use vlie_inference_flow_facts::Narrowing;
use vlie_name_resolution::ResolvedName;
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::fixture::{context, expr, local};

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
fn member_getter_contract_tracks_the_receiver_instead_of_the_read_value() {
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
fn generic_extension_getter_substitutes_receiver_arguments_and_clears_failed_reapplication() {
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
fn getter_contract_preserves_modeled_builtin_and_rejects_missing_class() {
    for (name, resolves) in [("String", true), ("Missing", false)] {
        let source = format!(
            r#"
            import kotlin.contracts.*
            val Any?.verified: Boolean
                get() {{ contract {{ returns(true) implies (this@verified is {name}) }}
                         return false }}
            fun f(x: Any?) = x.verified
        "#
        );
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 1);
        let read = ctx.bwsm.body.body_expr.expect("getter");
        let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[read] else {
            panic!("property read");
        };
        let receiver_type = crate::fixture::named(&ctx, "kotlin", "Any", Nullability::Nullable);
        let owner = vlie_declaration_index::source_facade(db, sf).expect("facade");
        let member_index = ctx
            .type_decl(owner)
            .members(db)
            .iter()
            .find(|m| m.name.as_str() == "verified")
            .expect("getter")
            .member_index;
        crate::fixture::record(&mut ctx, receiver, receiver_type);
        apply_getter_contracts::<InferenceWalk>(
            &mut ctx,
            read,
            receiver,
            ContractSource::Getter {
                owner,
                member_index,
                receiver: receiver_type,
                dispatch: None,
            },
        );
        if resolves {
            let string = crate::fixture::named(&ctx, "kotlin", "String", Nullability::NotNull);
            let facts = ctx.call_contract_narrowings.get(&read).expect("contract");
            assert_eq!(
                facts.on_true,
                [(local(&ctx, "x"), Narrowing::IsType(string))],
                "{name}"
            );
        } else {
            assert!(!ctx.call_contract_narrowings.contains_key(&read), "{name}");
        }
    }
}

#[test]
fn generic_member_getter_substitutes_class_type_arguments() {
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
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[read] else {
        panic!("getter");
    };
    let box_ty = crate::fixture::named(&ctx, "", "Box", Nullability::NotNull);
    let leaf_ty = crate::fixture::named(&ctx, "", "Leaf", Nullability::NotNull);
    let payload = crate::fixture::named(&ctx, "", "Payload", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = box_ty.kind(db) else {
        panic!("Box");
    };
    let TypeKind::Applied { base: leaf, .. } = leaf_ty.kind(db) else {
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
    let receiver_type = applied(*owner);
    let member_index = ctx
        .type_decl(*owner)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == "isLeaf")
        .expect("member")
        .member_index;
    crate::fixture::record(&mut ctx, receiver, receiver_type);
    apply_getter_contracts::<InferenceWalk>(
        &mut ctx,
        read,
        receiver,
        ContractSource::Getter {
            owner: *owner,
            member_index,
            receiver: receiver_type,
            dispatch: None,
        },
    );
    assert_eq!(
        ctx.call_contract_narrowings
            .get(&read)
            .expect("contract")
            .on_true,
        [(local(&ctx, "b"), Narrowing::IsType(applied(*leaf)))]
    );
}

#[test]
fn member_extension_getter_uses_inherited_dispatch_arguments_and_narrows_extension_place() {
    let source = r#"
        import kotlin.contracts.*
        class Payload
        open class Value<T>
        class Leaf<T>: Value<T>()
        open class Owner<T> {
            val Value<T>.verified: Boolean get() {
                contract {
                    returns(true) implies (this@verified is Leaf<T>)
                    returns(false) implies (this@verified !is Leaf<T>)
                }
                return this is Leaf<T>
            }
        }
        class Concrete: Owner<Payload>() {
            fun f(x: Value<Payload>) = x.verified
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
    let read = ctx.bwsm.body.body_expr.expect("getter read");
    let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[read] else {
        panic!("extension getter");
    };
    let owner_type = crate::fixture::named(&ctx, "", "Owner", Nullability::NotNull);
    let leaf_type = crate::fixture::named(&ctx, "", "Leaf", Nullability::NotNull);
    let value_type = crate::fixture::named(&ctx, "", "Value", Nullability::NotNull);
    let dispatch = crate::fixture::named(&ctx, "", "Concrete", Nullability::NotNull);
    let payload = crate::fixture::named(&ctx, "", "Payload", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = owner_type.kind(db) else {
        panic!("owner class");
    };
    let TypeKind::Applied { base: leaf, .. } = leaf_type.kind(db) else {
        panic!("leaf class");
    };
    let TypeKind::Applied { base: value, .. } = value_type.kind(db) else {
        panic!("value class");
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
    let receiver_type = applied(*value);
    let expected = applied(*leaf);
    let member_index = ctx
        .type_decl(*owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "verified")
        .expect("member extension getter")
        .member_index;
    crate::fixture::record(&mut ctx, receiver, receiver_type);
    for (dispatch, expected_fact) in [(Some(dispatch), true), (None, false)] {
        apply_getter_contracts::<InferenceWalk>(
            &mut ctx,
            read,
            receiver,
            ContractSource::Getter {
                owner: *owner,
                member_index,
                receiver: receiver_type,
                dispatch,
            },
        );
        if expected_fact {
            let facts = ctx
                .call_contract_narrowings
                .get(&read)
                .expect("getter contract");
            assert_eq!(
                facts.on_true,
                [(local(&ctx, "x"), Narrowing::IsType(expected))]
            );
            assert_eq!(
                facts.on_false,
                [(local(&ctx, "x"), Narrowing::IsNotType(expected))]
            );
        } else {
            assert!(!ctx.call_contract_narrowings.contains_key(&read));
        }
        assert!(ctx.refinements.facts().next().is_none());
    }
}

#[test]
fn getter_contract_assignment_and_read_of_same_property_have_distinct_effects() {
    let source = r#"
        import kotlin.contracts.*
        open class Box {
            var verified: Boolean
                get() { contract { returns(true) implies (this@Box is Leaf) }; return false }
                set(value) {}
        }
        class Leaf: Box()
        fun f(x: Box) { x.verified; x.verified = false }
    "#;
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 2);
    let assignment = expr(&ctx, |e| matches!(e, Expr::Assign { .. }));
    let Expr::Assign { target, .. } = ctx.bwsm.body.exprs[assignment] else {
        panic!("assignment");
    };
    let read = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, e)| {
            (id != target && matches!(e, Expr::FieldAccess { name, .. } if name == "verified"))
                .then_some(id)
        })
        .expect("property read");
    let owner_type = crate::fixture::named(&ctx, "", "Box", Nullability::NotNull);
    let leaf = crate::fixture::named(&ctx, "", "Leaf", Nullability::NotNull);
    let TypeKind::Applied { base: owner, .. } = owner_type.kind(db) else {
        panic!("owner class");
    };
    let member_index = ctx
        .type_decl(*owner)
        .members(db)
        .iter()
        .find(|member| member.name.as_str() == "verified")
        .expect("getter")
        .member_index;
    let source = ContractSource::Getter {
        owner: *owner,
        member_index,
        receiver: owner_type,
        dispatch: None,
    };
    for access in [read, target] {
        let Expr::FieldAccess { receiver, .. } = ctx.bwsm.body.exprs[access] else {
            panic!("property access");
        };
        crate::fixture::record(&mut ctx, receiver, owner_type);
        apply_getter_contracts::<InferenceWalk>(&mut ctx, access, receiver, source);
    }
    let facts = ctx
        .call_contract_narrowings
        .get(&read)
        .expect("read contract");
    assert_eq!(facts.on_true, [(local(&ctx, "x"), Narrowing::IsType(leaf))]);
    assert!(!ctx.call_contract_narrowings.contains_key(&target));
    assert!(ctx.refinements.facts().next().is_none());
}
