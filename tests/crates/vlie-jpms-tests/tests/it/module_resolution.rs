// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The modules javac resolves for the unnamed module, from its default
//! roots and the module options, and what a compilation observes
//! (`Modules.setupAllModules`).

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::JavaVersion;
use vlie_jpms::module_path::{path_modules, unnamed_module_resolved};
use vlie_jpms::{JdkModule, ModuleGraph, ModulePath, OptionModules, option_modules};
use vlie_salsa::{JavacOptions, PlatformArchive};

use crate::archives::{Archives, ClassFile, ModuleInfo};
use crate::graphs::{compile, depends, graph, node, options, platform};
use crate::project::Project;

fn sorted(names: impl IntoIterator<Item = SmolStr>) -> Vec<String> {
    let mut names: Vec<String> = names.into_iter().map(|n| n.to_string()).collect();
    names.sort();
    names
}

/// `java.base`, `java.sql` over `java.logging`, `java.hidden`, which exports
/// nothing, and `java.inner`, which exports to one module.
fn jdk() -> Vec<JdkModule> {
    vec![
        platform("java.base", "", Some(&[])),
        platform("java.logging", "java.base", Some(&[])),
        platform("java.sql", "java.base +java.logging", Some(&[])),
        platform("java.hidden", "java.base", None),
        platform("java.inner", "java.base", Some(&["java.sql"])),
    ]
}

fn resolved(graph: &ModuleGraph, args: &[&str]) -> Vec<String> {
    let path = ModulePath::default();
    let options = options(args);
    sorted(unnamed_module_resolved(
        graph,
        &options,
        &path,
        JavaVersion::LATEST,
    ))
}

/// The root set javac 27 resolves for each option list, over a JDK of five
/// modules: `--limit-modules` bounds what the roots and `ALL-SYSTEM` bring
/// in, and a module `--add-modules` names joins it without what it requires.
#[test]
fn the_module_options_decide_the_unnamed_modules_roots() {
    let graph = graph(Vec::new(), jdk());
    let (base, logging, sql) = ("java.base", "java.logging", "java.sql");
    let (hidden, inner) = ("java.hidden", "java.inner");
    for (args, expected) in [
        (&[][..], &[base, logging, sql][..]),
        (&["--add-modules", hidden], &[base, hidden, logging, sql]),
        (
            &["--add-modules", "ALL-SYSTEM"],
            &[base, hidden, inner, logging, sql],
        ),
        (&["--limit-modules", base], &[base]),
        (&["--limit-modules", sql], &[base, logging, sql]),
        (&["--limit-modules", logging], &[base, logging]),
        (&["--limit-modules", hidden], &[base]),
        (
            &["--limit-modules", hidden, "--add-modules", "ALL-SYSTEM"],
            &[base, hidden],
        ),
        (
            &["--limit-modules", base, "--add-modules", "ALL-SYSTEM"],
            &[base],
        ),
        (
            &["--limit-modules", base, "--add-modules", sql],
            &[base, sql],
        ),
        (
            &["--limit-modules", logging, "--add-modules", sql],
            &[base, logging, sql],
        ),
        (
            &["--add-modules", "absent"],
            &["absent", base, logging, sql],
        ),
        (&["--limit-modules", "absent"], &[base]),
    ] {
        assert_eq!(resolved(&graph, args), expected, "{args:?}");
    }
}

/// An incubator module is no default root and is resolved once named.
#[test]
fn a_module_not_resolved_by_default_waits_for_its_name() {
    let mut modules = jdk();
    modules[2].not_resolved_by_default = true;
    let graph = graph(Vec::new(), modules);
    assert_eq!(resolved(&graph, &[]), ["java.base", "java.logging"]);
    assert_eq!(
        resolved(&graph, &["--add-modules", "java.sql"]),
        ["java.base", "java.logging", "java.sql"]
    );
}

