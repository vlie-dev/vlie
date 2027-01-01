// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_declarations::InvocationKind;
use vlie_binary_declarations::kotlin_model::{
    KotlinContract, KotlinContractConstant, KotlinContractExpr, KotlinEffect, KotlinEffectKind,
    KotlinInvocationKind, KotlinType,
};
use vlie_declaration_types::contracts::from_kotlin_contract;
use vlie_declaration_types::{ContractCond, ContractEffect, ContractParam, ContractReturn};

#[test]
fn decodes_embedded_conjunction_and_receiver_null_checks() {
    // `returns(false) implies (this != null && p0 is kotlin.String)`
    let conclusion = KotlinContractExpr {
        negated: true,
        is_null_predicate: true,
        value_parameter: Some(0),
        and: vec![KotlinContractExpr {
            value_parameter: Some(1),
            is_instance_type: Some(KotlinType::class("kotlin.String")),
            ..KotlinContractExpr::default()
        }],
        ..KotlinContractExpr::default()
    };
    let contract = KotlinContract {
        effects: vec![KotlinEffect {
            kind: KotlinEffectKind::ReturnsConstant,
            arguments: vec![KotlinContractExpr {
                constant: Some(KotlinContractConstant::False),
                ..KotlinContractExpr::default()
            }],
            conclusion: Some(conclusion),
            invocation_kind: None,
        }],
    };

    let effects = from_kotlin_contract(&contract);
    assert_eq!(effects.len(), 1);
    let ContractEffect::ReturnsImplies {
        outcome,
        conclusion,
    } = &effects[0]
    else {
        panic!("expected ReturnsImplies, got {:?}", effects[0]);
    };
    assert_eq!(*outcome, ContractReturn::False);
    let ContractCond::And(operands) = conclusion else {
        panic!("expected And, got {conclusion:?}");
    };
    assert_eq!(operands.len(), 2);
    assert_eq!(
        operands[0],
        ContractCond::IsNull {
            param: ContractParam::Receiver,
            negated: true,
        }
    );
    assert!(matches!(
        &operands[1],
        ContractCond::IsType {
            param: ContractParam::Value(0),
            negated: false,
            ..
        }
    ));
}

#[test]
fn decodes_calls_in_place_including_unknown_kind() {
    let contract = KotlinContract {
        effects: vec![
            KotlinEffect {
                kind: KotlinEffectKind::CallsInPlace,
                arguments: vec![KotlinContractExpr {
                    value_parameter: Some(1),
                    ..KotlinContractExpr::default()
                }],
                conclusion: None,
                invocation_kind: Some(KotlinInvocationKind::ExactlyOnce),
            },
            KotlinEffect {
                kind: KotlinEffectKind::CallsInPlace,
                arguments: vec![KotlinContractExpr {
                    value_parameter: Some(2),
                    ..KotlinContractExpr::default()
                }],
                conclusion: None,
                invocation_kind: None,
            },
        ],
    };
    let effects = from_kotlin_contract(&contract);
    assert_eq!(
        &*effects,
        &[
            ContractEffect::CallsInPlace {
                param: ContractParam::Value(0),
                kind: Some(InvocationKind::ExactlyOnce),
            },
            ContractEffect::CallsInPlace {
                param: ContractParam::Value(1),
                kind: None,
            },
        ]
    );
}

#[test]
fn decodes_returns_not_null_and_negated_bool_param() {
    let contract = KotlinContract {
        effects: vec![KotlinEffect {
            kind: KotlinEffectKind::ReturnsNotNull,
            arguments: Vec::new(),
            conclusion: Some(KotlinContractExpr {
                negated: true,
                value_parameter: Some(1),
                ..KotlinContractExpr::default()
            }),
            invocation_kind: None,
        }],
    };
    let effects = from_kotlin_contract(&contract);
    assert_eq!(
        &*effects,
        &[ContractEffect::ReturnsImplies {
            outcome: ContractReturn::NotNull,
            conclusion: ContractCond::Not(Box::new(ContractCond::BoolParam(ContractParam::Value(
                0
            )))),
        }]
    );
}

#[test]
fn decodes_returns_null_and_skips_unknown_constant_arg() {
    let conclusion = KotlinContractExpr {
        value_parameter: Some(1),
        is_instance_type: Some(KotlinType::class("kotlin.String")),
        ..KotlinContractExpr::default()
    };
    let contract = KotlinContract {
        effects: vec![
            KotlinEffect {
                kind: KotlinEffectKind::ReturnsConstant,
                arguments: vec![KotlinContractExpr {
                    constant: Some(KotlinContractConstant::Null),
                    ..KotlinContractExpr::default()
                }],
                conclusion: Some(conclusion.clone()),
                invocation_kind: None,
            },
            KotlinEffect {
                kind: KotlinEffectKind::ReturnsConstant,
                arguments: vec![KotlinContractExpr::default()],
                conclusion: Some(conclusion),
                invocation_kind: None,
            },
        ],
    };
    let effects = from_kotlin_contract(&contract);
    assert_eq!(effects.len(), 1);
    assert!(matches!(
        &effects[0],
        ContractEffect::ReturnsImplies {
            outcome: ContractReturn::Null,
            conclusion: ContractCond::IsType {
                param: ContractParam::Value(0),
                negated: false,
                ..
            },
        }
    ));
}
