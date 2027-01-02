// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_salsa::{ClasspathInput, JarEntry};
use vlie_test_mocks::TestDb;

#[test]
fn java_star_import_does_not_shadow_kotlin_list() {
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return;
    };
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let hash = vlie_runtime::hash_file(&stdlib).expect("standard library jar");
    let jars = Arc::from([jdk.clone(), JarEntry::new(stdlib, *hash.as_bytes())]);
    let source = r#"
import java.awt.*

fun f(items: List<String>): Boolean {
    for (item in items) {}
    return items.isNotEmpty()
}
"#;
    let (mut test_db, file) = TestDb::single_kotlin(source);
    let classpath = ClasspathInput::new(test_db.db(), jars);
    test_db.db_mut().set_classpath(classpath);
    test_db.seal_workspace();
    let diagnostics = vlie_inference_bodies::type_diagnostics(test_db.db(), file);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}
