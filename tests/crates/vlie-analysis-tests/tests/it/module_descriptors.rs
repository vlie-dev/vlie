// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::collections::{BTreeMap, BTreeSet};
use vlie_analysis_modules::module_graph::{Deprecation, module_diagnostics, module_graph};
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{
    Compilation, CompilationId, FileCompilations, ModulePlacement, ModulePlacements, SourceFile,
};

/// Module `a` with a main descriptor in compilation `main` and a second
/// descriptor in compilation `second`, which the project model marks as
/// compiling tests when `marked`, and module `b`, which requires `a`.
/// The second descriptor's file precedes the main one in the workspace
/// when `second_first`.
fn two_descriptor_workspace(
    second: &str,
    marked: bool,
    second_first: bool,
) -> (vlie_test_mocks::TestDb, SourceFile) {
    let mut db = vlie_test_mocks::TestDb::new();
    let main = (
        "a/main/module-info.java".to_string(),
        "module a { exports a.api; }\n",
        id(":a", "main"),
    );
    let other = (
        format!("a/{second}/module-info.java"),
        "@Deprecated open module a {\n    requires b;\n    exports a.testkit;\n    \
         provides a.api.S with a.testkit.Impl;\n}\n",
        id(":a", second),
    );
    let descriptors = if second_first {
        [other, main]
    } else {
        [main, other]
    };
    let mut by_file = BTreeMap::new();
    for (path, text, compilation) in descriptors {
        let (_, file) = db.add_file_at(&path, text, Language::Java);
        by_file.insert(file, compilation);
    }
    let (dependent, file) = db.add_file_at(
        "b/main/module-info.java",
        "module b { requires a; }\n",
        Language::Java,
    );
    by_file.insert(file, id(":b", "main"));
    db.seal_workspace();
    let depends = |on: &[CompilationId]| Compilation {
        depends_on: on.to_vec(),
        ..Default::default()
    };
    let compilations = BTreeMap::from([
        (id(":a", "main"), depends(&[])),
        (
            id(":a", second),
            depends(&[id(":a", "main"), id(":b", "main")]),
        ),
        (id(":b", "main"), depends(&[id(":a", "main")])),
    ]);
    let tests = marked.then(|| id(":a", second)).into_iter().collect();
    let table = FileCompilations::builder(by_file, compilations)
        .tests(tests)
        .new(db.db());
    db.db_mut().set_file_compilations(table);
    (db, dependent)
}

fn cycles(db: &vlie_test_mocks::TestDb, file: SourceFile) -> usize {
    module_diagnostics(db.db(), file)
        .iter()
        .filter(|d| d.kind == DiagnosticKind::CyclicRequires)
        .count()
}

/// REQ-2856: another module reads the directives of a module's main
/// descriptors alone, whichever source set compiles the tests and
/// whichever descriptor the workspace lists first, while the test
/// descriptor keeps its own for the files under its root.
#[test]
fn a_test_descriptor_adds_nothing_to_what_other_modules_read() {
    for second in ["test", "integrationTest"] {
        for second_first in [false, true] {
            let (db, dependent) = two_descriptor_workspace(second, true, second_first);
            let graph = module_graph(db.db());
            let node = graph
                .modules
                .iter()
                .find(|module| module.name == "a")
                .unwrap();
            assert!(node.requires.is_empty(), "{:?}", node.requires);
            assert!(node.provides.is_empty(), "{:?}", node.provides);
            assert_eq!(node.deprecation, None);
            let exports: Vec<&str> = node.exports.iter().map(|e| e.package.as_str()).collect();
            assert_eq!(exports, ["a.api"]);
            let main_file = db.db().lookup_file(node.file).unwrap();
            assert_eq!(main_file.path(db.db()), "a/main/module-info.java");

            let test = node.descriptors.iter().find(|d| d.test).unwrap();
            assert_eq!(node.descriptors.len(), 2);
            assert_eq!(test.requires[0].name, "b");
            assert_eq!(test.exports[0].package, "a.testkit");
            assert_eq!(cycles(&db, dependent), 0);
            // javac compiles the test descriptor against `b`, whose
            // `requires` lead back to the module it declares.
            let test_file = db.db().lookup_file(test.file).unwrap();
            assert_eq!(cycles(&db, test_file), 1);
        }
    }
}

