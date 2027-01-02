// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract metadata in the shapes kotlinc writes, and in shapes it doesn't.
//! An operand that is an `&&` or `||` itself may be folded into the first
//! operand's expression (`ProtoBuf.Expression`).

use vlie_binary_declarations::InvocationKind;
use vlie_binary_declarations::kotlin_model::{
    KotlinContract, KotlinContractConstant, KotlinContractExpr, KotlinEffect, KotlinEffectKind,
    KotlinInvocationKind, KotlinType,
};
use vlie_declaration_types::contracts::from_kotlin_contract;
use vlie_declaration_types::{ContractCond, ContractEffect, ContractParam, ContractReturn};
use vlie_type_model::Nullability;

use super::class;

const RECEIVER: ContractParam = ContractParam::Receiver;
const FIRST: ContractParam = ContractParam::Value(0);
const SECOND: ContractParam = ContractParam::Value(1);

fn param(index: u32) -> KotlinContractExpr {
    KotlinContractExpr {
        value_parameter: Some(index),
        ..KotlinContractExpr::default()
    }
}

fn constant(value: KotlinContractConstant) -> KotlinContractExpr {
    KotlinContractExpr {
        constant: Some(value),
        ..KotlinContractExpr::default()
    }
}

fn is_null(index: u32) -> KotlinContractExpr {
    KotlinContractExpr {
        is_null_predicate: true,
        ..param(index)
    }
}

fn not(expr: KotlinContractExpr) -> KotlinContractExpr {
    KotlinContractExpr {
        negated: !expr.negated,
        ..expr
    }
}

fn effect(
    kind: KotlinEffectKind,
    arguments: Vec<KotlinContractExpr>,
    conclusion: Option<KotlinContractExpr>,
) -> KotlinEffect {
    KotlinEffect {
        kind,
        arguments,
        conclusion,
        invocation_kind: None,
    }
}

fn decode(effects: Vec<KotlinEffect>) -> Vec<ContractEffect> {
    from_kotlin_contract(&KotlinContract { effects }).to_vec()
}

/// The condition of `returns() implies conclusion`.
fn condition(conclusion: KotlinContractExpr) -> Option<ContractCond> {
    let mut effects = decode(vec![effect(
        KotlinEffectKind::ReturnsConstant,
        Vec::new(),
        Some(conclusion),
    )]);
    match effects.pop()? {
        ContractEffect::ReturnsImplies {
            outcome: ContractReturn::Normal,
            conclusion,
        } => Some(conclusion),
        other => panic!("a conditional return: {other:?}"),
    }
}

fn bool_param(param: ContractParam) -> ContractCond {
    ContractCond::BoolParam(param)
}

fn negated(cond: ContractCond) -> ContractCond {
    ContractCond::Not(Box::new(cond))
}

#[test]
fn a_call_in_place_keeps_its_parameter_and_invocation_kind() {
    for (written, expected) in [
        (
            Some(KotlinInvocationKind::AtMostOnce),
            Some(InvocationKind::Optional),
        ),
        (
            Some(KotlinInvocationKind::ExactlyOnce),
            Some(InvocationKind::ExactlyOnce),
        ),
        (
            Some(KotlinInvocationKind::AtLeastOnce),
            Some(InvocationKind::AtLeastOnce),
        ),
        (None, None),
    ] {
        for (index, param_ref) in [(0, RECEIVER), (1, FIRST), (2, SECOND)] {
            let mut call = effect(KotlinEffectKind::CallsInPlace, vec![param(index)], None);
            call.invocation_kind = written;
            assert_eq!(
                decode(vec![call]),
                [ContractEffect::CallsInPlace {
                    param: param_ref,
                    kind: expected,
                }],
                "{written:?} of parameter {index}"
            );
        }
    }
}

