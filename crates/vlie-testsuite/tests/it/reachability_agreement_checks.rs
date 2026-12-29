// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression checks for the Java reachability agreement runner.

use crate::reachability_agreement;

#[test]
fn reachability_agreement_fails_on_malformed_fixture_header() {
    assert!(
        !reachability_agreement::trials().is_empty(),
        "reachability agreement must discover Java diagnostics fixtures"
    );
    let dir = tempfile::tempdir().expect("tempdir");
    let bad = dir.path().join("Malformed.java");
    std::fs::write(&bad, "//! unknown-header-key: 1\nclass Malformed {}\n").expect("write fixture");
    let err = reachability_agreement::check_fixture(&bad)
        .expect_err("malformed fixture header must fail instead of silently passing");
    let msg = err.message().unwrap_or_default();
    assert!(msg.contains("unknown-header-key"), "{msg}");
}