/// REQ-2856: the project model's marking decides which descriptor is a
/// test's, never its directory or its compilation's name.
#[test]
fn an_unmarked_compilations_descriptor_is_part_of_the_module() {
    let (db, dependent) = two_descriptor_workspace("test", false, false);
    let graph = module_graph(db.db());
    let node = graph
        .modules
        .iter()
        .find(|module| module.name == "a")
        .unwrap();
    assert_eq!(node.requires[0].name, "b");
    assert_eq!(node.exports.len(), 2);
    assert_eq!(node.provides.len(), 1);
    assert_eq!(node.deprecation, Some(Deprecation::Deprecated));
    assert_eq!(cycles(&db, dependent), 1);
}

/// REQ-2856: a module only test compilations declare has their
/// descriptors as what other modules read.
#[test]
fn a_module_only_tests_declare_keeps_their_directives() {
    let mut db = vlie_test_mocks::TestDb::new();
    let (_, file) = db.add_file_at(
        "t/module-info.java",
        "module t { requires java.sql; exports t.kit; }\n",
        Language::Java,
    );
    db.seal_workspace();
    let id = id(":t", "test");
    let table = FileCompilations::builder(
        BTreeMap::from([(file, id.clone())]),
        BTreeMap::from([(id.clone(), Compilation::default())]),
    )
    .tests(BTreeSet::from([id]))
    .new(db.db());
    db.db_mut().set_file_compilations(table);
    let graph = module_graph(db.db());
    let node = graph
        .modules
        .iter()
        .find(|module| module.name == "t")
        .unwrap();
    assert_eq!(node.requires[0].name, "java.sql");
    assert_eq!(node.exports[0].package, "t.kit");
    assert!(node.descriptors[0].test);
}

fn id(module: &str, name: &str) -> CompilationId {
    CompilationId {
        module: SmolStr::new(module),
        name: SmolStr::new(name),
    }
}

/// A sealed workspace of `sources`, each a path, its text and the compilation
/// that compiles it, whose compilations depend on each other as `depends`
/// says, with the handles of its files in order. `:a`'s `test` compilation is
/// the one marked as compiling tests.
fn workspace(
    sources: &[(&str, &str, CompilationId)],
    depends: &[(CompilationId, &[CompilationId])],
) -> (vlie_test_mocks::TestDb, Vec<SourceFile>) {
    let mut db = vlie_test_mocks::TestDb::new();
    let mut by_file = BTreeMap::new();
    let mut files = Vec::new();
    for (path, text, compilation) in sources {
        let (source, file) = db.add_file_at(path, text, Language::Java);
        by_file.insert(file, compilation.clone());
        files.push(source);
    }
    db.seal_workspace();
    let compilations = depends
        .iter()
        .map(|(compilation, on)| {
            let on = Compilation {
                depends_on: on.to_vec(),
                ..Default::default()
            };
            (compilation.clone(), on)
        })
        .collect();
    let table = FileCompilations::builder(by_file, compilations)
        .tests(BTreeSet::from([id(":a", "test")]))
        .new(db.db());
    db.db_mut().set_file_compilations(table);
    (db, files)
}

fn kinds(db: &vlie_test_mocks::TestDb, file: SourceFile) -> Vec<DiagnosticKind> {
    module_diagnostics(db.db(), file)
        .iter()
        .map(|d| d.kind)
        .collect()
}

const HIDDEN: &str = "package a.internal;\npublic class Hidden {}\n";
const KIT_MODULE: &str = "module kit { exports kit; }\n";
const KIT: &str = "package kit;\npublic class Kit {}\n";
/// Uses a main package no descriptor needs to export to it and a module only
/// the test descriptor requires.
const TEST_SOURCE: &str = "package a;\nimport a.internal.Hidden;\nimport kit.Kit;\nclass T {}\n";