#[test]
fn a_return_outcome_is_the_constant_its_argument_names() {
    let returns = |kind, arguments| effect(kind, arguments, Some(param(1)));
    for (written, outcome) in [
        (
            returns(KotlinEffectKind::ReturnsConstant, Vec::new()),
            ContractReturn::Normal,
        ),
        (
            returns(
                KotlinEffectKind::ReturnsConstant,
                vec![constant(KotlinContractConstant::True)],
            ),
            ContractReturn::True,
        ),
        (
            returns(
                KotlinEffectKind::ReturnsConstant,
                vec![constant(KotlinContractConstant::False)],
            ),
            ContractReturn::False,
        ),
        (
            returns(
                KotlinEffectKind::ReturnsConstant,
                vec![constant(KotlinContractConstant::Null)],
            ),
            ContractReturn::Null,
        ),
        (
            returns(KotlinEffectKind::ReturnsNotNull, Vec::new()),
            ContractReturn::NotNull,
        ),
    ] {
        assert_eq!(
            decode(vec![written]),
            [ContractEffect::ReturnsImplies {
                outcome,
                conclusion: bool_param(FIRST),
            }],
            "{outcome:?}"
        );
    }
}

/// The metadata format says to drop an effect whose arguments differ from
/// those of its kind. The effects around it stay.
#[test]
fn a_malformed_effect_is_dropped_alone() {
    use KotlinEffectKind::{CallsInPlace, Other, ReturnsConstant, ReturnsNotNull};
    let sound = || effect(CallsInPlace, vec![param(1)], None);
    let truth = || constant(KotlinContractConstant::True);
    for (what, malformed) in [
        ("no callable", effect(CallsInPlace, Vec::new(), None)),
        (
            "two callables",
            effect(CallsInPlace, vec![param(1), param(2)], None),
        ),
        (
            "a callable that is a constant",
            effect(CallsInPlace, vec![truth()], None),
        ),
        (
            "a conditional call",
            effect(CallsInPlace, vec![param(1)], Some(param(2))),
        ),
        (
            "a return that implies nothing",
            effect(ReturnsConstant, vec![truth()], None),
        ),
        (
            "two returned constants",
            effect(ReturnsConstant, vec![truth(), truth()], Some(param(1))),
        ),
        (
            "a returned parameter",
            effect(ReturnsConstant, vec![param(2)], Some(param(1))),
        ),
        (
            "an empty conclusion",
            effect(
                ReturnsConstant,
                Vec::new(),
                Some(KotlinContractExpr::default()),
            ),
        ),
        (
            "a constant conclusion",
            effect(ReturnsConstant, Vec::new(), Some(truth())),
        ),
        (
            "a non-null return that implies nothing",
            effect(ReturnsNotNull, Vec::new(), None),
        ),
        (
            "a non-null return of a constant",
            effect(ReturnsNotNull, vec![truth()], Some(param(1))),
        ),
        (
            "a non-null return with an empty conclusion",
            effect(
                ReturnsNotNull,
                Vec::new(),
                Some(KotlinContractExpr::default()),
            ),
        ),
        (
            "an effect of a later Kotlin",
            effect(Other(3), vec![param(1)], Some(param(1))),
        ),
    ] {
        let expected = ContractEffect::CallsInPlace {
            param: FIRST,
            kind: None,
        };
        assert_eq!(
            decode(vec![sound(), malformed, sound()]),
            [expected.clone(), expected],
            "{what}"
        );
    }
    assert!(decode(Vec::new()).is_empty());
}

#[test]
fn a_primitive_condition_reads_its_negation_from_the_expression() {
    let mut nullable_string = KotlinType::class("kotlin.String");
    nullable_string.nullable = true;
    let is_string = |index| KotlinContractExpr {
        is_instance_type: Some(nullable_string.clone()),
        ..param(index)
    };
    let string = || {
        Box::new(class(
            &["kotlin", "String"],
            Vec::new(),
            Nullability::Nullable,
        ))
    };
    for (written, expected) in [
        (param(0), bool_param(RECEIVER)),
        (param(2), bool_param(SECOND)),
        (not(param(2)), negated(bool_param(SECOND))),
        (
            is_null(1),
            ContractCond::IsNull {
                param: FIRST,
                negated: false,
            },
        ),
        (
            not(is_null(0)),
            ContractCond::IsNull {
                param: RECEIVER,
                negated: true,
            },
        ),
        (
            is_string(1),
            ContractCond::IsType {
                param: FIRST,
                target_type: string(),
                negated: false,
            },
        ),
        (
            not(is_string(1)),
            ContractCond::IsType {
                param: FIRST,
                target_type: string(),
                negated: true,
            },
        ),
    ] {
        assert_eq!(condition(written.clone()), Some(expected), "{written:?}");
    }
}

