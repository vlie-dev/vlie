// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which modules a compilation observes and resolves (REQ-6964).
use crate::archives::{Archives, ClassFile, ModuleInfo};
use crate::graphs::{MODULE_PATH, assign, compile, depends, file_id, module, path_archives};
use crate::project::Project;
use salsa::Setter;
use smol_str::SmolStr;
use std::collections::BTreeMap;
use std::path::PathBuf;
use vlie_jpms::{
    archive_module_named, classpath_module_names, module_exists, module_graph, module_resolved,
};
use vlie_salsa::Compilation;

/// Whether the file at `path` observes each of `names`.
fn observed<const N: usize>(project: &Project, path: &str, names: [&str; N]) -> [bool; N] {
    let db = project.db.db();
    let graph = module_graph(db);
    names.map(|name| module_exists(db, &graph, project.file(path), name))
}

/// Whether the compilation of the file at `path` resolves each of `names`.
fn resolved<const N: usize>(project: &Project, path: &str, names: [&str; N]) -> [bool; N] {
    names.map(|name| module_resolved(project.db.db(), project.file(path), name))
}

/// REQ-2807: without a readable JDK the standard modules are assumed to be
/// there; once one is read, its own list decides.
#[test]
fn the_standard_modules_are_assumed_only_without_a_jdk() {
    let names = ["java.sql", "jdk.compiler", "jdk.hidden", "java.corba"];
    let project = Project::new(&[("A.java", "class A {}\n")]);
    assert_eq!(
        observed(&project, "A.java", names),
        [true, true, false, false]
    );
    let project = project.with_archives(Archives::new().standard_jdk());
    assert_eq!(
        observed(&project, "A.java", names),
        [true, false, true, false]
    );
}

/// A compilation observes the modules of the archives its own class path
/// lists, and every archive's while the model lists none for it.
#[test]
fn an_archives_module_is_observed_by_the_compilations_that_read_it() {
    let archives = Archives::new()
        .jar("one.jar", Some(module("one")), &[])
        .jar("two-3.1.jar", None, &[]);
    let (one, two) = (archives.path("one.jar"), archives.path("two-3.1.jar"));
    let sources = ["a/A.java", "b/B.java", "c/C.java", "d/D.java", "e/E.java"];
    let texts = sources.map(|path| (path, "class X {}\n"));
    let mut project = Project::new(&texts).with_archives(archives);
    let archives = |paths: &[&PathBuf]| Compilation {
        archives: Some(paths.iter().map(|path| (*path).clone()).collect()),
        ..Compilation::default()
    };
    compile(
        &mut project,
        &[
            ("a/A.java", ":a/main"),
            ("b/B.java", ":b/main"),
            ("c/C.java", ":c/main"),
            ("d/D.java", ":d/main"),
        ],
        &[
            (":a/main", archives(&[&one])),
            (
                ":b/main",
                archives(&[&two, &PathBuf::from("/not/pooled.jar")]),
            ),
            (":c/main", Compilation::default()),
        ],
        &[],
    );
    let names = ["one", "two", "two.3.1", "pooled"];
    for (path, expected) in [
        ("a/A.java", [true, false, false, false]),
        ("b/B.java", [false, true, false, false]),
        ("c/C.java", [true, true, false, false]),
        // The model names `:d/main` and doesn't describe it.
        ("d/D.java", [true, true, false, false]),
        ("e/E.java", [true, true, false, false]),
    ] {
        assert_eq!(observed(&project, path, names), expected, "{path}");
    }
}

/// The class path's module names are those its archives give, each once; an
/// archive that is no module gives none, and no class path gives none.
#[test]
fn the_class_path_names_the_module_of_each_archive() {
    let project = Project::new(&[]);
    assert!(classpath_module_names(project.db.db()).is_empty());
    let archives = Archives::new()
        .standard_jdk()
        .jar("x.jar", Some(module("m.n")), &[])
        .jar("y.jar", Some(module("m.n")), &[])
        .jar("Some-Lib-2.0.jar", None, &[])
        .jar("-1.jar", None, &[]);
    let project = project.with_archives(archives);
    let names = classpath_module_names(project.db.db());
    let mut names: Vec<_> = names
        .iter()
        .filter(|name| name.as_str() != "ct.sym")
        .collect();
    names.sort();
    assert_eq!(names, ["Some.Lib", "m.n"]);
}

