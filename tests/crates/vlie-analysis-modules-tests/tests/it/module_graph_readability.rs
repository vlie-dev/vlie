// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which modules and archives a module reads, and which module a file is in.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_analysis_modules::module_graph::module_diagnostics;
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;

use crate::archives::{Archives, ClassFile, ModuleInfo};
use crate::graphs::{compile, depends};
use crate::project::{DiagnosticProject as _, Expected, Project};

/// REQ-6964: a qualified export names a module of a build module that
/// depends on the exporting one, which javac compiling the exporter
/// doesn't see, so J25034 reports it; with no edges stated, it is seen.
#[test]
fn a_dependent_build_modules_module_is_not_observable() {
    let not_found = |edges: bool| {
        let mut db = vlie_salsa::TestDb::new();
        let (core, core_id) = db.add_file_at(
            "core/module-info.java",
            "module core {\n    exports p to ext;\n}\n",
            Language::Java,
        );
        db.add_file_at(
            "core/p/A.java",
            "package p;\npublic class A {}\n",
            Language::Java,
        );
        let (_, ext_id) = db.add_file_at(
            "ext/module-info.java",
            "module ext {\n    requires core;\n}\n",
            Language::Java,
        );
        db.seal_workspace();
        let dependencies = if edges {
            std::collections::BTreeMap::from([
                (SmolStr::new(":core"), Vec::new()),
                (SmolStr::new(":ext"), vec![SmolStr::new(":core")]),
            ])
        } else {
            std::collections::BTreeMap::new()
        };
        let assignments = vlie_salsa::ModuleAssignments::new(
            db.db(),
            std::collections::BTreeMap::from([
                (core_id, SmolStr::new(":core")),
                (ext_id, SmolStr::new(":ext")),
            ]),
            dependencies,
        );
        db.db_mut().set_module_assignments(assignments);
        module_diagnostics(db.db(), core)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::QualifiedTargetModuleNotFound)
            .count()
    };
    assert_eq!(not_found(true), 1);
    assert_eq!(not_found(false), 0);
}

/// BUG-1019, REQ-6964: a sibling workspace module whose JPMS name comes
/// from a Maven plugin (`declared_modules`) rather than a compiled
/// `module-info.java` is observable along build dependency edges and
/// invisible to unrelated sibling modules.
#[test]
fn a_plugin_declared_sibling_module_is_observable_only_along_build_edges() {
    use salsa::Setter;

    let mut db = vlie_salsa::TestDb::new();
    let (consumer, consumer_id) = db.add_file_at(
        "consumer/module-info.java",
        "module consumer {\n    requires io.netty.buffer;\n}\n",
        Language::Java,
    );
    let (unrelated, unrelated_id) = db.add_file_at(
        "unrelated/module-info.java",
        "module unrelated {\n    requires io.netty.buffer;\n}\n",
        Language::Java,
    );
    let (_, buffer_id) = db.add_file_at(
        "buffer/io/netty/buffer/Buf.java",
        "package io.netty.buffer;\npublic class Buf {}\n",
        Language::Java,
    );
    db.seal_workspace();

    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        std::collections::BTreeMap::from([
            (consumer_id, SmolStr::new(":consumer")),
            (unrelated_id, SmolStr::new(":unrelated")),
            (buffer_id, SmolStr::new(":buffer")),
        ]),
        std::collections::BTreeMap::from([
            (SmolStr::new(":consumer"), vec![SmolStr::new(":buffer")]),
            (SmolStr::new(":unrelated"), Vec::new()),
            (SmolStr::new(":buffer"), Vec::new()),
        ]),
    );
    assignments
        .set_declared_modules(db.db_mut())
        .to(std::collections::BTreeMap::from([(
            SmolStr::new(":buffer"),
            SmolStr::new("io.netty.buffer"),
        )]));
    db.db_mut().set_module_assignments(assignments);

    let missing = |sf| {
        module_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::ModuleNotFound)
            .count()
    };
    assert_eq!(missing(consumer), 0);
    assert_eq!(missing(unrelated), 1);
}