/// Below Java 11, `java.se` is a root only where the compilation observes it.
#[test]
fn a_limit_without_java_se_makes_every_observable_module_a_root() {
    let mut modules = jdk();
    modules.push(platform("java.se", "java.logging", None));
    modules.push(platform("jdk.tool", "java.base", Some(&[])));
    let graph = graph(Vec::new(), modules);
    let at_10 = |args: &[&str]| {
        let path = ModulePath::default();
        sorted(unnamed_module_resolved(
            &graph,
            &options(args),
            &path,
            JavaVersion(10),
        ))
    };
    assert_eq!(
        at_10(&[]),
        ["java.base", "java.logging", "java.se", "jdk.tool"]
    );
    assert_eq!(
        at_10(&["--limit-modules", "java.se,java.hidden"]),
        ["java.base", "java.logging", "java.se"]
    );
    assert_eq!(
        at_10(&["--limit-modules", "java.sql,java.hidden"]),
        ["java.base", "java.hidden", "java.logging", "java.sql"]
    );
}

fn module<'a>(name: &'a str, requires: &'a [(&'a str, bool)]) -> ModuleInfo<'a> {
    ModuleInfo {
        name,
        requires,
        ..ModuleInfo::default()
    }
}

/// The module path `names` of `archives`.
fn on_path(archives: &Archives, names: &[&str]) -> JavacOptions {
    JavacOptions {
        module_path: names.iter().map(|name| archives.path(name)).collect(),
        ..JavacOptions::default()
    }
}

fn add_modules(options: JavacOptions, names: &[&str]) -> JavacOptions {
    JavacOptions {
        add_modules: names.iter().map(SmolStr::new).collect(),
        ..options
    }
}

/// An archive on the module path is a module, and another of the class path
/// isn't; a directory entry names each archive right inside it; one
/// automatic module brings every other, which javac 27 resolves beside it,
/// also under `--limit-modules`.
#[test]
fn a_module_path_resolves_its_modules_and_every_automatic_one_together() {
    let archives = Archives::new()
        .jar("lib.jar", Some(module("lib", &[("dep", false)])), &[])
        .jar("dep.jar", Some(module("dep", &[])), &[])
        .jar("one.jar", None, &[ClassFile::class("one/One")])
        .jar("two-1.2.jar", None, &[ClassFile::class("two/Two")])
        .jar("classpath.jar", None, &[ClassFile::class("cp/Cp")]);
    let all = ["lib.jar", "dep.jar", "one.jar", "two-1.2.jar"];
    let listed = on_path(&archives, &all);
    let directory = on_path(&archives, &[""]);
    let missing = on_path(&archives, &["absent.jar"]);
    let project = Project::new(&[]).with_archives(archives);
    let empty = graph(Vec::new(), Vec::new());
    let resolved = |options: &JavacOptions| {
        let path = path_modules(project.db.db(), &options.module_path);
        sorted(unnamed_module_resolved(
            &empty,
            options,
            &path,
            JavaVersion::LATEST,
        ))
    };
    assert_eq!(
        resolved(&listed),
        ["java.base"],
        "a module path adds no root"
    );
    for (names, expected) in [
        (&["lib"][..], &["dep", "java.base", "lib"][..]),
        (&["dep"], &["dep", "java.base"]),
        (&["one"], &["java.base", "one", "two"]),
        (
            &["ALL-MODULE-PATH"],
            &["dep", "java.base", "lib", "one", "two"],
        ),
    ] {
        let options = add_modules(listed.clone(), names);
        assert_eq!(resolved(&options), expected, "{names:?}");
    }
    let limited = JavacOptions {
        limit_modules: Some(vec![SmolStr::new("lib"), SmolStr::new("one")]),
        ..add_modules(listed, &["ALL-MODULE-PATH"])
    };
    assert_eq!(
        resolved(&limited),
        ["dep", "java.base", "lib", "one", "two"]
    );
    let limited = JavacOptions {
        limit_modules: Some(vec![SmolStr::new("dep")]),
        ..limited
    };
    assert_eq!(resolved(&limited), ["dep", "java.base"]);

    let in_directory = add_modules(directory, &["ALL-MODULE-PATH"]);
    assert_eq!(
        resolved(&in_directory),
        ["classpath", "dep", "java.base", "lib", "one", "two"]
    );
    let absent = add_modules(missing, &["ALL-MODULE-PATH"]);
    assert_eq!(resolved(&absent), ["java.base"]);
}

