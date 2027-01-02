// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`vlie_inference_contract_attribution_kotlin::contracts::contract_effects`]
//! on top-level Kotlin functions, compound conditions, `callsInPlace` forms, and stdlib-modeled
//! vs. shadowed declarations.

use vlie_binary_declarations::InvocationKind;
use vlie_declaration_index::source_facade;
use vlie_declaration_types::{ContractCond, ContractEffect, ContractParam, ContractReturn};
use vlie_inference_contract_attribution_kotlin::contracts::{ContractSource, contract_effects};
use vlie_item_tree::TypeRef;
use vlie_salsa::TestDb;

use crate::common::add_kotlin_stdlib_stubs;
use crate::contracts::{
    add_stdlib_contract_functions, context_for_top_level_named, top_level_index_named,
    top_level_indices_named,
};

#[test]
fn top_level_returns_implies_covers_all_return_outcomes_and_conditions() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         fun assertTrue(flag: Boolean) {\n\
             contract {\n\
                 returns() implies flag\n\
             }\n\
         }\n\
         fun isNonNull(x: Any?): Boolean {\n\
             contract {\n\
                 returns(true) implies (x != null)\n\
             }\n\
             return x != null\n\
         }\n\
         fun isNullCheck(x: Any?): Boolean {\n\
             contract {\n\
                 returns(false) implies (null !== x)\n\
             }\n\
             return x === null\n\
         }\n\
         fun nullWhenNull(x: Any?): Any? {\n\
             contract {\n\
                 returns(null) implies (x == null)\n\
             }\n\
             return x\n\
         }\n\
         fun returnsNotNullWhenString(x: Any?): String? {\n\
             contract {\n\
                 returnsNotNull() implies (x is String)\n\
             }\n\
             return x as? String\n\
         }\n\
         fun negatedTypeCheck(x: Any?): Boolean {\n\
             contract {\n\
                 returns(true) implies (x !is String)\n\
             }\n\
             return x !is String\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for_top_level_named(db.db(), sf, "assertTrue");

    let e_normal = contract_effects(
        &ctx,
        &ContractSource::TopLevel {
            file: file_id,
            item_index: top_level_index_named(db.db(), sf, "assertTrue"),
        },
    );
    assert_eq!(
        e_normal.as_ref(),
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::Normal,
            conclusion: ContractCond::BoolParam(ContractParam::Value(0)),
        }]
    );

    let e_true = contract_effects(
        &ctx,
        &ContractSource::TopLevel {
            file: file_id,
            item_index: top_level_index_named(db.db(), sf, "isNonNull"),
        },
    );
    assert_eq!(
        e_true.as_ref(),
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            conclusion: ContractCond::IsNull {
                param: ContractParam::Value(0),
                negated: true,
            },
        }]
    );

    let e_false = contract_effects(
        &ctx,
        &ContractSource::TopLevel {
            file: file_id,
            item_index: top_level_index_named(db.db(), sf, "isNullCheck"),
        },
    );
    assert_eq!(
        e_false.as_ref(),
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::False,
            conclusion: ContractCond::IsNull {
                param: ContractParam::Value(0),
                negated: true,
            },
        }]
    );

    let e_null = contract_effects(
        &ctx,
        &ContractSource::TopLevel {
            file: file_id,
            item_index: top_level_index_named(db.db(), sf, "nullWhenNull"),
        },
    );
    assert_eq!(
        e_null.as_ref(),
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::Null,
            conclusion: ContractCond::IsNull {
                param: ContractParam::Value(0),
                negated: false,
            },
        }]
    );

    let e_not_null = contract_effects(
        &ctx,
        &ContractSource::TopLevel {
            file: file_id,
            item_index: top_level_index_named(db.db(), sf, "returnsNotNullWhenString"),
        },
    );
    assert_eq!(e_not_null.len(), 1);
    match &e_not_null[0] {
        ContractEffect::ReturnsImplies {
            outcome: ContractReturn::NotNull,
            conclusion:
                ContractCond::IsType {
                    param: ContractParam::Value(0),
                    target_type,
                    negated: false,
                },
        } => match target_type.as_ref() {
            TypeRef::Named { name, .. } => assert_eq!(name.as_str(), "String"),
            other => panic!("expected Named String TypeRef, got {other:?}"),
        },
        other => panic!("unexpected returnsNotNull effect: {other:?}"),
    }

    let e_not_is = contract_effects(
        &ctx,
        &ContractSource::TopLevel {
            file: file_id,
            item_index: top_level_index_named(db.db(), sf, "negatedTypeCheck"),
        },
    );
    assert_eq!(e_not_is.len(), 1);
    assert!(matches!(
        &e_not_is[0],
        ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            conclusion: ContractCond::IsType {
                param: ContractParam::Value(0),
                negated: true,
                ..
            },
        }
    ));
}

