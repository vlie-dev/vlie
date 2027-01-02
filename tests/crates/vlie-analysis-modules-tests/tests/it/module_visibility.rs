// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a file of a named or the unnamed module may name of another module
//! (JLS 7.7.1, 7.7.2, 7.7.5), with the range and arguments of each report.
//!
//! A source here has no space before a name a test expects a report at: the
//! syntax tree gives a node the space before it, and the analysis trims every
//! range once, after the checks (REQ-3419).

use std::sync::Arc;

use vlie_diagnostics::DiagnosticKind::{
    PackageNotExportedToUnnamed, PackageNotReadFromUnnamed, PackageNotVisible,
    TypeNotVisibleAcrossModule,
};
use vlie_salsa::{Compilation, PatchArchive};

use crate::archives::{Archives, ClassFile, ModuleInfo};
use crate::graphs::{compile, depends};
use crate::project::{DiagnosticProject as _, Expected, Project};

const USE: &str = "a/pa/Use.java";

/// Module `a`, which `requires` states, with `source` in package `pa`, beside
/// `b`, which exports `pb` to all and `pq` to `x`, and `d`, which nothing
/// requires.
fn named(requires: &str, source: &str) -> Project {
    Project::new(&[
        (
            "a/module-info.java",
            &format!("module a {{ {requires} }}\n"),
        ),
        (USE, &format!("package pa;{source}\n")),
        (
            "b/module-info.java",
            "module b { exports pb; exports pq to x; }\n",
        ),
        ("b/pb/B.java", "package pb;\npublic class B {}\n"),
        (
            "b/pq/Q.java",
            "package pq;\npublic class Q { public static int N; public static class In {} }\n",
        ),
        ("b/split/S.java", "package split;\npublic class S {}\n"),
        (
            "d/module-info.java",
            "module d { exports pd; exports split; }\n",
        ),
        ("d/pd/D.java", "package pd;\npublic class D {}\n"),
        ("d/split/T.java", "package split;\npublic class T {}\n"),
    ])
    .with_archives(Archives::new().standard_jdk())
}

/// An import, static or not, and a qualified name of a class its module
/// doesn't export to the reader are reported at the whole import or name.
#[test]
fn a_named_module_cant_name_a_class_its_owner_keeps() {
    let report = |at| (TypeNotVisibleAcrossModule, at, &["Q", "b", "pq", "a"][..]);
    for (source, expected) in [
        ("import pb.B;\nclass Use { B b; }", &[][..]),
        ("import pq.Q;\nclass Use {}", &[report("import pq.Q;")]),
        ("class Use {pq.Q q;}", &[report("pq.Q")]),
        (
            "import static pq.Q.N;\nclass Use {}",
            &[report("import static pq.Q.N;")],
        ),
        (
            "import static pq.Q.*;\nclass Use {}",
            &[report("import static pq.Q.*;")],
        ),
        (
            "import pq.*;\nclass Use {}",
            &[(
                TypeNotVisibleAcrossModule,
                "import pq.*;",
                &["pq.*", "b", "pq", "a"],
            )],
        ),
    ] {
        let project = named("requires b;", source);
        let expected: Vec<Expected<'_>> = expected
            .iter()
            .map(|(kind, at, args)| (*kind, *at, *args))
            .collect();
        project.expect(source, USE, &expected);
    }
    let project = named("requires b;", "class Use {pq.Q q;}").javac(&["--add-exports", "b/pq=a"]);
    project.expect("an added export", USE, &[]);
    let project =
        named("requires b;", "class Use {pq.Q q;}").javac(&["--add-exports", "b/pq=ALL-UNNAMED"]);
    project.expect("exported to the unnamed module", USE, &[report("pq.Q")]);
}

/// A module that isn't read is reported before what it exports.
#[test]
fn a_named_module_cant_name_a_package_of_a_module_it_doesnt_read() {
    let of_d = |at| (PackageNotVisible, at, &["pd", "a", "d"][..]);
    for (source, expected) in [
        ("import pd.D;\nclass Use {}", of_d("import pd.D;")),
        ("class Use {pd.D d;}", of_d("pd.D")),
        ("import pd.*;\nclass Use {}", of_d("import pd.*;")),
        (
            "class Use {pq.Q q;}",
            (PackageNotVisible, "pq.Q", &["pq", "a", "b"]),
        ),
        (
            "import java.sql.Driver;\nclass Use {}",
            (
                PackageNotVisible,
                "import java.sql.Driver;",
                &["java.sql", "a", "java.sql"],
            ),
        ),
        (
            "import jdk.hidden.*;\nclass Use {}",
            (
                PackageNotVisible,
                "import jdk.hidden.*;",
                &["jdk.hidden", "a", "jdk.hidden"],
            ),
        ),
    ] {
        named("", source).expect(source, USE, &[expected]);
    }
    let sources = "import pd.D;import java.util.logging.Logger;\nclass Use {}";
    named("requires d; requires java.sql;", sources).expect("all read", USE, &[]);
    named("", "class Use {pd.D d;}")
        .javac(&["--add-reads", "a=d"])
        .expect("an added read", USE, &[]);
}

