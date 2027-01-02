// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which of several options that set one thing decides a compilation's
//! findings: of two on one command line, and of the options of the default,
//! the module and the compilation.
//!
//! The rows about one command line hold what `javac -XDrawDiagnostics` of
//! JDK 27.0.1 prints for the same arguments.

use vlie_salsa::Compilation;

use crate::class_dirs::{Archives, ClassFile, ModuleInfo};
use crate::project::{Options, Project, java};

const FILE: &str = "app/main/A.java";
const TEST: &str = "app/test/B.java";

/// What a compilation of one class at level 25 reports with `args`, each
/// argument separated by a space.
fn reported(args: &str) -> Vec<String> {
    Project::new(&[(FILE, "class A {}")])
        .versions(java(25, 25))
        .javac(&args.split(' ').collect::<Vec<_>>())
        .all_found()
}

#[track_caller]
fn expect(cases: &[(&str, &[&str])]) {
    for (args, expected) in cases {
        assert_eq!(reported(args), *expected, "{args}");
    }
}

#[test]
fn the_last_value_of_an_option_that_takes_one_decides() {
    expect(&[
        ("-encoding KLINGON -encoding UTF-8", &[]),
        (
            "-encoding UTF-8 -encoding KLINGON",
            &["UnsupportedEncoding(KLINGON)"],
        ),
        ("-source 17 -target 11 -target 17", &[]),
        (
            "-source 11 -target 17 -source 21",
            &["SourceTargetConflict(21, 17)"],
        ),
        ("-source 21 -target 17 -source 17", &[]),
        ("--limit-modules 1c --limit-modules java.base", &[]),
        (
            "--limit-modules java.base --limit-modules 1c",
            &["BadModuleNameForOption(--limit-modules, 1c)"],
        ),
    ]);
}

/// `Option.ADD_MODULES`, `ADD_EXPORTS` and `ADD_READS` add to what an earlier
/// one gave.
#[test]
fn an_option_that_lists_names_keeps_those_of_each_use() {
    let bad = "BadModuleNameForOption(--add-modules, 1c)";
    let ignored = |option: &str, name: &str| format!("BadNameForOptionIgnored({option}, {name})");
    expect(&[
        ("--add-modules 1c --add-modules java.base", &[bad]),
        ("--add-modules java.base --add-modules 1c", &[bad]),
        ("--add-modules 1c --add-modules 1c", &[bad, bad]),
        ("--add-modules java.base --add-modules java.sql", &[]),
        (
            "--add-exports 1c/p=ALL-UNNAMED --add-exports 2c/p=ALL-UNNAMED",
            &[
                &ignored("--add-exports", "1c"),
                &ignored("--add-exports", "2c"),
            ],
        ),
        (
            "--add-reads 1c=ALL-UNNAMED --add-reads 2c=ALL-UNNAMED",
            &[&ignored("--add-reads", "1c"), &ignored("--add-reads", "2c")],
        ),
        // That one was given at all is what javac warns about.
        (
            "--add-opens a/b=c --add-opens d/e=f",
            &["AddOpensIgnored()"],
        ),
    ]);
}

/// javac's `options` lint is on unless an option turns it off, and no later
/// `-Xlint` turns on again what one option has turned off by name.
#[test]
fn a_lint_turned_off_by_name_stays_off() {
    let warned = "AddOpensIgnored()";
    for (lint, on) in [
        ("-parameters", true),
        ("-Xlint", true),
        ("-Xlint:all", true),
        ("-Xlint:options", true),
        ("-Xlint:deprecation", true),
        ("-Xlint:-deprecation", true),
        ("-Xlint:none", false),
        ("-Xlint:-options", false),
        ("-Xlint:all,-options", false),
        ("-Xlint:-options,all", false),
        ("-Xlint:all -Xlint:-options", false),
        ("-Xlint:-options -Xlint:all", false),
        ("-Xlint:-options -Xlint", false),
    ] {
        let found = reported(&format!("--add-opens a/b=c {lint}"));
        let expected = if on { vec![warned] } else { vec![] };
        assert_eq!(found, expected, "{lint}");
    }
}

/// An error has no lint that turns it off.
#[test]
fn no_lint_option_turns_an_error_off() {
    let error = ["BadModuleNameForOption(--add-modules, 1c)"];
    for lint in ["-Xlint:none", "-Xlint:-options", "-nowarn"] {
        assert_eq!(
            reported(&format!("--add-modules 1c {lint}")),
            error,
            "{lint}"
        );
    }
}

/// The processor interface, a processor that answers nothing and a class
/// that is no processor, as one class path, and what `args` report there.
fn processing(args: &str) -> Vec<String> {
    let archives = Archives::new();
    let classes = archives.classes(
        "classes",
        &[
            ClassFile::interface("javax/annotation/processing/Processor"),
            ClassFile::class("q/Good").implements("javax/annotation/processing/Processor"),
            ClassFile::class("q/Wrong"),
            ClassFile::class("q/Other"),
        ],
    );
    Project::new(&[(FILE, "class A {}")])
        .archive_class_path(&archives, &[classes])
        .versions(java(25, 25))
        .javac(&args.split(' ').collect::<Vec<_>>())
        .all_found()
}