/// REQ-2856: a main package only the test descriptor exports isn't visible to
/// an import in another module, and is to a test source of the module itself,
/// which also reads the module its own descriptor alone requires.
#[test]
fn a_test_descriptors_directives_reach_only_its_own_sources() {
    let (main, test) = (id(":a", "main"), id(":a", "test"));
    let (kit, b) = (id(":kit", "main"), id(":b", "main"));
    let (db, files) = workspace(
        &[
            (
                "b/b/Use.java",
                "package b;\nimport a.internal.Hidden;\nclass Use {}\n",
                b.clone(),
            ),
            ("a/test/a/T.java", TEST_SOURCE, test.clone()),
            ("a/main/module-info.java", "module a {}\n", main.clone()),
            ("a/main/a/internal/Hidden.java", HIDDEN, main.clone()),
            (
                "a/test/module-info.java",
                "module a { requires kit; exports a.internal; }\n",
                test.clone(),
            ),
            ("kit/module-info.java", KIT_MODULE, kit.clone()),
            ("kit/kit/Kit.java", KIT, kit.clone()),
            (
                "b/module-info.java",
                "module b { requires a; }\n",
                b.clone(),
            ),
        ],
        &[
            (main.clone(), &[]),
            (test, &[main.clone(), kit.clone()]),
            (kit, &[]),
            (b, &[main]),
        ],
    );
    assert_eq!(
        kinds(&db, files[0]),
        [DiagnosticKind::TypeNotVisibleAcrossModule]
    );
    assert_eq!(kinds(&db, files[1]), []);
}

/// REQ-2856: a source root two compilations share gives each a descriptor, so
/// a test source in another root of the test compilation is of the module its
/// compilation's view of the shared descriptor declares.
#[test]
fn a_shared_source_root_gives_each_compilation_its_descriptor() {
    const DESCRIPTOR: &str = "module a { requires kit; }\n";
    let (main, test, kit) = (id(":a", "main"), id(":a", "test"), id(":kit", "main"));
    let (db, files) = workspace(
        &[
            ("extra/a/T.java", TEST_SOURCE, test.clone()),
            ("shared/module-info.java", DESCRIPTOR, main.clone()),
            ("shared/a/internal/Hidden.java", HIDDEN, main.clone()),
            ("shared/module-info.java", DESCRIPTOR, test.clone()),
            ("shared/a/internal/Hidden.java", HIDDEN, test.clone()),
            ("kit/module-info.java", KIT_MODULE, kit.clone()),
            ("kit/kit/Kit.java", KIT, kit.clone()),
        ],
        &[
            (main.clone(), &[]),
            (test, &[main, kit.clone()]),
            (kit, &[]),
        ],
    );
    let graph = module_graph(db.db());
    let (module, descriptor) = graph.owning_descriptor(db.db(), files[0]).unwrap();
    assert_eq!(module.name, "a");
    assert_eq!(descriptor.file, files[3].file_id(db.db()));
    assert!(descriptor.test);
    let (_, main) = graph.owning_descriptor(db.db(), files[2]).unwrap();
    assert_eq!(main.file, files[1].file_id(db.db()));
    assert!(!main.test);
    assert_eq!(module.requires.len(), 1, "one directive, read once");
    assert_eq!(kinds(&db, files[0]), []);
}

/// REQ-2856: a descriptor whose path holds no directory owns the sources of
/// its compilation, a test's as any other's, and none by their path.
#[test]
fn a_descriptor_at_the_workspace_root_owns_its_compilations_sources() {
    let (main, test, kit) = (id(":a", "main"), id(":a", "test"), id(":kit", "main"));
    let (db, files) = workspace(
        &[
            ("a/T.java", TEST_SOURCE, test.clone()),
            (
                "module-info.java",
                "module a { requires kit; exports a; }\n",
                test.clone(),
            ),
            ("main/module-info.java", "module a {}\n", main.clone()),
            ("main/a/internal/Hidden.java", HIDDEN, main.clone()),
            ("kit/module-info.java", KIT_MODULE, kit.clone()),
            ("kit/kit/Kit.java", KIT, kit.clone()),
            (
                "other/O.java",
                "package other;\nclass O {}\n",
                id(":o", "main"),
            ),
        ],
        &[
            (main.clone(), &[]),
            (test, &[main, kit.clone()]),
            (kit, &[]),
            (id(":o", "main"), &[]),
        ],
    );
    let graph = module_graph(db.db());
    let (module, descriptor) = graph.owning_descriptor(db.db(), files[0]).unwrap();
    assert_eq!(module.name, "a");
    assert_eq!(descriptor.exports[0].package, "a");
    assert!(module.requires.is_empty(), "{:?}", module.requires);
    assert_eq!(kinds(&db, files[0]), []);
    assert!(graph.owning_module(db.db(), files[6]).is_none());
}

