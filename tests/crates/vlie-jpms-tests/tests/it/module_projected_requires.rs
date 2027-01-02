// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incremental graph, module path, and placement tests.

use vlie_jpms::module_path::unnamed_module_resolved;
use vlie_jpms::{ModulePath, graph_with_jdk, projection};

use crate::archives::Archives;
use crate::graphs::options;
use crate::project::Project;

/// REQ-5461, REQ-9422: `--limit-modules` names modules whose `requires`
/// bound what the compilation observes, so a file's projection keeps
/// them: the unnamed module of a compilation limited to `lib`, which
/// requires `java.sql`, resolves `java.sql` through the file's
/// projection as through the whole graph.
#[test]
fn a_files_projection_keeps_the_requires_of_its_limit_modules() {
    let args = ["--limit-modules", "lib"];
    let project = Project::new(&[
        (
            "lib/module-info.java",
            "module lib { requires java.sql; }\n",
        ),
        ("app/Use.java", "class Use { java.sql.Connection c; }\n"),
    ])
    .with_archives(Archives::new().standard_jdk())
    .javac(&args);
    let (db, file) = (project.db.db(), project.file("app/Use.java"));
    let javac = options(&args);

    let target = vlie_core::JavaVersion::LATEST;
    let path = ModulePath::default();
    let projected = projection::file_graph(db, file);
    let archive = vlie_library_index::jdk_module_archive_for_file(db, file.file_id(db));
    let whole = graph_with_jdk(db, archive);
    let from_file = unnamed_module_resolved(&projected, &javac, &path, target);
    let from_compilation = unnamed_module_resolved(&whole, &javac, &path, target);
    assert!(
        from_compilation.contains("java.sql"),
        "lib requires java.sql, so the limit observes it: {from_compilation:?}"
    );
    assert_eq!(from_file, from_compilation);
    assert_eq!(projected.requires_of("lib"), whole.requires_of("lib"));
}
