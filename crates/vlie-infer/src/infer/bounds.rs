// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bounds on an inference variable, with provenance, and the incorporation
//! rules that cross two bounds into a new constraint.
//!
//! Both reference compilers carry provenance and both memoize the cross
//! product: javac keys an `IncorporationBinaryOp` on the pair of bounds and
//! their operation kind, and K2 tracks a `derivedFrom` set plus a
//! `ConstraintPosition` per constraint. Vlie needs it for the same reason K2
//! does — so an inference failure (`J10002`, `K10003`) can be attributed to the
//! argument that caused it rather than to the solver.

use vlie_salsa::WellKnownType;
use vlie_types::Type;

use super::{Constraint, Rel};

/// Which side of the variable a bound constrains.
///
/// javac's `InferenceBound`, K2's `ConstraintKind`. Both use exactly these
/// three.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum BoundKind {
    /// `T <: α`
    Lower,
    /// `α <: T`
    Upper,
    /// `α = T`
    Equal,
}

/// Where a bound came from, for diagnostics and for cycle attribution.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum BoundSource {
    /// From the type parameter's own declared bound (§18.1.3).
    DeclaredBound,
    /// From matching an argument against a parameter type.
    Argument(u16),
    /// From the call's expected/target type.
    ExpectedType,
    /// From the receiver's own type arguments, or what a builder lambda's body
    /// recorded against its receiver (PCLA).
    Receiver,
    /// A bound contributed by an expression in a postponed Kotlin body.
    BuilderBody(u32),
    /// From an explicit type argument written at the call (§15.12.2.1).
    Explicit,
    /// Derived by incorporation from two existing bounds.
    Incorporated,
    /// Derived by incorporation from a declared bound and call-site
    /// information. Keeps declared-bound attribution for bound-violation
    /// diagnostics (`J10003` / `K10005`) while still counting as information
    /// from the call (`informed` and K2 readiness).
    IncorporatedFromDeclaredBound,
}

impl BoundSource {
    /// Whether attribution came from a body through a receiver or callback.
    pub(crate) fn is_builder_body(self) -> bool {
        matches!(self, Self::Receiver | Self::BuilderBody(_))
    }

    /// Whether this bound is a declared bound or was derived by incorporating
    /// one with call-site information.
    pub(crate) fn is_from_declared_bound(self) -> bool {
        matches!(
            self,
            Self::DeclaredBound | Self::IncorporatedFromDeclaredBound
        )
    }
}

/// One bound on one variable.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bound<'db> {
    pub kind: BoundKind,
    pub ty: Type<'db>,
    pub source: BoundSource,
}

impl<'db> Bound<'db> {
    pub(crate) fn lower(ty: Type<'db>, source: BoundSource) -> Self {
        Self {
            kind: BoundKind::Lower,
            ty,
            source,
        }
    }
    pub(crate) fn upper(ty: Type<'db>, source: BoundSource) -> Self {
        Self {
            kind: BoundKind::Upper,
            ty,
            source,
        }
    }
    pub(crate) fn equal(ty: Type<'db>, source: BoundSource) -> Self {
        Self {
            kind: BoundKind::Equal,
            ty,
            source,
        }
    }
}

/// The bounds accumulated for one variable, kept separated by kind so
/// resolution can ask for exactly the set a step needs.
#[derive(Clone, Debug, Default)]
pub(crate) struct VarBounds<'db> {
    pub lower: Vec<Bound<'db>>,
    pub upper: Vec<Bound<'db>>,
    pub equal: Vec<Bound<'db>>,
}

impl<'db> VarBounds<'db> {
    pub(crate) fn push(&mut self, b: Bound<'db>) {
        match b.kind {
            BoundKind::Lower => self.lower.push(b),
            BoundKind::Upper => self.upper.push(b),
            BoundKind::Equal => self.equal.push(b),
        }
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = &Bound<'db>> {
        self.lower
            .iter()
            .chain(self.upper.iter())
            .chain(self.equal.iter())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.lower.is_empty() && self.upper.is_empty() && self.equal.is_empty()
    }
}

