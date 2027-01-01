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
            let param = contract_param(arg.value_parameter?)?;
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

fn contract_param(raw: u32) -> Option<ContractParam> {
    match raw {
        0 => Some(ContractParam::Receiver),
        n => usize::try_from(n - 1).ok().map(ContractParam::Value),
    }
}

fn decode_cond(expr: &KotlinContractExpr, depth: u32) -> Option<ContractCond> {
    if depth >= MAX_CONTRACT_DEPTH {
        return None;
    }
    let embedded = match expr.value_parameter {
        Some(raw) => Some(decode_primitive(raw, expr)?),
        None => None,
    };

    if !expr.and.is_empty() {
        let mut operands = Vec::with_capacity(usize::from(embedded.is_some()) + expr.and.len());
        let has_embedded = embedded.is_some();
        if let Some(first) = embedded {
            operands.push(first);
        }
        for child in &expr.and {
            operands.push(decode_cond(child, depth + 1)?);
        }
        let combined = if operands.len() == 1 {
            operands.pop()?
        } else {
            ContractCond::And(operands.into_boxed_slice())
        };
        return Some(if !has_embedded && expr.negated {
            ContractCond::Not(Box::new(combined))
        } else {
            combined
        });
    }

    if !expr.or.is_empty() {
        let mut operands = Vec::with_capacity(usize::from(embedded.is_some()) + expr.or.len());
        let has_embedded = embedded.is_some();
        if let Some(first) = embedded {
            operands.push(first);
        }
        for child in &expr.or {
            operands.push(decode_cond(child, depth + 1)?);
        }
        let combined = if operands.len() == 1 {
            operands.pop()?
        } else {
            ContractCond::Or(operands.into_boxed_slice())
        };
        return Some(if !has_embedded && expr.negated {
            ContractCond::Not(Box::new(combined))
        } else {
            combined
        });
    }

    embedded
}

fn decode_primitive(raw_param: u32, expr: &KotlinContractExpr) -> Option<ContractCond> {
    let param = contract_param(raw_param)?;
    if expr.is_null_predicate {
        return Some(ContractCond::IsNull {
            param,
            negated: expr.negated,
        });
    }
    if let Some(ty) = &expr.is_instance_type {
        return Some(ContractCond::IsType {
            param,
            target_type: Box::new(kotlin_metadata_type_ref(ty)),
            negated: expr.negated,
        });
    }
    let base = ContractCond::BoolParam(param);
    Some(if expr.negated {
        ContractCond::Not(Box::new(base))
    } else {
        base
    })
}

