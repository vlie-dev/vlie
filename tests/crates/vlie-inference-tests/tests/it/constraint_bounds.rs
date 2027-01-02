// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use BoundKind::{Equal, Lower, Upper};
use vlie_inference_constraints::bounds::{
    Bound, BoundKind, BoundSource, CaptureImplied, Implied, capture_implied, implied_kind,
};
use vlie_inference_constraints::{CaptureOf, Rel};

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
    let db = vlie_test_mocks::TestDb::default();
    let owner = vlie_salsa::TypeId::new(
        db.db(),
        vlie_salsa::DeclOrigin::Error,
        vlie_salsa::FqName::from_segments("", &["Box"]),
    );
    let capture = CaptureOf {
        owner,
        index: 0,
        wildcard: vlie_type_model::TypeArg::Star,
        declared: None,
    };
    let err = Bound::equal(
        vlie_type_model::Type::new_error(db.db()),
        BoundSource::Incorporated,
    );
    assert_eq!(
        capture_implied(db.db(), &capture, &err),
        CaptureImplied::Nothing
    );
    let null_lower = Bound::lower(
        vlie_type_model::Type::null_type(db.db()),
        BoundSource::Argument(0),
    );
    assert_eq!(
        capture_implied(db.db(), &capture, &null_lower),
        CaptureImplied::Nothing
    );
}

#[test]
fn capture_implied_absorbs_java_null_type_lower_bound() {
    let db = vlie_test_mocks::TestDb::default();
    let owner = vlie_salsa::TypeId::new(
        db.db(),
        vlie_salsa::DeclOrigin::Error,
        vlie_salsa::FqName::from_segments("", &["Box"]),
    );
    let capture = CaptureOf {
        owner,
        index: 0,
        wildcard: vlie_type_model::TypeArg::Star,
        declared: None,
    };
    let java_null_lower = Bound::lower(
        vlie_type_model::Type::java_null_type(db.db()),
        BoundSource::Argument(0),
    );
    assert_eq!(
        capture_implied(db.db(), &capture, &java_null_lower),
        CaptureImplied::Nothing
    );
}