/// REQ-7913: of two archives of one module name a compilation means the one
/// its class path lists first, and the pool's first when it lists none.
#[test]
fn an_archive_module_is_the_first_of_its_name_the_compilation_reads() {
    let archives =
        Archives::new()
            .jar("auto.jar", None, &[])
            .jar("explicit.jar", Some(module("auto")), &[]);
    let (auto, explicit) = (archives.path("auto.jar"), archives.path("explicit.jar"));
    let sources = ["pool/A.java", "first/A.java", "second/A.java"];
    let mut project = Project::new(&sources.map(|path| (path, "class A {}\n")));
    project = project.with_archives(archives);
    let reading = |paths: [&PathBuf; 2]| Compilation {
        archives: Some(paths.into_iter().cloned().collect()),
        ..Compilation::default()
    };
    compile(
        &mut project,
        &[("first/A.java", ":f/main"), ("second/A.java", ":s/main")],
        &[
            (":f/main", reading([&explicit, &auto])),
            (":s/main", reading([&auto, &explicit])),
        ],
        &[],
    );
    let is_explicit = |path: &str| {
        let file = file_id(&project, path);
        archive_module_named(project.db.db(), file, "auto").map(|m| m.descriptor.is_some())
    };
    assert_eq!(is_explicit("first/A.java"), Some(true));
    assert_eq!(is_explicit("second/A.java"), Some(false));
    assert_eq!(is_explicit("pool/A.java"), Some(false), "the pool's first");
    let file = file_id(&project, "pool/A.java");
    assert!(archive_module_named(project.db.db(), file, "Auto").is_none());
}

/// A virtual exploded module is discovered by descriptor identity, even
/// though the fixture's directory does not exist on the real filesystem.
#[test]
fn an_exploded_class_directory_is_read_as_a_module() {
    let archives = Archives::new().directory(
        "exploded",
        Some(ModuleInfo {
            name: "exploded",
            ..ModuleInfo::default()
        }),
        &[ClassFile::class("p/C")],
    );
    let project = Project::new(&[("A.java", "class A {}")]).with_archives(archives);
    let db = project.db.db();
    let file = project.file("A.java").file_id(db);
    let module = archive_module_named(db, file, "exploded").expect("exploded descriptor");
    assert!(module.descriptor.is_some());
}

/// A build module sees the modules of the build modules its edges lead to,
/// over any number of them and through a cycle, and never a dependent's.
#[test]
fn a_workspace_module_is_observed_along_the_builds_edges() {
    let mut project = Project::new(&[
        ("a/module-info.java", "module a {}\n"),
        ("b/module-info.java", "module b {}\n"),
        ("c/module-info.java", "module c {}\n"),
        ("d/module-info.java", "module d {}\n"),
        ("free/module-info.java", "module free {}\n"),
        ("loose/module-info.java", "module loose {}\n"),
    ]);
    let names = ["a", "b", "c", "d", "free", "loose", "absent"];
    assert_eq!(
        observed(&project, "a/module-info.java", names),
        [true, true, true, true, true, true, false],
        "no build model"
    );
    assign(
        &mut project,
        &[
            ("a/module-info.java", ":a"),
            ("b/module-info.java", ":b"),
            ("c/module-info.java", ":c"),
            ("d/module-info.java", ":d"),
            ("free/module-info.java", ":free"),
        ],
        &[
            (":a", &[":b", ":gone"]),
            (":b", &[":c"]),
            (":c", &[":a"]),
            (":d", &[":a", ":a"]),
        ],
    );
    for (path, expected) in [
        ("a/module-info.java", [true, true, true, false, false]),
        ("c/module-info.java", [true, true, true, false, false]),
        ("d/module-info.java", [true, true, true, true, false]),
        // The model states no edges for `:free` and no build module at all
        // for `loose`'s file.
        ("free/module-info.java", [true, true, true, true, true]),
        ("loose/module-info.java", [true, true, true, true, true]),
    ] {
        let [a, b, c, d, free, loose, absent] = observed(&project, path, names);
        assert_eq!([a, b, c, d, free], expected, "{path}");
        assert!(
            loose,
            "{path}: a module of no build module is a missing fact"
        );
        assert!(!absent, "{path}");
    }
}

/// A name a build plugin gives a build module without a descriptor is
/// observed along the same edges.
#[test]
fn a_plugin_declared_name_is_observed_along_the_builds_edges() {
    let sources = ["a/A.java", "b/B.java", "c/C.java", "free/F.java"];
    let mut project = Project::new(&sources.map(|path| (path, "class A {}\n")));
    let assignments = assign(
        &mut project,
        &[("a/A.java", ":a"), ("b/B.java", ":b"), ("c/C.java", ":c")],
        &[(":a", &[":b"]), (":b", &[]), (":c", &[])],
    );
    let names = ["named.b", "other"];
    assert_eq!(observed(&project, "a/A.java", names), [false, false]);
    let declared = BTreeMap::from([(SmolStr::new(":b"), SmolStr::new("named.b"))]);
    assignments
        .set_declared_modules(project.db.db_mut())
        .to(declared);
    for (path, expected) in [
        ("a/A.java", [true, false]),
        ("b/B.java", [true, false]),
        ("c/C.java", [false, false]),
        ("free/F.java", [true, false]),
    ] {
        assert_eq!(observed(&project, path, names), expected, "{path}");
    }
}

