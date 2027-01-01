// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Verifies committed test fixtures for `vlie-ext-wasm-tests` are present.

use vlie_test_support as _;

use std::path::Path;

#[test]
fn committed_fixtures_exist() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/repeat.wat");
    assert!(path.exists(), "missing fixture: {}", path.display());
}
