// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a [`Type`](crate::Type) contains anywhere in its structure, computed
//! once when the type is interned (ADR-0872).

use std::ops::BitOr;

/// The structural facts about a type that inference and its checks ask over
/// and over: whether it is or contains an inference variable, a transient
/// capture, an unresolved type, a type parameter, a type Kotlin reads
/// otherwise, a warning enhancement or a platform nullability.
///
/// [`Type::new`](crate::Type::new) computes the flags from the type's own
/// kind and nullability and the flags of its direct children, so a question that used to walk
/// the whole type is one bit test. The children are a class type's arguments
/// and enclosing type, an array's element, a function type's receiver,
/// parameters and return, an intersection's parts, a flexible type's bounds
/// and a capture's bounds.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct TypeFlags(u8);

impl TypeFlags {
    /// No flag set: a ground, resolved type with no type parameter in it.
    pub const NONE: Self = Self(0);
    /// The type is or contains a [`TypeKind::InferVar`](crate::TypeKind::InferVar).
    pub const HAS_INFER_VAR: Self = Self(1);
    /// The type is or contains a capture minted at a
    /// [`CaptureSite`](crate::CaptureSite) other than `Expression`, one that
    /// lives only while one invocation is checked (ADR-0541).
    pub const HAS_TRANSIENT_CAPTURE: Self = Self(1 << 1);
    /// The type is or contains `Error`, or a class type whose class didn't
    /// resolve.
    pub const HAS_ERROR: Self = Self(1 << 2);
    /// The type is or contains a [`TypeKind::TypeParam`](crate::TypeKind::TypeParam).
    pub const HAS_TYPE_PARAM: Self = Self(1 << 3);
    /// The type is or contains one Kotlin may read as a class of its own: a
    /// kind only Java's types have, a
    /// [`TypeKind::Primitive`](crate::TypeKind::Primitive), `void` or a
    /// [`TypeKind::Array`](crate::TypeKind::Array), or a class of
    /// `java.lang` or a package below it.
    pub const HAS_JAVA_TYPE: Self = Self(1 << 4);
    /// The type or a descendant carries a [`crate::WarningEnhancement`] from
    /// a warning-mode Java annotation or synthetic explicit-type-argument
    /// flexibility.
    pub const HAS_ENHANCED_FOR_WARNING: Self = Self(1 << 5);
    /// The type or a part of it has the platform nullability,
    /// [`Nullability::Unknown`](crate::Nullability::Unknown). The type of a
    /// warning enhancement is no such part.
    pub const HAS_PLATFORM_NULLABILITY: Self = Self(1 << 6);
    /// The flags no type stored in an `InferenceResult` may carry, because
    /// each names solver state of one call (REQ-2401).
    pub const SOLVER_STATE: Self = Self(Self::HAS_INFER_VAR.0 | Self::HAS_TRANSIENT_CAPTURE.0);

    /// Whether any flag of `other` is set in `self`.
    pub fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// The flags of `self` that aren't in `other`.
    pub(crate) fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

impl BitOr for TypeFlags {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solver_state_is_infer_var_or_transient_capture() {
        assert!(TypeFlags::SOLVER_STATE.intersects(TypeFlags::HAS_INFER_VAR));
        assert!(TypeFlags::SOLVER_STATE.intersects(TypeFlags::HAS_TRANSIENT_CAPTURE));
        assert!(
            !TypeFlags::SOLVER_STATE.intersects(TypeFlags::HAS_ERROR | TypeFlags::HAS_TYPE_PARAM)
        );
    }

    #[test]
    fn none_intersects_nothing() {
        assert!(!TypeFlags::NONE.intersects(TypeFlags::SOLVER_STATE));
    }
}
