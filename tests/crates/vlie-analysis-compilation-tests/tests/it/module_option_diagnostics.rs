// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The options that name modules, against the modules of a small JDK and a
//! module path, as javac's `Modules` reads them.

use vlie_core::TargetVersions;
use vlie_salsa::{Compilation, JarEntry, PlatformArchive};

use crate::class_dirs::{Archives, ClassFile, ModuleInfo};
use crate::project::{Options, Project, java, release};

const FILE: &str = "app/main/A.java";

const BASE: ModuleInfo = ModuleInfo("java.base", &[], &["java.lang", "java.util"]);
const SQL: ModuleInfo = ModuleInfo("java.sql", &["java.base"], &["java.sql"]);

fn not_found(option: &str, name: &str) -> String {
    format!("ModuleForOptionNotFound({option}, {name})")
}

/// What a compilation of one file reports that compiles with `args` at
/// `versions` against a JDK 25 of `java.base` and `java.sql`.
fn reported(args: &[&str], versions: TargetVersions) -> Vec<String> {
    let archives = Archives::new();
    Project::new(&[(FILE, "class A {}")])
        .archive_class_path(&archives, &archives.jdk(&[(25, &[BASE, SQL])]))
        .versions(versions)
        .javac(args)
        .all_found()
}

#[track_caller]
fn expect(versions: TargetVersions, cases: &[(&[&str], &[&str])]) {
    for (args, expected) in cases {
        assert_eq!(reported(args, versions), *expected, "{args:?}");
    }
}

fn missing(name: &str) -> String {
    format!("ModuleNotFound({name})")
}

/// REQ-6924: `Modules.initAddExports` and `initAddReads` each warn about a
/// module the compilation doesn't resolve.
#[test]
fn a_module_the_compilation_does_not_resolve_is_reported_with_its_option() {
    let (exports, reads) = ("--add-exports", "--add-reads");
    expect(
        java(25, 25),
        &[
            (&[exports, "java.sql/p=ALL-UNNAMED"], &[]),
            (&[exports, "x/p=ALL-UNNAMED"], &[&not_found(exports, "x")]),
            (
                &[exports, "java.sql/p=y,java.base,z"],
                &[&not_found(exports, "y"), &not_found(exports, "z")],
            ),
            // The source decides before its targets are looked at.
            (&[exports, "x/p=y"], &[&not_found(exports, "x")]),
            (&[reads, "java.sql=java.base,ALL-UNNAMED"], &[]),
            (&[reads, "x=java.base"], &[&not_found(reads, "x")]),
            (&[reads, "java.sql=y"], &[&not_found(reads, "y")]),
            // The limit hides a module that is a root without it.
            (
                &[
                    "--limit-modules",
                    "java.base",
                    exports,
                    "java.sql/p=ALL-UNNAMED",
                ],
                &[&not_found(exports, "java.sql")],
            ),
            (
                &[
                    "--limit-modules",
                    "java.sql",
                    exports,
                    "java.sql/p=ALL-UNNAMED",
                ],
                &[],
            ),
            // Each name once for an option, however often it is written.
            (
                &[
                    exports,
                    "x/p=java.sql",
                    exports,
                    "x/q=java.sql",
                    reads,
                    "x=java.sql",
                ],
                &[&not_found(exports, "x"), &not_found(reads, "x")],
            ),
            (&[exports, "x/p=java.sql", "-Xlint:-options"], &[]),
        ],
    );
}

/// REQ-6924: `Modules.computeTransitiveClosure` reports each module that
/// `--limit-modules` or `--add-modules` names and javac 27 doesn't find, once
/// for both, before the warnings. It is an error no lint option silences.
#[test]
fn an_absent_module_a_limit_or_root_names_is_an_error() {
    let (limit, add, exports) = ("--limit-modules", "--add-modules", "--add-exports");
    expect(
        java(25, 25),
        &[
            (&[limit, "java.sql,x"], &[&missing("x")]),
            (&[limit, "java.sql"], &[]),
            (&[add, "java.sql,ALL-SYSTEM,ALL-MODULE-PATH"], &[]),
            (
                &[limit, "x,y,x", add, "z,x"],
                &[&missing("x"), &missing("y"), &missing("z")],
            ),
            (&[limit, "x", "-Xlint:none"], &[&missing("x")]),
            (
                &[exports, "y/p=ALL-UNNAMED", limit, "java.base,x"],
                &[&missing("x"), &not_found(exports, "y")],
            ),
            // A limit that hides a module doesn't make it absent.
            (&[limit, "java.base", add, "java.sql"], &[]),
        ],
    );
}

