// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_type_model::TypeFlags;

#[test]
fn solver_state_is_infer_var_or_transient_capture() {
    assert!(TypeFlags::SOLVER_STATE.intersects(TypeFlags::HAS_INFER_VAR));
    assert!(TypeFlags::SOLVER_STATE.intersects(TypeFlags::HAS_TRANSIENT_CAPTURE));
    assert!(!TypeFlags::SOLVER_STATE.intersects(TypeFlags::HAS_ERROR | TypeFlags::HAS_TYPE_PARAM));
}

#[test]
fn none_intersects_nothing() {
    assert!(!TypeFlags::NONE.intersects(TypeFlags::SOLVER_STATE));
}

/// The facts are independent: each has a bit of its own, and joining two
/// keeps both.
#[test]
fn each_flag_is_told_from_every_other() {
    let flags = [
        TypeFlags::HAS_INFER_VAR,
        TypeFlags::HAS_TRANSIENT_CAPTURE,
        TypeFlags::HAS_ERROR,
        TypeFlags::HAS_TYPE_PARAM,
        TypeFlags::HAS_JAVA_TYPE,
        TypeFlags::HAS_ENHANCED_FOR_WARNING,
        TypeFlags::HAS_PLATFORM_NULLABILITY,
    ];
    for (i, a) in flags.into_iter().enumerate() {
        for (j, b) in flags.into_iter().enumerate() {
            assert_eq!(a.intersects(b), i == j, "{a:?}, {b:?}");
            assert!((a | b).intersects(a) && (a | b).intersects(b));
        }
        assert_eq!(a | TypeFlags::NONE, a);
    }
    assert_eq!(TypeFlags::default(), TypeFlags::NONE);
}
