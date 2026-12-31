// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unified type representation for Java and Kotlin.
//!
//! All resolved types are Salsa-interned [`Type`] values for O(1) equality.
//! [`InferTy`] is the separate, transient representation used only while a
//! single body is being inferred.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Captures bounded by each other are one interned type each, whichever bound they are read through. | pure data structure or algorithm | REQ-2446 | `kind::capture::tests::mutually_bounded_captures_read_through_each_other_as_themselves` |
//! | A capture outside a cycle takes the place of its placeholder in the bounds that name it. | pure data structure or algorithm | REQ-2446 | `kind::capture::tests::a_capture_no_cycle_leads_back_to_is_put_in_the_bounds_that_name_it` |
//! | A rewrite of a capture's bounds reaches the whole cycle, so its captures stay one group. | pure data structure or algorithm | REQ-2446 | `kind::capture::tests::mapping_the_bounds_of_a_capture_keeps_its_cycle_one_group` |
//! | A capture that is its own bound is bounded by the error type. | an error path that no source file can reach | REQ-1202 | `kind::capture::tests::a_capture_that_is_its_own_bound_is_bounded_by_the_error_type` |
//! | Following upper bounds ends for a chain that leads back into itself. | an error path that no source file can reach | REQ-1202 | `kind::capture::tests::a_chain_of_upper_bounds_that_never_ends_reads_as_the_error_type` |
//! | `InferTy` does not implement `salsa::SalsaValue` and cannot enter Salsa outputs. | pure data structure or algorithm | REQ-2007 | `infer_ty::tests::infer_ty_does_not_implement_salsa_value` |

#[cfg(test)]
use vlie_test_support as _;

pub mod constant;
mod flags;
mod infer_ty;
mod kind;
pub mod mapping;
mod nullability;
mod primitive;
mod type_arg;

pub use flags::TypeFlags;
pub use infer_ty::{InferTy, InferenceVarId};
pub use kind::{
    CaptureBounds, CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Type, TypeKind,
    WarningEnhancement, WarningEnhancementOrigin,
};
pub use nullability::Nullability;
pub use primitive::PrimitiveType;
pub use type_arg::TypeArg;
