// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which compilations the option checks run for: each set of options,
//! language level and platform of a build module once, the default options
//! where a file compiles with them, and a new answer after each input
//! changes.

use std::sync::Arc;

use salsa::Setter as _;
use vlie_diagnostics::{DiagnosticKind, Severity};
use vlie_salsa::{Compilation, Db as _, ModulePlacement};

use crate::project::{Options, Project, captured, compilation_id, java, javac, release};

const MAIN: &str = "app/main/A.java";
const TEST: &str = "app/test/B.java";
const LIB: &str = "lib/main/C.java";

/// Options that always report `AddOpensIgnored()`.
const OPENS: [&str; 2] = ["--add-opens", "a/b=c"];
const IGNORED: &str = "AddOpensIgnored()";

/// Module `app` with a main and a test compilation, and module `lib`.
fn project() -> Project {
    Project::new(&[
        (MAIN, "class A {}"),
        (TEST, "class B {}"),
        (LIB, "class C {}"),
    ])
    .versions(java(25, 25))
    .modules(&[("app", &["lib"]), ("lib", &[])])
    .compilations(&["app/main", "app/test", "lib/main"].map(|name| (name, Compilation::default())))
}

/// ADR-0615: a compilation compiles with its own options, else with its
/// module's, else with the default ones, which belong to no module.
#[test]
fn the_nearest_options_of_a_compilation_are_checked() {
    for (what, options, expected) in [
        (
            "default",
            Options::default().every(&OPENS),
            vec![IGNORED.to_owned()],
        ),
        (
            "module",
            Options::default().module("app", &OPENS),
            vec![format!("app: {IGNORED}")],
        ),
        (
            "one compilation",
            Options::default().compilation("app/test", &OPENS),
            vec![format!("app: {IGNORED}")],
        ),
        (
            "a compilation that overrides its module",
            Options::default()
                .module("lib", &OPENS)
                .compilation("lib/main", &[]),
            vec![],
        ),
        (
            "both modules",
            Options::default()
                .module("lib", &OPENS)
                .module("app", &OPENS),
            vec![format!("app: {IGNORED}"), format!("lib: {IGNORED}")],
        ),
        (
            "a module of no file",
            Options::default().module("gone", &OPENS),
            vec![format!("gone: {IGNORED}")],
        ),
        (
            "a compilation of no file",
            Options::default().compilation("app/gone", &OPENS),
            vec![],
        ),
    ] {
        assert_eq!(project().options(options).all_found(), expected, "{what}");
    }
}

/// The default options are checked only where a file compiles with them, or
/// where nothing else has options.
#[test]
fn default_options_no_file_compiles_with_are_not_checked() {
    let defaults = || Options::default().every(&OPENS);
    let all_others = defaults().module("app", &[]).module("lib", &[]);
    assert!(project().options(all_others).all_found().is_empty());
    let app_only = defaults().module("app", &[]);
    assert_eq!(project().options(app_only).all_found(), [IGNORED]);
    assert_eq!(Project::new(&[]).options(defaults()).all_found(), [IGNORED]);
}

/// A module reports once what two of its compilations find, whether they
/// share their options or not.
#[test]
fn compilations_that_find_the_same_report_it_once() {
    let own = Options::default()
        .module("app", &OPENS)
        .compilation("app/test", &[&OPENS[..], &["-parameters"]].concat());
    assert_eq!(
        project().options(own).all_found(),
        [format!("app: {IGNORED}")]
    );

    let twice = ["--add-modules", "1c,1c"];
    let one = "app: BadModuleNameForOption(--add-modules, 1c)";
    let options = Options::default().module("app", &twice);
    assert_eq!(
        project().options(options).all_found(),
        [one, one],
        "one finds it twice"
    );
}

/// ADR-0615: compilations of one set of options compile at their own levels.
#[test]
fn each_level_of_one_option_set_is_checked() {
    let build = |main, test| {
        project()
            .file_versions(java(25, 25), &[(MAIN, main), (TEST, test)])
            .options(Options::default().module("app", &[]))
            .all_found()
    };
    let system = |level| format!("app: SourceLevelWithoutSystemModules({level})");
    assert_eq!(build(java(17, 25), java(21, 25)), [system(17), system(21)]);
    assert_eq!(build(java(17, 25), java(17, 25)), [system(17)]);
    assert_eq!(build(release(17), java(21, 25)), [system(21)]);
}

/// A compilation without a Java file never runs javac, so its options say
/// nothing, and neither does a module the model gives only such ones.
#[test]
fn a_compilation_without_a_java_file_has_no_option_check() {
    let found = |file, text| {
        Project::new(&[(file, text)])
            .versions(java(25, 25))
            .modules(&[("app", &[])])
            .compilations(&[("app/main", Compilation::default())])
            .options(Options::default().module("app", &OPENS))
            .all_found()
    };
    assert_eq!(
        found("app/main/A.java", "class A {}"),
        [format!("app: {IGNORED}")]
    );
    assert!(found("app/main/A.kt", "class A").is_empty());
}