/// How the two bound *types* relate when a variable carries both bounds at
/// once (JLS §18.3; K2 `ConstraintIncorporator.directWithVariable`).
///
/// `Swap` means the implied constraint is `second REL first` rather than
/// `first REL second` — getting this orientation wrong silently inverts every
/// derived constraint, so it is expressed as data and unit-tested rather than
/// written out at each call site.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Implied {
    pub rel: Rel,
    pub swap: bool,
}

/// The §18.3 kind algebra, over bound *kinds* alone.
///
/// | a | b | implies |
/// | --- | --- | --- |
/// | `α = S` | `α = T` | `S = T` |
/// | `α = S` | `α <: T` | `S <: T` |
/// | `α = S` | `T <: α` | `T <: S` |
/// | `S <: α` | `α <: T` | `S <: T` |
///
/// Two bounds on the same side imply nothing here — they are combined at
/// resolution time by `lub`/`glb` instead, and manufacturing a constraint for
/// them would invent facts.
pub(crate) fn implied_kind(a: BoundKind, b: BoundKind) -> Option<Implied> {
    use BoundKind::{Equal, Lower, Upper};
    let (rel, swap) = match (a, b) {
        (Equal, Equal) => (Rel::Equal, false),
        (Equal, Upper) => (Rel::Subtype, false),
        (Upper, Equal) => (Rel::Subtype, true),
        (Equal, Lower) => (Rel::Subtype, true),
        (Lower, Equal) => (Rel::Subtype, false),
        (Lower, Upper) => (Rel::Subtype, false),
        (Upper, Lower) => (Rel::Subtype, true),
        (Lower, Lower) | (Upper, Upper) => return None,
    };
    Some(Implied { rel, swap })
}

/// The constraint implied by holding both bounds at once, ready for
/// reduction, attributed to `source`: the session decides it, so that a
/// contradiction derived from a declared bound is reported as a bound
/// violation (J10003 / K10005) rather than against the call's own arguments
/// or target (J10002 / K10004).
pub(crate) fn implied_constraint<'db>(
    a: &Bound<'db>,
    b: &Bound<'db>,
    source: BoundSource,
) -> Option<Constraint<'db>> {
    let imp = implied_kind(a.kind, b.kind)?;
    let (lhs, rhs) = if imp.swap { (b.ty, a.ty) } else { (a.ty, b.ty) };
    Some(Constraint {
        lhs,
        rhs,
        rel: imp.rel,
        source,
    })
}

/// What a proper bound on a variable of a capture bound implies (JLS
/// 18.3.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CaptureImplied<'db> {
    /// The bound set has no solution.
    False,
    /// `lhs <: rhs` must hold.
    Subtype(Type<'db>, Type<'db>),
    Nothing,
}

