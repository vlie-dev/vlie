// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared callables used by editor features.

pub use vlie_analysis::callables::*;

use vlie_hir_queries::{DefKind, ExprId, InferenceResult, MemberId};

/// The callable declaration that inference resolved at `expr`.
pub fn call_member<'db>(
    inference: &InferenceResult<'db>,
    expr: ExprId<'db>,
) -> Option<MemberId<'db>> {
    let resolved = inference
        .call_resolutions
        .get(expr)
        .or_else(|| inference.constructor_resolution(expr))?;
    match resolved.kind {
        DefKind::Function(m) | DefKind::Constructor(m) => Some(m),
        _ => None,
    }
}

#[cfg(test)]
pub mod tests;
#[cfg(all(not(test), feature = "test-utils"))]
/// Test-fixture archive helpers re-exported for downstream `vlie-ide-*` tests.
pub mod tests {
    pub use crate::test_fixtures::{use_archives, use_fixture_archives};
}
