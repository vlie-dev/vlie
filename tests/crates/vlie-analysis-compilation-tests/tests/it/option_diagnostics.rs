// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the options and the language level of one compilation decide before
//! javac reads a file, as `Arguments.validate`, the file manager's
//! `Locations` and `Modules` do, each code beside options that give none.

use std::path::PathBuf;

use vlie_core::TargetVersions;
use vlie_diagnostics::{DiagnosticKind, Severity};
use vlie_salsa::{
    ClassOutputDirectory, Compilation, GeneratedClassFile, JavacOptions, ModulePlacement,
};

use crate::class_dirs::{Archives, ClassFile, Method, PUBLIC};
use crate::project::{Options, Project, java, javac, release};

const FILE: &str = "app/main/A.java";

/// Everything a workspace of one file reports that compiles with `args` at
/// `versions`.
fn reported(args: &[&str], versions: TargetVersions) -> Vec<String> {
    Project::new(&[(FILE, "class A {}")])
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

#[test]
fn a_compilation_with_javacs_defaults_reports_nothing() {
    let project = Project::new(&[(FILE, "class A {}")]).versions(java(25, 25));
    assert!(project.all_found().is_empty(), "no options at all");
    assert!(
        reported(&[], java(25, 25)).is_empty(),
        "options that say nothing"
    );
    assert!(
        Project::new(&[]).javac(&[]).all_found().is_empty(),
        "no file"
    );
}

/// REQ-6901: `Charset.forName` knows the name or an alias in any case.
#[test]
fn only_an_encoding_the_platform_lacks_is_reported() {
    expect(
        java(25, 25),
        &[
            (&["-encoding", "KLINGON"], &["UnsupportedEncoding(KLINGON)"]),
            (&["-encoding", "utf8"], &[]),
            (&["-encoding", "ISO-8859-1"], &[]),
        ],
    );
}

/// REQ-6913: `BaseFileManager.handleOption` rejects a value the location
/// can't read.
#[test]
fn a_value_a_location_rejects_is_reported_with_its_reason() {
    let options = javac(&["--module-source-path", "src/{a,b"]);
    let [(option, reason)] = &options.rejected[..] else {
        panic!("an unclosed brace: {options:?}");
    };
    assert_eq!(option, "--module-source-path");
    let report = format!("IllegalArgumentForOption({option}, {reason})");
    expect(
        java(25, 25),
        &[
            (&["--module-source-path", "src/{a,b"], &[&report]),
            (&["--module-source-path", "src/{a,b}"], &[]),
        ],
    );
}

/// REQ-6960: `Locations` warns about a path element it doesn't find, in the
/// `path` lint category, which is off unless asked for.
#[test]
fn a_missing_path_element_is_reported_under_its_lint() {
    let missing = |args| JavacOptions {
        missing_path_elements: vec![PathBuf::from("gone.jar"), PathBuf::from("lost")],
        ..javac(args)
    };
    let found = |args| {
        Project::new(&[(FILE, "class A {}")])
            .versions(java(25, 25))
            .options(Options::default().parsed(missing(args)))
            .all_found()
    };
    assert_eq!(
        found(&["-Xlint:path"]),
        ["PathElementNotFound(gone.jar)", "PathElementNotFound(lost)"]
    );
    assert!(found(&[]).is_empty());
}

/// REQ-6914, REQ-6915, REQ-6970: `-m` needs an output directory, then a
/// module source path, and then a directory for each module there.
#[test]
fn compiling_modules_by_name_needs_an_output_and_their_sources() {
    let no_output = "OutputDirRequiredWithModule()";
    let no_source_path = "ModuleSourcePathRequiredWithModule()";
    expect(
        java(25, 25),
        &[
            (&["-m", "a"], &[no_output]),
            (&["-m", "a", "--module-source-path", "src"], &[no_output]),
            (&["-m", "a", "-d", "out"], &[no_source_path]),
            (&["-d", "out"], &[]),
            (
                &["-m", "a,b", "-d", "out", "--module-source-path", "src"],
                &[
                    "ModuleNotFoundInModuleSourcePath(a)",
                    "ModuleNotFoundInModuleSourcePath(b)",
                ],
            ),
        ],
    );
    let placement = ModulePlacement::SourcePath {
        name: "a".into(),
        root: "src/a".into(),
    };
    let placed = Project::new(&[(FILE, "class A {}")])
        .versions(java(25, 25))
        .placed(&[(FILE, placement)])
        .javac(&["-m", "a,b", "-d", "out", "--module-source-path", "src"]);
    assert_eq!(placed.all_found(), ["ModuleNotFoundInModuleSourcePath(b)"]);
}

/// The build gives a class output directory outside the options, and where
/// the model doesn't say whether it does, neither check has an answer.
#[test]
fn the_output_directory_of_the_model_counts_and_an_unknown_one_reports_nothing() {
    for (directory, expected) in [
        (ClassOutputDirectory::Unknown, &[][..]),
        (
            ClassOutputDirectory::Absent,
            &["app: OutputDirRequiredWithModule()"],
        ),
        (
            ClassOutputDirectory::Present("out".into()),
            &["app: ModuleSourcePathRequiredWithModule()"],
        ),
    ] {
        let compilation = Compilation {
            class_output_dir: directory.clone(),
            ..Compilation::default()
        };
        let project = Project::new(&[(FILE, "class A {}")])
            .versions(java(25, 25))
            .modules(&[("app", &[])])
            .compilations(&[("app/main", compilation)])
            .options(Options::default().module("app", &["-m", "a"]));
        assert_eq!(project.all_found(), expected, "{directory:?}");
    }
}

/// REQ-6906 to REQ-6911: `Arguments.validate` warns about a source level it
/// will drop and about one that compiles against another release's classes.
#[test]
fn an_old_source_level_is_warned_about_unless_the_options_account_for_it() {
    let boot = "SourceLevelWithoutBootClassPath(8)";
    let source = "ObsoleteSourceLevel(8)";
    let target = "ObsoleteTargetLevel(8)";
    let suppression = "ObsoleteLevelSuppression()";
    expect(
        java(8, 25),
        &[
            (&[], &[boot, source, target, suppression]),
            (
                &["-bootclasspath", "rt.jar"],
                &[source, target, suppression],
            ),
            (&["-target", "11"], &[boot, source, suppression]),
            (&["-target", "1.8"], &[boot, source, target, suppression]),
            (&["-Xlint:-options"], &[]),
            (&["-nowarn"], &[]),
        ],
    );
    expect(release(8), &[(&[], &[source, target, suppression])]);
    expect(release(9), &[(&[], &[])]);

    let system = "SourceLevelWithoutSystemModules(9)";
    expect(
        java(9, 25),
        &[(&[], &[system]), (&["--system", "none"], &[])],
    );
    expect(java(25, 25), &[(&[], &[])]);
    expect(java(17, 17), &[(&[], &[])]);
}

/// The level of a workspace with no options at all is checked the same way.
#[test]
fn a_workspace_without_options_has_its_level_checked() {
    let project = Project::new(&[(FILE, "class A {}")]).versions(java(17, 25));
    assert_eq!(project.all_found(), ["SourceLevelWithoutSystemModules(17)"]);
    let kotlin = Project::new(&[("app/main/A.kt", "class A")]).versions(java(17, 25));
    assert!(kotlin.all_found().is_empty(), "javac compiles no file");
}

/// REQ-6954: a `-target` below the source level stops javac before its other
/// checks, and only the encoding is read by then.
#[test]
fn a_target_below_the_source_level_stops_every_later_check() {
    let conflict = |source, target| format!("SourceTargetConflict({source}, {target})");
    expect(
        java(25, 25),
        &[
            (
                &["-source", "17", "-target", "11"],
                &[&conflict("17", "11")],
            ),
            (
                &["-source", "1.8", "-target", "1.7"],
                &[&conflict("1.8", "1.7")],
            ),
            (&["-target", "17"], &[&conflict("25", "17")]),
            (&["-source", "17", "-target", "17"], &[]),
            (&["-source", "17", "-target", "21"], &[]),
            // Not a number, which `Option.TARGET` rejects itself.
            (&["-source", "17", "-target", "next"], &[]),
            (
                &[
                    "-source",
                    "17",
                    "-target",
                    "11",
                    "--add-opens",
                    "a/b=c",
                    "-Xbootclasspath:",
                    "-encoding",
                    "KLINGON",
                ],
                &["UnsupportedEncoding(KLINGON)", &conflict("17", "11")],
            ),
            // The same options without a conflict.
            (
                &["--add-opens", "a/b=c", "-Xbootclasspath:"],
                &["NoJavaLang()", "AddOpensIgnored()"],
            ),
        ],
    );
    // `--release` excludes `-target`, which the option parser reports.
    expect(release(17), &[(&["-target", "11"], &[])]);
}

/// REQ-6916, REQ-6917: Java 8 remains accepted, in either spelling, by
/// compilers that support it.
#[test]
fn supported_source_and_target_are_accepted_by_the_compiling_javac() {
    for (args, compiler) in [
        (&["-source", "8", "-target", "8"][..], 8),
        (&["-source", "1.8", "-target", "1.8"], 11),
        (&["-source", "8", "-target", "8"], 19),
        (&["-source", "8", "-target", "8"], 25),
        (&["-source", "17", "-target", "17"], 25),
    ] {
        let found = Project::new(&[(FILE, "class A {}")])
            .versions(java(compiler, compiler))
            .javac(args)
            .found(&[
                DiagnosticKind::OptionRemovedSource,
                DiagnosticKind::OptionRemovedTarget,
            ]);
        assert!(found.is_empty(), "{args:?} by javac {compiler}: {found:?}");
    }
}

/// REQ-6918, REQ-6919: a pair of options javac refuses together, and one it
/// ignores.
#[test]
fn options_that_exclude_each_other_or_do_nothing_are_reported() {
    let both = "ProcessorPathWithProcessorModulePath()";
    let none: &[&str] = &["-proc:none"];
    for (args, expected) in [
        (
            &["-processorpath", "p.jar", "--processor-module-path", "m"][..],
            &[both][..],
        ),
        (&["-processorpath", "p.jar"], &[]),
        (&["--processor-module-path", "m"], &[]),
        (
            &["--add-opens", "java.base/java.lang=ALL-UNNAMED"],
            &["AddOpensIgnored()"],
        ),
        (
            &[
                "--add-opens",
                "java.base/java.lang=ALL-UNNAMED",
                "-Xlint:-options",
            ],
            &[],
        ),
    ] {
        assert_eq!(
            reported(&[args, none].concat(), java(25, 25)),
            expected,
            "{args:?}"
        );
    }
}

/// REQ-6920, REQ-6921: a name that is no module name fails the compilation in
/// `--add-modules` and `--limit-modules`, and is skipped in the others.
#[test]
fn a_malformed_module_or_package_name_is_reported_with_its_option() {
    let fails = |option: &str, name: &str| format!("BadModuleNameForOption({option}, {name})");
    let ignored = |option: &str, name: &str| format!("BadNameForOptionIgnored({option}, {name})");
    expect(
        java(25, 25),
        &[
            (
                &["--add-modules", "a.b,1c"],
                &[&fails("--add-modules", "1c")],
            ),
            (&["--add-modules", "ALL-SYSTEM,ALL-MODULE-PATH"], &[]),
            // A name of the launcher's option that javac's own doesn't know.
            (
                &["--add-modules", "ALL-DEFAULT"],
                &[&fails("--add-modules", "ALL-DEFAULT")],
            ),
            (
                &["--add-modules", "ALL-OTHERS"],
                &[&fails("--add-modules", "ALL-OTHERS")],
            ),
            // `isValidName` is asked about no empty item.
            (&["--add-modules", "a,,b"], &[]),
            (
                &["--add-modules", "a,,1c"],
                &[&fails("--add-modules", "1c")],
            ),
            (&["--limit-modules", "a,,b"], &[]),
            (
                &["--limit-modules", "a,,1c"],
                &[&fails("--limit-modules", "1c")],
            ),
            (
                &["--limit-modules", "a-b"],
                &[&fails("--limit-modules", "a-b")],
            ),
            (
                &["--limit-modules", "ALL-SYSTEM"],
                &[&fails("--limit-modules", "ALL-SYSTEM")],
            ),
            (
                &["--add-exports", "a-b/c.1d=e,f-g,ALL-UNNAMED"],
                &[
                    &ignored("--add-exports", "a-b"),
                    &ignored("--add-exports", "c.1d"),
                    &ignored("--add-exports", "f-g"),
                ],
            ),
            (&["--add-exports", "a/b=c,ALL-UNNAMED"], &[]),
            (
                &["--add-reads", "a-b=c-d,ALL-UNNAMED,e"],
                &[
                    &ignored("--add-reads", "a-b"),
                    &ignored("--add-reads", "c-d"),
                ],
            ),
            (&["--add-reads", "a=b,ALL-UNNAMED"], &[]),
        ],
    );
}

/// REQ-6925: `Modules.checkNoAllModulePath`. A compilation compiles a named
/// module with a `module-info.java`, a module source path or a patched
/// module.
#[test]
fn all_module_path_is_rejected_only_for_a_named_module() {
    let args = ["--add-modules", "ALL-MODULE-PATH"];
    let kind = [DiagnosticKind::AllModulePathInvalid];
    let invalid = ["AllModulePathInvalid()"];
    let project = |text| Project::new(&[(FILE, text)]).versions(java(25, 25));
    assert!(project("class A {}").javac(&args).found(&kind).is_empty());
    assert_eq!(
        project("class A {}")
            .javac(&[&args[..], &["--module-source-path", "src"]].concat())
            .found(&kind),
        invalid
    );
    let patch = ModulePlacement::Patch { name: "m".into() };
    let patched = project("class A {}").placed(&[(FILE, patch)]).javac(&args);
    assert_eq!(patched.found(&kind), invalid);
    let named =
        || Project::new(&[("app/main/module-info.java", "module m {}")]).versions(java(25, 25));
    assert_eq!(named().javac(&args).found(&kind), invalid);
    assert!(
        named()
            .javac(&["--add-modules", "ALL-SYSTEM"])
            .found(&kind)
            .is_empty()
    );
}

/// ADR-0605: a class file a processor generated is read at the level and by
/// the javac of the module it was generated for.
#[test]
fn an_unreadable_generated_class_file_is_a_finding_of_its_module() {
    let archives = Archives::new();
    let old_interface = ClassFile::interface("Gen")
        .version(51, 0)
        .method(Method::new("m", "()V", PUBLIC));
    let root = archives.classes("out", &[old_interface]);
    let generated = |module: Option<&str>, class_path: &str| GeneratedClassFile {
        module: module.map(Into::into),
        name: "Gen".into(),
        root: root.clone(),
        class_path: class_path.into(),
    };
    let found = |module, class_path| {
        Project::new(&[(FILE, "class A {}"), ("lib/main/B.java", "class B {}")])
            .versions(java(25, 25))
            .modules(&[("app", &[]), ("lib", &[])])
            .options(Options::default().module("app", &[]).module("lib", &[]))
            .captured(Vec::new(), vec![generated(module, class_path)])
            .all_found()
    };
    let reason = "default method found in version 51.0 classfile";
    assert_eq!(
        found(Some("app"), "Gen.class"),
        [format!("app: GeneratedClassFileUnreadable(Gen, {reason})")]
    );
    assert!(
        found(Some("other"), "Gen.class").is_empty(),
        "no such module"
    );
    assert!(found(Some("app"), "Gone.class").is_empty(), "deleted since");
}

/// A check that the configuration turns off reports nothing, and one it gives
/// another level reports at that level.
#[test]
fn the_configuration_turns_an_option_check_off_or_sets_its_level() {
    use vlie_analysis_compilation::compilation::compilation_diagnostics;

    let kind = DiagnosticKind::AddOpensIgnored;
    let project = |level| {
        Project::new(&[(FILE, "class A {}")])
            .versions(java(25, 25))
            .javac(&["--add-opens", "a/b=c"])
            .levels(&[("app/**", kind, level)])
    };
    assert!(project(None).all_found().is_empty());
    let found = compilation_diagnostics(project(Some(Severity::Hint)).db.db());
    let levels: Vec<_> = found
        .iter()
        .map(|f| (f.diagnostic.kind, f.severity))
        .collect();
    assert_eq!(levels, [(kind, Severity::Hint)]);
    assert_eq!(found[0].lint, Some("options"));
}