/// JLS 7.4.3: a package several modules hold is visible once one of them is
/// read and exports it; the one that is read is named when none does, and a
/// package the file's own module holds is its own.
#[test]
fn a_split_package_is_visible_through_any_module_that_exports_it() {
    const STAR: &str = "import split.*;\nclass Use {}";
    let at = "import split.*;";
    named("requires d;", STAR).expect("d exports it", USE, &[]);
    named("requires b; requires d;", STAR).expect("b keeps it, d exports it", USE, &[]);
    named("requires b;", STAR).expect(
        "b is read and keeps it",
        USE,
        &[(
            TypeNotVisibleAcrossModule,
            at,
            &["split.*", "b", "split", "a"],
        )],
    );
    named("", STAR).expect(
        "neither is read",
        USE,
        &[(PackageNotVisible, at, &["split", "a", "b"])],
    );
    named("", "import pa.*;import nowhere.*;\nclass Use {}").expect(
        "its own package and one nothing holds",
        USE,
        &[],
    );
}

/// REQ-9714: a compilation below Java 9 has no module system.
#[test]
fn below_java_9_no_module_hides_a_package() {
    let source = "import pd.D;\nclass Use {pq.Q q;}";
    named("", source).java(8).expect("named", USE, &[]);
    let source = "import jdk.internal.misc.Unsafe;import jdk.hidden.*;\nclass Use {}";
    unnamed(source).java(8).expect("unnamed", APP, &[]);
    unnamed(source).java(9).expect(
        // A JDK without `java.se` makes every system module a root below 11,
        // so `jdk.hidden` is resolved and keeps its package.
        "at 9",
        APP,
        &[
            (
                PackageNotExportedToUnnamed,
                "import jdk.internal.misc.Unsafe;",
                &["jdk.internal.misc", "java.base"],
            ),
            (
                PackageNotExportedToUnnamed,
                "import jdk.hidden.*;",
                &["jdk.hidden", "jdk.hidden"],
            ),
        ],
    );
}

const APP: &str = "src/app/Use.java";

/// A workspace without a named module, so `source` is in the unnamed one.
fn unnamed(source: &str) -> Project {
    Project::new(&[(APP, &format!("package app;{source}\n"))])
        .with_archives(Archives::new().standard_jdk())
}

#[test]
fn the_unnamed_module_names_only_what_resolved_modules_export_to_all() {
    let kept = &["jdk.internal.misc", "java.base"][..];
    let unread = &["jdk.hidden", "jdk.hidden"][..];
    for (source, expected) in [
        (
            "import java.util.List;import java.sql.*;\nclass Use {}",
            None,
        ),
        (
            "import jdk.internal.misc.Unsafe;\nclass Use {}",
            Some((
                PackageNotExportedToUnnamed,
                "import jdk.internal.misc.Unsafe;",
                kept,
            )),
        ),
        (
            "import jdk.internal.misc.*;\nclass Use {}",
            Some((
                PackageNotExportedToUnnamed,
                "import jdk.internal.misc.*;",
                kept,
            )),
        ),
        (
            "class Use {jdk.internal.misc.Unsafe u;}",
            Some((
                PackageNotExportedToUnnamed,
                "jdk.internal.misc.Unsafe",
                kept,
            )),
        ),
        (
            "import jdk.hidden.Secret;\nclass Use {}",
            Some((
                PackageNotReadFromUnnamed,
                "import jdk.hidden.Secret;",
                unread,
            )),
        ),
        (
            "import jdk.hidden.*;\nclass Use {}",
            Some((PackageNotReadFromUnnamed, "import jdk.hidden.*;", unread)),
        ),
    ] {
        unnamed(source).expect(source, APP, expected.as_slice());
    }
    let hidden = "import jdk.hidden.*;\nclass Use {jdk.internal.misc.Unsafe u;}";
    unnamed(hidden)
        .javac(&[
            "--add-modules",
            "jdk.hidden",
            "--add-exports",
            "java.base/jdk.internal.misc=ALL-UNNAMED",
            "--add-exports",
            "jdk.hidden/jdk.hidden=ALL-UNNAMED",
        ])
        .expect("added", APP, &[]);
    unnamed("import jdk.hidden.*;\nclass Use {}")
        .javac(&["--add-modules", "jdk.hidden"])
        .expect(
            "resolved and kept",
            APP,
            &[(PackageNotExportedToUnnamed, "import jdk.hidden.*;", unread)],
        );
}

