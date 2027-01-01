// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scope types for function-level name resolution.
//!
//! Types are defined in `vlie-hir-queries` (where they are built by the lowering pass)
//! and re-exported here so resolution consumers can depend on a single crate.

pub use vlie_hir_queries::{
    BodyScopes, ImplicitReceiver, ImplicitReceiverKind, IntroductionRule, PatternIntroduction,
    ScopeData, ScopeIdx, ScopeKind,
};
