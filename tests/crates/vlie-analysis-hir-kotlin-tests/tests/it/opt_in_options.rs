// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The markers a compilation accepts by kotlinc's `-opt-in` option.

use std::collections::BTreeMap;
use std::sync::Arc;

use salsa::Setter;
use vlie_diagnostics::DiagnosticKind::KOptInUsageError;
use vlie_salsa::{
    Compilation, CompilationId, FileCompilations, KotlincOptions, SourceFile, TestDb,
};

use crate::support::{OPT_IN, Project};

/// Uses of an API of each of five markers.
const USES: &str = "\
package api
@RequiresOptIn annotation class Internal
@RequiresOptIn annotation class Preview
@Internal fun internalApi() {}
@Preview fun previewApi() {}
class Api { @RequiresOptIn annotation class Nested }
@Api.Nested fun nestedApi() {}
@RequiresOptIn annotation class `Api$Dollar`
@`Api$Dollar` fun dollarApi() {}
fun caller() { internalApi(); previewApi(); nestedApi(); dollarApi() }
";

const INTERNAL: (&str, &str) = ("internalApi", "Internal");
const PREVIEW: (&str, &str) = ("previewApi", "Preview");
const NESTED: (&str, &str) = ("nestedApi", "Nested");
const DOLLAR: (&str, &str) = ("dollarApi", "Api$Dollar");

/// The names reported in `project`, and those of their markers.
#[track_caller]
fn assert_reported(project: &Project, options: &[&str], expected: &[(&str, &str)]) {
    let found = project.findings(KOptInUsageError);
    let found: Vec<_> = found
        .iter()
        .map(|d| (d.args[0].as_str(), d.args[1].as_str()))
        .collect();
    assert_eq!(found, expected, "options: {options:?}");
}

/// kotlinc accepts a use of every marker the module's `-opt-in` options
/// name, and still reports the markers they don't.
#[test]
fn a_compiler_opt_in_option_accepts_only_the_markers_it_names() {
    let mut project = Project::new(&[OPT_IN], USES);
    for (options, expected) in [
        (&[][..], &[INTERNAL, PREVIEW, NESTED, DOLLAR][..]),
        (&["-opt-in=api.Internal"], &[PREVIEW, NESTED, DOLLAR]),
        (&["-opt-in", "api.Internal"], &[PREVIEW, NESTED, DOLLAR]),
        (&["-Xopt-in=api.Internal"], &[PREVIEW, NESTED, DOLLAR]),
        (&["-opt-in=api.Internal,api.Preview"], &[NESTED, DOLLAR]),
        (
            &[
                "-opt-in=api.Internal",
                "-opt-in=api.Api.Nested",
                "-opt-in=api.Api$Dollar",
            ],
            &[PREVIEW],
        ),
        // A `$` belongs to a class's name: it is no nesting separator.
        (
            &[
                "-opt-in=api.Internal",
                "-opt-in=api.Preview",
                "-opt-in=api.Api$Nested",
                "-opt-in=api.Api.Dollar",
            ],
            &[NESTED, DOLLAR],
        ),
        // A marker is named in full.
        (
            &[
                "-opt-in=Internal",
                "-opt-in=api",
                "-opt-in=api.Internal.More",
            ],
            &[INTERNAL, PREVIEW, NESTED, DOLLAR],
        ),
        // Any other option accepts nothing.
        (&["-Werror"], &[INTERNAL, PREVIEW, NESTED, DOLLAR]),
    ] {
        project.set_options(options);
        assert_reported(&project, options, expected);
    }
}

#[test]
fn a_marker_of_the_root_package_is_named_by_its_class_alone() {
    let uses = USES.replace("package api\n", "");
    let options = &["-opt-in=Internal", "-opt-in=Api.Nested"];
    let project = Project::new(&[OPT_IN], &uses).options(options);
    assert_reported(&project, options, &[PREVIEW, DOLLAR]);
}

/// The reports follow an edit of the module's options in one database, and
/// an edit leaves the reports of every other marker as they were.
#[test]
fn an_edit_of_the_options_updates_the_reports() {
    let mut project = Project::new(&[OPT_IN], USES);
    assert_reported(&project, &[], &[INTERNAL, PREVIEW, NESTED, DOLLAR]);
    for (options, expected) in [
        (
            &["-opt-in=api.Internal"][..],
            &[PREVIEW, NESTED, DOLLAR][..],
        ),
        (&["-opt-in=api.Preview"], &[INTERNAL, NESTED, DOLLAR]),
        (&[], &[INTERNAL, PREVIEW, NESTED, DOLLAR]),
    ] {
        project.set_options(options);
        assert_reported(&project, options, expected);
    }
}

/// An option accepts a marker in its own compilation: another one's files
/// that use the same API are still reported.
#[test]
fn an_option_accepts_a_marker_in_its_own_compilation_alone() {
    let mut db = TestDb::new();
    db.add_kotlin(OPT_IN);
    let (file_a, id_a) = db.add_kotlin(
        "\
package p
@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class Exp
@Exp
fun callExp(): Int = 1
fun useA(): Int = callExp()
",
    );
    let (file_b, id_b) = db.add_kotlin("package p\nfun useB(): Int = callExp()\n");
    db.seal_workspace();
    let named = |module: &str| CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let compilations = |args_a: &[&str], args_b: &[&str]| {
        let of = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(ToString::to_string).collect();
            Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(&args))),
                ..Compilation::default()
            }
        };
        BTreeMap::from([(named("app"), of(args_a)), (named("other"), of(args_b))])
    };
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(id_a, named("app")), (id_b, named("other"))]),
        compilations(&[], &[]),
    );
    db.db_mut().set_file_compilations(table);
    let mut project = Project::over(db, file_a);
    let counts = |project: &Project| {
        let count = |file: SourceFile| project.findings_in(file, KOptInUsageError).len();
        [count(file_a), count(file_b)]
    };
    assert_eq!(counts(&project), [1, 1]);
    for (args_a, args_b, expected) in [
        (&["-opt-in=p.Exp"][..], &[][..], [0, 1]),
        (&["-opt-in=p.Other"], &["-Xopt-in=p.Exp"], [1, 0]),
        (&["-opt-in=p.Exp"], &["-opt-in=p.Exp"], [0, 0]),
    ] {
        table
            .set_compilations(project.db.db_mut())
            .to(compilations(args_a, args_b));
        assert_eq!(
            counts(&project),
            expected,
            "app: {args_a:?}, other: {args_b:?}"
        );
    }
}
