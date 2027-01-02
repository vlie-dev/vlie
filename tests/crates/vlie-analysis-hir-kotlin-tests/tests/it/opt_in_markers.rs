// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which annotation is an error-level experimental marker, which use
//! requires it, and how often its level is read.

use vlie_analysis_hir_context::run_hir_checks;
use vlie_analysis_hir_kotlin::hir::body_checks;
use vlie_diagnostics::DiagnosticKind::KOptInUsageError;
use vlie_salsa::{Db, SourceFile};

use crate::support::{OPT_IN, Project, executions};

/// The marker `Marker` under the annotations `meta`, and a use of what it
/// marks, which the check must report when `reported`.
#[track_caller]
fn assert_marker(meta: &str, reported: bool) {
    let used = if reported { "«api()»" } else { "api()" };
    let source = format!(
        "\
package app
import kotlin.RequiresOptIn.Level.ERROR as Fatal
import kotlin.RequiresOptIn.Level.WARNING as Advisory
enum class Other {{ WARNING, ERROR, NOTE }}
annotation class Plain(val level: Other = Other.ERROR)
{meta} annotation class Marker
@Marker fun api() {{}}
fun use() {{ {used} }}
"
    );
    let found = Project::new(&[OPT_IN], &source).expect(KOptInUsageError);
    let expected: &[[&str; 2]] = if reported { &[["api", "Marker"]] } else { &[] };
    assert_eq!(found, expected, "meta-annotation: {meta}");
}

/// kotlinc reads the level by its entry's name, and takes an omitted one as
/// an error.
#[test]
fn a_marker_requires_an_opt_in_unless_its_level_is_warning() {
    for (meta, reported) in [
        ("@RequiresOptIn", true),
        ("@RequiresOptIn()", true),
        ("@RequiresOptIn(\"unstable\")", true),
        ("@RequiresOptIn(message = \"unstable\")", true),
        ("@RequiresOptIn(level = RequiresOptIn.Level.ERROR)", true),
        ("@RequiresOptIn(level = RequiresOptIn.Level.WARNING)", false),
        ("@RequiresOptIn(\"unstable\", missing = 1)", true),
        (
            "@RequiresOptIn(\"unstable\", RequiresOptIn.Level.ERROR)",
            true,
        ),
        (
            "@RequiresOptIn(\"unstable\", RequiresOptIn.Level.WARNING)",
            false,
        ),
        (
            "@RequiresOptIn(\"unstable\", level = RequiresOptIn.Level.WARNING)",
            false,
        ),
        (
            "@RequiresOptIn(level = RequiresOptIn.Level.WARNING, message = \"unstable\")",
            false,
        ),
        ("@RequiresOptIn(level = Fatal)", true),
        ("@RequiresOptIn(level = Advisory)", false),
        ("@RequiresOptIn(level = ((Fatal)))", true),
        ("@RequiresOptIn(level = ((Advisory)))", false),
        (
            "@RequiresOptIn(level = kotlin.RequiresOptIn.Level.WARNING)",
            false,
        ),
        // `Experimental` takes its level first.
        ("@Experimental", true),
        ("@Experimental(Experimental.Level.ERROR)", true),
        ("@Experimental(Experimental.Level.WARNING)", false),
        ("@Experimental(level = Experimental.Level.WARNING)", false),
    ] {
        assert_marker(meta, reported);
    }
}

/// The entry's name decides, whichever enum declares it, and a level that
/// resolves to no entry is unknown.
#[test]
fn a_level_is_the_enum_entry_it_resolves_to() {
    for (level, reported) in [
        ("Other.ERROR", true),
        ("Other.NOTE", true),
        ("Other.WARNING", false),
        ("Other.MISSING", false),
        ("Missing.ERROR", false),
        ("missing", false),
        ("()", false),
        ("\"ERROR\"", false),
        ("Other.valueOf(\"ERROR\")", false),
    ] {
        assert_marker(&format!("@RequiresOptIn(level = {level})"), reported);
    }
}

#[test]
fn only_kotlins_meta_annotations_make_a_marker() {
    for (meta, reported) in [
        ("@kotlin.RequiresOptIn", true),
        ("", false),
        ("@Plain", false),
        ("@Plain(level = Other.ERROR)", false),
        ("@Missing", false),
        ("@OptIn(Marker::class)", false),
        // The level belongs to the meta-annotation, in any place.
        (
            "@Plain(Other.ERROR) @RequiresOptIn(level = Advisory)",
            false,
        ),
        ("@Plain(Other.WARNING) @RequiresOptIn(level = Fatal)", true),
    ] {
        assert_marker(meta, reported);
    }
}

