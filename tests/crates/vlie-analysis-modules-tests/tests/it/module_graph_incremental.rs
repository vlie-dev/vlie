// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an edit of a descriptor, a module path or a placement computes again.

use std::collections::BTreeMap;
use std::sync::Arc;

use salsa::Setter;
use vlie_analysis_modules::module_graph::module_diagnostics;
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::ModulePlacement;

use crate::archives::{Archives, ClassFile, ModuleInfo};
use crate::graphs::{QueryLog, options as javac_options};
use crate::project::{DiagnosticProject as _, Expected, Project};

/// REQ-9422: a file's module diagnostics read the graph only as far as
/// its module's `requires` reach, so a descriptor edit outside that
/// closure leaves them cached, and one inside it computes them again.
#[test]
fn a_descriptor_edit_recomputes_only_the_files_that_read_it() {
    use parking_lot::Mutex;

    let logs: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
    let mut db = vlie_salsa::TestDb::with_logs(Arc::clone(&logs));
    db.add_file_at(
        "d/module-info.java",
        "module d { requires z; }\n",
        Language::Java,
    );
    let (reader, _) = db.add_file_at(
        "d/pd/D.java",
        "package pd;\nimport pz.Z;\npublic class D { Z z; }\n",
        Language::Java,
    );
    let (descriptor, _) = db.add_file_at(
        "z/module-info.java",
        "module z { exports pz; }\n",
        Language::Java,
    );
    db.add_file_at(
        "z/pz/Z.java",
        "package pz;\npublic class Z {}\n",
        Language::Java,
    );
    db.add_file_at("u/module-info.java", "module u {}\n", Language::Java);
    let (bystander, _) = db.add_file_at(
        "u/pu/U.java",
        "package pu;\npublic class U {}\n",
        Language::Java,
    );
    db.seal_workspace();
    let executed = |logs: &Mutex<Option<Vec<String>>>| {
        let events = logs.lock().replace(Vec::new()).unwrap_or_default();
        events
            .iter()
            .filter(|e| e.contains("module_diagnostics"))
            .count()
    };

    module_diagnostics(db.db(), reader);
    module_diagnostics(db.db(), bystander);
    *logs.lock() = Some(Vec::new());
    db.set_file_text(descriptor, "module z { requires u; exports pz; }\n");

    module_diagnostics(db.db(), bystander);
    assert_eq!(
        executed(&logs),
        0,
        "u reads nothing z requires, so its diagnostics stay cached"
    );
    module_diagnostics(db.db(), reader);
    assert_eq!(
        executed(&logs),
        1,
        "d requires z, so its diagnostics are computed again"
    );

    // An edit of z's exports, services and deprecation is no fact u's
    // checks read either: u reaches z by no edge, so the projection it
    // reads keeps only z's name and packages.
    db.set_file_text(
        descriptor,
        "@Deprecated module z { requires u; exports pz to d; provides pz.Z with pz.Z; }\n",
    );
    module_diagnostics(db.db(), bystander);
    assert_eq!(
        executed(&logs),
        0,
        "z's exports, provides and deprecation are no fact of u's checks"
    );
    module_diagnostics(db.db(), reader);
    assert_eq!(
        executed(&logs),
        1,
        "d reads z's exports, so its diagnostics are computed again"
    );
}

/// REQ-9422: the module path's modules are read once per distinct module
/// path, and an edit of the options naming it reads them again and
/// changes what the unnamed module sees, while another file of the same
/// module path shares the read.
#[test]
fn a_module_path_edit_reads_its_modules_again_and_changes_visibility() {
    let api = ModuleInfo {
        name: "api",
        ..ModuleInfo::default()
    };
    let archives =
        Archives::new()
            .standard_jdk()
            .jar("api.jar", Some(api), &[ClassFile::class("api/Api")]);
    let api_jar = archives.path("api.jar").display().to_string();
    let source = "import api.Api;\nclass Use { Api a; }\n";
    let (db, log) = QueryLog::database();
    let mut project = Project::in_database(
        db,
        &[("app/First.java", source), ("app/Second.java", source)],
    )
    .with_archives(archives)
    .javac(&["--add-modules", "api"]);
    let kept: Expected<'_> = (
        DiagnosticKind::PackageNotExportedToUnnamed,
        "import api.Api;",
        &["api", "api"],
    );

    project.expect("on the class path", "app/First.java", &[]);
    log.runs([]);
    let options = project.db.db().compiler_options().unwrap();
    options
        .set_default(project.db.db_mut())
        .to(Arc::new(javac_options(&[
            "--add-modules",
            "api",
            "-p",
            &api_jar,
        ])));
    project.expect("on the module path", "app/First.java", &[kept]);
    assert_eq!(
        log.runs(["module_path_modules"]),
        [1],
        "the new module path is read once"
    );
    project.expect("on the module path", "app/Second.java", &[kept]);
    assert_eq!(
        log.runs(["module_path_modules"]),
        [0],
        "a file of the same module path shares it"
    );
}

/// REQ-9422: the module `--patch-module` compiles a compilation's other
/// sources into follows the placements: removing the one patch placement
/// recomputes the compilation's patches, and the source beside it leaves
/// `java.base` for the unnamed module, which can't see
/// `jdk.internal.misc`.
#[test]
fn a_patch_placement_edit_recomputes_the_compilations_module() {
    let (db, log) = QueryLog::database();
    let patch = ModulePlacement::Patch {
        name: "java.base".into(),
    };
    let beside = "patch/p/Beside.java";
    let mut project = Project::in_database(
        db,
        &[
            (
                "patch/java/lang/Extra.java",
                "package java.lang;\nclass Extra {}\n",
            ),
            (
                beside,
                "package p;import jdk.internal.misc.Unsafe;\nclass Beside { Unsafe u; }\n",
            ),
        ],
    )
    .with_archives(Archives::new().standard_jdk())
    .placed(vec![("patch/java/lang/Extra.java", patch)]);

    project.expect("compiled into java.base", beside, &[]);
    log.runs([]);
    let placements = project.db.db().module_placements().unwrap();
    placements
        .set_by_file(project.db.db_mut())
        .to(BTreeMap::new());
    project.expect(
        "in the unnamed module",
        beside,
        &[(
            DiagnosticKind::PackageNotExportedToUnnamed,
            "import jdk.internal.misc.Unsafe;",
            &["jdk.internal.misc", "java.base"],
        )],
    );
    assert_eq!(
        log.runs(["compilation_patches"]),
        [1],
        "the placements are read once again"
    );
}