#[test]
fn a_connective_joins_its_operands_in_written_order() {
    let and = |first: KotlinContractExpr, rest| KotlinContractExpr { and: rest, ..first };
    let or = |first: KotlinContractExpr, rest| KotlinContractExpr { or: rest, ..first };
    let none = KotlinContractExpr::default;
    let [r, a, b] = [RECEIVER, FIRST, SECOND].map(bool_param);
    let all = |conds: &[&ContractCond]| ContractCond::And(conds.iter().copied().cloned().collect());
    let any = |conds: &[&ContractCond]| ContractCond::Or(conds.iter().copied().cloned().collect());
    for (source, written, expected) in [
        (
            "this && a && b",
            and(param(0), vec![param(1), param(2)]),
            all(&[&r, &a, &b]),
        ),
        (
            "this || a || b",
            or(param(0), vec![param(1), param(2)]),
            any(&[&r, &a, &b]),
        ),
        (
            "!a && b",
            and(not(param(1)), vec![param(2)]),
            all(&[&negated(a.clone()), &b]),
        ),
        (
            "!a || b",
            or(not(param(1)), vec![param(2)]),
            any(&[&negated(a.clone()), &b]),
        ),
        (
            "this && a || b",
            or(none(), vec![and(param(0), vec![param(1)]), param(2)]),
            any(&[&all(&[&r, &a]), &b]),
        ),
        (
            "(this || a) && !b",
            and(none(), vec![or(param(0), vec![param(1)]), not(param(2))]),
            all(&[&any(&[&r, &a]), &negated(b.clone())]),
        ),
        (
            "!((this || a) && b)",
            not(and(none(), vec![or(param(0), vec![param(1)]), param(2)])),
            negated(all(&[&any(&[&r, &a]), &b])),
        ),
        (
            "!((this && a) || b)",
            not(or(none(), vec![and(param(0), vec![param(1)]), param(2)])),
            negated(any(&[&all(&[&r, &a]), &b])),
        ),
        ("one operand of &&", and(none(), vec![param(1)]), a.clone()),
        ("one operand of ||", or(none(), vec![param(1)]), a.clone()),
        (
            "a negated single operand",
            not(and(none(), vec![param(1)])),
            negated(a.clone()),
        ),
    ] {
        assert_eq!(condition(written), Some(expected), "{source}");
    }
}

/// Half a condition would promise more than the contract does.
#[test]
fn an_operand_that_says_nothing_drops_the_whole_condition() {
    for empty in [
        KotlinContractExpr::default(),
        not(KotlinContractExpr::default()),
        constant(KotlinContractConstant::True),
    ] {
        for written in [
            KotlinContractExpr {
                and: vec![param(1), empty.clone()],
                ..param(0)
            },
            KotlinContractExpr {
                or: vec![empty.clone()],
                ..param(0)
            },
            KotlinContractExpr {
                and: vec![KotlinContractExpr {
                    or: vec![param(1), empty],
                    ..KotlinContractExpr::default()
                }],
                ..KotlinContractExpr::default()
            },
        ] {
            assert_eq!(condition(written.clone()), None, "{written:?}");
        }
    }
}

/// A class file may nest a formula as deep as it likes (REQ-9889).
#[test]
fn a_formula_nests_at_most_64_levels() {
    let nested = |levels: usize| {
        (1..levels).fold(param(1), |inner, _| KotlinContractExpr {
            negated: true,
            and: vec![inner],
            ..KotlinContractExpr::default()
        })
    };
    let expected = (1..64).fold(bool_param(FIRST), |inner, _| negated(inner));
    assert_eq!(condition(nested(64)), Some(expected));
    assert_eq!(condition(nested(65)), None);
    assert_eq!(condition(nested(500)), None);
}