/// javac 27 keeps `java.base` under any `--limit-modules`, and resolves a
/// module `--add-modules` names there without what it requires.
#[test]
fn a_limit_hides_every_module_but_java_base_and_the_added_ones() {
    let source = "import java.util.List;import java.sql.Driver;\
                  import java.util.logging.Logger;\nclass Use {}";
    let sql = (
        PackageNotReadFromUnnamed,
        "import java.sql.Driver;",
        &["java.sql", "java.sql"][..],
    );
    let logging = (
        PackageNotReadFromUnnamed,
        "import java.util.logging.Logger;",
        &["java.util.logging", "java.logging"][..],
    );
    for (args, expected) in [
        (&["--limit-modules", "java.sql"][..], &[][..]),
        (&["--limit-modules", "java.base"], &[sql, logging]),
        (&["--limit-modules", "app"], &[sql, logging]),
        (
            &[
                "--limit-modules",
                "java.base",
                "--add-modules",
                "ALL-SYSTEM",
            ],
            &[sql, logging],
        ),
        (
            &["--limit-modules", "java.base", "--add-modules", "java.sql"],
            &[logging],
        ),
    ] {
        unnamed(source)
            .javac(args)
            .expect(&args.join(" "), APP, expected);
    }
}

fn exporting(name: &'static str) -> ModuleInfo<'static> {
    ModuleInfo {
        name,
        exports: &[("lib.api", &[])],
        ..ModuleInfo::default()
    }
}

/// Of the module path's modules holding a star-imported package the resolved
/// one is named, and a package the unnamed module holds itself, in its
/// sources or its class path, is its own, which a module path or a patch
/// archive doesn't make it.
#[test]
fn a_star_import_of_a_package_the_unnamed_module_holds_is_its_own() {
    let archives = || {
        let keeping = ModuleInfo {
            name: "keeping",
            ..ModuleInfo::default()
        };
        Archives::new()
            .standard_jdk()
            .jar(
                "first.jar",
                Some(exporting("first")),
                &[ClassFile::class("lib/api/A"), ClassFile::class("lib/in/I")],
            )
            .jar(
                "keeping.jar",
                Some(keeping),
                &[ClassFile::class("lib/in/K")],
            )
            .jar("classpath.jar", None, &[ClassFile::class("lib/in/C")])
            .jar("other.jar", None, &[ClassFile::class("lib/other/C")])
    };
    const STAR: &str = "package app;import lib.in.*;\nclass Use {}\n";
    let at = "import lib.in.*;";
    let path = "{lib}/first.jar:{lib}/keeping.jar";
    let all = "{lib}/first.jar:{lib}/keeping.jar:{lib}/classpath.jar";
    let build = |sources: &[(&str, &str)], args: &[&str]| {
        Project::new(sources).with_archives(archives()).javac(args)
    };
    let alone = [(APP, STAR)];
    build(&alone, &["-p", path]).expect("the class path holds it", APP, &[]);
    build(&alone, &["-p", all]).expect(
        "no module of the path is resolved",
        APP,
        &[(PackageNotReadFromUnnamed, at, &["lib.in", "first"])],
    );
    build(&alone, &["-p", all, "--add-modules", "keeping"]).expect(
        "the resolved one keeps it",
        APP,
        &[(PackageNotExportedToUnnamed, at, &["lib.in", "keeping"])],
    );
    let holding = [
        (APP, STAR),
        ("src/lib/in/Own.java", "package lib.in;\nclass Own {}\n"),
    ];
    build(&holding, &["-p", all]).expect("its sources hold it", APP, &[]);
    let other = [
        (APP, STAR),
        ("src/lib/in2/O.java", "package lib.in2;\nclass O {}\n"),
    ];
    build(&other, &["-p", all]).expect(
        "its sources hold another",
        APP,
        &[(PackageNotReadFromUnnamed, at, &["lib.in", "first"])],
    );

    let archives = archives();
    let patches = Arc::from([PatchArchive {
        module: "java.sql".into(),
        path: archives.path("classpath.jar"),
    }]);
    let patching = Compilation {
        patches,
        ..Compilation::default()
    };
    let mut project = Project::new(&alone).with_archives(archives);
    compile(
        &mut project,
        &[(APP, ":app/main")],
        &[(":app/main", patching)],
        &[],
    );
    project.expect("first.jar is on the class path", APP, &[]);
    let project = project.javac(&["-p", path]);
    project.expect(
        "only a patch of java.sql holds it beside the path",
        APP,
        &[(PackageNotExportedToUnnamed, at, &["lib.in", "java.sql"])],
    );
}

/// An unresolved module of the workspace may reach the unnamed module as a
/// class path entry; a resolved one keeps what it doesn't export.
#[test]
fn a_workspace_module_hides_nothing_from_the_unnamed_module_unresolved() {
    let build = |args: &[&str]| {
        let source = "package app;import pw.W;import pw.*;\nclass Use {}\n";
        let mut project = Project::new(&[
            (APP, source),
            ("w/module-info.java", "module w {}\n"),
            ("w/pw/W.java", "package pw;\npublic class W {}\n"),
        ])
        .with_archives(Archives::new().standard_jdk())
        .javac(args);
        let files = [
            (APP, ":app/main"),
            ("w/module-info.java", ":w/main"),
            ("w/pw/W.java", ":w/main"),
        ];
        compile(
            &mut project,
            &files,
            &[
                (":app/main", depends(&[":w/main"])),
                (":w/main", Compilation::default()),
            ],
            &[],
        );
        project
    };
    build(&[]).expect("unresolved", APP, &[]);
    let kept = &["pw", "w"][..];
    build(&["--add-modules", "w"]).expect(
        "resolved",
        APP,
        &[
            (PackageNotExportedToUnnamed, "import pw.W;", kept),
            (PackageNotExportedToUnnamed, "import pw.*;", kept),
        ],
    );
    build(&["--add-modules", "w", "--add-exports", "w/pw=ALL-UNNAMED"]).expect("added", APP, &[]);
}

/// A class an archive patches into a module nothing describes is judged by
/// the JDK module that owns its package, as the JDK's own classes of it are.
#[test]
fn a_class_patched_into_an_unknown_module_goes_by_its_package() {
    let archives = Archives::new().standard_jdk().jar(
        "extra.jar",
        None,
        &[
            ClassFile::class("java/sql/Extra"),
            ClassFile::class("added/N"),
        ],
    );
    let patches = Arc::from([PatchArchive {
        module: "ghost".into(),
        path: archives.path("extra.jar"),
    }]);
    let source = "package pa;import java.sql.Extra;import added.N;\nclass Use {}\n";
    let mut project = Project::new(&[("a/module-info.java", "module a {}\n"), (USE, source)])
        .with_archives(archives);
    let patching = Compilation {
        patches,
        ..Compilation::default()
    };
    let files = [("a/module-info.java", ":a/main"), (USE, ":a/main")];
    compile(&mut project, &files, &[(":a/main", patching)], &[]);
    project.expect(
        "ghost",
        USE,
        &[(
            PackageNotVisible,
            "import java.sql.Extra;",
            &["java.sql", "a", "java.sql"],
        )],
    );
}

/// A module path module's `requires transitive` carries its reads to the
/// reader and a plain one doesn't; an automatic module carries every other
/// automatic one; and a required module nothing ships leaves every module
/// the reader doesn't reach unreported (REQ-9784).
#[test]
fn a_named_module_reads_through_the_module_path() {
    let info = |name, requires| ModuleInfo {
        name,
        requires,
        ..exporting(name)
    };
    let build = |requires: &str, source: &str| {
        let archives = Archives::new()
            .standard_jdk()
            .jar(
                "lib.jar",
                Some(info("lib", &[("carried", true), ("kept", false)])),
                &[],
            )
            .jar(
                "carried.jar",
                Some(ModuleInfo {
                    exports: &[("carried", &[])],
                    ..info("carried", &[])
                }),
                &[ClassFile::class("carried/C")],
            )
            .jar(
                "kept.jar",
                Some(ModuleInfo {
                    exports: &[("kept", &[])],
                    ..info("kept", &[])
                }),
                &[ClassFile::class("kept/K")],
            )
            .jar(
                "partial.jar",
                Some(info("partial", &[("ghost", true)])),
                &[],
            )
            .jar("one.jar", None, &[ClassFile::class("one/O")])
            .jar("two.jar", None, &[ClassFile::class("two/T")]);
        Project::new(&[
            (
                "a/module-info.java",
                &format!("module a {{ {requires} }}\n"),
            ),
            (USE, &format!("package pa;{source}\nclass Use {{}}\n")),
        ])
        .with_archives(archives)
        .javac(&["-p", "{lib}/"])
    };
    fn unread<'a>(at: &'a str, args: &'a [&'a str]) -> Expected<'a> {
        (PackageNotVisible, at, args)
    }
    build("requires lib;", "import carried.C;import kept.K;").expect(
        "through lib",
        USE,
        &[unread("import kept.K;", &["kept", "a", "kept"])],
    );
    build("requires one;", "import two.T;import kept.K;").expect(
        "through an automatic module",
        USE,
        &[unread("import kept.K;", &["kept", "a", "kept"])],
    );
    build("", "import two.T;").expect(
        "an automatic module nothing requires",
        USE,
        &[unread("import two.T;", &["two", "a", "two"])],
    );
    build("requires partial;", "import kept.K;").expect("through a missing module", USE, &[]);
}