/// A malformed name is reported as such (REQ-6920, REQ-6921) and looked up
/// nowhere.
#[test]
fn a_malformed_name_is_not_looked_up() {
    let ignored = |option: &str, name: &str| format!("BadNameForOptionIgnored({option}, {name})");
    expect(
        java(25, 25),
        &[
            (
                &["--add-exports", "a-b/p=x"],
                &[&ignored("--add-exports", "a-b")],
            ),
            (
                &["--add-exports", "java.sql/p-q=x"],
                &[&ignored("--add-exports", "p-q")],
            ),
            (
                &["--add-exports", "java.sql/p=x-y"],
                &[&ignored("--add-exports", "x-y")],
            ),
            (&["--add-reads", "a-b=x"], &[&ignored("--add-reads", "a-b")]),
            (
                &["--add-reads", "java.sql=x-y"],
                &[&ignored("--add-reads", "x-y")],
            ),
            (
                &["--limit-modules", "a-b"],
                &["BadModuleNameForOption(--limit-modules, a-b)"],
            ),
        ],
    );
}

/// REQ-6922, REQ-6923: under `--release` the system modules are those of the
/// release, which no option changes.
#[test]
fn a_system_module_is_closed_to_options_under_release() {
    let exports = ["--add-exports", "java.sql/p=x"];
    let reads = ["--add-reads", "java.sql=x"];
    expect(
        release(25),
        &[
            (&exports, &["AddExportsWithRelease(java.sql)"]),
            (&reads, &["AddReadsWithRelease(java.sql)"]),
            (&["--limit-modules", "java.sql"], &[]),
        ],
    );
    expect(
        java(25, 25),
        &[
            (&exports, &[&not_found("--add-exports", "x")]),
            (&reads, &[&not_found("--add-reads", "x")]),
        ],
    );

    // A resolved module of the module path is no system module. The
    // unnamed compilation needs an explicit root for it.
    let archives = Archives::new();
    let module = archives.module(
        "m",
        &ModuleInfo("m", &["java.base"], &[]),
        &[ClassFile::class("p/C")],
    );
    let path = module.path.display().to_string();
    let mut pool = archives.jdk(&[(25, &[BASE, SQL])]);
    pool.push(module);
    let project = Project::new(&[(FILE, "class A {}")])
        .archive_class_path(&archives, &pool)
        .versions(release(25))
        .javac(&[
            "--module-path",
            &path,
            "--add-modules",
            "m",
            "--add-exports",
            "m/p=ALL-UNNAMED",
            "--add-reads",
            "m=x",
        ]);
    assert_eq!(project.all_found(), [not_found("--add-reads", "x")]);
}

/// Without the JDK's own modules an unknown name may be one of them.
#[test]
fn no_module_is_missing_where_the_jdk_is_unknown() {
    let project = Project::new(&[(FILE, "class A {}")])
        .versions(java(25, 25))
        .javac(&[
            "--add-exports",
            "x/p=y",
            "--add-reads",
            "x=y",
            "--limit-modules",
            "x",
            "--add-modules",
            "y",
        ]);
    assert!(project.all_found().is_empty());
}

/// The module a compilation compiles is observed like one on its path.
#[test]
fn a_module_the_compilation_compiles_is_observed() {
    let archives = Archives::new();
    let project = |name: &str| {
        Project::new(&[("app/main/module-info.java", "module own {}")])
            .archive_class_path(&archives, &archives.jdk(&[(25, &[BASE, SQL])]))
            .versions(java(25, 25))
            .javac(&["--add-reads", &format!("{name}=ALL-UNNAMED")])
            .all_found()
    };
    assert!(project("own").is_empty());
    assert_eq!(project("other"), [not_found("--add-reads", "other")]);
}