/// REQ-2856: a source `--patch-module` places in a module is compiled against
/// its compilation's own descriptor of that module, and where the compilation
/// holds none, against the directives other modules read.
#[test]
fn a_patched_source_reads_its_own_compilations_descriptor() {
    let (main, test, kit) = (id(":a", "main"), id(":a", "test"), id(":kit", "main"));
    let bare = id(":a", "integrationTest");
    let (mut db, files) = workspace(
        &[
            ("a/test/a/T.java", TEST_SOURCE, test.clone()),
            ("a/it/a/T.java", TEST_SOURCE, bare.clone()),
            ("a/main/module-info.java", "module a {}\n", main.clone()),
            ("a/main/a/internal/Hidden.java", HIDDEN, main.clone()),
            (
                "a/test/module-info.java",
                "module a { requires kit; }\n",
                test.clone(),
            ),
            ("kit/module-info.java", KIT_MODULE, kit.clone()),
            ("kit/kit/Kit.java", KIT, kit.clone()),
        ],
        &[
            (main.clone(), &[]),
            (test, &[main.clone(), kit.clone()]),
            (bare, &[main, kit.clone()]),
            (kit, &[]),
        ],
    );
    let patch = ModulePlacement::Patch {
        name: SmolStr::new("a"),
    };
    let placed = files[..2]
        .iter()
        .map(|file| (file.file_id(db.db()), patch.clone()))
        .collect();
    let placements = ModulePlacements::new(db.db(), placed);
    db.db_mut().set_module_placements(placements);
    assert_eq!(kinds(&db, files[0]), []);
    assert_eq!(kinds(&db, files[1]), [DiagnosticKind::PackageNotVisible]);
}

/// REQ-8538: the graph and the `import module` descriptors read which
/// compilations compile tests, so a warm database whose marking changes
/// answers as a fresh one with that marking does.
#[test]
fn a_changed_test_marking_answers_as_a_fresh_database_does() {
    use salsa::Setter;

    let marking = |marked: bool| -> BTreeSet<CompilationId> {
        marked.then(|| id(":a", "test")).into_iter().collect()
    };
    let load = |marked: bool| {
        let (main, test, b) = (id(":a", "main"), id(":a", "test"), id(":b", "main"));
        let (mut db, files) = workspace(
            &[
                (
                    "b/module-info.java",
                    "module b { requires a; }\n",
                    b.clone(),
                ),
                (
                    "b/b/Use.java",
                    "package b;\nimport module a;\nimport a.internal.Hidden;\nclass Use {}\n",
                    b.clone(),
                ),
                (
                    "a/main/module-info.java",
                    "module a { exports a.api; }\n",
                    main.clone(),
                ),
                ("a/main/a/internal/Hidden.java", HIDDEN, main.clone()),
                (
                    "a/test/module-info.java",
                    "module a { requires b; exports a.internal; }\n",
                    test.clone(),
                ),
            ],
            &[
                (main.clone(), &[]),
                (test, &[main.clone(), b.clone()]),
                (b, &[main]),
            ],
        );
        let table = db.db().file_compilations().unwrap();
        table.set_tests(db.db_mut()).to(marking(marked));
        (db, files)
    };
    let answers = |db: &vlie_test_mocks::TestDb, files: &[SourceFile]| {
        let diagnostics: Vec<_> = files
            .iter()
            .map(|&file| module_diagnostics(db.db(), file))
            .collect();
        let use_file = files[1].file_id(db.db());
        let packages =
            vlie_declaration_index::module_import_packages(db.db(), use_file, "a").unwrap();
        let test_sources: Vec<_> = files
            .iter()
            .map(|&file| vlie_analysis_symbols::is_test_source(db.db(), file))
            .collect();
        (diagnostics, packages, test_sources)
    };
    let fresh = [false, true].map(|marked| {
        let (db, files) = load(marked);
        answers(&db, &files)
    });
    assert_ne!(
        fresh[0].0, fresh[1].0,
        "the marking changes the diagnostics"
    );
    assert_ne!(fresh[0].1, fresh[1].1, "the marking changes the imports");
    assert_eq!(fresh[0].2, [false, false, false, false, false]);
    assert_eq!(fresh[1].2, [false, false, false, false, true]);

    let (mut warm, files) = load(false);
    for marked in [false, true, false] {
        let table = warm.db().file_compilations().unwrap();
        table.set_tests(warm.db_mut()).to(marking(marked));
        assert_eq!(
            answers(&warm, &files),
            fresh[usize::from(marked)],
            "marked: {marked}"
        );
    }
}
