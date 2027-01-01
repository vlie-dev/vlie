// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Opt-in per-body lowering facts extraction and compiler-independent semantic
//! type records.

#[cfg(test)]
use vlie_test_support as _;

/// Opt-in per-body lowering facts extraction.
pub mod lowering_facts;
/// Compiler-independent semantic type observations.
pub mod type_records;

pub use lowering_facts::{
    BodyInferenceWithFacts, BodyLoweringFacts, CapturedMutableLocal, CapturedWrite, Coercion,
    CoercionKind, LoweringFactsInput, LoweringInvocation, LoweringLambdaReceiver,
    LoweringReferenceSite, extract_lowering_facts,
};
