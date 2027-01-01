// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use vlie_release_check::release::permitted;

#[test]
fn release_notice_opt_outs_are_absolute() {
    for key in ["CI", "VLIE_NO_RELEASE_CHECK", "VLIE_BUNDLED_SERVER"] {
        assert!(!permitted(
            |name| name == key,
            || panic!("environment opt-out must short-circuit")
        ));
    }
    assert!(!permitted(|_| false, || Some(Some(false))));
    assert!(!permitted(|_| false, || None));
    assert!(permitted(|_| false, || Some(None)));
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(vlie_config::USER_CONFIG_FILE_NAME),
        "release_check = false",
    )
    .unwrap();
    assert!(!permitted(
        |_| false,
        || vlie_config::load_in(dir.path())
            .ok()
            .map(|config| config.release_check)
    ));
}