/// Of two archives of one name the module path's first is the module,
/// whatever the pool's order and whether an entry names an archive or its
/// directory, whose archives go by their file names.
#[test]
fn the_first_archive_of_a_name_on_the_module_path_is_the_module() {
    let archives = Archives::new()
        .jar("b.jar", Some(module("dup", &[("from.b", false)])), &[])
        .jar("a.jar", Some(module("dup", &[("from.a", false)])), &[]);
    let paths = [
        (on_path(&archives, &["a.jar", "b.jar"]), "from.a"),
        (on_path(&archives, &["b.jar", "a.jar"]), "from.b"),
        (
            on_path(&archives, &["absent.jar", "b.jar", "", "a.jar"]),
            "from.b",
        ),
        (on_path(&archives, &[""]), "from.a"),
    ];
    let project = Project::new(&[]).with_archives(archives);
    let empty = graph(Vec::new(), Vec::new());
    for (options, required) in paths {
        let options = add_modules(options, &["dup"]);
        let path = path_modules(project.db.db(), &options.module_path);
        let resolved = unnamed_module_resolved(&empty, &options, &path, JavaVersion::LATEST);
        assert_eq!(
            sorted(resolved),
            ["dup", required, "java.base"],
            "{:?}",
            options.module_path
        );
    }
}

/// A workspace or JDK descriptor of a name comes before the module path's,
/// so an automatic archive of that name brings no other automatic module.
#[test]
fn a_described_module_is_no_automatic_one() {
    let archives = Archives::new()
        .jar("app.jar", None, &[ClassFile::class("app/A")])
        .jar("other.jar", None, &[ClassFile::class("other/O")]);
    let options = add_modules(on_path(&archives, &["app.jar", "other.jar"]), &["app"]);
    let project = Project::new(&[]).with_archives(archives);
    let path = path_modules(project.db.db(), &options.module_path);
    let resolved = |graph: &ModuleGraph| {
        sorted(unnamed_module_resolved(
            graph,
            &options,
            &path,
            JavaVersion::LATEST,
        ))
    };
    let empty = graph(Vec::new(), Vec::new());
    assert_eq!(resolved(&empty), ["app", "java.base", "other"]);
    let described = graph(vec![node("app", "lib")], Vec::new());
    assert_eq!(resolved(&described), ["app", "java.base", "lib"]);
}

/// Without a class path, with a pool no entry of the path names, or with an
/// archive that is no module, a module path holds no module.
#[test]
fn a_module_path_without_its_archives_is_empty() {
    let project = Project::new(&[]);
    let path = [std::path::PathBuf::from("/lib/a.jar")];
    assert_eq!(*path_modules(project.db.db(), &path), ModulePath::default());
    assert_eq!(*path_modules(project.db.db(), &[]), ModulePath::default());
    let archives = Archives::new()
        .jar("a.jar", None, &[])
        .jar("-1.jar", None, &[]);
    let nameless = [archives.path("-1.jar")];
    let project = project.with_archives(archives);
    assert_eq!(*path_modules(project.db.db(), &path), ModulePath::default());
    // `-1` leaves no name for an automatic module.
    assert_eq!(
        *path_modules(project.db.db(), &nameless),
        ModulePath::default()
    );
}

fn observed(
    project: &Project,
    options: &JavacOptions,
    compiled: Option<&[&str]>,
    platform: Option<&PlatformArchive>,
) -> OptionModules {
    let compiled = compiled.map(|names| names.iter().map(SmolStr::new).collect());
    let target = JavaVersion::LATEST;
    option_modules(
        project.db.db(),
        options,
        compiled.as_ref(),
        platform,
        None,
        target,
    )
}

