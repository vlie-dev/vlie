// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;
use vlie_type_model::TypeFlags;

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
