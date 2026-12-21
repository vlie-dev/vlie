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
    /// Whether a value of `self` nullability is assignable to a target of
    /// `target` nullability, ignoring the underlying type. See the
    /// Nullability Rules table in the type representation specification
    /// (`project/specs/SPC-0500-type-representation.md`).
    ///
    /// Only `NotNull` targets reject a non-`NotNull` source — `Nullable` and
    /// `Unknown` targets accept anything, since Java does not statically
    /// enforce nullability on unannotated or platform types.
    pub fn is_assignable_to(self, target: Nullability) -> bool {
        target != Nullability::NotNull || self == Nullability::NotNull
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Nullability::*;

    #[test]
    fn not_null_assignable_to_everything() {
        assert!(NotNull.is_assignable_to(NotNull));
        assert!(NotNull.is_assignable_to(Nullable));
        assert!(NotNull.is_assignable_to(Unknown));
    }

    #[test]
    fn nullable_assignable_only_to_non_not_null_targets() {
        assert!(!Nullable.is_assignable_to(NotNull));
        assert!(Nullable.is_assignable_to(Nullable));
        assert!(Nullable.is_assignable_to(Unknown));
    }

    #[test]
    fn unknown_assignable_only_to_non_not_null_targets() {
        assert!(!Unknown.is_assignable_to(NotNull));
        assert!(Unknown.is_assignable_to(Nullable));
        assert!(Unknown.is_assignable_to(Unknown));
    }
}
