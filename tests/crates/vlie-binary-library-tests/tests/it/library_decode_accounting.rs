// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_library_index::timing::*;

#[test]
fn background_decode_is_not_charged_to_analysis() {
    assert!(!is_background());
    in_background(|| {
        assert!(in_background(|| measure_decode(|| is_background())));
        assert!(is_background());
    });
    assert!(!is_background());
    let result = std::panic::catch_unwind(|| in_background(|| panic!("cancelled")));
    assert!(result.is_err());
    assert!(!is_background());
}
