// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incremental graph, module path, and placement tests.

use std::collections::BTreeMap;

use vlie_core::Language;

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_analysis_modules::module_graph::module_path::unnamed_module_resolved;
use vlie_analysis_modules::module_graph::{ModulePath, graph_with_jdk, projection};

/// REQ-5461, REQ-9422: `--limit-modules` names modules whose `requires`
/// bound what the compilation observes, so a file's projection keeps
/// them: the unnamed module of a compilation limited to `lib`, which
/// requires `java.sql`, resolves `java.sql` through the file's
/// projection as through the whole graph.
#[test]
fn a_files_projection_keeps_the_requires_of_its_limit_modules() {
    let Some(jdk) = vlie_gold::jdk_jar_entry() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = vlie_salsa::TestDb::new();
    db.add_file_at(
        "lib/module-info.java",
        "module lib { requires java.sql; }\n",
        Language::Java,
    );
    let (use_sf, use_id) = db.add_file_at(
        "app/Use.java",
        "class Use { java.sql.Connection c; }\n",
        Language::Java,
    );
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);
    let javac = Arc::new(vlie_salsa::JavacOptions {
        limit_modules: Some(vec![SmolStr::new("lib")]),
        ..Default::default()
    });
    let opts = vlie_salsa::CompilerOptions::new(
        db.db(),
        BTreeMap::new(),
        BTreeMap::new(),
        javac.clone(),
        BTreeMap::new(),
        Arc::default(),
    );
    vlie_salsa::Db::set_compiler_options(db.db_mut(), opts);
    db.seal_workspace();

    let target = vlie_core::JavaVersion::LATEST;
    let path = ModulePath::default();
    let projected = projection::file_graph(db.db(), use_sf);
    let whole = graph_with_jdk(
        db.db(),
        vlie_library_index::jdk_module_archive_for_file(db.db(), use_id),
    );
    let from_file = unnamed_module_resolved(&projected, &javac, &path, target);
    let from_compilation = unnamed_module_resolved(&whole, &javac, &path, target);
    assert!(
        from_compilation.contains("java.sql"),
        "lib requires java.sql, so the limit observes it: {from_compilation:?}"
    );
    assert_eq!(from_file, from_compilation);
    assert_eq!(projected.requires_of("lib"), whole.requires_of("lib"));
}