/// REQ-6904: javac compiles one patched module without a module source
/// path, and each compilation patches modules of its own.
#[test]
fn modules_patched_in_different_compilations_do_not_add_up() {
    let patch = |name: &str| ModulePlacement::Patch { name: name.into() };
    let build = |files: &[(&str, ModulePlacement)], args: &[&str]| {
        Project::new(&[
            (MAIN, "class A {}"),
            ("app/main/D.java", "class D {}"),
            (TEST, "class B {}"),
        ])
        .versions(java(25, 25))
        .modules(&[("app", &[])])
        .compilations(&["app/main", "app/test"].map(|name| (name, Compilation::default())))
        .placed(files)
        .options(Options::default().module("app", args))
        .all_found()
    };
    let same = [(MAIN, patch("one")), ("app/main/D.java", patch("two"))];
    assert_eq!(build(&same, &[]), ["app: TooManyPatchedModules(one, two)"]);
    assert!(build(&same, &["--module-source-path", "src"]).is_empty());
    assert!(build(&[(MAIN, patch("one")), (TEST, patch("two"))], &[]).is_empty());

    // Without compilations the module's own files are all there is to read.
    let whole = Project::new(&[(MAIN, "class A {}"), (TEST, "class B {}")])
        .versions(java(25, 25))
        .modules(&[("app", &[])])
        .placed(&[(MAIN, patch("one")), (TEST, patch("two"))])
        .options(Options::default().module("app", &[]));
    assert_eq!(whole.all_found(), ["app: TooManyPatchedModules(one, two)"]);
}

/// A finding has the most severe level of the files of the compilations that
/// found it, and a check that is off in all of them doesn't run.
#[test]
fn a_finding_has_the_level_of_the_compilations_that_found_it() {
    use vlie_analysis_compilation::compilation::compilation_diagnostics;

    let kind = DiagnosticKind::AddOpensIgnored;
    let level = |main, test| {
        let project = project()
            .options(Options::default().module("app", &OPENS))
            .levels(&[("app/main/**", kind, main), ("app/test/**", kind, test)]);
        let found = compilation_diagnostics(project.db.db());
        found
            .iter()
            .map(|finding| finding.severity)
            .collect::<Vec<_>>()
    };
    assert_eq!(level(None, None), []);
    assert_eq!(level(None, Some(Severity::Hint)), [Severity::Hint]);
    assert_eq!(
        level(Some(Severity::Error), Some(Severity::Hint)),
        [Severity::Error]
    );
}

/// A capture gives way to an answer the live checks decided and stays beside
/// any other, in the module that reported it.
#[test]
fn a_captured_entry_is_reported_beside_the_live_findings() {
    let key = "compiler.warn.proc.unmatched.processor.options";
    let project = project()
        .options(Options::default().module("app", &OPENS).module("lib", &[]))
        .captured(vec![captured(Some("lib"), key, None)], Vec::new());
    assert_eq!(
        project.all_found(),
        [
            format!("app: {IGNORED}"),
            "lib: ProcessorUnmatchedOptions(said (reported by the build's javac at sync noon))"
                .to_owned(),
        ]
    );
}

/// Each input the answer reads changes it on its own, and an edit within a
/// file that no check reads doesn't run the query again.
#[test]
fn the_answer_follows_each_input_it_reads() {
    let system =
        |module: &str, level: u8| format!("{module}: SourceLevelWithoutSystemModules({level})");
    let mut project = project().options(Options::default().module("app", &[]).module("lib", &[]));
    let query = ["compilation_diagnostics"];
    assert!(project.all_found().is_empty());

    project.edit(MAIN, "class A { int f; }");
    let (found, ran) = project.executed(&query, Project::all_found);
    assert!(found.is_empty());
    assert!(ran.is_empty(), "no option check reads a class's text");

    // The language level.
    let versions = project.db.db().language_versions().unwrap();
    versions.set_default(project.db.db_mut()).to(java(17, 25));
    let (found, ran) = project.executed(&query, Project::all_found);
    assert_eq!(found, [system("app", 17), system("lib", 17)]);
    assert_eq!(ran, query);

    // The options.
    let options = project.db.db().compiler_options().unwrap();
    let off = Arc::new(javac(&["-Xlint:-options"]));
    let by_module = options.by_module(project.db.db()).clone();
    let by_module = by_module
        .into_iter()
        .map(|(module, own)| {
            (
                module.clone(),
                if module == "lib" { off.clone() } else { own },
            )
        })
        .collect();
    options.set_by_module(project.db.db_mut()).to(by_module);
    assert_eq!(project.all_found(), [system("app", 17)]);

    // The module of a file: `app`'s files go to `lib`.
    let compilations = project.db.db().file_compilations().unwrap();
    let in_lib = [MAIN, TEST, LIB].map(|path| (project.id(path), compilation_id(LIB)));
    compilations
        .set_by_file(project.db.db_mut())
        .to(in_lib.into());
    assert!(project.all_found().is_empty());

    // The files of the workspace: the last of `app`'s goes.
    let own = [MAIN, TEST, LIB].map(|path| (project.id(path), compilation_id(path)));
    compilations.set_by_file(project.db.db_mut()).to(own.into());
    assert_eq!(project.all_found(), [system("app", 17)]);
    let workspace = project.db.db().workspace().unwrap();
    let only_lib = Arc::from([project.id(LIB)]);
    workspace.set_files(project.db.db_mut()).to(only_lib);
    assert!(project.all_found().is_empty());
}

/// A model that names files, modules and compilations no one else knows is
/// read as one that doesn't.
#[test]
fn a_model_with_dangling_names_reports_nothing_wrong() {
    let mut project = project().options(
        Options::default()
            .module("", &[])
            .compilation("gone/main", &[])
            .unpinned(&["nowhere"]),
    );
    let compilations = project.db.db().file_compilations().unwrap();
    // Every file belongs to a compilation the table doesn't describe.
    let by_file = [MAIN, TEST, LIB].map(|path| (project.id(path), compilation_id("x/y")));
    compilations
        .set_by_file(project.db.db_mut())
        .to(by_file.into());
    assert!(project.all_found().is_empty());
    compilations
        .set_compilations(project.db.db_mut())
        .to([].into());
    compilations.set_by_file(project.db.db_mut()).to([].into());
    assert!(project.all_found().is_empty());
}