/// A root another build module declares may be missing from the module path
/// only because that one isn't built yet, which no check can tell for a
/// limit: REQ-6924 reports a limit outside the module path.
#[test]
fn a_root_that_another_build_module_declares_is_not_absent() {
    let archives = Archives::new();
    let found = |args: &[&str]| {
        Project::new(&[
            ("app/main/module-info.java", "module own {}"),
            ("lib/main/module-info.java", "module other {}"),
        ])
        .archive_class_path(&archives, &archives.jdk(&[(25, &[BASE, SQL])]))
        .versions(java(25, 25))
        .modules(&[("app", &[]), ("lib", &[])])
        .options(Options::default().module("app", args))
        .all_found()
    };
    assert!(found(&["--add-modules", "other"]).is_empty());
    assert_eq!(
        found(&["--add-modules", "x"]),
        [format!("app: {}", missing("x"))]
    );
    assert_eq!(
        found(&["--limit-modules", "java.base,other"]),
        [format!("app: {}", missing("other"))]
    );
}

/// A compilation of a named module resolves only what the module requires
/// and `--add-modules` names, so an option that names another system module
/// is ignored, also under `--release` (javac 27).
#[test]
fn a_system_module_a_named_module_does_not_require_is_not_resolved() {
    let archives = Archives::new();
    let jdk = archives.jdk(&[(25, &[BASE, SQL])]);
    let (exports, reads) = ("--add-exports", "--add-reads");
    let (plain, requiring) = ("module own {}", "module own { requires java.sql; }");
    let found = |text: &str, args: &[&str]| described_by(&archives, text, &jdk, args).all_found();
    for (args, unresolved) in [
        (&[exports, "java.sql/p=own"], exports),
        (&[exports, "own/p=java.sql"], exports),
        (&[reads, "own=java.sql"], reads),
        (&[reads, "java.sql=own"], reads),
    ] {
        assert_eq!(
            found(plain, args),
            [not_found(unresolved, "java.sql")],
            "{args:?}"
        );
        assert!(found(requiring, args).is_empty(), "{args:?}");
        let added = [args, &["--add-modules", "java.sql"][..]].concat();
        assert!(found(plain, &added).is_empty(), "{added:?}");
        assert!(found(plain, &["--limit-modules", "java.sql"]).is_empty());
    }
    let released = |text: &str, args: &[&str]| {
        described_by(&archives, text, &jdk, args)
            .versions(release(25))
            .all_found()
    };
    let args = [exports, "java.sql/p=own", reads, "java.sql=own"];
    assert_eq!(
        released(plain, &args),
        [exports, reads].map(|o| not_found(o, "java.sql"))
    );
    assert_eq!(
        released(requiring, &args),
        [
            "AddExportsWithRelease(java.sql)",
            "AddReadsWithRelease(java.sql)"
        ]
    );
}

/// What a compilation resolves through a module that isn't there is unknown,
/// so a module it finds is no error beside that one's.
#[test]
fn no_module_is_unresolved_beside_an_absent_requirement() {
    let archives = Archives::new();
    let jdk = archives.jdk(&[(25, &[BASE, SQL])]);
    let found = |args: &[&str]| {
        described_by(&archives, "module own { requires gone; }", &jdk, args).all_found()
    };
    assert!(found(&["--add-reads", "own=java.sql"]).is_empty());
    assert_eq!(
        found(&["--add-reads", "own=x"]),
        [not_found("--add-reads", "x")]
    );
}

const DESCRIPTOR: &str = "app/main/module-info.java";

/// `text` as the descriptor of a compilation that compiles with `args`
/// against the modules of `jdk`.
fn described_by(archives: &Archives, text: &str, jdk: &[JarEntry], args: &[&str]) -> Project {
    Project::new(&[(DESCRIPTOR, text)])
        .archive_class_path(archives, jdk)
        .versions(java(25, 25))
        .javac(args)
}

