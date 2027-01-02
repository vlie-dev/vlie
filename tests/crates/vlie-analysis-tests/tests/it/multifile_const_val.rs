// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::Arc;

use vlie_salsa::{ClasspathInput, JarEntry};
use vlie_test_mocks::TestDb;

/// Kotlin `const val`s initialized from public `const val`s in both parts of a
/// `@file:JvmMultifileClass` library must fold to compile-time constants so
/// Java callers can use them in annotations (`J15028`), switch `case` labels
/// (`J22017`), and narrowing conversions (`J08002`) without diagnostics.
#[test]
fn java_uses_kotlin_consts_folded_from_two_part_multifile_jar() {
    let jar_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/kotlin-multifile-overloads.jar");
    let hash = vlie_runtime::hash_classpath_entry_cached(&jar_path)
        .expect("kotlin-multifile-overloads.jar fixture");
    let mut jars = vec![JarEntry::new(jar_path, *hash.as_bytes())];
    if let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() {
        let fp = vlie_binary_archives::archive_version_fingerprint(&stdlib);
        jars.push(JarEntry::new(stdlib, fp));
    }
    if let Some(jdk) = vlie_binary_archives::jdk_jar_entry() {
        jars.push(jdk.clone());
    }

    let mut db = TestDb::new();
    let (_kt_file, _) = db.add_file_at(
        "A.kt",
        r#"
import lib.flow.FIRST
import lib.flow.SECOND

const val X1: Int = FIRST
const val X2: Int = SECOND
"#,
        vlie_core::Language::Kotlin,
    );
    let (java_file, _) = db.add_file_at(
        "Use.java",
        r#"
@interface I {
    int value();
}

@I(AKt.X1)
class Use {
    @I(AKt.X2)
    int switchOn(int n) {
        switch (n) {
            case AKt.X1:
                return 1;
            case AKt.X2:
                return 2;
            default:
                return 0;
        }
    }

    byte narrowFirst() {
        return AKt.X1;
    }

    byte narrowSecond() {
        return AKt.X2;
    }
}
"#,
        vlie_core::Language::Java,
    );
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars.as_slice()));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let diags = vlie_analysis::all_diagnostics(db.db(), java_file);
    assert!(
        diags.is_empty(),
        "expected no Java diagnostics when using constants folded from a two-part multifile jar, got {diags:?}"
    );
}