#[test]
fn top_level_compound_boolean_formulas_and_method_style_connectives() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.*\n\
         fun bothNonNull(a: Any?, b: Any?): Boolean {\n\
             contract {\n\
                 returns(true) implies (a != null && b != null)\n\
             }\n\
             return a != null && b != null\n\
         }\n\
         fun eitherFlag(a: Boolean, b: Boolean): Boolean {\n\
             contract {\n\
                 returns(true) implies (!a || b)\n\
             }\n\
             return !a || b\n\
         }\n\
         fun methodConnectives(a: Boolean, b: Boolean): Boolean {\n\
             contract {\n\
                 returns(true) implies (a.not().and(b).or(a))\n\
             }\n\
             return false\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for_top_level_named(db.db(), sf, "bothNonNull");

    let both = contract_effects(
        &ctx,
        &ContractSource::TopLevel {
            file: file_id,
            item_index: top_level_index_named(db.db(), sf, "bothNonNull"),
        },
    );
    assert_eq!(
        both.as_ref(),
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            conclusion: ContractCond::And(Box::new([
                ContractCond::IsNull {
                    param: ContractParam::Value(0),
                    negated: true,
                },
                ContractCond::IsNull {
                    param: ContractParam::Value(1),
                    negated: true,
                },
            ])),
        }]
    );

    let either = contract_effects(
        &ctx,
        &ContractSource::TopLevel {
            file: file_id,
            item_index: top_level_index_named(db.db(), sf, "eitherFlag"),
        },
    );
    assert_eq!(
        either.as_ref(),
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            conclusion: ContractCond::Or(Box::new([
                ContractCond::Not(Box::new(ContractCond::BoolParam(ContractParam::Value(0)))),
                ContractCond::BoolParam(ContractParam::Value(1)),
            ])),
        }]
    );

    let method_form = contract_effects(
        &ctx,
        &ContractSource::TopLevel {
            file: file_id,
            item_index: top_level_index_named(db.db(), sf, "methodConnectives"),
        },
    );
    assert_eq!(
        method_form.as_ref(),
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::True,
            conclusion: ContractCond::Or(Box::new([
                ContractCond::And(Box::new([
                    ContractCond::Not(Box::new(ContractCond::BoolParam(ContractParam::Value(0)))),
                    ContractCond::BoolParam(ContractParam::Value(1)),
                ])),
                ContractCond::BoolParam(ContractParam::Value(0)),
            ])),
        }]
    );
}