/// A compilation finds the JDK's modules, its module path's and those it
/// compiles, and resolves those it compiles and `java.base` while nothing
/// requires another. Another workspace module may be one whose output the
/// module path of a named module lacks; only the JDK's are system modules.
#[test]
fn a_compilation_finds_its_jdk_its_module_path_and_what_it_compiles() {
    let archives = Archives::new()
        .standard_jdk()
        .jar("lib.jar", Some(module("lib", &[])), &[])
        .jar("auto.jar", None, &[])
        .jar("classpath.jar", None, &[]);
    let options = on_path(&archives, &["lib.jar", "auto.jar"]);
    let project = Project::new(&[
        ("mine/module-info.java", "module mine {}\n"),
        ("theirs/module-info.java", "module theirs {}\n"),
    ])
    .with_archives(archives);
    let modules = observed(&project, &options, Some(&["mine"]), None);
    for (name, finds, resolves, system) in [
        ("java.base", true, true, true),
        ("java.sql", true, false, true),
        ("jdk.hidden", true, false, true),
        ("lib", true, false, false),
        ("auto", true, false, false),
        ("mine", true, true, false),
        ("theirs", false, false, false),
        ("classpath", false, false, false),
        ("absent", false, false, false),
    ] {
        assert_eq!(modules.finds(name), finds, "{name}");
        assert_eq!(modules.resolves(name), resolves, "{name}");
        assert_eq!(modules.is_system_module(name), system, "{name}");
    }
    assert!(modules.may_build("theirs") && !modules.may_build("absent"));
    let unnamed = observed(&project, &options, None, None);
    for (name, finds, resolves) in [
        ("java.sql", true, true),
        ("jdk.hidden", true, false),
        ("lib", true, false),
        ("theirs", false, false),
    ] {
        assert_eq!(unnamed.finds(name), finds, "unnamed: {name}");
        assert_eq!(unnamed.resolves(name), resolves, "unnamed: {name}");
        assert!(!unnamed.may_build(name), "unnamed: {name}");
    }

    let unread = PlatformArchive {
        path: "/no/such/modules".into(),
        release: None,
    };
    let without = observed(&project, &options, Some(&["mine"]), Some(&unread));
    assert!(!without.is_system_module("java.base"));
    for name in ["java.base", "lib", "absent"] {
        assert!(
            without.finds(name) && without.resolves(name),
            "no JDK: {name}"
        );
    }
}

/// A compilation of named modules resolves what each of their descriptors
/// requires, directly or through others, and what `--add-modules` names,
/// within `--limit-modules` (javac 27, `Modules.setupAllModules`).
#[test]
fn a_compilation_of_named_modules_resolves_what_they_require() {
    let archives = Archives::new()
        .standard_jdk()
        .jar(
            "lib.jar",
            Some(module("lib", &[("java.sql", false), ("optional", false)])),
            &[],
        )
        .jar("auto.jar", None, &[])
        .jar("robot.jar", None, &[]);
    let path = ["lib.jar", "auto.jar", "robot.jar"].map(|jar| archives.path(jar));
    let path = std::env::join_paths(path).unwrap().into_string().unwrap();
    let project = Project::new(&[
        ("plain/module-info.java", "module plain {}\n"),
        (
            "lib.user/module-info.java",
            "module lib.user { requires lib; }\n",
        ),
        (
            "auto.user/module-info.java",
            "module auto.user { requires auto; }\n",
        ),
        (
            "unbuilt.user/module-info.java",
            "module unbuilt.user { requires lib.user; }\n",
        ),
        (
            "broken/module-info.java",
            "module broken { requires gone; }\n",
        ),
    ])
    .with_archives(archives);
    let names = [
        "java.sql",
        "java.logging",
        "jdk.hidden",
        "lib",
        "auto",
        "robot",
        "lib.user",
        "optional",
    ];
    let resolved = |compiled: &[&str], args: &[&str]| {
        let options = options(&[&["-p", &path], args].concat());
        let modules = observed(&project, &options, Some(compiled), None);
        names
            .into_iter()
            .filter(|name| modules.resolves(name))
            .collect::<Vec<_>>()
    };
    let (sql, logging, hidden) = ("java.sql", "java.logging", "jdk.hidden");
    let found = [sql, logging, hidden, "lib", "auto", "robot"];
    for (compiled, args, expected) in [
        (&["plain"][..], &[][..], &[][..]),
        // What a compiled module requires and nothing finds is resolved.
        (
            &["lib.user"],
            &[],
            &[sql, logging, "lib", "lib.user", "optional"],
        ),
        // One automatic module brings every other.
        (&["auto.user"], &[], &["auto", "robot"]),
        (&["plain", "auto.user"], &[], &["auto", "robot"]),
        // The output of `lib.user` isn't on the module path.
        (&["unbuilt.user"], &[], &[sql, logging, "lib", "optional"]),
        (&["plain"], &["--add-modules", sql], &[sql, logging]),
        (
            &["plain"],
            &["--add-modules", "ALL-SYSTEM"],
            &[sql, logging, hidden],
        ),
        (
            &["plain"],
            &["--add-modules", "gone,optional"],
            &["optional"],
        ),
        (&["plain"], &["--limit-modules", sql], &[]),
        (
            &["lib.user"],
            &["--limit-modules", "java.base"],
            &["lib.user"],
        ),
        (
            &["lib.user"],
            &["--limit-modules", "java.base", "--add-modules", "lib"],
            &["lib", "lib.user"],
        ),
        // What these resolve isn't known, so each module they find counts.
        (&["broken"], &[], &found),
        (&["unread"], &[], &found),
        (&[], &[], &found),
    ] {
        assert_eq!(resolved(compiled, args), expected, "{compiled:?} {args:?}");
    }
}

