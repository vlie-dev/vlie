// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public benchmark harness facts, answer judging, protocol client,
//! process lifecycle, and comparison contract tests.

use vlie_test_support as _;

use std::path::Path;

#[test]
fn committed_fixtures_exist() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/facts-sample.jsonl");
    assert!(path.exists(), "missing fixture: {}", path.display());
}
