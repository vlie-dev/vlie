// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Three-state nullability: `NotNull`, `Nullable`, `Unknown` (platform type).

/// Nullability of a [`crate::Type`].
///
/// `Unknown` marks a Java platform type with no nullability annotation —
/// distinct from `Nullable` because assigning it to a `NotNull` target is a
/// coercion warning, not a hard error.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Nullability {
    NotNull,
    Nullable,
    Unknown,
}

impl Nullability {
    /// Whether `self` is a subtype of `target` nullability, ignoring the
    /// underlying type. See the Nullability Rules table in the type
    /// representation specification
    /// (`project/specs/SPC-0500-type-representation.md`).
    ///
    /// Only `NotNull` supertypes reject a non-`NotNull` subtype — `Nullable`
    /// and `Unknown` supertypes accept any nullability, while platform
    /// coercion (`Unknown` to `NotNull`) belongs to assignability rather than
    /// subtyping.
    pub fn is_subtype_of(self, target: Nullability) -> bool {
        target != Nullability::NotNull || self == Nullability::NotNull
    }
}