#[test]
fn top_level_calls_in_place_variants_named_args_default_kind_and_multiple_effects() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         import kotlin.contracts.contract\n\
         import kotlin.contracts.InvocationKind\n\
         fun allKinds(\n\
             once: () -> Unit,\n\
             atLeast: () -> Unit,\n\
             atMost: () -> Unit,\n\
             unknownExplicit: () -> Unit,\n\
             unknownDefault: () -> Unit,\n\
         ) {\n\
             contract {\n\
                 callsInPlace(once, InvocationKind.EXACTLY_ONCE)\n\
                 callsInPlace(kind = InvocationKind.AT_LEAST_ONCE, lambda = atLeast)\n\
                 this.callsInPlace(atMost, InvocationKind.AT_MOST_ONCE)\n\
                 callsInPlace(unknownExplicit, InvocationKind.UNKNOWN)\n\
                 callsInPlace(unknownDefault)\n\
             }\n\
         }\n\
         fun combined(flag: Boolean, block: () -> Unit) {\n\
             contract {\n\
                 this.returns() implies flag\n\
                 callsInPlace(block, InvocationKind.EXACTLY_ONCE)\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for_top_level_named(db.db(), sf, "allKinds");

    let kinds = contract_effects(
        &ctx,
        &ContractSource::TopLevel {
            file: file_id,
            item_index: top_level_index_named(db.db(), sf, "allKinds"),
        },
    );
    assert_eq!(
        kinds.as_ref(),
        &[
            ContractEffect::CallsInPlace {
                param: ContractParam::Value(0),
                kind: Some(InvocationKind::ExactlyOnce),
            },
            ContractEffect::CallsInPlace {
                param: ContractParam::Value(1),
                kind: Some(InvocationKind::AtLeastOnce),
            },
            ContractEffect::CallsInPlace {
                param: ContractParam::Value(2),
                kind: Some(InvocationKind::Optional),
            },
            ContractEffect::CallsInPlace {
                param: ContractParam::Value(3),
                kind: None,
            },
            ContractEffect::CallsInPlace {
                param: ContractParam::Value(4),
                kind: None,
            },
        ]
    );

    let combined = contract_effects(
        &ctx,
        &ContractSource::TopLevel {
            file: file_id,
            item_index: top_level_index_named(db.db(), sf, "combined"),
        },
    );
    assert_eq!(
        combined.as_ref(),
        &[
            ContractEffect::ReturnsImplies {
                outcome: ContractReturn::Normal,
                conclusion: ContractCond::BoolParam(ContractParam::Value(0)),
            },
            ContractEffect::CallsInPlace {
                param: ContractParam::Value(1),
                kind: Some(InvocationKind::ExactlyOnce),
            },
        ]
    );
}

#[test]
fn stdlib_modeled_contracts_match_expected_effects_across_top_level_and_facade_sources() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (kotlin_sf, text_sf) = add_stdlib_contract_functions(&mut db);
    db.seal_workspace();

    let ctx = context_for_top_level_named(db.db(), kotlin_sf, "with");
    let kotlin_file = kotlin_sf.file_id(db.db());
    let text_file = text_sf.file_id(db.db());
    let kotlin_facade = source_facade(db.db(), kotlin_sf).expect("kotlin facade");
    let text_facade = source_facade(db.db(), text_sf).expect("kotlin.text facade");

    // `require` has 2 overloads: 1-arg (`returns() implies value`) and 2-arg (+ `AT_MOST_ONCE`).
    let req_indices = top_level_indices_named(db.db(), kotlin_sf, "require");
    assert_eq!(req_indices.len(), 2);
    assert_eq!(
        contract_effects(
            &ctx,
            &ContractSource::TopLevel {
                file: kotlin_file,
                item_index: req_indices[0],
            },
        )
        .as_ref(),
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::Normal,
            conclusion: ContractCond::BoolParam(ContractParam::Value(0)),
        }]
    );
    assert_eq!(
        contract_effects(
            &ctx,
            &ContractSource::Member {
                owner: kotlin_facade,
                member_index: req_indices[1],
            },
        )
        .as_ref(),
        &[
            ContractEffect::ReturnsImplies {
                outcome: ContractReturn::Normal,
                conclusion: ContractCond::BoolParam(ContractParam::Value(0)),
            },
            ContractEffect::CallsInPlace {
                param: ContractParam::Value(1),
                kind: Some(InvocationKind::Optional),
            },
        ]
    );

    let check_indices = top_level_indices_named(db.db(), kotlin_sf, "check");
    assert_eq!(
        contract_effects(
            &ctx,
            &ContractSource::TopLevel {
                file: kotlin_file,
                item_index: check_indices[1],
            },
        )
        .as_ref(),
        &[
            ContractEffect::ReturnsImplies {
                outcome: ContractReturn::Normal,
                conclusion: ContractCond::BoolParam(ContractParam::Value(0)),
            },
            ContractEffect::CallsInPlace {
                param: ContractParam::Value(1),
                kind: Some(InvocationKind::Optional),
            },
        ]
    );

    for fn_name in ["requireNotNull", "checkNotNull"] {
        let indices = top_level_indices_named(db.db(), kotlin_sf, fn_name);
        assert_eq!(indices.len(), 2);
        assert_eq!(
            contract_effects(
                &ctx,
                &ContractSource::TopLevel {
                    file: kotlin_file,
                    item_index: indices[0],
                },
            )
            .as_ref(),
            &[ContractEffect::ReturnsImplies {
                outcome: ContractReturn::Normal,
                conclusion: ContractCond::IsNull {
                    param: ContractParam::Value(0),
                    negated: true,
                },
            }]
        );
        assert_eq!(
            contract_effects(
                &ctx,
                &ContractSource::TopLevel {
                    file: kotlin_file,
                    item_index: indices[1],
                },
            )
            .as_ref(),
            &[
                ContractEffect::ReturnsImplies {
                    outcome: ContractReturn::Normal,
                    conclusion: ContractCond::IsNull {
                        param: ContractParam::Value(0),
                        negated: true,
                    },
                },
                ContractEffect::CallsInPlace {
                    param: ContractParam::Value(1),
                    kind: Some(InvocationKind::Optional),
                },
            ]
        );
    }

    // Scope functions (`let`, `apply`, `also`, `takeIf`, `takeUnless`, `with`, `repeat`).
    for scope_fn in ["let", "apply", "also", "takeIf", "takeUnless"] {
        let idx = top_level_index_named(db.db(), kotlin_sf, scope_fn);
        let expected = [ContractEffect::CallsInPlace {
            param: ContractParam::Value(0),
            kind: Some(InvocationKind::ExactlyOnce),
        }];
        assert_eq!(
            contract_effects(
                &ctx,
                &ContractSource::TopLevel {
                    file: kotlin_file,
                    item_index: idx,
                },
            )
            .as_ref(),
            &expected,
            "top-level mismatch for {scope_fn}"
        );
        assert_eq!(
            contract_effects(
                &ctx,
                &ContractSource::Member {
                    owner: kotlin_facade,
                    member_index: idx,
                },
            )
            .as_ref(),
            &expected,
            "facade member mismatch for {scope_fn}"
        );
    }

    let with_idx = top_level_index_named(db.db(), kotlin_sf, "with");
    assert_eq!(
        contract_effects(
            &ctx,
            &ContractSource::TopLevel {
                file: kotlin_file,
                item_index: with_idx,
            },
        )
        .as_ref(),
        &[ContractEffect::CallsInPlace {
            param: ContractParam::Value(1),
            kind: Some(InvocationKind::ExactlyOnce),
        }]
    );

    let repeat_idx = top_level_index_named(db.db(), kotlin_sf, "repeat");
    assert_eq!(
        contract_effects(
            &ctx,
            &ContractSource::TopLevel {
                file: kotlin_file,
                item_index: repeat_idx,
            },
        )
        .as_ref(),
        &[ContractEffect::CallsInPlace {
            param: ContractParam::Value(1),
            kind: None,
        }]
    );

    // `isNullOrEmpty` and `isNullOrBlank` imply `Receiver != null` when returning `false`.
    for text_fn in ["isNullOrEmpty", "isNullOrBlank"] {
        let idx = top_level_index_named(db.db(), text_sf, text_fn);
        let expected = [ContractEffect::ReturnsImplies {
            outcome: ContractReturn::False,
            conclusion: ContractCond::IsNull {
                param: ContractParam::Receiver,
                negated: true,
            },
        }];
        assert_eq!(
            contract_effects(
                &ctx,
                &ContractSource::TopLevel {
                    file: text_file,
                    item_index: idx,
                },
            )
            .as_ref(),
            &expected
        );
        assert_eq!(
            contract_effects(
                &ctx,
                &ContractSource::Member {
                    owner: text_facade,
                    member_index: idx,
                },
            )
            .as_ref(),
            &expected
        );
    }
}