/// Two samples of one workspace can each hold a build module of the same
/// module name, and each finds its own sibling, whichever the workspace
/// lists first.
#[test]
fn a_name_two_build_modules_declare_is_found_along_either_edge() {
    let mut project = Project::new(&[
        ("one/lib/module-info.java", "module lib {}\n"),
        ("two/lib/module-info.java", "module lib {}\n"),
        ("one/app/module-info.java", "module app { requires lib; }\n"),
        ("two/app/module-info.java", "module app { requires lib; }\n"),
        ("alone/module-info.java", "module alone { requires lib; }\n"),
    ]);
    assign(
        &mut project,
        &[
            ("one/lib/module-info.java", ":one:lib"),
            ("two/lib/module-info.java", ":two:lib"),
            ("one/app/module-info.java", ":one:app"),
            ("two/app/module-info.java", ":two:app"),
            ("alone/module-info.java", ":alone"),
        ],
        &[
            (":one:lib", &[]),
            (":two:lib", &[]),
            (":one:app", &[":one:lib"]),
            (":two:app", &[":two:lib"]),
            (":alone", &[]),
        ],
    );
    for (path, expected) in [
        ("one/app/module-info.java", [true, true]),
        ("two/app/module-info.java", [true, true]),
        ("two/lib/module-info.java", [true, false]),
        ("alone/module-info.java", [false, false]),
    ] {
        assert_eq!(observed(&project, path, ["lib", "app"]), expected, "{path}");
    }
}

/// REQ-2856: a test descriptor tells no other build module that its module
/// is there, unless only tests declare it.
#[test]
fn a_test_descriptor_makes_its_module_observable_only_alone() {
    let observed_by_user = |with_main: bool| {
        let mut sources = vec![
            ("kit/test/module-info.java", "module m {}\n"),
            ("user/U.java", "class U {}\n"),
        ];
        let mut modules = vec![
            ("kit/test/module-info.java", ":kit"),
            ("user/U.java", ":user"),
        ];
        let mut files = vec![("kit/test/module-info.java", ":kit/test")];
        if with_main {
            sources.push(("main/module-info.java", "module m {}\n"));
            modules.push(("main/module-info.java", ":main"));
            files.push(("main/module-info.java", ":main/main"));
        }
        let mut project = Project::new(&sources);
        compile(
            &mut project,
            &files,
            &[(":kit/test", depends(&[])), (":main/main", depends(&[]))],
            &[":kit/test"],
        );
        let edges: [(&str, &[&str]); 3] = [(":kit", &[]), (":main", &[]), (":user", &[":kit"])];
        assign(&mut project, &modules, &edges);
        observed(&project, "user/U.java", ["m"])
    };
    assert_eq!(observed_by_user(false), [true]);
    assert_eq!(
        observed_by_user(true),
        [false],
        "its main module is :main's"
    );
}

/// The answer follows the edges and the assignment the model states now.
#[test]
fn a_changed_build_edge_changes_what_a_file_observes() {
    let mut project = Project::new(&[
        ("a/module-info.java", "module a {}\n"),
        ("b/module-info.java", "module b {}\n"),
    ]);
    let assignments = assign(
        &mut project,
        &[("a/module-info.java", ":a"), ("b/module-info.java", ":b")],
        &[(":a", &[]), (":b", &[])],
    );
    let sees_b = |project: &Project| observed(project, "a/module-info.java", ["b"]);
    assert_eq!(sees_b(&project), [false]);
    let edges = |on: &[&str]| {
        let on = on.iter().map(SmolStr::new).collect();
        BTreeMap::from([(SmolStr::new(":a"), on), (SmolStr::new(":b"), Vec::new())])
    };
    let db = project.db.db_mut();
    assignments.set_dependencies(db).to(edges(&[":b"]));
    assert_eq!(sees_b(&project), [true]);
    let db = project.db.db_mut();
    assignments.set_dependencies(db).to(edges(&[]));
    assert_eq!(sees_b(&project), [false]);
    let b = file_id(&project, "b/module-info.java");
    let mut files = assignments.by_file(project.db.db()).clone();
    files.insert(b, SmolStr::new(":a"));
    assignments.set_by_file(project.db.db_mut()).to(files);
    assert_eq!(sees_b(&project), [true], "b's descriptor moved into :a");
}