/// A test descriptor's own `requires` resolve a module for the compilation
/// that compiles it, beside those of the main descriptor of its name.
#[test]
fn a_compilation_resolves_what_its_test_descriptor_requires() {
    let mut project = Project::new(&[
        ("main/module-info.java", "module m {}\n"),
        ("test/module-info.java", "module m { requires java.sql; }\n"),
    ])
    .with_archives(Archives::new().standard_jdk());
    compile(
        &mut project,
        &[
            ("main/module-info.java", ":m/main"),
            ("test/module-info.java", ":m/test"),
        ],
        &[(":m/main", depends(&[])), (":m/test", depends(&[]))],
        &[":m/test"],
    );
    let modules = observed(&project, &options(&[]), Some(&["m"]), None);
    assert!(modules.resolves("java.sql"));
    assert!(!modules.resolves("jdk.hidden"));
}

type Clash = (SmolStr, SmolStr, SmolStr);

fn clash(package: &str, first: &str, second: &str) -> Clash {
    (package.into(), first.into(), second.into())
}

/// `Modules.initVisiblePackages`: a package the unnamed module reads from two
/// modules clashes once for each later exporter. An export to another module,
/// a module that isn't resolved and a package one module holds alone don't.
#[test]
fn the_unnamed_module_reports_a_package_two_modules_export() {
    let exports = |name, exports| ModuleInfo {
        name,
        exports,
        ..ModuleInfo::default()
    };
    let archives = Archives::new()
        .jar(
            "a.jar",
            Some(exports("a", &[("p", &[]), ("only.a", &[])])),
            &[],
        )
        .jar(
            "b.jar",
            Some(exports("b", &[("p", &[]), ("q", &["x"])])),
            &[],
        )
        .jar("c.jar", Some(exports("c", &[("p", &[]), ("q", &[])])), &[]);
    let listed = on_path(&archives, &["c.jar", "b.jar", "a.jar"]);
    let project = Project::new(&[]).with_archives(archives);
    for (names, expected) in [
        (&[][..], vec![]),
        (&["a"], vec![]),
        (&["a", "b"], vec![clash("p", "a", "b")]),
        (
            &["ALL-MODULE-PATH"],
            vec![clash("p", "a", "b"), clash("p", "a", "c")],
        ),
    ] {
        let options = add_modules(listed.clone(), names);
        let modules = observed(&project, &options, None, None);
        assert_eq!(modules.unnamed_clashes(), expected, "{names:?}");
        assert_eq!(modules.automatic_clashes(), [], "{names:?}");
    }
}

/// Each resolved automatic module reads every resolved module, so it meets
/// each clash itself, also one of a package exported to it alone.
#[test]
fn every_automatic_module_reports_the_packages_it_reads_twice() {
    let for_auto = ModuleInfo {
        name: "b",
        exports: &[("p", &["auto"])],
        ..ModuleInfo::default()
    };
    let archives = Archives::new()
        .jar("auto.jar", None, &[ClassFile::class("p/A")])
        .jar("zed.jar", None, &[ClassFile::class("z/Z")])
        .jar("b.jar", Some(for_auto), &[ClassFile::class("p/B")]);
    let listed = on_path(&archives, &["auto.jar", "zed.jar", "b.jar"]);
    let options = add_modules(listed, &["ALL-MODULE-PATH"]);
    let project = Project::new(&[]).with_archives(archives);
    let modules = observed(&project, &options, None, None);
    assert_eq!(modules.unnamed_clashes(), [], "b exports p to auto alone");
    assert_eq!(
        modules.automatic_clashes(),
        [("p".into(), "auto".into(), "b".into(), "auto".into())]
    );
}