/// JLS 18.3.2 for `α`, captured from the wildcard `capture.wildcard` whose
/// type parameter declares `capture.declared`, given the proper bound `b`. A
/// captured variable is a fresh type, so no type equals it and nothing lies
/// below it but a `? super` wildcard's bound; above it lies whatever its
/// bounds reach.
pub(crate) fn capture_implied<'db>(
    db: &'db dyn vlie_salsa::Db,
    capture: &super::CaptureOf<'db>,
    b: &Bound<'db>,
) -> CaptureImplied<'db> {
    use vlie_types::{Nullability, TypeArg, TypeKind};
    // Error types stop cascades (SPC-0570 invariant 1).
    if matches!(b.ty.kind(db), TypeKind::Error) {
        return CaptureImplied::Nothing;
    }
    // JLS 18.3.2 restricts `S <: α -> false` to proper types other than the
    // null type (`Never?` / Java `Never!`).
    if b.kind == BoundKind::Lower
        && matches!(b.ty.kind(db), TypeKind::Never)
        && b.ty.nullability(db) != Nullability::NotNull
    {
        return CaptureImplied::Nothing;
    }
    let is_object =
        |t: Option<Type<'db>>| t.is_none_or(|t| t.is_bare(db, WellKnownType::JavaLangObject));
    match (&capture.wildcard, b.kind) {
        (TypeArg::Invariant(_), _) => CaptureImplied::Nothing,
        (_, BoundKind::Equal) => CaptureImplied::False,
        (TypeArg::Contravariant(lower), BoundKind::Lower) => CaptureImplied::Subtype(b.ty, *lower),
        (_, BoundKind::Lower) => CaptureImplied::False,
        // Above a `? extends T` capture lies what `T` reaches when the
        // declared bound is `Object`, and what that bound reaches when `T`
        // is; when neither is, JLS 18.3.2 implies nothing.
        (TypeArg::Covariant(t), BoundKind::Upper) if is_object(capture.declared) => {
            CaptureImplied::Subtype(*t, b.ty)
        }
        (TypeArg::Covariant(t), BoundKind::Upper) if !is_object(Some(*t)) => {
            CaptureImplied::Nothing
        }
        (_, BoundKind::Upper) => match capture.declared {
            Some(declared) if !is_object(Some(declared)) => CaptureImplied::Subtype(declared, b.ty),
            _ => CaptureImplied::Nothing,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use BoundKind::{Equal, Lower, Upper};

    #[test]
    fn same_side_bounds_imply_no_constraint() {
        // Two lower bounds are combined by lub at resolution time, two uppers
        // by glb; §18.3 has no cross rule for either, and inventing one would
        // manufacture a constraint the program never stated.
        assert_eq!(implied_kind(Lower, Lower), None);
        assert_eq!(implied_kind(Upper, Upper), None);
    }

    #[test]
    fn equality_crossed_with_a_bound_keeps_the_bounds_own_direction() {
        // `α = S` with `α <: T` is `S <: T` (no swap): the equal type is the
        // subtype side. `α = S` with `T <: α` is `T <: S` (swap): the lower
        // bound's type is the subtype side. An inverted orientation here would
        // reverse every derived constraint in the system.
        assert_eq!(
            implied_kind(Equal, Upper),
            Some(Implied {
                rel: Rel::Subtype,
                swap: false
            })
        );
        assert_eq!(
            implied_kind(Equal, Lower),
            Some(Implied {
                rel: Rel::Subtype,
                swap: true
            })
        );
    }

    #[test]
    fn a_lower_and_an_upper_bound_imply_lower_subtype_upper() {
        // `S <: α` and `α <: T` give `S <: T` — the transitivity that makes
        // incorporation find contradictions at all.
        assert_eq!(
            implied_kind(Lower, Upper),
            Some(Implied {
                rel: Rel::Subtype,
                swap: false
            })
        );
        assert_eq!(
            implied_kind(Upper, Lower),
            Some(Implied {
                rel: Rel::Subtype,
                swap: true
            })
        );
    }

    #[test]
    fn two_equalities_imply_equality() {
        assert_eq!(
            implied_kind(Equal, Equal),
            Some(Implied {
                rel: Rel::Equal,
                swap: false
            })
        );
    }

    #[test]
    fn capture_implied_absorbs_error_and_null_lower_bounds() {
        let db = vlie_salsa::TestDb::default();
        let owner = vlie_salsa::TypeId::new(
            db.db(),
            vlie_salsa::DeclOrigin::Error,
            vlie_salsa::FqName::from_segments("", &["Box"]),
        );
        let capture = super::super::CaptureOf {
            owner,
            index: 0,
            wildcard: vlie_types::TypeArg::Star,
            declared: None,
        };
        let err = Bound::equal(
            vlie_types::Type::new_error(db.db()),
            BoundSource::Incorporated,
        );
        assert_eq!(
            capture_implied(db.db(), &capture, &err),
            CaptureImplied::Nothing
        );
        let null_lower = Bound::lower(
            vlie_types::Type::null_type(db.db()),
            BoundSource::Argument(0),
        );
        assert_eq!(
            capture_implied(db.db(), &capture, &null_lower),
            CaptureImplied::Nothing
        );
    }

    #[test]
    fn capture_implied_absorbs_java_null_type_lower_bound() {
        let db = vlie_salsa::TestDb::default();
        let owner = vlie_salsa::TypeId::new(
            db.db(),
            vlie_salsa::DeclOrigin::Error,
            vlie_salsa::FqName::from_segments("", &["Box"]),
        );
        let capture = super::super::CaptureOf {
            owner,
            index: 0,
            wildcard: vlie_types::TypeArg::Star,
            declared: None,
        };
        let java_null_lower = Bound::lower(
            vlie_types::Type::java_null_type(db.db()),
            BoundSource::Argument(0),
        );
        assert_eq!(
            capture_implied(db.db(), &capture, &java_null_lower),
            CaptureImplied::Nothing
        );
    }
}
