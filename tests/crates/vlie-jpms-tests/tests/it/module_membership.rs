// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which module a file compiles into (REQ-2856).
use salsa::Setter;
use std::collections::BTreeMap;

use crate::graphs::{
    compilation_id, compile, depends, file_id, modules, named, on_source_path, patch,
};
use crate::project::Project;
use vlie_jpms::module_graph;
use vlie_salsa::{FileId, ModulePlacements};
const CLASS: &str = "package p;\nclass A {}\n";

/// REQ-2820, REQ-2856: a file is its compilation's module's, wherever it
/// lies; only a file whose compilation holds no descriptor goes by its path.
#[test]
fn a_files_compilation_decides_its_module_before_its_path() {
    let mut project = Project::new(&[
        ("a/module-info.java", "module a {}\n"),
        ("b/module-info.java", "module b {}\n"),
        ("a/p/Mine.java", CLASS),
        ("a/p/Theirs.java", CLASS),
        ("a/p/Bare.java", CLASS),
        ("a/p/Loose.java", CLASS),
        ("generated/p/G.java", CLASS),
        ("ab/p/Near.java", CLASS),
        ("other/p/O.java", CLASS),
    ]);
    let paths = [
        "a/p/Mine.java",
        "a/p/Theirs.java",
        "a/p/Bare.java",
        "a/p/Loose.java",
        "generated/p/G.java",
        "ab/p/Near.java",
        "other/p/O.java",
    ];
    let a = Some("a");
    assert_eq!(
        modules(&project, paths)[..],
        named(&[a, a, a, a, None, None, None])
    );
    compile(
        &mut project,
        &[
            ("a/module-info.java", ":a/main"),
            ("b/module-info.java", ":b/main"),
            ("a/p/Mine.java", ":a/main"),
            ("a/p/Theirs.java", ":b/main"),
            ("a/p/Bare.java", ":a/docs"),
            ("generated/p/G.java", ":a/main"),
            ("other/p/O.java", ":o/main"),
        ],
        &[(":a/main", depends(&[])), (":b/main", depends(&[]))],
        &[],
    );
    assert_eq!(
        modules(&project, paths)[..],
        named(&[a, Some("b"), a, a, a, None, None])
    );
}

/// `--patch-module` compiles a file into the module it names before any
/// descriptor, and a source path placement leaves the descriptors to say.
#[test]
fn a_files_own_placement_comes_first() {
    let project = Project::new(&[
        ("a/module-info.java", "module a {}\n"),
        ("a/p/Patched.java", CLASS),
        ("a/p/Placed.java", CLASS),
        ("x/p/Placed.java", CLASS),
    ])
    .placed(vec![
        ("a/p/Patched.java", patch("java.base")),
        ("a/p/Placed.java", on_source_path("other", "other")),
        ("x/p/Placed.java", on_source_path("x", "x")),
    ]);
    let paths = ["a/p/Patched.java", "a/p/Placed.java", "x/p/Placed.java"];
    assert_eq!(
        modules(&project, paths)[..],
        named(&[Some("java.base"), Some("a"), None])
    );
}

/// javac's single-module mode compiles every source of one run into one
/// module, so a file beside a patched one is in the patched module too. A
/// descriptor, another compilation, two patched modules in one compilation
/// and a module source path each leave it out.
#[test]
fn a_file_beside_a_patched_one_is_in_the_patched_module() {
    let mut project = Project::new(&[
        ("patch/p/A.java", CLASS),
        ("patch/p/B.java", CLASS),
        ("patch/p/Beside.java", CLASS),
        ("own/module-info.java", "module own {}\n"),
        ("own/p/Own.java", CLASS),
        ("far/p/Far.java", CLASS),
        ("nowhere/p/N.java", CLASS),
    ])
    .placed(vec![
        ("patch/p/A.java", patch("m")),
        ("patch/p/B.java", patch("m")),
    ]);
    let paths = [
        "patch/p/Beside.java",
        "own/p/Own.java",
        "far/p/Far.java",
        "nowhere/p/N.java",
    ];
    let (m, own) = (Some("m"), Some("own"));
    assert_eq!(
        modules(&project, paths)[..],
        named(&[m, own, m, m]),
        "one workspace without compilations is one run"
    );
    compile(
        &mut project,
        &[
            ("patch/p/A.java", ":p/main"),
            ("patch/p/B.java", ":p/main"),
            ("patch/p/Beside.java", ":p/main"),
            ("far/p/Far.java", ":far/main"),
        ],
        &[],
        &[],
    );
    assert_eq!(modules(&project, paths)[..], named(&[m, own, None, None]));
    let project = project.javac(&["--module-source-path", "src"]);
    assert_eq!(
        modules(&project, paths)[..],
        named(&[None, own, None, None])
    );
    let project = project.javac(&[]).placed(vec![
        ("patch/p/A.java", patch("m")),
        ("patch/p/B.java", patch("other")),
    ]);
    assert_eq!(
        modules(&project, paths)[..],
        named(&[None, own, None, None]),
        "two patched modules leave the rest unknown"
    );
    assert_eq!(
        modules(&project, ["patch/p/A.java", "patch/p/B.java"])[..],
        named(&[m, Some("other")])
    );
}