/// An `--add-exports` to the reader makes a package visible as an export
/// does, unless `--release` closes the JDK, its name is no package name or
/// its module isn't resolved.
#[test]
fn an_added_export_clashes_as_a_declared_one_does() {
    let archives = Archives::new().standard_jdk().jar(
        "lib.jar",
        Some(ModuleInfo {
            name: "lib",
            exports: &[("jdk.internal.misc", &[])],
            ..ModuleInfo::default()
        }),
        &[],
    );
    let path = archives.path("lib.jar").display().to_string();
    let project = Project::new(&[]).with_archives(archives);
    let clashes = |export: &str, added: &str, release: Option<u16>| {
        let options = options(&["-p", &path, "--add-modules", added, "--add-exports", export]);
        let modules = option_modules(
            project.db.db(),
            &options,
            None,
            None,
            release,
            JavaVersion::LATEST,
        );
        modules.unnamed_clashes().to_vec()
    };
    let found = [clash("jdk.internal.misc", "lib", "java.base")];
    let to_all = "java.base/jdk.internal.misc=ALL-UNNAMED";
    assert_eq!(clashes(to_all, "lib", None), found);
    assert_eq!(clashes(to_all, "java.sql", None), [], "lib isn't resolved");
    assert_eq!(
        clashes(to_all, "lib", Some(25)),
        [],
        "--release closes the JDK"
    );
    for other in [
        "java.base/jdk.internal.misc=lib",
        "java.base/java.util=ALL-UNNAMED",
        "jdk.hidden/jdk.internal.misc=ALL-UNNAMED",
        "absent/jdk.internal.misc=ALL-UNNAMED",
    ] {
        assert_eq!(clashes(other, "lib", None), [], "{other}");
    }

    // Two modules made to export one package clash, if it is one.
    for (package, expected) in [("q", vec![clash("q", "java.base", "lib")]), ("1q", vec![])] {
        let args = ["java.base", "lib"].map(|name| format!("{name}/{package}=ALL-UNNAMED"));
        let options = options(&[
            "-p",
            &path,
            "--add-modules",
            "lib",
            "--add-exports",
            &args[0],
            "--add-exports",
            &args[1],
        ]);
        let found = observed(&project, &options, None, None);
        assert_eq!(found.unnamed_clashes(), expected, "{package}");
    }
}

/// The same pool and options answer the same in every database, in an order
/// no hash decides.
#[test]
fn clashes_come_in_module_name_order() {
    let names: Vec<String> = (0..30).map(|n| format!("m{:02}", (n * 7) % 30)).collect();
    let answer = || {
        let mut archives = Archives::new();
        for name in &names {
            let info = ModuleInfo {
                name,
                exports: &[("shared", &[])],
                ..ModuleInfo::default()
            };
            archives = archives.jar(&format!("{name}.jar"), Some(info), &[]);
        }
        let options = add_modules(on_path(&archives, &[""]), &["ALL-MODULE-PATH"]);
        let project = Project::new(&[]).with_archives(archives);
        observed(&project, &options, None, None)
            .unnamed_clashes()
            .to_vec()
    };
    let expected: Vec<Clash> = (1..30)
        .map(|n| clash("shared", "m00", &format!("m{n:02}")))
        .collect();
    assert_eq!(answer(), expected);
    assert_eq!(answer(), expected);
}

/// The archive of a module path entry is read once for every path naming it
/// in the same order, and the result is one value.
#[test]
fn one_module_path_is_one_value() {
    let archives = Archives::new().jar("a.jar", Some(module("a", &[])), &[]);
    let options = on_path(&archives, &["a.jar"]);
    let another = on_path(&archives, &["a.jar"]);
    let project = Project::new(&[]).with_archives(archives);
    let first = path_modules(project.db.db(), &options.module_path);
    let second = path_modules(project.db.db(), &another.module_path);
    assert!(Arc::ptr_eq(&first, &second));
    assert_ne!(*first, ModulePath::default());
}