/// REQ-7913: of two archives that are both module `auto`, a compilation
/// reads the one its class view reads first, so `requires transitive
/// auto` names the explicit module its classpath lists and gives no
/// J25043, though the pool holds an automatic `auto` before it, as
/// jetty's holds `jakarta.servlet` 5 beside the 6 its ee10 modules read.
#[test]
fn a_required_archive_module_is_the_one_the_compilation_reads() {
    let transitive_automatic = |lists_explicit: bool| {
        let explicit = ModuleInfo {
            name: "auto",
            exports: &[("pa", &[])],
            ..ModuleInfo::default()
        };
        let class = [ClassFile::class("pa/A")];
        let archives = Archives::new().jar("auto.jar", None, &class).jar(
            "explicit.jar",
            Some(explicit),
            &class,
        );
        let listed = vec![archives.path("explicit.jar")];
        let mut project = Project::new(&[(
            "m/module-info.java",
            "module m { requires transitive auto; }\n",
        )])
        .with_archives(archives);
        if lists_explicit {
            let compilation = vlie_salsa::Compilation {
                archives: Some(Arc::from(listed)),
                ..Default::default()
            };
            compile(
                &mut project,
                &[("m/module-info.java", ":m/main")],
                &[(":m/main", compilation)],
                &[],
            );
        }
        project
            .module_diagnostics("m/module-info.java")
            .iter()
            .filter(|d| d.kind == DiagnosticKind::RequiresTransitiveAutomaticModule)
            .count()
    };
    assert_eq!(
        transitive_automatic(false),
        1,
        "the pool's first is automatic"
    );
    assert_eq!(
        transitive_automatic(true),
        0,
        "the compilation reads the explicit module first"
    );
}

/// REQ-9784: in a workspace that declares named project modules with no
/// `--module-path`, an unattributed sibling file (outside every module's
/// root and with no `ModulePlacement`) is treated as a missing attribution
/// fact and reports no module visibility diagnostics.
#[test]
fn unattributed_file_in_named_module_workspace_preserves_missing_fact_rule() {
    let project = Project::new(&[
        ("mod_a/module-info.java", "module a {}\n"),
        ("mod_a/pa/A.java", "package pa;\npublic class A {}\n"),
        (
            "extra/Use.java",
            "import jdk.internal.misc.Unsafe;\n\
             import java.sql.Connection;\n\
             class Use { Unsafe u; Connection c; }\n",
        ),
    ])
    .with_archives(Archives::new().standard_jdk());
    project.expect("an unattributed sibling", "extra/Use.java", &[]);
}

/// REQ-9784, REQ-9785: a file's own compilation and path decide its
/// module, not what the rest of the workspace declares. A file of a
/// recorded compilation that compiles no module is in the unnamed module
/// beside another compilation's named module, so its import of
/// `jdk.internal.misc.Unsafe` is `J04010`; a file with no logical path is
/// of an unknown module even in a workspace that declares no module,
/// where the same file at a path is checked.
#[test]
fn a_files_own_compilation_and_path_decide_its_module() {
    const USE: &str = "import jdk.internal.misc.Unsafe;\nclass Use { Unsafe u; }\n";
    let kept: Expected<'_> = (
        DiagnosticKind::PackageNotExportedToUnnamed,
        "import jdk.internal.misc.Unsafe;",
        &["jdk.internal.misc", "java.base"],
    );
    let mut project = Project::new(&[
        ("lib/module-info.java", "module lib {}\n"),
        ("app/Use.java", USE),
    ])
    .with_archives(Archives::new().standard_jdk());
    compile(
        &mut project,
        &[
            ("lib/module-info.java", ":lib/main"),
            ("app/Use.java", ":app/main"),
        ],
        &[(":lib/main", depends(&[])), (":app/main", depends(&[]))],
        &[],
    );
    project.expect(
        "a class-path compilation beside a named module is the unnamed module's",
        "app/Use.java",
        &[kept],
    );

    for (path, expected) in [("src/Use.java", &[kept][..]), ("", &[])] {
        Project::new(&[(path, USE)])
            .with_archives(Archives::new().standard_jdk())
            .expect("a file is checked where it has a path", path, expected);
    }
}