/// REQ-6924, REQ-6925, REQ-6926: after a syntax error
/// `JavaCompiler.parseFiles` hands `Modules` no file, so javac 27 compiles the
/// unnamed module, and the name the descriptor would declare is unknown.
#[test]
fn a_descriptor_with_a_syntax_error_declares_no_module() {
    let archives = Archives::new();
    let jdk = archives.jdk(&[(25, &[BASE, SQL])]);
    let all = ["--add-modules", "ALL-MODULE-PATH"];
    let reads = ["--add-reads", "own=ALL-UNNAMED"];
    let found = |text: &str, args: &[&str]| described_by(&archives, text, &jdk, args).all_found();
    for unfinished in [
        "module",
        "module own",
        "module own { exports",
        "module own { # }",
    ] {
        assert!(found(unfinished, &all).is_empty(), "{unfinished}");
        assert_eq!(
            found(unfinished, &reads),
            [not_found("--add-reads", "own")],
            "{unfinished}"
        );
    }
    // javac attributes these descriptors, whose errors come after the modules
    // are known.
    for parsed in [
        "module own {}",
        "module own { requires gone; exports nowhere; }",
    ] {
        assert_eq!(found(parsed, &all), ["AllModulePathInvalid()"], "{parsed}");
        assert!(found(parsed, &reads).is_empty(), "{parsed}");
    }
    // With a module source path `Modules` reads no file to know that the
    // compilation has several modules.
    let several = [&all[..], &["--module-source-path", "src"]].concat();
    assert_eq!(
        found("module own { exports", &several),
        ["AllModulePathInvalid()"]
    );
}

/// The compilation that holds the unfinished descriptor is the only one that
/// loses its module.
#[test]
fn a_syntax_error_in_one_descriptor_leaves_the_other_compilations_named() {
    let archives = Archives::new();
    let found = |main: &str, test: &str| {
        Project::new(&[(DESCRIPTOR, main), ("app/test/module-info.java", test)])
            .archive_class_path(&archives, &archives.jdk(&[(25, &[BASE, SQL])]))
            .versions(java(25, 25))
            .modules(&[("app", &[])])
            .compilations(&["app/main", "app/test"].map(|name| (name, Compilation::default())))
            .options(Options::default().module("app", &["--add-modules", "ALL-MODULE-PATH"]))
            .all_found()
    };
    let (finished, unfinished) = ("module own {}", "module own { exports");
    assert_eq!(found(finished, unfinished), ["app: AllModulePathInvalid()"]);
    assert_eq!(found(unfinished, finished), ["app: AllModulePathInvalid()"]);
    assert!(found(unfinished, unfinished).is_empty());
}

/// Typing in a descriptor reaches the option checks only as it starts or
/// stops to parse, or changes what it declares.
#[test]
fn an_edit_of_a_descriptor_recomputes_the_checks_when_it_parses_or_not() {
    let archives = Archives::new();
    let jdk = archives.jdk(&[(25, &[BASE, SQL])]);
    let args = ["--add-modules", "ALL-MODULE-PATH"];
    let mut project = described_by(&archives, "module own { }", &jdk, &args);
    let watched = ["compilation_diagnostics"];
    let mut after = |text: &str| {
        project.edit(DESCRIPTOR, text);
        project.executed(&watched, Project::all_found)
    };
    let (invalid, ran) = (
        vec!["AllModulePathInvalid()".to_owned()],
        watched.map(str::to_owned),
    );
    after("module own { }");
    assert_eq!(after("// Said\nmodule own {  }"), (invalid.clone(), vec![]));
    assert_eq!(after("module own {  exports"), (vec![], ran.to_vec()));
    assert_eq!(after("module own {  exports "), (vec![], vec![]));
    assert_eq!(after("module own {  }"), (invalid, ran.to_vec()));
}

/// Two modules that export package `p`, a third that exports another, and
/// what the unnamed module reports with these `args` beside them.
fn clashes(archives: &Archives, source: &str, extra: &[JarEntry], args: &[&str]) -> Vec<String> {
    let module = |name: &str, info: ModuleInfo, class| {
        archives.module(name, &info, &[ClassFile::class(class)])
    };
    let mut pool = archives.jdk(&[(25, &[BASE, SQL])]);
    let modules = [
        module("one", ModuleInfo("one", &["java.base"], &["p"]), "p/A"),
        module("two", ModuleInfo("two", &["java.base"], &["p"]), "p/B"),
        module("three", ModuleInfo("three", &["java.base"], &["q"]), "q/C"),
    ];
    let path: Vec<String> = modules
        .iter()
        .chain(extra)
        .map(|entry| entry.path.display().to_string())
        .collect();
    pool.extend(modules);
    pool.extend_from_slice(extra);
    let path = std::env::join_paths(path).unwrap().into_string().unwrap();
    let args = [&["--module-path", &path], args].concat();
    Project::new(&[(FILE, source)])
        .archive_class_path(archives, &pool)
        .versions(java(25, 25))
        .javac(&args)
        .all_found()
}