#[test]
fn the_last_processor_list_and_processing_mode_decide() {
    for (args, expected) in [
        ("-processor q.Wrong", vec!["ProcessorWrongType(q.Wrong)"]),
        ("-processor q.Wrong -processor q.Good", vec![]),
        (
            "-processor q.Good -processor q.Wrong",
            vec!["ProcessorWrongType(q.Wrong)"],
        ),
        (
            "-processor q.Other -processor q.Wrong",
            vec!["ProcessorWrongType(q.Wrong)"],
        ),
        ("-proc:none -processor q.Wrong", vec![]),
        ("-processor q.Wrong -proc:none", vec![]),
        (
            "-proc:none -processor q.Wrong -proc:full",
            vec!["ProcessorWrongType(q.Wrong)"],
        ),
        ("-proc:only", vec!["ProcOnlyWithoutProcessors()"]),
        ("-proc:only -proc:full", vec![]),
        ("-proc:only -proc:none", vec![]),
        ("-proc:none -proc:only", vec!["ProcOnlyWithoutProcessors()"]),
    ] {
        assert_eq!(processing(args), expected, "{args}");
    }
}

/// Two compilations of one module, the module's options and the default ones
/// each say something else about one thing, and each compilation reads the
/// nearest (ADR-0615) whole: no option of a farther one is mixed in.
#[test]
fn a_compilations_own_options_replace_the_farther_ones_whole() {
    let build = |options: Options| {
        Project::new(&[(FILE, "class A {}"), (TEST, "class B {}")])
            .versions(java(25, 25))
            .modules(&[("app", &[])])
            .compilations(&["app/main", "app/test"].map(|name| (name, Compilation::default())))
            .options(options)
            .all_found()
    };
    let bad = |name: &str| format!("app: BadModuleNameForOption(--add-modules, {name})");
    let add = |name| ["--add-modules", name];
    let all = || {
        Options::default()
            .every(&add("0a"))
            .module("app", &add("1b"))
    };
    assert_eq!(build(all()), [bad("1b")]);
    assert_eq!(
        build(all().compilation("app/main", &add("2c"))),
        [bad("2c"), bad("1b")]
    );
    assert_eq!(
        build(
            all()
                .compilation("app/main", &add("2c"))
                .compilation("app/test", &add("3d"))
        ),
        [bad("2c"), bad("3d")]
    );
    // An empty list of its own is a compilation's answer too.
    let silent = all()
        .compilation("app/main", &[])
        .compilation("app/test", &[]);
    assert!(build(silent).is_empty());
    // A lint option applies to the options it stands among.
    let opens = ["--add-opens", "a/b=c"];
    let quiet = Options::default()
        .module("app", &["--add-opens", "a/b=c", "-Xlint:-options"])
        .compilation("app/test", &opens);
    assert_eq!(build(quiet), ["app: AddOpensIgnored()"]);
    let quiet_test = Options::default()
        .module("app", &opens)
        .compilation("app/test", &["--add-opens", "a/b=c", "-Xlint:-options"]);
    assert_eq!(build(quiet_test), ["app: AddOpensIgnored()"]);
}

/// `--release` takes the place of `-source` in the model's level, and the
/// checks that only a source level has say nothing under it, whatever level
/// the module's other compilation has.
#[test]
fn a_release_and_a_source_level_are_checked_apart() {
    let archives = Archives::new();
    let base = ModuleInfo("java.base", &[], &["java.lang"]);
    let jdk = archives.jdk(&[(25, &[base])]);
    let build = |main, test| {
        Project::new(&[(FILE, "class A {}"), (TEST, "class B {}")])
            .archive_class_path(&archives, &jdk)
            .file_versions(java(25, 25), &[(FILE, main), (TEST, test)])
            .modules(&[("app", &[])])
            .compilations(&["app/main", "app/test"].map(|name| (name, Compilation::default())))
            .options(Options::default().module("app", &["--add-reads", "java.base=ALL-UNNAMED"]))
            .all_found()
    };
    let closed = "app: AddReadsWithRelease(java.base)".to_owned();
    let level = "app: SourceLevelWithoutSystemModules(17)".to_owned();
    let release = crate::project::release;
    assert_eq!(
        build(release(25), release(25)).as_slice(),
        std::slice::from_ref(&closed)
    );
    assert_eq!(
        build(java(17, 25), java(17, 25)).as_slice(),
        std::slice::from_ref(&level)
    );
    assert_eq!(
        build(release(25), java(17, 25)),
        [closed.clone(), level.clone()]
    );
    assert_eq!(build(java(17, 25), release(25)), [level, closed]);
}
