// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::VlieDatabase;
use vlie_workspace::bootstrap_classpath;

/// Confirms `bootstrap_classpath` adds a `kotlin-stdlib*.jar` entry when one is
/// discoverable on this host. Skips locally, and fails on CI, when no stdlib
/// is found.
#[test]
fn bootstrap_classpath_includes_kotlin_stdlib_when_available() {
    let Some(stdlib_path) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_fixtures::testing::lacks("the Kotlin standard library jar", false);
        return;
    };

    let tmp = tempfile::TempDir::new().unwrap();
    let mut db = VlieDatabase::new();
    let warnings = bootstrap_classpath(&mut db, tmp.path());
    assert!(warnings.is_empty(), "{warnings:?}");

    let classpath = db.classpath().expect("classpath should be set");
    assert!(
        classpath
            .jars(&db)
            .iter()
            .any(|jar| jar.path == stdlib_path),
        "expected classpath to include the detected kotlin-stdlib jar at {stdlib_path:?}"
    );
    assert_eq!(
        db.availability(),
        vlie_salsa::AvailabilityLevel::FullSemantic
    );
}