/// An import under another name is the same annotation, and takes its own
/// name out of the file's default imports.
#[test]
fn a_renamed_meta_annotation_makes_a_marker() {
    let found = Project::new(
        &[OPT_IN],
        "\
import kotlin.RequiresOptIn as Renamed
@Renamed annotation class First
@Renamed(level = Renamed.Level.WARNING) annotation class Mild
@RequiresOptIn annotation class Unresolved
@First fun first() {}
@Mild fun mild() {}
@Unresolved fun unresolved() {}
fun use() { «first()»; mild(); unresolved() }
",
    )
    .expect(KOptInUsageError);
    assert_eq!(found, [["first", "First"]]);
}

/// A class of the meta-annotation's name in another package, or nested in
/// one of `kotlin`, is another class.
#[test]
fn a_class_named_as_the_meta_annotation_makes_no_marker() {
    for source in [
        "package app\nannotation class RequiresOptIn\n@RequiresOptIn annotation class Marker\n\
         @Marker fun api() {}\nfun use() = api()",
        "import kotlin.Outer.RequiresOptIn\n@RequiresOptIn annotation class Marker\n\
         @Marker fun api() {}\nfun use() = api()",
    ] {
        let nested = "package kotlin\nclass Outer { annotation class RequiresOptIn }";
        Project::new(&[OPT_IN, nested], source).expect(KOptInUsageError);
    }
}

#[test]
fn an_annotation_that_is_no_marker_requires_nothing() {
    Project::new(
        &[OPT_IN],
        "\
@RequiresOptIn class NoAnnotationClass
annotation class Plain
@NoAnnotationClass fun first() {}
@Plain fun second() {}
@Missing fun third() {}
fun fourth() {}
fun use() { first(); second(); third(); fourth(); missing() }
",
    )
    .expect(KOptInUsageError);
}

/// A marker is found where the declaration it marks is written, not where
/// it is used.
#[test]
fn a_marker_is_resolved_in_the_scope_of_the_declaration() {
    let library = "\
package lib
import kotlin.RequiresOptIn
import markers.Far
import markers.Far as Aliased
@Far fun far() {}
@Aliased fun aliased() {}
@markers.Far fun qualified() {}
class Api {
    @RequiresOptIn annotation class Inner
    @Inner fun inner() {}
    @Far val property = 1
    class Nested { @Inner fun nested() {} }
}
@Api.Inner fun outside() {}
@Inner fun unresolved() {}
";
    let markers = "package markers\n@RequiresOptIn annotation class Far";
    let found = Project::new(
        &[OPT_IN, markers, library],
        "\
package app
import lib.*
annotation class Far
annotation class Inner
fun use(api: Api, nested: Api.Nested) {
    «far()»
    «aliased()»
    «qualified()»
    «api.inner()»
    «api.property»
    «nested.nested()»
    «outside()»
    unresolved()
}
",
    )
    .expect(KOptInUsageError);
    assert_eq!(
        found,
        [
            ["far", "Far"],
            ["aliased", "Far"],
            ["qualified", "Far"],
            ["inner", "Inner"],
            ["property", "Far"],
            ["nested", "Inner"],
            ["outside", "Inner"],
        ]
    );
}

