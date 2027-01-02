// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unified Kotlin contract model shared by decoded `@kotlin.Metadata` stubs
//! and source `contract { ... }` blocks.

use std::sync::Arc;

use vlie_binary_declarations::InvocationKind;
use vlie_binary_declarations::kotlin_model::{
    KotlinContract, KotlinContractConstant, KotlinContractExpr, KotlinEffect, KotlinEffectKind,
    KotlinInvocationKind,
};

use crate::kotlin_metadata_type_ref;
use vlie_item_tree::TypeRef;

/// Recursion cap when decoding nested `&&`/`||`/`!` contract formulas from
/// untrusted bytecode metadata (`REQ-9889`).
const MAX_CONTRACT_DEPTH: u32 = 64;

/// Which parameter of a Kotlin function a contract effect refers to.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ContractParam {
    /// The extension receiver (or dispatch receiver when the function declares
    /// no extension receiver): `this` in source, index `0` in `@Metadata`.
    Receiver,
    /// A 0-based value parameter (excluding any extension receiver): index
    /// `i + 1` in `@Metadata`.
    Value(usize),
}

/// Which return outcome triggers a `returns(...) implies (...)` effect.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ContractReturn {
    /// Any normal return (`returns()`).
    Normal,
    /// Returning boolean `true` (`returns(true)`).
    True,
    /// Returning boolean `false` (`returns(false)`).
    False,
    /// Returning `null` (`returns(null)`).
    Null,
    /// Returning a non-null value (`returnsNotNull()`).
    NotNull,
}

/// A boolean condition implied by a Kotlin contract effect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContractCond {
    /// `param == null` (`negated == false`) or `param != null` (`negated == true`).
    IsNull { param: ContractParam, negated: bool },
    /// `param is T` (`negated == false`) or `param !is T` (`negated == true`).
    IsType {
        param: ContractParam,
        target_type: Box<TypeRef>,
        negated: bool,
    },
    /// A boolean parameter (or `this` of type `Boolean`) whose call-site
    /// expression supplies its own narrowings (`require(cond)`).
    BoolParam(ContractParam),
    /// Logical negation `!inner`.
    Not(Box<ContractCond>),
    /// Logical conjunction `operands[0] && operands[1] && ...`.
    And(Box<[ContractCond]>),
    /// Logical disjunction `operands[0] || operands[1] || ...`.
    Or(Box<[ContractCond]>),
}

/// One Kotlin contract effect, normalized from either `@kotlin.Metadata` or a
/// source `contract { ... }` block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContractEffect {
    /// `callsInPlace(param, kind)`: `kind` is `None` for
    /// `InvocationKind.UNKNOWN`.
    CallsInPlace {
        param: ContractParam,
        kind: Option<InvocationKind>,
    },
    /// `returns(...) implies conclusion` or `returnsNotNull() implies conclusion`.
    ReturnsImplies {
        outcome: ContractReturn,
        conclusion: ContractCond,
    },
}

/// Convert a decoded `@kotlin.Metadata` contract into normalized
/// [`ContractEffect`]s. Unrecognized or malformed effects are skipped.
pub fn from_kotlin_contract(contract: &KotlinContract) -> Arc<[ContractEffect]> {
    let effects: Vec<ContractEffect> = contract.effects.iter().filter_map(decode_effect).collect();
    Arc::from(effects)
}

fn decode_effect(effect: &KotlinEffect) -> Option<ContractEffect> {
    match effect.kind {
        KotlinEffectKind::CallsInPlace => {
            if effect.conclusion.is_some() {
                return None;
            }
            let [arg] = effect.arguments.as_slice() else {
                return None;
            };
            let param = contract_param(arg.value_parameter?);
            let kind = effect.invocation_kind.map(|k| match k {
                KotlinInvocationKind::AtMostOnce => InvocationKind::Optional,
                KotlinInvocationKind::ExactlyOnce => InvocationKind::ExactlyOnce,
                KotlinInvocationKind::AtLeastOnce => InvocationKind::AtLeastOnce,
            });
            Some(ContractEffect::CallsInPlace { param, kind })
        }
        KotlinEffectKind::ReturnsConstant => {
            let conclusion = decode_cond(effect.conclusion.as_ref()?, 0)?;
            let outcome = match effect.arguments.as_slice() {
                [] => ContractReturn::Normal,
                [arg] => match arg.constant? {
                    KotlinContractConstant::True => ContractReturn::True,
                    KotlinContractConstant::False => ContractReturn::False,
                    KotlinContractConstant::Null => ContractReturn::Null,
                },
                _ => return None,
            };
            Some(ContractEffect::ReturnsImplies {
                outcome,
                conclusion,
            })
        }
        KotlinEffectKind::ReturnsNotNull => {
            if !effect.arguments.is_empty() {
                return None;
            }
            let conclusion = decode_cond(effect.conclusion.as_ref()?, 0)?;
            Some(ContractEffect::ReturnsImplies {
                outcome: ContractReturn::NotNull,
                conclusion,
            })
        }
        KotlinEffectKind::Other(_) => None,
    }
}

/// The parameter a metadata expression numbers `raw`: `0` for the receiver,
/// then the value parameters from `1`.
fn contract_param(raw: u32) -> ContractParam {
    match raw {
        0 => ContractParam::Receiver,
        n => ContractParam::Value(n as usize - 1),
    }
}

fn decode_cond(expr: &KotlinContractExpr, depth: u32) -> Option<ContractCond> {
    if depth >= MAX_CONTRACT_DEPTH {
        return None;
    }
    let embedded = expr
        .value_parameter
        .map(|raw| decode_primitive(contract_param(raw), expr));
    type ContractJoin = fn(Box<[ContractCond]>) -> ContractCond;
    let (children, join): (_, ContractJoin) = if !expr.and.is_empty() {
        (&expr.and, ContractCond::And)
    } else if !expr.or.is_empty() {
        (&expr.or, ContractCond::Or)
    } else {
        return embedded;
    };
    // The flag negates the expression's own condition when it has one.
    let negated = embedded.is_none() && expr.negated;
    let mut operands: Vec<ContractCond> = embedded.into_iter().collect();
    for child in children {
        operands.push(decode_cond(child, depth + 1)?);
    }
    let combined = match operands.len() {
        1 => operands.pop()?,
        _ => join(operands.into_boxed_slice()),
    };
    Some(if negated {
        ContractCond::Not(Box::new(combined))
    } else {
        combined
    })
}

fn decode_primitive(param: ContractParam, expr: &KotlinContractExpr) -> ContractCond {
    if expr.is_null_predicate {
        return ContractCond::IsNull {
            param,
            negated: expr.negated,
        };
    }
    if let Some(ty) = &expr.is_instance_type {
        return ContractCond::IsType {
            param,
            target_type: Box::new(kotlin_metadata_type_ref(ty)),
            negated: expr.negated,
        };
    }
    let base = ContractCond::BoolParam(param);
    if expr.negated {
        ContractCond::Not(Box::new(base))
    } else {
        base
    }
}