/// Every `--add-reads` target must be resolved, which the `requires` of a
/// module the reader itself never reaches can do, as javac 27 compiles `a`
/// beside `z` with `--add-reads a=java.sql`.
#[test]
fn an_added_read_of_a_module_another_source_module_resolves_counts() {
    let build = |z: &str| {
        Project::new(&[
            ("a/module-info.java", "module a {}\n"),
            (USE, "package pa;import java.sql.Driver;\nclass Use {}\n"),
            ("z/module-info.java", z),
        ])
        .with_archives(Archives::new().standard_jdk())
        .javac(&["--add-reads", "a=java.sql"])
    };
    build("module z { requires java.sql; }\n").expect("z resolves it", USE, &[]);
    build("module z {}\n").expect(
        "nothing resolves it",
        USE,
        &[(
            PackageNotVisible,
            "import java.sql.Driver;",
            &["java.sql", "a", "java.sql"],
        )],
    );
}

/// `--limit-modules` bounds what an added read resolves, and never hides a
/// module the workspace itself compiles.
#[test]
fn a_limit_bounds_the_modules_an_added_read_finds() {
    let build = |args: &[&str]| {
        Project::new(&[
            ("a/module-info.java", "module a {}\n"),
            (
                USE,
                "package pa;import java.sql.Driver;import pz.Z;\nclass Use {}\n",
            ),
            (
                "z/module-info.java",
                "module z { requires java.sql; exports pz; }\n",
            ),
            ("z/pz/Z.java", "package pz;\npublic class Z {}\n"),
        ])
        .with_archives(Archives::new().standard_jdk())
        .javac(args)
    };
    let reads = ["--add-reads", "a=java.sql,z"];
    build(&reads).expect("no limit", USE, &[]);
    build(&[reads[0], reads[1], "--limit-modules", "java.sql"]).expect("within it", USE, &[]);
    build(&[reads[0], reads[1], "--limit-modules", "java.base"]).expect(
        "outside it",
        USE,
        &[(
            PackageNotVisible,
            "import java.sql.Driver;",
            &["java.sql", "a", "java.sql"],
        )],
    );
}

/// Without a class path the workspace's own modules still decide, and a
/// patch archive the pool doesn't hold adds no package.
#[test]
fn a_missing_class_path_leaves_the_workspaces_modules_to_decide() {
    let mut project = Project::new(&[
        ("a/module-info.java", "module a {}\n"),
        (
            USE,
            "package pa;import pw.*;import added.*;\nclass Use {}\n",
        ),
        ("w/module-info.java", "module w {}\n"),
        ("w/pw/W.java", "package pw;\npublic class W {}\n"),
    ]);
    let patches = Arc::from([PatchArchive {
        module: "w".into(),
        path: "/no/such/added.jar".into(),
    }]);
    let patching = Compilation {
        patches,
        ..Compilation::default()
    };
    compile(
        &mut project,
        &[("a/module-info.java", ":a/main"), (USE, ":a/main")],
        &[(":a/main", patching)],
        &[],
    );
    let unread: Expected<'_> = (PackageNotVisible, "import pw.*;", &["pw", "a", "w"]);
    project.expect("no class path", USE, &[unread]);
}
