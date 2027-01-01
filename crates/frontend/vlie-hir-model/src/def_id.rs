// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR definition identifier and kind.

use vlie_salsa::TypeId;

use crate::BindingId;
use crate::FunctionLoc;

/// Globally unique identifier for any definition.
///
/// Every variant holds interned handles or small integers, so a `DefId` is
/// `Copy` and compares without touching the heap (ADR-0862 step 6).
#[derive(Copy, Clone, PartialEq, Eq, Hash)]
pub struct DefId<'db> {
    pub kind: DefKind<'db>,
}

impl<'db> DefId<'db> {
    pub fn new(kind: DefKind<'db>) -> Self {
        Self { kind }
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Hash)]
pub enum DefKind<'db> {
    /// Type (class, interface, enum, etc.) — wraps TypeId.
    Type(TypeId<'db>),
    /// A Kotlin type alias, distinct from the type it expands to.
    TypeAlias(vlie_declaration_index::TypeAliasLoc<'db>),
    /// Function/method — wraps MemberId.
    Function(MemberId<'db>),
    /// Field — wraps MemberId.
    Field(MemberId<'db>),
    /// Property (Kotlin) — wraps MemberId.
    Property(MemberId<'db>),
    /// Constructor — wraps MemberId.
    Constructor(MemberId<'db>),
    /// Local variable (function-scoped).
    /// STABILITY: Local DefIds are only meaningful within a single revision of
    /// `inference`. If a body is re-lowered and BindingId indices shift, stale
    /// local DefIds from a previous revision must not be compared against new ones.
    /// In practice this is safe because `inference` always reads from the current
    /// `function_body` result — no cross-revision local DefId comparisons occur.
    Local {
        body_owner: FunctionLoc<'db>,
        binding: BindingId<'db>,
    },
    /// Type parameter.
    TypeParam { owner: TypeId<'db>, index: u16 },
    /// A qualified package name in a declaration or reference.
    Package(vlie_salsa::Name<'db>),
}

/// A member of a type: the type that declares it and the member's index in
/// that type's declaration (`vlie_declaration_index::type_decl(db, owner).member(db, index)`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct MemberId<'db> {
    /// The type that declares the member.
    pub owner: TypeId<'db>,
    /// The member's index in its owner's declaration.
    pub index: u32,
}

impl<'db> MemberId<'db> {
    /// The member at `index` of `owner`.
    pub fn new(owner: TypeId<'db>, index: u32) -> Self {
        Self { owner, index }
    }
}
