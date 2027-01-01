// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_store::path_identity;

/// Two modules, names and paths that spell the same text when joined
/// name different files.
#[test]
fn an_identity_keeps_its_parts_apart() {
    let path = "p/Shared.java";
    let identity = path_identity(Some(("app:main", "test")), path);
    assert_ne!(identity, path_identity(Some(("app", "main:test")), path));
    assert_ne!(identity, path_identity(Some(("app:maintest", "")), path));
    assert_ne!(identity, path_identity(None, path));
    assert_ne!(identity, path_identity(None, "app:maintestp/Shared.java"));
}