/// REQ-6926: `Modules.addVisiblePackages` reads a package from one module.
#[test]
fn a_package_the_unnamed_module_reads_twice_is_reported() {
    let archives = Archives::new();
    let unnamed = |args: &[&str]| clashes(&archives, "class A {}", &[], args);
    assert_eq!(
        unnamed(&["--add-modules", "one,two,three"]),
        ["PackageClashFromRequiresInUnnamed(p, one, two)"]
    );
    assert!(unnamed(&["--add-modules", "one,three"]).is_empty());
    assert!(unnamed(&[]).is_empty(), "no root resolves either module");

    // A named module reads what it requires, which its own checks decide.
    let source_path = ["--add-modules", "one,two", "--module-source-path", "src"];
    assert!(unnamed(&source_path).is_empty());
}

/// An automatic module reads every resolved module, so it meets the clash
/// too, and the message names it as the reader, as javac 27 reports both for
/// these modules.
#[test]
fn a_package_an_automatic_module_reads_twice_names_the_reader() {
    let archives = Archives::new();
    let automatic = archives.jar("auto.jar", &[ClassFile::class("r/D")]);
    let found = |names| {
        let automatic = std::slice::from_ref(&automatic);
        clashes(
            &archives,
            "class A {}",
            automatic,
            &["--add-modules", names],
        )
    };
    assert!(found("auto").is_empty(), "it resolves no module by itself");
    assert_eq!(
        found("auto,one,two"),
        [
            "PackageClashFromRequires(p, one, two, auto)",
            "PackageClashFromRequiresInUnnamed(p, one, two)",
        ]
    );
}

/// REQ-6924, REQ-6956: two compilations of one build module that share their
/// options but compile at releases 10 and 17 read the JDK's modules of their
/// own release. `java.xml.bind` is a system module at release 10 and none at
/// 17, so the release-17 compilation reports it as not found, whichever
/// compilation comes first.
#[test]
fn each_release_of_one_option_set_reads_its_own_jdk_modules() {
    let bind = || ModuleInfo("java.xml.bind", &["java.base"], &[]);
    let archives = Archives::new();
    let jdk = archives.jdk(&[(10, &[BASE, bind()]), (17, &[BASE])]);
    let found = |main, test| {
        let test_file = "app/test/B.java";
        Project::new(&[(FILE, "class A {}"), (test_file, "class B {}")])
            .archive_class_path(&archives, &jdk)
            .file_versions(
                java(25, 25),
                &[(FILE, release(main)), (test_file, release(test))],
            )
            .modules(&[("app", &[])])
            .compilations(&["app/main", "app/test"].map(|name| (name, Compilation::default())))
            .options(Options::default().module("app", &["--limit-modules", "java.xml.bind"]))
            .all_found()
    };
    let absent = [format!("app: {}", missing("java.xml.bind"))];
    assert_eq!(found(10, 17), absent);
    assert_eq!(found(17, 10), absent);
    assert!(found(10, 10).is_empty());
}

/// A compilation with a platform of its own reads that JDK's
/// modules and not the workspace's.
#[test]
fn a_compilation_reads_the_modules_of_its_own_platform() {
    let archives = Archives::new();
    let extra = ModuleInfo("jdk.extra", &["java.base"], &[]);
    let jdk = archives.jdk(&[(25, &[BASE]), (21, &[BASE, extra])]);
    let found = |platform: Option<&JarEntry>| {
        let compilation = Compilation {
            platform: platform.map(|entry| PlatformArchive {
                path: entry.path.clone(),
                release: entry.release,
            }),
            ..Compilation::default()
        };
        Project::new(&[(FILE, "class A {}")])
            .archive_class_path(&archives, &jdk)
            .versions(java(25, 25))
            .modules(&[("app", &[])])
            .compilations(&[("app/main", compilation)])
            .options(Options::default().module("app", &["--limit-modules", "jdk.extra"]))
            .all_found()
    };
    let absent = [format!("app: {}", missing("jdk.extra"))];
    assert_eq!(found(None), absent);
    assert_eq!(found(Some(&jdk[0])), absent);
    assert!(found(Some(&jdk[1])).is_empty());
}
