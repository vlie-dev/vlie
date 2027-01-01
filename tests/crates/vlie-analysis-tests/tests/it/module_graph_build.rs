// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::Arc;
use vlie_analysis_modules::module_graph::module_graph;
use vlie_core::Language;

/// REQ-9903: a `module-info.java` the build's compiler skips declares no
/// module, so the files beside it stay in the unnamed module.
#[test]
fn a_descriptor_outside_the_default_build_declares_no_module() {
    let named = |built: bool| {
        let mut db = vlie_salsa::TestDb::new();
        let (_, file_id) = db.add_file_at(
            "src/module-info.java",
            "module m { exports p; }\n",
            Language::Java,
        );
        db.add_file_at(
            "src/p/A.java",
            "package p;\npublic class A {}\n",
            Language::Java,
        );
        db.seal_workspace();
        if !built {
            let inner = db.db_mut();
            let default_build =
                vlie_salsa::DefaultBuild::new(inner, std::collections::BTreeSet::from([file_id]));
            inner.set_default_build(default_build);
        }
        module_graph(db.db()).has_named_module
    };
    assert!(named(true));
    assert!(!named(false));
}

/// A JDK replaced in place keeps its path, and the classpath pool records
/// it with a new hash, so the graph's JDK modules are converted again
/// from freshly read descriptors; an unchanged pool reuses both memos.
#[test]
fn a_jdk_replaced_in_place_rebuilds_the_graphs_jdk_modules() {
    use parking_lot::Mutex;
    use salsa::Setter;
    use vlie_salsa::{ClasspathInput, JarEntry};

    let logs: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
    let mut db = vlie_salsa::TestDb::with_logs(Arc::clone(&logs));
    db.add_file_at("A.java", "class A {}\n", Language::Java);
    let image = PathBuf::from("/replaced-jdk/lib/modules");
    let classpath =
        ClasspathInput::new(db.db(), Arc::from([JarEntry::new(image.clone(), [1; 16])]));
    vlie_salsa::Db::set_classpath(db.db_mut(), classpath);
    db.seal_workspace();
    let executed = |logs: &Mutex<Option<Vec<String>>>| {
        let events = logs.lock().replace(Vec::new()).unwrap_or_default();
        [
            "jdk_modules_for_archive",
            "jdk_module_descriptors_for_archive",
        ]
        .map(|query| events.iter().filter(|e| e.contains(query)).count())
    };

    *logs.lock() = Some(Vec::new());
    module_graph(db.db());
    assert_eq!(executed(&logs), [1, 1], "the first graph reads the JDK");
    module_graph(db.db());
    assert_eq!(executed(&logs), [0, 0], "an unchanged pool reuses both");

    classpath
        .set_jars(db.db_mut())
        .to(Arc::from([JarEntry::new(image, [2; 16])]));
    module_graph(db.db());
    assert_eq!(
        executed(&logs),
        [1, 1],
        "a new archive hash must read and convert the descriptors again"
    );
}
