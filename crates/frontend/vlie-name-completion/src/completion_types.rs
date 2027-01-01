// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Owned name completion candidates.

use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_hir_queries::BindingId;
use vlie_salsa::TypeId;

/// A candidate from `visible_names_at` — a name visible at a given scope position.
///
/// `PartialEq` is derived because Salsa backdates on it: `visible_names_in_scope`
/// is memoized, and an equality that missed a change would suppress
/// invalidation of everything downstream. Structural by construction — see the
/// guard in `crates/vlie-salsa/tests/it/partial_eq_guard.rs`.
#[derive(Clone, Debug, PartialEq)]
pub struct CompletionCandidate<'db> {
    /// The name as it appears in source.
    pub name: SmolStr,
    /// What this name refers to.
    pub kind: CompletionCandidateKind<'db>,
}

/// Discriminates what a `CompletionCandidate` resolves to.
#[derive(Clone, Debug, PartialEq)]
pub enum CompletionCandidateKind<'db> {
    /// A locally-bound variable or parameter.
    Local(BindingId<'db>),
    /// A local variable or parameter of the body `owner`, which declares the
    /// local or anonymous class whose member's body sees it (JLS 15.9.5,
    /// 6.3), as [`vlie_name_resolution::ResolvedName::Captured`] names one.
    Captured {
        owner: vlie_hir_queries::FunctionLoc<'db>,
        binding: BindingId<'db>,
    },
    /// A top-level function or script property in the file's item tree.
    TopLevel { file: FileId, item_index: u32 },
    /// A member (method, field, property) of a known owner type.
    Member {
        owner: TypeId<'db>,
        member_index: u32,
    },
    /// A type declaration (class, interface, enum, object, …).
    Type(TypeId<'db>),
    /// A Kotlin extension member whose receiver type is known.
    Extension {
        receiver: TypeId<'db>,
        member_index: u32,
    },
}

