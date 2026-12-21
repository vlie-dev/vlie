// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A single physical file participates in distinct Kotlin compilation views.

use vlie_salsa::{VlieDatabase, can_read_internal, kotlinc_options_of};
use vlie_vfs::Vfs;

#[test]
fn shared_source_has_transitive_views_and_directed_friends() {
    let dir = tempfile::tempdir().expect("Kotlin compilation fixture");
    let root = dir
        .path()
        .canonicalize()
        .expect("Kotlin compilation fixture");
    for path in ["shared", "tests", ".vlie"] {
        std::fs::create_dir(root.join(path)).expect("Kotlin compilation fixture");
    }
    std::fs::write(root.join("shared/Common.kt"), "internal class Common")
        .expect("Kotlin compilation fixture");
    std::fs::write(root.join("tests/Test.kt"), "class Test").expect("Kotlin compilation fixture");
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version":3,"modules":[{"id":"app",
        "source_roots":[{"path":"shared","kind":"source","language":"kotlin"},
          {"path":"tests","kind":"test","language":"kotlin"}],
        "compilations":[
          {"name":"commonMain","target_platform":"common","source_roots":["shared"],"scopes":[]},
          {"name":"nativeMain","target_platform":"native","kmp_depends_on":["commonMain"],
           "source_roots":[],"scopes":[]},
          {"name":"appleMain","target_platform":"native","kmp_depends_on":["nativeMain"],
           "source_roots":[],"scopes":[],"kotlin_compiler_args":["-Xcontext-parameters"]},
          {"name":"commonTest","target_platform":"common","friend_compilations":["commonMain"],
           "source_roots":[],"scopes":["test"]},
          {"name":"appleTest","target_platform":"native","friend_compilations":["appleMain"],"kmp_depends_on":["commonTest"],
           "source_roots":["tests"],"scopes":["test"]}]}]}"#,
    )
    .expect("Kotlin compilation fixture");
    let mut db = VlieDatabase::default();
    vlie_workspace::bootstrap_workspace(&mut db, &mut Vfs::new(), &root);
    let table = db.file_compilations().expect("Kotlin compilation fixture");
    let file = |name: &str| {
        *table
            .by_file(&db)
            .iter()
            .find(|(_, id)| id.name == name)
            .expect("Kotlin compilation fixture")
            .0
    };
    let main = file("appleMain");
    let test = file("appleTest");
    assert_ne!(file("commonMain"), main);
    assert!(can_read_internal(&db, main, file("commonMain")));
    assert!(can_read_internal(&db, test, main));
    assert!(can_read_internal(&db, test, file("nativeMain")));
    assert!(can_read_internal(&db, test, file("commonMain")));
    assert!(!can_read_internal(&db, main, test));
    assert!(
        kotlinc_options_of(&db, main)
            .expect("Kotlin compilation fixture")
            .context_parameters
    );
}
