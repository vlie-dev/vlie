// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incremental graph, module path, and placement tests.

use std::collections::BTreeMap;
use std::path::PathBuf;

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;

use super::module_path::unnamed_module_resolved;
use super::*;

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

/// REQ-5461, REQ-9422: `--limit-modules` names modules whose `requires`
/// bound what the compilation observes, so a file's projection keeps
/// them: the unnamed module of a compilation limited to `lib`, which
/// requires `java.sql`, resolves `java.sql` through the file's
/// projection as through the whole graph.
#[test]
fn a_files_projection_keeps_the_requires_of_its_limit_modules() {
    let Some(jdk) = vlie_gold::jdk_jar_entry() else {
        vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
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

/// REQ-9422: the module path's modules are read once per distinct module
/// path, and an edit of the options naming it reads them again and
/// changes what the unnamed module sees, while another file of the same
/// module path shares the read.
#[test]
fn a_module_path_edit_reads_its_modules_again_and_changes_visibility() {
    use parking_lot::Mutex;
    use salsa::Setter;

    let Some(jdk) = vlie_gold::jdk_jar_entry() else {
        vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let fixture = "// ===== file: modulepath/api/module-info.java =====\n\
                   module api {}\n\
                   // ===== file: modulepath/api/api/Api.java =====\n\
                   package api;\npublic class Api {}\n";
    let files = vlie_fixtures::split_multi_file_fixture(fixture, Language::Java);
    let jars = vlie_gold::module_path::build_jars(&files).unwrap();
    let module_path: Vec<PathBuf> = jars.iter().map(|j| j.path.clone()).collect();

    let logs: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
    let mut db = vlie_salsa::TestDb::with_logs(Arc::clone(&logs));
    let (first, _) = db.add_file_at(
        "app/First.java",
        "import api.Api;\nclass First { Api a; }\n",
        Language::Java,
    );
    let (second, _) = db.add_file_at(
        "app/Second.java",
        "import api.Api;\nclass Second { Api a; }\n",
        Language::Java,
    );
    let mut pool = vec![jdk.clone()];
    pool.extend(jars);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from(pool));
    db.db_mut().set_classpath(classpath);
    let options = |module_path: Vec<PathBuf>| {
        Arc::new(vlie_salsa::JavacOptions {
            module_path,
            add_modules: vec![SmolStr::new("api")],
            ..Default::default()
        })
    };
    let opts = vlie_salsa::CompilerOptions::new(
        db.db(),
        BTreeMap::new(),
        BTreeMap::new(),
        options(Vec::new()),
        BTreeMap::new(),
        Arc::default(),
    );
    vlie_salsa::Db::set_compiler_options(db.db_mut(), opts);
    db.seal_workspace();
    let kinds = |db: &vlie_salsa::TestDb, file| {
        module_diagnostics(db.db(), file)
            .iter()
            .map(|d| d.kind)
            .collect::<Vec<_>>()
    };
    let executed = |logs: &Mutex<Option<Vec<String>>>| {
        let events = logs.lock().replace(Vec::new()).unwrap_or_default();
        events
            .iter()
            .filter(|e| e.contains("module_path_modules"))
            .count()
    };

    // On the class path, the archive is the unnamed module's own.
    assert_eq!(kinds(&db, first), Vec::new());
    *logs.lock() = Some(Vec::new());
    opts.set_default(db.db_mut()).to(options(module_path));
    assert_eq!(
        kinds(&db, first),
        vec![DiagnosticKind::PackageNotExportedToUnnamed],
        "on the module path, api exports nothing to the unnamed module"
    );
    assert_eq!(executed(&logs), 1, "the new module path is read once");
    assert_eq!(
        kinds(&db, second),
        vec![DiagnosticKind::PackageNotExportedToUnnamed]
    );
    assert_eq!(
        executed(&logs),
        0,
        "a file of the same module path shares it"
    );
}

/// REQ-9422: the module `--patch-module` compiles a compilation's other
/// sources into follows the placements: removing the one patch placement
/// recomputes the compilation's patches, and the source beside it leaves
/// `java.base` for the unnamed module, which can't see `sun.nio.ch`.
#[test]
fn a_patch_placement_edit_recomputes_the_compilations_module() {
    use parking_lot::Mutex;
    use salsa::Setter;

    let Some(jdk) = vlie_gold::jdk_jar_entry() else {
        vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let logs: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
    let mut db = vlie_salsa::TestDb::with_logs(Arc::clone(&logs));
    let (_, patched) = db.add_file_at(
        "patch/java/lang/Extra.java",
        "package java.lang;\nclass Extra {}\n",
        Language::Java,
    );
    let (beside, _) = db.add_file_at(
        "patch/p/Beside.java",
        "package p;\nimport sun.nio.ch.DirectBuffer;\nclass Beside { DirectBuffer b; }\n",
        Language::Java,
    );
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
    db.db_mut().set_classpath(classpath);
    let placed = BTreeMap::from([(
        patched,
        vlie_salsa::ModulePlacement::Patch {
            name: SmolStr::new("java.base"),
        },
    )]);
    let placements = vlie_salsa::ModulePlacements::new(db.db(), placed);
    vlie_salsa::Db::set_module_placements(db.db_mut(), placements);
    db.seal_workspace();
    let kinds = |db: &vlie_salsa::TestDb| {
        module_diagnostics(db.db(), beside)
            .iter()
            .map(|d| d.kind)
            .collect::<Vec<_>>()
    };
    let executed = |logs: &Mutex<Option<Vec<String>>>| {
        let events = logs.lock().replace(Vec::new()).unwrap_or_default();
        events
            .iter()
            .filter(|e| e.contains("compilation_patches"))
            .count()
    };

    assert_eq!(
        kinds(&db),
        Vec::new(),
        "compiled into java.base, the source sees its own sun.nio.ch"
    );
    *logs.lock() = Some(Vec::new());
    placements.set_by_file(db.db_mut()).to(BTreeMap::new());
    assert_eq!(
        kinds(&db),
        vec![DiagnosticKind::PackageNotExportedToUnnamed],
        "in the unnamed module, java.base doesn't export sun.nio.ch to it"
    );
    assert_eq!(executed(&logs), 1, "the placements are read once again");
}
