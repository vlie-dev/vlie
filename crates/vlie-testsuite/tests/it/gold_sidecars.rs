// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gold sidecar comparison preserves the fixture's source bytes (REQ-9406).

use vlie_gold::layer::assert_sidecar;

#[test]
fn sidecar_comparison_preserves_crlf() {
    let directory = tempfile::tempdir().expect("temporary gold directory");
    let path = directory.path().join("source.gold");
    let source = "## Source\nval a = '\r\n'\n";
    std::fs::write(&path, source).expect("writing the sidecar");
    assert_sidecar(&path, source);
    if std::env::var_os("UPDATE_EXPECT").is_none() {
        let normalized = source.replace("\r\n", "\n");
        assert!(std::panic::catch_unwind(|| assert_sidecar(&path, &normalized)).is_err());
    }
}