/// `Modules.getObservableModule` in javac 27 gives a module the compilation
/// resolves: what the file's own descriptor requires, directly or through
/// others, or for the unnamed module a default root, and what
/// `--add-modules` names, each within `--limit-modules`.
#[test]
fn a_file_names_the_modules_its_compilation_resolves() {
    let names = [
        "java.sql",
        "java.logging",
        "jdk.hidden",
        "lib",
        "dep",
        "gone",
    ];
    let (used, unused) = ("use/module-info.java", "none/module-info.java");
    let build = |args: &[&str]| {
        let files = [
            (used, "module use { requires lib; }\n"),
            ("free/A.java", "class A {}\n"),
        ];
        let mut project = Project::new(&[&files[..], &[(unused, "module none {}\n")]].concat())
            .with_archives(path_archives())
            .javac(&[&["-p", MODULE_PATH], args].concat());
        compile(
            &mut project,
            &[
                (used, ":use/main"),
                (unused, ":none/main"),
                ("free/A.java", ":free/main"),
            ],
            &[":use/main", ":none/main", ":free/main"].map(|id| (id, depends(&[]))),
            &[],
        );
        project
    };
    let (yes, no) = (true, false);
    for (args, in_use, in_none, in_free) in [
        (
            &[][..],
            [no, no, no, yes, yes, no],
            [no; 6],
            [yes, yes, no, no, no, no],
        ),
        (
            &["--add-modules", "java.sql"][..],
            [yes, yes, no, yes, yes, no],
            [yes, yes, no, no, no, no],
            [yes, yes, no, no, no, no],
        ),
        (
            &["--limit-modules", "java.logging", "--add-modules", "lib"],
            [no, no, no, yes, no, no],
            [no, no, no, yes, no, no],
            [no, yes, no, yes, no, no],
        ),
    ] {
        let project = build(args);
        assert_eq!(
            resolved(&project, used, names),
            in_use,
            "requires lib: {args:?}"
        );
        assert_eq!(
            resolved(&project, unused, names),
            in_none,
            "requires none: {args:?}"
        );
        assert_eq!(
            resolved(&project, "free/A.java", names),
            in_free,
            "unnamed: {args:?}"
        );
        for path in [used, unused, "free/A.java"] {
            assert_eq!(resolved(&project, path, ["java.base"]), [true], "{path}");
        }
        assert_eq!(resolved(&project, unused, ["none"]), [true], "itself");
        assert_eq!(
            resolved(&project, unused, ["use"]),
            [false],
            "another compilation's"
        );
    }
}

/// REQ-9784: each module a file finds counts while what its compilation
/// resolves isn't known, and a name it doesn't find never does.
#[test]
fn a_found_module_counts_where_what_is_resolved_is_unknown() {
    let file = "m/module-info.java";
    let plain = [(file, "module m {}\n")];
    let names = ["java.sql", "gone"];
    let with_jdk = || Project::new(&plain).with_archives(Archives::new().standard_jdk());
    assert_eq!(
        resolved(&Project::new(&plain), file, names),
        [true, false],
        "no JDK"
    );
    assert_eq!(resolved(&with_jdk(), file, names), [false, false]);
    assert_eq!(
        resolved(&with_jdk().java(8), file, names),
        [true, false],
        "no module system"
    );

    // The module path doesn't name the archive that holds the required
    // module, so its `requires` aren't read.
    let requires = [(file, "module m { requires lib; }\n")];
    let project = Project::new(&requires).with_archives(path_archives());
    assert_eq!(
        resolved(&project, file, ["java.sql", "jdk.hidden", "gone"]),
        [true, true, false]
    );

    // No compilation places a file beside a module's directory.
    let outside = Project::new(&[plain[0], ("other/A.java", "class A {}\n")])
        .with_archives(Archives::new().standard_jdk());
    assert_eq!(
        resolved(&outside, "other/A.java", ["jdk.hidden", "gone"]),
        [true, false]
    );
}

/// The compilation's own descriptor decides, so a change to its `requires`
/// changes the answer.
#[test]
fn an_edited_descriptor_changes_what_its_compilation_resolves() {
    let file = "m/module-info.java";
    let mut project =
        Project::new(&[(file, "module m {}\n")]).with_archives(Archives::new().standard_jdk());
    for (text, expected) in [
        ("module m {}\n", [false, false]),
        ("module m { requires java.logging; }\n", [false, true]),
        ("module m { requires java.sql; }\n", [true, true]),
        ("module m {}\n", [false, false]),
    ] {
        project.edit(file, text);
        assert_eq!(
            resolved(&project, file, ["java.sql", "java.logging"]),
            expected,
            "{text}"
        );
    }
}