#[test]
fn shadowed_stdlib_names_without_contract_blocks_yield_no_effects() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let _ = add_stdlib_contract_functions(&mut db);
    let (user_sf, user_file) = db.add_kotlin(
        "package user\n\
         fun require(value: Boolean) {}\n\
         fun check(value: Boolean) {}\n\
         fun requireNotNull(value: Any?): Any = value!!\n\
         fun checkNotNull(value: Any?): Any = value!!\n\
         fun String?.isNullOrEmpty(): Boolean = false\n\
         fun String?.isNullOrBlank(): Boolean = false\n\
         fun <T, R> T.let(block: (T) -> R): R = block(this)\n\
         fun <R> run(block: () -> R): R = block()\n\
         fun <T, R> with(receiver: T, block: T.() -> R): R = receiver.block()\n\
         fun <T> T.apply(block: T.() -> Unit): T { block(); return this }\n\
         fun <T> T.also(block: (T) -> Unit): T { block(this); return this }\n",
    );
    db.seal_workspace();

    let ctx = context_for_top_level_named(db.db(), user_sf, "require");
    let user_facade = source_facade(db.db(), user_sf).expect("user facade");

    for name in [
        "require",
        "check",
        "requireNotNull",
        "checkNotNull",
        "isNullOrEmpty",
        "isNullOrBlank",
        "let",
        "run",
        "with",
        "apply",
        "also",
    ] {
        let idx = top_level_index_named(db.db(), user_sf, name);
        assert!(
            contract_effects(
                &ctx,
                &ContractSource::TopLevel {
                    file: user_file,
                    item_index: idx,
                },
            )
            .is_empty(),
            "shadowed top-level `{name}` must not inherit stdlib contract effects"
        );
        assert!(
            contract_effects(
                &ctx,
                &ContractSource::Member {
                    owner: user_facade,
                    member_index: idx,
                },
            )
            .is_empty(),
            "shadowed facade member `{name}` must not inherit stdlib contract effects"
        );
    }
}
