// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inference-supplied facts consulted during name resolution.

use vlie_hir_queries::{ExprId, FunctionLoc};
use vlie_salsa::Db;

/// Inference-dependent facts name resolution reads from above.
///
/// Name resolution sits below type inference, yet whether a Java `switch`
/// statement is enhanced by its selector's type (JLS 14.11.2) — which decides
/// JLS 6.3.2 pattern-variable introductions — depends on inferred types. A
/// caller with inference passes its answer; one without passes
/// [`WrittenFacts`].
pub trait ResolutionFacts<'db> {
    /// Whether the Java `switch` statement `switch` in `func` is enhanced by
    /// its selector's inferred type (JLS 14.11.2), and so completes normally
    /// only through its arms (JLS 14.22).
    fn switch_is_enhanced(
        &self,
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        switch: ExprId<'db>,
    ) -> bool;
}

/// Resolution facts read from syntax and declarations alone, without type
/// inference: a `switch` statement is judged enhanced from its case labels
/// alone.
#[derive(Copy, Clone, Debug)]
pub struct WrittenFacts;

impl<'db> ResolutionFacts<'db> for WrittenFacts {
    fn switch_is_enhanced(
        &self,
        _db: &'db dyn Db,
        _func: FunctionLoc<'db>,
        _switch: ExprId<'db>,
    ) -> bool {
        false
    }
}

/// Resolution facts that delegate `switch_is_enhanced` for a single body `func`
/// to `is_enhanced`.
pub struct SwitchFacts<'a, 'db> {
    func: FunctionLoc<'db>,
    is_enhanced: &'a dyn Fn(ExprId<'db>) -> bool,
}

impl<'a, 'db> SwitchFacts<'a, 'db> {
    /// Constructs facts for `func` using `is_enhanced` for its switches.
    pub fn new(func: FunctionLoc<'db>, is_enhanced: &'a dyn Fn(ExprId<'db>) -> bool) -> Self {
        Self { func, is_enhanced }
    }
}

impl<'db> ResolutionFacts<'db> for SwitchFacts<'_, 'db> {
    fn switch_is_enhanced(
        &self,
        _db: &'db dyn Db,
        func: FunctionLoc<'db>,
        switch: ExprId<'db>,
    ) -> bool {
        func == self.func && (self.is_enhanced)(switch)
    }
}
