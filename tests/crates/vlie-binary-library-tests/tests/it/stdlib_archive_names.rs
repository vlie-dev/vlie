// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_archives::kotlin_stdlib::is_stdlib_jar;

#[test]
fn recognizes_stdlib_jar_names() {
    assert!(is_stdlib_jar("kotlin-stdlib.jar"));
    assert!(is_stdlib_jar("kotlin-stdlib-2.0.21.jar"));
    assert!(!is_stdlib_jar("kotlin-stdlib-sources.jar"));
    assert!(!is_stdlib_jar("kotlin-stdlib-common.jar"));
    assert!(!is_stdlib_jar("kotlin-reflect.jar"));
    assert!(!is_stdlib_jar("kotlin-stdlib-2.0.21-sources.jar"));
}