/// The report covers the use with its receiver and names the function or
/// property, or the class of a constructor.
#[test]
fn every_resolved_use_of_a_marked_declaration_is_reported() {
    let found = Project::new(
        &[OPT_IN],
        "\
@RequiresOptIn annotation class Marker
@Marker fun top() = 1
@Marker val value = 1
@Marker var state = 1
@Marker class Made
@Marker fun String.extended() = 1
class Api @Marker constructor() {
    @Marker constructor(n: Int) : this(@OptIn(Marker::class) n, \"\")
    constructor(n: Int, s: String)
    @Marker fun call() = 1
    @Marker val field = 1
    fun implicit() { «call()»; «field»; «this.call()» }
    companion object { @Marker fun shared() = 1 }
}
fun use(api: Api, maybe: Api?) {
    «top()»
    «value»
    «Made()»
    «Api()»
    «Api(1)»
    Api(1, \"\")
    «api.call()»
    «maybe?.call()»
    «api.field»
    «maybe?.field»
    «Api.shared()»
    «\"\".extended()»
    («top()») + 1
    \"${«top()»}\"
}
",
    )
    .expect(KOptInUsageError);
    let names: Vec<_> = found.iter().map(|args| args[0].as_str()).collect();
    assert_eq!(
        names,
        [
            "call", "field", "call", "top", "value", "Made", "Api", "Api", "call", "call", "field",
            "field", "shared", "extended", "top", "top"
        ]
    );
    assert!(found.iter().all(|args| args[1] == "Marker"));
}

/// Each marker of a declaration and of its class is required, and one that
/// both bear only once.
#[test]
fn a_use_is_reported_once_for_each_marker_it_requires() {
    let found = Project::new(
        &[OPT_IN],
        "\
@RequiresOptIn annotation class First
@RequiresOptIn annotation class Second
@RequiresOptIn(level = RequiresOptIn.Level.WARNING) annotation class Mild
@First @Second @Mild fun both() {}
@First class Api {
    @Second fun other() {}
    @First fun same() {}
}
fun use(@OptIn(First::class) api: Api) {
    ««both()»»
    ««api.other()»»
    «api.same()»
}
",
    )
    .expect(KOptInUsageError);
    assert_eq!(
        found,
        [
            ["both", "First"],
            ["both", "Second"],
            ["other", "Second"],
            ["other", "First"],
            ["same", "First"],
        ]
    );
}

#[test]
fn a_local_or_a_type_is_no_marked_use() {
    Project::new(
        &[OPT_IN],
        "\
@RequiresOptIn annotation class Marker
@Marker object Single
fun use(api: Int) {
    val local = api
    local
    api
    { 1 }
    missing.call()
}
",
    )
    .expect(KOptInUsageError);
}

const MARKER: &str = "package api\n\
    @RequiresOptIn(level = RequiresOptIn.Level.ERROR) annotation class Marker";

/// The level of a marker is read once, however many calls, bodies and files
/// use what it marks, and read again when its file changes.
#[test]
fn a_marker_level_is_read_once_across_calls_bodies_and_files() {
    let uses = "package api\n@Marker fun call() {}\nfun f() { «call()»; «call()» }\n\
                fun g() { «call()» }\n@Marker fun accepted() { call(); call() }";
    let second = "package api\nfun h() { call(); call() }";
    let (mut project, logs) = Project::logged(&[OPT_IN, MARKER, second], uses);
    executions(&logs, "requires_opt_in");
    let second = project.library(2);
    let others = |project: &Project| project.findings_in(second, KOptInUsageError).len();

    project.expect(KOptInUsageError);
    assert_eq!(others(&project), 2);
    assert_eq!(executions(&logs, "requires_opt_in"), 1);

    project.edit_library(1, &MARKER.replace("ERROR", "WARNING"));
    assert!(project.findings(KOptInUsageError).is_empty());
    assert_eq!(others(&project), 0);
    assert_eq!(executions(&logs, "requires_opt_in"), 1);

    project.edit_library(1, MARKER);
    project.expect(KOptInUsageError);
    assert_eq!(others(&project), 2);
    assert_eq!(executions(&logs, "requires_opt_in"), 1);
}

/// The flag belongs to the marker and its compilation view, so an edit of a
/// use, of an annotation that covers one, or of the accepted markers reads no
/// marker again. Removing the meta-annotation does.
#[test]
fn only_an_edit_of_the_marker_reads_its_level_again() {
    let uses = |body: &str| format!("package api\n@Marker fun call() {{}}\n{body}");
    let (mut project, logs) = Project::logged(&[OPT_IN, MARKER], &uses("fun f() { «call()» }"));
    executions(&logs, "requires_opt_in");
    project.expect(KOptInUsageError);
    assert_eq!(executions(&logs, "requires_opt_in"), 1);

    for body in [
        "fun f() { «call()»; «call()» }",
        "@OptIn(Marker::class) fun f() { call() }",
        "@Marker fun f() { call() }\nfun g() { «call()» }",
    ] {
        project.edit(&uses(body));
        project.expect(KOptInUsageError);
        assert_eq!(executions(&logs, "requires_opt_in"), 0, "body: {body}");
    }

    let plain = "package api\nannotation class Marker";
    project.edit_library(1, plain);
    project.edit(&uses("fun f() { call() }"));
    project.expect(KOptInUsageError);
    assert_eq!(executions(&logs, "requires_opt_in"), 1);
}

/// The number of K15001 in `file`, memoized as the analysis memoizes the
/// diagnostics of a file.
#[salsa::tracked(returns(copy))]
fn opt_in_errors(db: &dyn Db, file: SourceFile) -> usize {
    run_hir_checks(db, file, &body_checks()[..1], &[]).len()
}

/// An edit of the marker's file that keeps its level leaves the files that
/// use the marker alone.
#[test]
fn an_edit_that_keeps_the_level_checks_no_using_file_again() {
    let uses = "package api\n@Marker fun call() {}\nfun f() { «call()» }";
    let (mut project, logs) = Project::logged(&[OPT_IN, MARKER], uses);
    assert_eq!(opt_in_errors(project.db.db(), project.file), 1);
    executions(&logs, "opt_in_errors");

    let commented = MARKER.replace("annotation class", "/* same */ annotation class");
    project.edit_library(1, &commented);
    assert_eq!(opt_in_errors(project.db.db(), project.file), 1);
    let events = logs.lock().take().unwrap_or_default();
    let ran = |name: &str| events.iter().filter(|e| e.contains(name)).count();
    assert_eq!(ran("requires_opt_in("), 1, "the level is read again");
    assert_eq!(ran("opt_in_errors("), 0, "and its callers are not");
}