/// A reassigned compilation moves a file between modules, and the graph's
/// own answer moves with it.
#[test]
fn a_reassigned_file_changes_its_module() {
    let mut project = Project::new(&[
        ("a/module-info.java", "module a {}\n"),
        ("b/module-info.java", "module b {}\n"),
        ("src/p/A.java", CLASS),
    ]);
    let table = compile(
        &mut project,
        &[
            ("a/module-info.java", ":a/main"),
            ("b/module-info.java", ":b/main"),
            ("src/p/A.java", ":a/main"),
        ],
        &[],
        &[],
    );
    let file = file_id(&project, "src/p/A.java");
    let answers = |project: &Project| {
        let db = project.db.db();
        let source = project.file("src/p/A.java");
        let graph = module_graph(db);
        let owner = graph.owning_module(db, source).map(|m| m.name.to_string());
        let index = graph.owning_module_index(db, source);
        assert_eq!(index.map(|i| graph.modules[i].name.to_string()), owner);
        assert_eq!(
            modules(project, ["src/p/A.java"]).as_slice(),
            std::slice::from_ref(&owner)
        );
        owner
    };
    assert_eq!(answers(&project).as_deref(), Some("a"));
    for (compilation, module) in [
        (Some(":b/main"), Some("b")),
        (None, None),
        (Some(":a/main"), Some("a")),
    ] {
        let mut files = table.by_file(project.db.db()).clone();
        match compilation {
            Some(id) => files.insert(file, compilation_id(id)),
            None => files.remove(&file),
        };
        table.set_by_file(project.db.db_mut()).to(files);
        assert_eq!(answers(&project).as_deref(), module, "{compilation:?}");
    }
}

/// Placements that name a file the workspace doesn't hold say nothing of
/// the files it does.
#[test]
fn a_placement_of_an_absent_file_is_ignored() {
    let mut project = Project::new(&[("src/p/A.java", CLASS)]);
    compile(&mut project, &[("src/p/A.java", ":a/main")], &[], &[]);
    let absent = BTreeMap::from([(FileId::new(77), patch("m"))]);
    let placements = ModulePlacements::new(project.db.db(), absent);
    project.db.db_mut().set_module_placements(placements);
    assert_eq!(modules(&project, ["src/p/A.java"]), [None]);
}

/// The reader's module identifies source signatures read as declarations,
/// including distinct source sets of a named module and known unnamed
/// compilations. Unknown placement does not establish a shared module.
#[test]
fn same_module_for_declared_signatures() {
    use vlie_jpms::same_type_module;

    let mut project = Project::new(&[
        ("m/module-info.java", "module m {}"),
        ("m/p/A.java", CLASS),
        ("m/p/B.java", CLASS),
        ("n/module-info.java", "module n {}"),
        ("n/p/A.java", CLASS),
        ("free/p/A.java", CLASS),
        ("free/p/B.java", CLASS),
        ("other/p/A.java", CLASS),
        ("unknown/X.java", "class X {}"),
        ("unknown/Y.java", "class Y {}"),
    ]);
    compile(
        &mut project,
        &[
            ("m/module-info.java", ":m/main"),
            ("m/p/A.java", ":m/main"),
            ("m/p/B.java", ":m/test"),
            ("n/module-info.java", ":n/main"),
            ("n/p/A.java", ":n/main"),
            ("free/p/A.java", ":free/main"),
            ("free/p/B.java", ":free/main"),
            ("other/p/A.java", ":other/main"),
        ],
        &[],
        &[],
    );
    let same = |a, b| same_type_module(project.db.db(), project.file(a), project.file(b));
    assert!(same("m/p/A.java", "m/p/B.java"));
    assert!(!same("m/p/A.java", "n/p/A.java"));
    assert!(same("free/p/A.java", "free/p/B.java"));
    assert!(!same("free/p/A.java", "other/p/A.java"));
    assert!(!same("unknown/X.java", "unknown/Y.java"));
    assert!(same("unknown/X.java", "unknown/X.java"));
}
